use std::collections::BTreeMap;

use chrono::{DateTime, Utc};

use crate::infra::store::Store;
use crate::model::{
    AssetCandidate, PartReceipt, QueueRow, QueueStats, UploadState, content_changed, known_size,
    part_key, queue_stats_in,
};

pub const META_SCAN_WATERMARK: &str = "scanWatermark";

/// Adds every candidate atomically, preserving unchanged row progress and
/// resetting rows whose content changed.
pub fn enqueue_all(store: &Store, candidates: &[AssetCandidate], now: DateTime<Utc>) -> usize {
    if candidates.is_empty() {
        return 0;
    }
    store.mutate(|state| {
        let mut inserted = 0usize;
        for candidate in candidates {
            match state.rows.get_mut(&candidate.local_id) {
                None => {
                    inserted += 1;
                    let row = QueueRow::new(candidate, now);
                    state.rows.insert(candidate.local_id.clone(), row);
                }
                Some(previous) => {
                    if content_changed(previous, candidate) {
                        let discovered = previous.discovered_at;
                        previous.reset_for_new_content(candidate, now);
                        previous.discovered_at = discovered;
                    } else {
                        previous.platform = candidate.platform.clone();
                        previous.kind = candidate.kind;
                        previous.size_bytes = known_size(candidate.size_bytes, previous.size_bytes);
                        previous.taken_at = candidate.taken_at;
                        previous.modified_at = candidate.modified_at;
                        previous.file_name = Some(candidate.file_name.clone());
                        previous.mime_type = Some(candidate.mime_type.clone());
                        if candidate.folder_id.is_some() {
                            previous.folder_id = candidate.folder_id.clone();
                        }
                    }
                }
            }
        }
        inserted
    })
}

pub fn by_local_id(store: &Store, local_id: &str) -> Option<QueueRow> {
    store.read(|state| state.rows.get(local_id).cloned())
}

pub fn update_row(
    store: &Store,
    local_id: &str,
    f: impl FnOnce(&mut QueueRow),
) -> Option<QueueRow> {
    store.mutate(|state| {
        let row = state.rows.get_mut(local_id)?;
        f(row);
        Some(row.clone())
    })
}

pub fn next_batch(store: &Store, limit: usize, now: DateTime<Utc>) -> Vec<QueueRow> {
    if limit == 0 {
        return Vec::new();
    }
    store.read(|state| {
        let mut rows: Vec<QueueRow> = state
            .rows
            .values()
            .filter(|row| {
                !row.state.is_terminal() && row.next_attempt_at.is_none_or(|due| due <= now)
            })
            .cloned()
            .collect();
        rows.sort_by(|a, b| {
            let a_due = a.next_attempt_at.is_some();
            let b_due = b.next_attempt_at.is_some();
            a.next_attempt_at
                .is_some()
                .cmp(&b.next_attempt_at.is_some())
                .then_with(|| {
                    if a_due && b_due {
                        a.next_attempt_at.cmp(&b.next_attempt_at)
                    } else {
                        std::cmp::Ordering::Equal
                    }
                })
                .then_with(|| match (a.taken_at, b.taken_at) {
                    (Some(x), Some(y)) => y.cmp(&x),
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => std::cmp::Ordering::Equal,
                })
                .then_with(|| a.discovered_at.cmp(&b.discovered_at))
                .then_with(|| a.local_id.cmp(&b.local_id))
        });
        rows.truncate(limit);
        rows
    })
}

pub fn states_for(store: &Store, ids: &[String]) -> BTreeMap<String, UploadState> {
    store.read(|state| {
        ids.iter()
            .filter_map(|id| state.rows.get(id).map(|row| (id.clone(), row.state)))
            .collect()
    })
}

pub fn server_ids_for(store: &Store, ids: &[String]) -> BTreeMap<String, String> {
    store.read(|state| {
        ids.iter()
            .filter_map(|id| {
                state.rows.get(id).and_then(|row| {
                    row.server_asset_id
                        .as_ref()
                        .map(|asset_id| (id.clone(), asset_id.clone()))
                })
            })
            .collect()
    })
}

