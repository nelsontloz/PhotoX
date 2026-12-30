use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use crate::{
    AlbumProgress, AppSettings, AssetCandidate, BackupStatus, LibraryItem, MediaFolder,
    PhotoPermission, QueueStats, Route, ServerAlbum, ServerAsset, TransferProgress, UploadState,
};

/// Bounded cache capacity for decoded gallery thumbnails and GPU textures.
pub const THUMB_CACHE_CAP: usize = 48;
/// Maximum number of device/server thumbnail fetches allowed in flight.
pub const THUMB_FETCH_CONCURRENCY: usize = 4;

/// Small insertion-ordered key set used for LRU-ish cache eviction.
#[derive(Debug, Clone, Default)]
pub struct LruKeys {
    order: VecDeque<String>,
}

impl LruKeys {
    pub fn touch(&mut self, key: &str) {
        if let Some(pos) = self.order.iter().position(|existing| existing == key) {
            if let Some(existing) = self.order.remove(pos) {
                self.order.push_back(existing);
            }
            return;
        }
        self.order.push_back(key.to_string());
    }

    pub fn pop_oldest(&mut self) -> Option<String> {
        self.order.pop_front()
    }

    pub fn remove(&mut self, key: &str) {
        if let Some(pos) = self.order.iter().position(|existing| existing == key) {
            self.order.remove(pos);
        }
    }

    pub fn clear(&mut self) {
        self.order.clear();
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }
}

/// Decoded RGBA pixels produced off the UI thread. The UI only uploads these
/// to an egui texture.
#[derive(Debug, Clone)]
pub struct DecodedImage {
    pub width: usize,
    pub height: usize,
    pub pixels: Arc<[u8]>,
}

