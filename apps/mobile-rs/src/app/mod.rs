pub mod actions;
pub mod auth;
pub mod queue;
pub mod request;
pub mod retry;
pub mod sync;
pub mod uploader;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use chrono::{DateTime, Utc};
use tokio::runtime::Handle;

use crate::infra::store::Store;
use crate::model::{
    Action, AlbumsView, AppSettings, AppView, AssetCandidate, FolderAlbumSheetView, LibraryItem,
    LibraryView, LruKeys, MediaFilter, PhotoPermission, PlatformHints, QueueStats, Route,
    ServerAlbum, ServerAsset, SyncReport, Tab, ThumbState, TransferProgress, ViewerItem,
    ViewerView, device_thumb_key, merge_library_items, queue_stats_in, resolve_backup_status,
    server_thumb_key,
};
use crate::ports::{
    Api, BackgroundScheduler, Clock, MediaLibrary, NetworkStatus, PlayerApi, TokenStore, Wakelock,
};
use auth::AuthManager;
use request::{RequestScope, RequestTicket};

pub struct AppDeps {
    pub store: Arc<Store>,
    pub api: Arc<dyn Api>,
    pub token_store: Arc<dyn TokenStore>,
    pub media: Arc<dyn MediaLibrary>,
    pub network: Arc<dyn NetworkStatus>,
    pub wakelock: Arc<dyn Wakelock>,
    pub scheduler: Arc<dyn BackgroundScheduler>,
    pub player: Arc<dyn PlayerApi>,
    pub clock: Arc<dyn Clock>,
    pub spool_dir: PathBuf,
    pub platform: PlatformHints,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct LibraryState {
    pub title: Option<String>,
    pub folder_id: Option<String>,
    pub device: Vec<AssetCandidate>,
    pub server: Vec<ServerAsset>,
    pub device_loading: bool,
    pub server_loading: bool,
    pub loading_more: bool,
    pub device_total: u64,
    pub server_offset: u64,
    pub server_total: u64,
    pub server_available: bool,
    pub server_error: Option<String>,
    pub error: Option<String>,
    pub selected: BTreeSet<String>,
    pub has_more_device: bool,
    pub has_more_server: bool,
}

pub(crate) struct AppState {
    pub route: Route,
    pub last_tab: Tab,
    pub busy: bool,
    pub error: Option<String>,
    pub auth_required: bool,
    pub syncing: bool,
    pub discovering: bool,
    pub permission: PhotoPermission,
    pub last_report: Option<SyncReport>,
    pub library: LibraryState,
    pub library_revision: u64,
    pub albums: AlbumsView,
    pub albums_loaded: bool,
    pub viewer: Option<ViewerView>,
    pub folder_sheet: Option<FolderAlbumSheetView>,
    pub server_albums: Vec<ServerAlbum>,
    pub server_albums_loaded: bool,
    pub thumbs: BTreeMap<String, ThumbState>,
    pub thumb_order: LruKeys,
    pub thumb_inflight: usize,
    pub previews: BTreeMap<String, ThumbState>,
    pub pending_scope_change: Option<crate::model::PendingScopeChange>,
    pub playheads: BTreeMap<String, f64>,
    pub folder_sheet_busy: bool,
    pub platform: PlatformHints,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            route: Route::Login,
            last_tab: Tab::Library,
            busy: false,
            error: None,
            auth_required: false,
            syncing: false,
            discovering: false,
            permission: PhotoPermission::NotDetermined,
            last_report: None,
            library: LibraryState::default(),
            library_revision: 0,
            albums: AlbumsView::default(),
            albums_loaded: false,
            viewer: None,
            folder_sheet: None,
            server_albums: Vec::new(),
            server_albums_loaded: false,
            thumbs: BTreeMap::new(),
            thumb_order: LruKeys::default(),
            thumb_inflight: 0,
            previews: BTreeMap::new(),
            pending_scope_change: None,
            playheads: BTreeMap::new(),
            folder_sheet_busy: false,
            platform: PlatformHints::default(),
        }
    }
}