pub fn unlinked_uploaded(store: &Store, limit: usize) -> Vec<QueueRow> {
    if limit == 0 {
        return Vec::new();
    }
    store.read(|state| {
        let mut rows: Vec<QueueRow> = state
            .rows
            .values()
            .filter(|row| {
                matches!(row.state, UploadState::Uploaded | UploadState::Duplicate)
                    && row.album_linked_at.is_none()
                    && row.folder_id.is_some()
            })
            .cloned()
            .collect();
        rows.sort_by(|a, b| {
            a.discovered_at
                .cmp(&b.discovered_at)
                .then_with(|| a.local_id.cmp(&b.local_id))
        });
        rows.truncate(limit);
        rows
    })
}

pub fn mark_album_linked(store: &Store, local_ids: &[String], now: DateTime<Utc>) {
    if local_ids.is_empty() {
        return;
    }
    store.mutate(|state| {
        for id in local_ids {
            if let Some(row) = state.rows.get_mut(id) {
                row.album_linked_at = Some(now);
            }
        }
    });
}

pub fn forget_folder_album(store: &Store, folder_id: &str) {
    store.mutate(|state| {
        for row in state.rows.values_mut() {
            if row.folder_id.as_deref() == Some(folder_id) {
                row.album_linked_at = None;
            }
        }
    });
}

pub fn mark_parts_pending(store: &Store, local_id: &str) {
    update_row(store, local_id, |row| {
        row.state = UploadState::Pending;
        row.next_attempt_at = None;
        row.last_error = None;
        row.error_code = None;
    });
}

pub fn record_part_ack(
    store: &Store,
    upload_id: &str,
    part_index: u32,
    bytes: u64,
    sha256: Option<String>,
    now: DateTime<Utc>,
) {
    store.mutate(|state| {
        state.parts.insert(
            part_key(upload_id, part_index),
            PartReceipt {
                upload_id: upload_id.to_string(),
                part_index,
                bytes,
                sha256,
                acknowledged_at: Some(now),
            },
        );
    });
}

pub fn parts_for(store: &Store, upload_id: &str) -> Vec<PartReceipt> {
    store.read(|state| {
        let mut parts: Vec<PartReceipt> = state
            .parts
            .values()
            .filter(|p| p.upload_id == upload_id)
            .cloned()
            .collect();
        parts.sort_by_key(|p| p.part_index);
        parts
    })
}

pub fn clear_parts(store: &Store, upload_id: &str) {
    store.mutate(|state| {
        state.parts.retain(|_, p| p.upload_id != upload_id);
    });
}

pub fn reset_interrupted(store: &Store) {
    store.mutate(|state| {
        for row in state.rows.values_mut() {
            if row.state.is_interrupted() {
                row.state = UploadState::Pending;
            }
        }
    });
}

pub fn retry_failed(store: &Store) -> usize {
    store.mutate(|state| {
        let mut moved = 0;
        for row in state.rows.values_mut() {
            if row.state.is_failed() {
                row.state = UploadState::Pending;
                row.attempts = 0;
                row.next_attempt_at = None;
                row.last_error = None;
                row.error_code = None;
                row.upload_id = None;
                row.part_size = None;
                row.part_count = None;
                row.protocol = None;
                moved += 1;
            }
        }
        moved
    })
}

pub fn requeue_now(store: &Store, local_ids: &[String]) -> usize {
    store.mutate(|state| {
        let mut moved = 0;
        for id in local_ids {
            if let Some(row) = state.rows.get_mut(id)
                && matches!(
                    row.state,
                    UploadState::FailedRetryable
                        | UploadState::FailedPermanent
                        | UploadState::SkippedQuota
                )
            {
                row.state = UploadState::Pending;
                row.attempts = 0;
                row.next_attempt_at = None;
                row.last_error = None;
                row.error_code = None;
                row.upload_id = None;
                row.part_size = None;
                row.part_count = None;
                row.protocol = None;
                moved += 1;
            }
        }
        moved
    })
}

pub fn clear_non_terminal(store: &Store) -> usize {
    store.mutate(|state| {
        let before = state.rows.len();
        state.rows.retain(|_, row| row.state.is_terminal());
        before - state.rows.len()
    })
}

pub fn wipe_account_data(store: &Store) {
    store.mutate(|state| {
        state.rows.clear();
        state.parts.clear();
        state.meta.clear();
    });
}

pub fn stats(store: &Store) -> QueueStats {
    store.read(queue_stats_in)
}

