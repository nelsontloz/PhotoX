//! Single-writer persistence for the app state.
//!
//! `Store` owns the in-memory document behind a mutex and sends coalesced
//! snapshots to a dedicated writer thread. The writer performs atomic
//! tmp + fsync + rename writes; the app loop never blocks on disk I/O except
//! for explicit `flush`.

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use crate::model::{QueueStats, StoreState};

enum WriterMsg {
    Snapshot(String),
    Flush(SyncSender<Result<(), String>>),
    Shutdown,
}

struct WriterHandle {
    tx: Sender<WriterMsg>,
    join: Option<JoinHandle<()>>,
}

pub struct Store {
    path: PathBuf,
    state: Mutex<StoreState>,
    writer: Mutex<Option<WriterHandle>>,
    recovered_from_corrupt: bool,
    revision: AtomicU64,
}

impl Store {
    /// Loads the state file (fresh state when missing or unreadable). A corrupt
    /// file is preserved beside the store as `.corrupt` before defaults apply.
    pub fn open(path: impl Into<PathBuf>) -> Result<Arc<Self>, String> {
        let path = path.into();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("create store dir {}: {e}", parent.display()))?;
        }
        let mut recovered = false;
        let state = match fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<StoreState>(&bytes) {
                Ok(state) => state,
                Err(_) => {
                    let bad_path = path.with_extension("json.corrupt");
                    let _ = fs::write(&bad_path, &bytes);
                    recovered = true;
                    StoreState::default()
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => StoreState::default(),
            Err(e) => return Err(format!("read store {}: {e}", path.display())),
        };

        let (tx, rx) = mpsc::channel::<WriterMsg>();
        let write_path = path.clone();
        let join = std::thread::Builder::new()
            .name("photox-store-writer".into())
            .spawn(move || writer_loop(write_path, rx))
            .map_err(|e| format!("spawn store writer: {e}"))?;

        Ok(Arc::new(Self {
            path,
            state: Mutex::new(state),
            writer: Mutex::new(Some(WriterHandle {
                tx,
                join: Some(join),
            })),
            recovered_from_corrupt: recovered,
            revision: AtomicU64::new(0),
        }))
    }

    pub fn recovered_from_corrupt(&self) -> bool {
        self.recovered_from_corrupt
    }

    pub fn path(&self) -> &PathBuf {
        &self.path
    }

    pub fn read<T>(&self, f: impl FnOnce(&StoreState) -> T) -> T {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        f(&guard)
    }

    /// Advances on every mutation so cached views can skip rebuilding.
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    /// Mutates the state and schedules an atomic snapshot write. All mutations
    /// go through this lock, so callers never observe a half-applied change.
    pub fn mutate<T>(&self, f: impl FnOnce(&mut StoreState) -> T) -> T {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let out = f(&mut guard);
        self.revision.fetch_add(1, Ordering::Release);
        if let Ok(json) = serde_json::to_string(&*guard)
            && let Some(handle) = self
                .writer
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
        {
            let _ = handle.tx.send(WriterMsg::Snapshot(json));
        }
        out
    }

    /// Schedules a snapshot without mutating state.
    pub fn commit(&self) {
        let json = {
            let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            serde_json::to_string(&*guard).ok()
        };
        if let Some(json) = json
            && let Some(handle) = self
                .writer
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
        {
            let _ = handle.tx.send(WriterMsg::Snapshot(json));
        }
    }

    /// Waits until every snapshot queued so far has been written.
    pub fn flush(&self) -> Result<(), String> {
        self.commit();
        let (tx, rx) = mpsc::sync_channel(1);
        {
            let guard = self.writer.lock().unwrap_or_else(|e| e.into_inner());
            let handle = guard
                .as_ref()
                .ok_or_else(|| "store writer closed".to_string())?;
            handle
                .tx
                .send(WriterMsg::Flush(tx))
                .map_err(|_| "store writer closed".to_string())?;
        }
        rx.recv()
            .unwrap_or_else(|_| Err("store writer closed".to_string()))
    }

    pub fn stats(&self) -> QueueStats {
        self.read(crate::model::queue_stats_in)
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        if let Some(mut handle) = self.writer.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = handle.tx.send(WriterMsg::Shutdown);
            if let Some(join) = handle.join.take() {
                let _ = join.join();
            }
        }
    }
}