impl AppState {
    pub(crate) fn mark_library_changed(&mut self) {
        self.library_revision = self.library_revision.wrapping_add(1);
    }

    pub(crate) fn remember_thumb(&mut self, key: &str) {
        self.thumb_order.touch(key);
        while self.thumbs.len() > crate::model::THUMB_CACHE_CAP {
            let Some(old) = self.thumb_order.pop_oldest() else {
                break;
            };
            self.thumbs.remove(&old);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct LibraryCacheKey {
    store_revision: u64,
    library_revision: u64,
    account_generation: u64,
}

struct LibraryCacheEntry {
    key: LibraryCacheKey,
    view: LibraryView,
}

pub(crate) struct AppInner {
    pub store: Arc<Store>,
    pub api: Arc<dyn Api>,
    pub auth: Arc<AuthManager>,
    pub media: Arc<dyn MediaLibrary>,
    pub network: Arc<dyn NetworkStatus>,
    pub wakelock: Arc<dyn Wakelock>,
    pub scheduler: Arc<dyn BackgroundScheduler>,
    pub player: Arc<dyn PlayerApi>,
    pub clock: Arc<dyn Clock>,
    pub spool_dir: PathBuf,
    pub rt: Handle,
    pub state: Mutex<AppState>,
    pub scope: Arc<RequestScope>,
    pub transfer: Arc<Mutex<TransferProgress>>,
    pub waker: RwLock<Option<Arc<dyn Fn() + Send + Sync>>>,
    pub sync_running: AtomicBool,
    pub sync_again: AtomicBool,
    pub account_generation: AtomicU64,
    library_cache: Mutex<Option<LibraryCacheEntry>>,
    stats_cache: Mutex<Option<(u64, QueueStats)>>,
    library_generation: AtomicU64,
    state_revision: AtomicU64,
}

impl AppInner {
    pub(crate) fn state(&self) -> std::sync::MutexGuard<'_, AppState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn wake(&self) {
        self.state_revision.fetch_add(1, Ordering::Release);
        let waker = self.waker.read().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(waker) = waker {
            waker();
        }
    }

    pub(crate) fn settings(&self) -> AppSettings {
        self.store.read(|s| s.settings.clone())
    }

    pub(crate) fn stats(&self) -> QueueStats {
        let mut cache = self.stats_cache.lock().unwrap_or_else(|e| e.into_inner());
        let revision = self.store.revision();
        if let Some((cached_revision, stats)) = *cache
            && cached_revision == revision
        {
            return stats;
        }
        let stats = self.store.read(queue_stats_in);
        if self.store.revision() == revision {
            *cache = Some((revision, stats));
        }
        stats
    }

    pub(crate) fn sync_context(&self) -> sync::SyncContext {
        let wake = self.waker.read().unwrap_or_else(|e| e.into_inner()).clone();
        let waker: Arc<dyn Fn() + Send + Sync> = wake.clone().unwrap_or_else(|| Arc::new(|| {}));
        let uploader = Arc::new(
            uploader::Uploader::new(
                self.api.clone(),
                self.auth.clone(),
                self.media.clone(),
                self.store.clone(),
                self.clock.clone(),
                self.spool_dir.clone(),
            )
            .with_progress(self.transfer.clone(), waker),
        );
        sync::SyncContext {
            api: self.api.clone(),
            auth: self.auth.clone(),
            media: self.media.clone(),
            network: self.network.clone(),
            store: self.store.clone(),
            uploader,
            retry: retry::RetryPolicy::default(),
            clock: self.clock.clone(),
            filter: MediaFilter,
        }
    }

    pub(crate) fn build_library_view(&self, state: &AppState) -> LibraryView {
        let key = LibraryCacheKey {
            store_revision: self.store.revision(),
            library_revision: state.library_revision,
            account_generation: self.account_generation.load(Ordering::SeqCst),
        };
        {
            let cache = self.library_cache.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(entry) = cache.as_ref()
                && entry.key == key
            {
                let mut view = entry.view.clone();
                view.selected = Arc::new(state.library.selected.clone());
                return view;
            }
        }
        let mut view = self.build_library_view_uncached(state);
        let generation = self.library_generation.fetch_add(1, Ordering::SeqCst) + 1;
        view.generation = generation;
        view.selected = Arc::new(state.library.selected.clone());
        let mut cache = self.library_cache.lock().unwrap_or_else(|e| e.into_inner());
        *cache = Some(LibraryCacheEntry {
            key,
            view: view.clone(),
        });
        view
    }

    fn build_library_view_uncached(&self, state: &AppState) -> LibraryView {
        let settings = self.settings();
        let device_ids: Vec<String> = state
            .library
            .device
            .iter()
            .map(|c| c.local_id.clone())
            .collect();
        let states = queue::states_for(&self.store, &device_ids);
        let server_ids = queue::server_ids_for(&self.store, &device_ids);
        let server_by_id: BTreeMap<String, ServerAsset> = state
            .library
            .server
            .iter()
            .map(|s| (s.id.clone(), s.clone()))
            .collect();
        let mut claimed_server_ids: BTreeSet<String> = BTreeSet::new();
        let mut items: Vec<LibraryItem> = Vec::new();
        for device in &state.library.device {
            if let Some(server_id) = server_ids.get(&device.local_id) {
                claimed_server_ids.insert(server_id.clone());
                items.push(LibraryItem::backed_up(
                    device.clone(),
                    server_by_id.get(server_id).cloned(),
                ));
            } else {
                items.push(LibraryItem::device_only(device.clone()));
            }
        }
        if state.library.folder_id.is_none() {
            for server in &state.library.server {
                if claimed_server_ids.contains(&server.id) {
                    continue;
                }
                items.push(LibraryItem::online_only(server.clone()));
            }
        }
        let items = merge_library_items(items);
        let photo_count = items.iter().filter(|item| !item.is_video()).count();
        let video_count = items.len() - photo_count;
        let scope = crate::model::AlbumScope::of(&settings);
        let scope_note = if let Some(folder_id) = state.library.folder_id.as_deref() {
            let in_scope = scope.all
                || settings.upload_folder_ids.iter().any(|id| id == folder_id)
                || (scope.uses_default
                    && state
                        .albums
                        .folders
                        .iter()
                        .any(|f| f.id == folder_id && f.is_camera));
            if in_scope {
                None
            } else {
                Some("This album is outside your backup scope.".to_string())
            }
        } else if scope.is_partial(&settings) {
            Some(format!(
                "Backup covers {} selected albums, not the whole library.",
                settings.upload_folder_ids.len()
            ))
        } else {
            None
        };
        LibraryView {
            title: state.library.title.clone(),
            folder_id: state.library.folder_id.clone(),
            generation: 0,
            items: Arc::new(items),
            states: Arc::new(states),
            server_ids: Arc::new(server_ids),
            loading: state.library.device_loading || state.library.server_loading,
            loading_more: state.library.loading_more,
            device_loaded: state.library.device.len() as u64,
            device_total: state.library.device_total,
            server_offset: state.library.server_offset,
            server_total: state.library.server_total,
            server_available: state.library.server_available,
            server_error: state.library.server_error.clone(),
            error: state.library.error.clone(),
            selected: Arc::new(state.library.selected.clone()),
            scope_note,
            has_more_device: state.library.has_more_device,
            has_more_server: state.library.has_more_server,
            photo_count,
            video_count,
        }
    }

    pub(crate) fn viewer_items_from_library(&self, state: &AppState) -> Vec<ViewerItem> {
        let settings = self.settings();
        let library = self.build_library_view(state);
        library
            .items
            .iter()
            .cloned()
            .map(|item| {
                let backup_status = item.device.as_ref().map(|device| {
                    resolve_backup_status(
                        library.states.get(&device.local_id).copied(),
                        device,
                        &settings,
                        MediaFilter,
                    )
                });
                let backup_error = item.device.as_ref().and_then(|device| {
                    self.store.read(|s| {
                        s.rows
                            .get(&device.local_id)
                            .and_then(|r| r.last_error.clone())
                    })
                });
                let preview_key = if let Some(device) = &item.device {
                    device_thumb_key(&device.local_id, crate::model::VIEWER_PREVIEW_SIZE)
                } else if let Some(server) = &item.server {
                    server
                        .thumbnail_file_id
                        .as_deref()
                        .map(server_thumb_key)
                        .unwrap_or_default()
                } else {
                    String::new()
                };
                ViewerItem {
                    key: item.key(),
                    title: item.title(),
                    is_video: item.is_video(),
                    device: item.device,
                    server: item.server,
                    preview_key,
                    backup_status,
                    backup_error,
                }
            })
            .collect()
    }

    pub(crate) fn spawn_scoped<F, Fut>(self: &Arc<Self>, key: &str, f: F)
    where
        F: FnOnce(Arc<AppInner>, RequestTicket) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = ()> + Send + 'static,
    {
        let ticket = self.scope.begin(key);
        let task_ticket = ticket.clone();
        let scope = self.scope.clone();
        let inner = self.clone();
        let handle = self.rt.spawn(async move {
            f(inner, task_ticket.clone()).await;
            scope.finish(&task_ticket);
        });
        self.scope.track(&ticket, handle.abort_handle());
    }
}

/// Public application handle owned by the egui shell.
pub struct App {
    inner: Arc<AppInner>,
}

impl App {
    pub fn new(deps: AppDeps, rt: Handle) -> Self {
        let auth = Arc::new(AuthManager::new(
            deps.api.clone(),
            deps.token_store.clone(),
            deps.clock.clone(),
        ));
        let initial_state = AppState {
            platform: deps.platform,
            ..Default::default()
        };
        let inner = Arc::new(AppInner {
            store: deps.store,
            api: deps.api,
            auth,
            media: deps.media,
            network: deps.network,
            wakelock: deps.wakelock,
            scheduler: deps.scheduler,
            player: deps.player,
            clock: deps.clock,
            spool_dir: deps.spool_dir,
            rt,
            state: Mutex::new(initial_state),
            scope: Arc::new(RequestScope::new()),
            transfer: Arc::new(Mutex::new(TransferProgress::default())),
            waker: RwLock::new(None),
            sync_running: AtomicBool::new(false),
            sync_again: AtomicBool::new(false),
            account_generation: AtomicU64::new(0),
            library_cache: Mutex::new(None),
            stats_cache: Mutex::new(None),
            library_generation: AtomicU64::new(0),
            state_revision: AtomicU64::new(0),
        });
        Self { inner }
    }

    #[allow(dead_code)]
    pub(crate) fn set_platform_hints(&self, hints: PlatformHints) {
        self.inner.state().platform = hints;
        self.inner.wake();
    }

    pub fn set_waker(&self, waker: Arc<dyn Fn() + Send + Sync>) {
        *self.inner.waker.write().unwrap_or_else(|e| e.into_inner()) = Some(waker);
    }

    pub fn spawn_bootstrap(&self) {
        let inner = self.inner.clone();
        let rt = self.inner.rt.clone();
        rt.spawn(async move {
            inner.bootstrap().await;
        });
    }

    pub async fn bootstrap(&self) {
        self.inner.bootstrap().await;
    }

    pub fn apply_action(&self, action: Action) {
        actions::apply_action(&self.inner, action);
    }

    /// Cheap change token combining controller state, persisted store rows and
    /// transfer progress. The shell caches `view()` until this moves.
    pub fn revision(&self) -> (u64, u64, u64) {
        (
            self.inner.state_revision.load(Ordering::Acquire),
            self.inner.store.revision(),
            self.inner
                .transfer
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .revision(),
        )
    }

    pub fn view(&self) -> AppView {
        let state = self.inner.state();
        let settings = self.inner.settings();
        let stats = self.inner.stats();
        let transfer = self
            .inner
            .transfer
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let library = self.inner.build_library_view(&state);
        let viewer = state.viewer.clone().map(|mut viewer| {
            for item in &mut viewer.items {
                if let Some(device) = &item.device {
                    item.backup_status = Some(resolve_backup_status(
                        library.states.get(&device.local_id).copied(),
                        device,
                        &settings,
                        MediaFilter,
                    ));
                    item.backup_error = self.inner.store.read(|s| {
                        s.rows
                            .get(&device.local_id)
                            .and_then(|row| row.last_error.clone())
                    });
                }
            }
            viewer
        });
        let server_url = if settings.api_base_url.is_empty() {
            self.inner.api.base_url()
        } else {
            settings.api_base_url.clone()
        };
        AppView {
            route: state.route.clone(),
            signed_in: self.inner.auth.is_signed_in(),
            busy: state.busy,
            error: state.error.clone(),
            auth_required: state.auth_required,
            syncing: state.syncing,
            discovering: state.discovering,
            permission: state.permission,
            settings: settings.clone(),
            stats,
            last_report: state.last_report.clone(),
            transfer,
            platform: state.platform,
            default_server_url: photox_core::DEFAULT_API_BASE_URL.to_string(),
            library,
            albums: state.albums.clone(),
            viewer,
            folder_sheet: state.folder_sheet.clone(),
            server_albums: state.server_albums.clone(),
            server_albums_loaded: state.server_albums_loaded,
            thumbs: Arc::new(state.thumbs.clone()),
            previews: Arc::new(state.previews.clone()),
            pending_scope_change: state.pending_scope_change.clone(),
            playheads: state.playheads.clone(),
            server_url,
        }
    }

    /// Advances player state and returns how long until the next repaint, if
    /// any time-based work is due.
    pub fn tick(&self, _now: DateTime<Utc>, _frame: u64) -> Option<Duration> {
        let mut state = self.inner.state();
        let mut playing = false;
        let mut repaint_now = false;
        let mut playhead_update = None;
        let mut changed = false;
        if let Some(viewer) = state.viewer.as_mut()
            && viewer.playing
        {
            if let Some(position) = self.inner.player.position_secs() {
                viewer.position_secs = position;
            }
            if let Some(duration) = self.inner.player.duration_secs() {
                viewer.duration_secs = Some(duration);
            }
            if let Some(error) = self.inner.player.last_error() {
                viewer.error = Some(error);
                viewer.playing = false;
                repaint_now = true;
            } else if let Some(duration) = viewer.duration_secs
                && duration > 0.0
                && viewer.position_secs >= duration - 0.15
            {
                viewer.playing = false;
                viewer.position_secs = 0.0;
                repaint_now = true;
            }
            playing = viewer.playing;
            changed = true;
            if let Some(item) = viewer.current() {
                playhead_update = Some((item.key.clone(), viewer.position_secs));
            }
        }
        if let Some((key, position)) = playhead_update {
            state.playheads.insert(key, position);
        }
        if changed || repaint_now {
            self.inner.state_revision.fetch_add(1, Ordering::Release);
        }
        let active_transfer = self
            .inner
            .transfer
            .lock()
            .map(|p| p.active())
            .unwrap_or(false);
        if playing || active_transfer {
            Some(Duration::from_millis(100))
        } else if repaint_now {
            Some(Duration::ZERO)
        } else {
            None
        }
    }

    /// Wait for spawned work to settle; useful in tests and headless harnesses.
    pub async fn wait_until_idle(&self, timeout: Duration) -> bool {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            if !self.inner.state().busy
                && !self.inner.state().syncing
                && !self.inner.state().library.device_loading
                && !self.inner.state().library.server_loading
            {
                return true;
            }
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}