pub fn get_meta(store: &Store, key: &str) -> Option<String> {
    store.read(|state| state.meta.get(key).cloned())
}

pub fn set_meta(store: &Store, key: &str, value: String) {
    store.mutate(|state| {
        state.meta.insert(key.to_string(), value);
    });
}

pub fn set_scan_watermark(store: &Store, watermark: DateTime<Utc>) {
    set_meta(store, META_SCAN_WATERMARK, watermark.to_rfc3339());
}

pub fn scan_watermark(store: &Store) -> Option<DateTime<Utc>> {
    let raw = get_meta(store, META_SCAN_WATERMARK)?;
    if raw.is_empty() {
        return None;
    }
    DateTime::parse_from_rfc3339(&raw)
        .ok()
        .map(|dt| dt.with_timezone(&Utc))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{MediaKind, UploadProtocol};
    use chrono::TimeZone;

    fn candidate(id: &str, size: u64) -> AssetCandidate {
        AssetCandidate {
            local_id: id.into(),
            platform: "android".into(),
            kind: MediaKind::Photo,
            file_name: format!("{id}.jpg"),
            mime_type: "image/jpeg".into(),
            size_bytes: size,
            taken_at: Some(Utc.with_ymd_and_hms(2025, 1, 1, 0, 0, 0).unwrap()),
            modified_at: Some(Utc.with_ymd_and_hms(2025, 1, 1, 0, 0, 0).unwrap()),
            folder_id: Some("cam".into()),
        }
    }

    fn store() -> (tempfile::TempDir, std::sync::Arc<Store>) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("store.json")).unwrap();
        (dir, store)
    }

    #[test]
    fn enqueue_preserves_progress_and_resets_on_content_change() {
        let (_dir, store) = store();
        let now = Utc::now();
        assert_eq!(enqueue_all(&store, &[candidate("a", 10)], now), 1);
        update_row(&store, "a", |row| {
            row.state = UploadState::Uploaded;
            row.sha256 = Some("hash".into());
            row.upload_id = Some("session".into());
            row.protocol = Some(UploadProtocol::Session);
            row.attempts = 3;
        });
        assert_eq!(enqueue_all(&store, &[candidate("a", 10)], now), 0);
        let row = by_local_id(&store, "a").unwrap();
        assert_eq!(row.state, UploadState::Uploaded);
        assert_eq!(row.sha256.as_deref(), Some("hash"));

        assert_eq!(enqueue_all(&store, &[candidate("a", 11)], now), 0);
        let row = by_local_id(&store, "a").unwrap();
        assert_eq!(row.state, UploadState::Discovered);
        assert!(row.sha256.is_none());
        assert!(row.upload_id.is_none());
        assert_eq!(row.attempts, 0);
        assert_eq!(row.size_bytes, 11);
    }

    #[test]
    fn next_batch_orders_due_and_schedules_retry() {
        let (_dir, store) = store();
        let now = Utc::now();
        enqueue_all(&store, &[candidate("a", 1), candidate("b", 2)], now);
        let due = Utc::now() + chrono::Duration::minutes(5);
        update_row(&store, "a", |row| {
            row.next_attempt_at = Some(due);
        });
        let batch = next_batch(&store, 10, now);
        assert_eq!(batch.len(), 1);
        assert_eq!(batch[0].local_id, "b");
        assert!(next_batch(&store, 10, due).len() == 2);
    }

    #[test]
    fn parts_and_failed_requeue() {
        let (_dir, store) = store();
        let now = Utc::now();
        enqueue_all(&store, &[candidate("a", 1)], now);
        record_part_ack(&store, "up", 1, 8, None, now);
        record_part_ack(&store, "up", 0, 8, Some("h".into()), now);
        let parts = parts_for(&store, "up");
        assert_eq!(
            parts.iter().map(|p| p.part_index).collect::<Vec<_>>(),
            vec![0, 1]
        );
        clear_parts(&store, "up");
        assert!(parts_for(&store, "up").is_empty());

        update_row(&store, "a", |row| {
            row.state = UploadState::FailedPermanent;
        });
        assert_eq!(retry_failed(&store), 1);
        assert_eq!(
            by_local_id(&store, "a").unwrap().state,
            UploadState::Pending
        );
    }
}