impl DecodedImage {
    pub fn new(width: usize, height: usize, pixels: Vec<u8>) -> Self {
        Self {
            width,
            height,
            pixels: Arc::from(pixels.into_boxed_slice()),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PlatformHints {
    pub safe_top: f32,
    pub safe_bottom: f32,
    pub safe_left: f32,
    pub safe_right: f32,
    pub ime_bottom: f32,
    pub has_back_button: bool,
    pub supports_device_backup: bool,
    pub supports_background: bool,
}

#[derive(Debug, Clone, Default)]
pub struct SyncReport {
    pub permission: PhotoPermission,
    pub scanned: usize,
    pub enqueued: usize,
    pub uploaded: usize,
    pub duplicates: usize,
    pub linked: usize,
    pub failed: usize,
    pub skipped: usize,
    pub remaining: u32,
    pub auth_required: bool,
    pub paused: bool,
    pub already_running: bool,
    pub waiting_for_wifi: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum ThumbState {
    Loading,
    Ready(Arc<DecodedImage>),
    Failed,
}

/// Longest side requested for the fullscreen viewer preview.
pub const VIEWER_PREVIEW_SIZE: u32 = 2560;

pub fn device_thumb_key(local_id: &str, size: u32) -> String {
    format!("dev:{local_id}:{size}")
}

pub fn server_thumb_key(file_id: &str) -> String {
    format!("srv:{file_id}")
}

#[derive(Debug, Clone, Default)]
pub struct LibraryView {
    pub title: Option<String>,
    pub folder_id: Option<String>,
    /// Advances whenever the cached library content is rebuilt.
    pub generation: u64,
    pub items: Arc<Vec<LibraryItem>>,
    pub states: Arc<BTreeMap<String, UploadState>>,
    pub server_ids: Arc<BTreeMap<String, String>>,
    pub loading: bool,
    pub loading_more: bool,
    pub device_loaded: u64,
    pub device_total: u64,
    pub server_offset: u64,
    pub server_total: u64,
    pub server_available: bool,
    pub server_error: Option<String>,
    pub error: Option<String>,
    pub selected: Arc<BTreeSet<String>>,
    pub scope_note: Option<String>,
    pub has_more_device: bool,
    pub has_more_server: bool,
    pub photo_count: usize,
    pub video_count: usize,
}

#[derive(Debug, Clone, Default)]
pub struct AlbumsView {
    pub folders: Vec<MediaFolder>,
    pub loading: bool,
    pub error: Option<String>,
    pub progress: BTreeMap<String, AlbumProgress>,
}

#[derive(Debug, Clone)]
pub struct FolderAlbumSheetView {
    pub folder_id: String,
    pub folder_name: String,
    pub server_albums: Vec<ServerAlbum>,
    pub server_albums_loaded: bool,
    pub selected_album_id: Option<String>,
    pub busy: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ViewerItem {
    pub key: String,
    pub title: String,
    pub is_video: bool,
    pub device: Option<AssetCandidate>,
    pub server: Option<ServerAsset>,
    pub preview_key: String,
    pub backup_status: Option<BackupStatus>,
    pub backup_error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ViewerView {
    pub items: Vec<ViewerItem>,
    pub index: usize,
    pub playing: bool,
    pub position_secs: f64,
    pub duration_secs: Option<f64>,
    pub error: Option<String>,
}

impl ViewerView {
    pub fn current(&self) -> Option<&ViewerItem> {
        self.items.get(self.index)
    }
}

#[derive(Debug, Clone)]
pub struct PendingScopeChange {
    pub next: AppSettings,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct AppView {
    pub route: Route,
    pub signed_in: bool,
    pub busy: bool,
    pub error: Option<String>,
    pub auth_required: bool,
    pub syncing: bool,
    pub discovering: bool,
    pub permission: PhotoPermission,
    pub settings: AppSettings,
    pub stats: QueueStats,
    pub last_report: Option<SyncReport>,
    pub transfer: TransferProgress,
    pub platform: PlatformHints,
    pub default_server_url: String,
    pub library: LibraryView,
    pub albums: AlbumsView,
    pub viewer: Option<ViewerView>,
    pub folder_sheet: Option<FolderAlbumSheetView>,
    pub server_albums: Vec<ServerAlbum>,
    pub server_albums_loaded: bool,
    pub thumbs: Arc<BTreeMap<String, ThumbState>>,
    pub previews: Arc<BTreeMap<String, ThumbState>>,
    pub pending_scope_change: Option<PendingScopeChange>,
    pub playheads: BTreeMap<String, f64>,
    pub server_url: String,
}

impl Default for AppView {
    fn default() -> Self {
        Self {
            route: Route::Login,
            signed_in: false,
            busy: false,
            error: None,
            auth_required: false,
            syncing: false,
            discovering: false,
            permission: PhotoPermission::NotDetermined,
            settings: AppSettings::default(),
            stats: QueueStats::default(),
            last_report: None,
            transfer: TransferProgress::default(),
            platform: PlatformHints::default(),
            default_server_url: photox_core::DEFAULT_API_BASE_URL.to_string(),
            library: LibraryView::default(),
            albums: AlbumsView::default(),
            viewer: None,
            folder_sheet: None,
            server_albums: Vec::new(),
            server_albums_loaded: false,
            thumbs: Arc::new(BTreeMap::new()),
            previews: Arc::new(BTreeMap::new()),
            pending_scope_change: None,
            playheads: BTreeMap::new(),
            server_url: String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lru_keys_touch_move_remove_and_bounds() {
        let mut keys = LruKeys::default();
        assert!(keys.is_empty());
        for key in ["a", "b", "c"] {
            keys.touch(key);
        }
        assert_eq!(keys.len(), 3);
        keys.touch("a");
        assert_eq!(keys.pop_oldest().as_deref(), Some("b"));
        keys.remove("c");
        assert_eq!(keys.pop_oldest().as_deref(), Some("a"));
        assert!(keys.is_empty());
        keys.touch("x");
        keys.clear();
        assert!(keys.is_empty());
    }
}