fn writer_loop(path: PathBuf, rx: mpsc::Receiver<WriterMsg>) {
    while let Ok(msg) = rx.recv() {
        match msg {
            WriterMsg::Shutdown => break,
            WriterMsg::Flush(ack) => {
                let _ = ack.send(Ok(()));
            }
            WriterMsg::Snapshot(first) => {
                // Coalesce consecutive snapshots: only the newest state matters.
                let mut latest = first;
                let mut flushes: Vec<SyncSender<Result<(), String>>> = Vec::new();
                let mut shutdown = false;
                while let Ok(next) = rx.try_recv() {
                    match next {
                        WriterMsg::Snapshot(json) => latest = json,
                        WriterMsg::Flush(ack) => flushes.push(ack),
                        WriterMsg::Shutdown => {
                            shutdown = true;
                            break;
                        }
                    }
                }
                let result = write_atomic(&path, &latest);
                for ack in flushes {
                    let _ = ack.send(result.clone());
                }
                if shutdown {
                    return;
                }
            }
        }
    }
}

fn write_atomic(path: &PathBuf, json: &str) -> Result<(), String> {
    let parent = path.parent().unwrap_or_else(|| std::path::Path::new("."));
    fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
    let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
    {
        let mut file =
            fs::File::create(&tmp).map_err(|e| format!("create {}: {e}", tmp.display()))?;
        file.write_all(json.as_bytes())
            .map_err(|e| format!("write {}: {e}", tmp.display()))?;
        file.sync_all()
            .map_err(|e| format!("sync {}: {e}", tmp.display()))?;
    }
    fs::rename(&tmp, path).map_err(|e| format!("rename {}: {e}", tmp.display()))?;
    if let Ok(dir) = fs::File::open(parent) {
        let _ = dir.sync_all();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AppSettings, QueueRow, UploadState};
    use chrono::Utc;

    #[test]
    fn revision_advances_on_mutate_only() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("store.json")).unwrap();
        assert_eq!(store.revision(), 0);
        store.mutate(|s| s.settings.include_videos = true);
        assert_eq!(store.revision(), 1);
        store.read(|_| ());
        assert_eq!(store.revision(), 1);
        store.mutate(|s| s.settings.include_videos = false);
        assert_eq!(store.revision(), 2);
    }

    #[test]
    fn loads_default_and_persists_atomically() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.json");
        let store = Store::open(&path).unwrap();
        assert!(!store.recovered_from_corrupt());
        store.mutate(|s| {
            s.settings.include_videos = true;
            s.meta
                .insert("scanWatermark".into(), "2025-01-01T00:00:00Z".into());
        });
        store.flush().unwrap();
        drop(store);

        let reopen = Store::open(&path).unwrap();
        assert!(!reopen.recovered_from_corrupt());
        reopen.read(|s| {
            assert!(s.settings.include_videos);
            assert_eq!(
                s.meta.get("scanWatermark").map(String::as_str),
                Some("2025-01-01T00:00:00Z")
            );
        });
    }

    #[test]
    fn corrupt_file_recovers_without_crashing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.json");
        fs::write(&path, b"{not json").unwrap();
        let store = Store::open(&path).unwrap();
        assert!(store.recovered_from_corrupt());
        assert!(path.with_extension("json.corrupt").exists());
        store.read(|s| assert_eq!(s.settings, AppSettings::default()));
    }

    #[test]
    fn coalesces_snapshots_and_flush_sees_latest() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.json");
        let store = Store::open(&path).unwrap();
        for i in 0..50 {
            store.mutate(|s| {
                s.meta.insert("counter".into(), i.to_string());
            });
        }
        store.flush().unwrap();
        let saved: StoreState = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved.meta.get("counter").map(String::as_str), Some("49"));
    }

    #[test]
    fn queue_row_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("store.json")).unwrap();
        let candidate = crate::model::AssetCandidate {
            local_id: "asset-1".into(),
            platform: "android".into(),
            kind: crate::model::MediaKind::Photo,
            file_name: "a.jpg".into(),
            mime_type: "image/jpeg".into(),
            size_bytes: 42,
            taken_at: None,
            modified_at: None,
            folder_id: Some("folder".into()),
        };
        let row = QueueRow::new(&candidate, Utc::now());
        store.mutate(|s| {
            s.rows.insert("asset-1".into(), row.clone());
        });
        store.flush().unwrap();
        drop(store);
        let reopened = Store::open(dir.path().join("store.json")).unwrap();
        reopened.read(|s| {
            let saved = s.rows.get("asset-1").unwrap();
            assert_eq!(saved.state, UploadState::Discovered);
            assert_eq!(saved.size_bytes, 42);
            assert_eq!(saved.folder_id.as_deref(), Some("folder"));
        });
    }
}
