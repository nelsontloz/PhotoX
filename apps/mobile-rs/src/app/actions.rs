use std::sync::Arc;
use std::sync::atomic::Ordering;

use photox_core::{ApiError, CreateAlbumRequest, normalize_server_url};

use crate::app::auth::authed_api;
use crate::app::queue;
use crate::app::sync;
use crate::app::uploader::clear_upload_spool;
use crate::app::{AppInner, AppState};
use crate::model::{
    Action, AlbumProgress, AppSettings, AssetCandidate, BackupStatus, DecodedImage, MediaFilter,
    PendingScopeChange, PhotoPermission, Route, ServerAlbum, ServerAsset, THUMB_FETCH_CONCURRENCY,
    Tab, ThumbRequest, ThumbState, ViewerView, album_scope_label, only_album_in_scope,
    prune_missing_folders, resolve_backup_status,
};

const DEVICE_PAGE_SIZE: u64 = 100;
const SERVER_PAGE_LIMIT: u64 = photox_core::ASSET_PAGE_LIMIT;
const ALBUM_PROGRESS_PAGE_SIZE: u64 = 500;
const ALBUM_PROGRESS_MAX_ASSETS: u64 = 20_000;

pub(crate) fn apply_action(inner: &Arc<AppInner>, action: Action) {
    match action {
        Action::SignIn {
            email,
            password,
            server_url,
        } => {
            if inner.state().busy {
                return;
            }
            inner.state().busy = true;
            inner.state().error = None;
            inner.wake();
            let inner2 = inner.clone();
            inner.rt.spawn(async move {
                sign_in_task(inner2, email, password, server_url).await;
            });
        }
        Action::SignOut => {
            if inner.state().busy {
                return;
            }
            inner.state().busy = true;
            inner.wake();
            let inner2 = inner.clone();
            inner.rt.spawn(async move {
                sign_out_task(inner2).await;
            });
        }
        Action::OpenTab(tab) => {
            {
                let mut state = inner.state();
                state.route = Route::Shell(tab);
                state.last_tab = tab;
                state.pending_scope_change = None;
                state.library.selected.clear();
            }
            inner.scope.cancel_all();
            match tab {
                Tab::Library => inner.ensure_library_loaded(),
                Tab::Albums => inner.ensure_albums_loaded(),
                Tab::Backup => {}
            }
            inner.wake();
        }
        Action::OpenSettings => {
            inner.state().route = Route::Settings;
            inner.scope.cancel_all();
            inner.wake();
        }
        Action::NavigateBack => {
            let mut state = inner.state();
            match &state.route {
                Route::AlbumDetail { .. } => {
                    state.route = Route::Shell(Tab::Albums);
                    state.library = Default::default();
                    state.mark_library_changed();
                    drop(state);
                    inner.scope.cancel_all();
                    inner.ensure_albums_loaded();
                }
                Route::Settings => {
                    let tab = state.last_tab;
                    state.route = Route::Shell(tab);
                    drop(state);
                    inner.scope.cancel_all();
                }
                Route::Shell(_) | Route::Login => {
                    if state.viewer.is_some() {
                        drop(state);
                        close_viewer(inner);
                    } else if state.folder_sheet.is_some() {
                        state.folder_sheet = None;
                        drop(state);
                        inner.scope.cancel_all();
                    }
                }
            }
            inner.wake();
        }
        Action::OpenAlbum { folder_id, title } => {
            {
                let mut state = inner.state();
                state.route = Route::AlbumDetail {
                    folder_id: folder_id.clone(),
                    title: title.clone(),
                };
                state.library = Default::default();
                state.library.folder_id = Some(folder_id);
                state.library.title = Some(title);
                state.mark_library_changed();
            }
            inner.scope.cancel_all();
            inner.load_library_first_page();
        }
        Action::SyncNow => {
            inner.spawn_sync();
        }
        Action::RetryFailed => {
            queue::retry_failed(&inner.store);
            inner.spawn_sync();
            inner.wake();
        }
        Action::TogglePaused => {
            let paused = inner.settings().paused;
            let mut next = inner.settings();
            next.paused = !paused;
            inner.store.mutate(|s| s.settings = next.clone());
            if !next.paused {
                inner.spawn_sync();
            }
            inner.wake();
        }
        Action::SetServerUrl(url) => {
            if let Some(target) = normalize_server_url(&url) {
                inner.api.set_base_url(target.clone());
                inner.store.mutate(|s| s.settings.api_base_url = target);
                inner.wake();
            }
        }
        Action::SetWifiOnly(value) => update_setting(inner, |s| s.wifi_only = value),
        Action::SetChargingOnly(value) => update_setting(inner, |s| s.charging_only = value),
        Action::SetIncludeVideos(value) => {
            let current = inner.settings();
            if current.include_videos == value {
                return;
            }
            let mut next = current;
            next.include_videos = value;
            apply_settings(inner, next, true);
        }
        Action::UpdateSettings(next) => {
            let current = inner.settings();
            let scope_changed = next.upload_all_folders != current.upload_all_folders
                || next.include_videos != current.include_videos
                || next.upload_folder_ids != current.upload_folder_ids;
            if let Some(target) = normalize_server_url(&next.api_base_url) {
                inner.api.set_base_url(target);
            }
            apply_settings(inner, next, scope_changed);
        }
        Action::BackUpNow { local_ids } => {
            back_up_now(inner, &local_ids);
        }
        Action::RefreshLibrary => {
            if matches!(
                inner.state().route,
                Route::Shell(Tab::Library) | Route::AlbumDetail { .. }
            ) {
                inner.state().library.selected.clear();
                inner.load_library_first_page();
            }
        }
        Action::LoadMoreLibrary => {
            load_more_library(inner);
        }
        Action::RetryServerLibrary => {
            {
                let mut state = inner.state();
                state.library.server_error = None;
                state.library.server_available = true;
                state.library.server_loading = true;
                state.mark_library_changed();
            }
            inner.wake();
            inner.load_server_page(0, true);
        }
        Action::ToggleSelect { local_id } => {
            let mut state = inner.state();
            let is_device = state
                .library
                .device
                .iter()
                .any(|candidate| candidate.local_id == local_id);
            if is_device && !state.library.selected.remove(&local_id) {
                state.library.selected.insert(local_id);
            }
            drop(state);
            inner.wake();
        }
        Action::ClearSelection => {
            inner.state().library.selected.clear();
            inner.wake();
        }
        Action::RequestThumb { key, request } => {
            request_image(inner, key, request, false);
        }
        Action::RequestPreview { key, request } => {
            request_image(inner, key, request, true);
        }
        Action::OpenViewer { key } => open_viewer(inner, &key),
        Action::CloseViewer => close_viewer(inner),
        Action::ViewerNext => viewer_step(inner, 1),
        Action::ViewerPrev => viewer_step(inner, -1),
        Action::ViewerPlay => viewer_play(inner),
        Action::ViewerPause => viewer_pause(inner),
        Action::ViewerSeek(pos) => viewer_seek(inner, pos),
        Action::ViewerBackUpNow => {
            let local_id = inner
                .state()
                .viewer
                .as_ref()
                .and_then(|v| v.current())
                .and_then(|item| item.device.as_ref())
                .map(|d| d.local_id.clone());
            if let Some(local_id) = local_id {
                back_up_now(inner, &[local_id]);
            }
        }
        Action::RefreshAlbums => {
            inner.state().albums_loaded = false;
            inner.load_albums();
        }
        Action::RefreshServerAlbums => refresh_server_albums(inner),
        Action::OpenFolderAlbumSheet {
            folder_id,
            folder_name,
        } => {
            let settings = inner.settings();
            let state = inner.state();
            let sheet = crate::model::FolderAlbumSheetView {
                folder_id: folder_id.clone(),
                folder_name,
                server_albums: state.server_albums.clone(),
                server_albums_loaded: state.server_albums_loaded,
                selected_album_id: settings.folder_albums.get(&folder_id).cloned(),
                busy: false,
                error: None,
            };
            drop(state);
            inner.state().folder_sheet = Some(sheet);
            inner.wake();
            refresh_server_albums(inner);
        }
        Action::CloseFolderAlbumSheet => {
            inner.state().folder_sheet = None;
            inner.wake();
        }
        Action::SetFolderAlbum {
            folder_id,
            album_id,
        } => set_folder_album(inner, folder_id, album_id),
        Action::CreateServerAlbum {
            folder_id,
            name,
            hidden_from_timeline,
        } => create_server_album(inner, folder_id, name, hidden_from_timeline),
        Action::SetAlbumInScope { folder_id, include } => {
            let settings = inner.settings();
            let folders = inner.state().albums.folders.clone();
            if let Some(album) = folders.iter().find(|f| f.id == folder_id) {
                let next = crate::model::with_album_in_scope(&settings, album, include, &folders);
                propose_scope_change(inner, next);
            }
        }
        Action::OnlyAlbumInScope { folder_id } => {
            let settings = inner.settings();
            let folders = inner.state().albums.folders.clone();
            if let Some(album) = folders.iter().find(|f| f.id == folder_id) {
                let next = only_album_in_scope(&settings, album, false);
                propose_scope_change(inner, next);
            }
        }
        Action::SetAllFoldersInScope => {
            let mut next = inner.settings();
            if !next.upload_all_folders {
                next.upload_all_folders = true;
                next.upload_folder_ids.clear();
                propose_scope_change(inner, next);
            }
        }
        Action::ConfirmScopeChange => {
            let pending = inner.state().pending_scope_change.take();
            if let Some(pending) = pending {
                apply_settings(inner, pending.next, true);
            }
            inner.wake();
        }
        Action::CancelScopeChange => {
            inner.state().pending_scope_change = None;
            inner.wake();
        }
        Action::RefreshPermission => refresh_permission(inner),
    }
}

fn update_setting(inner: &Arc<AppInner>, update: impl FnOnce(&mut AppSettings)) {
    let mut next = inner.settings();
    update(&mut next);
    let scheduler = inner.scheduler.clone();
    inner.store.mutate(|s| s.settings = next.clone());
    let _ = scheduler;
    let inner2 = inner.clone();
    inner.rt.spawn(async move {
        let _ = inner2.scheduler.update_settings(next).await;
    });
    inner.wake();
}

fn apply_settings(inner: &Arc<AppInner>, next: AppSettings, scope_changed: bool) {
    inner.store.mutate(|s| s.settings = next.clone());
    let inner2 = inner.clone();
    let settings = next.clone();
    inner.rt.spawn(async move {
        let _ = inner2.scheduler.update_settings(settings).await;
    });
    if scope_changed {
        queue::set_meta(&inner.store, queue::META_SCAN_WATERMARK, String::new());
        queue::clear_non_terminal(&inner.store);
        inner.spawn_sync();
    }
    inner.wake();
}

fn propose_scope_change(inner: &Arc<AppInner>, next: AppSettings) {
    let current = inner.settings();
    if next == current {
        return;
    }
    let message = format!(
        "Backup scope will change to {}. Queued items not yet uploaded will be discarded.",
        album_scope_label(&next)
    );
    inner.state().pending_scope_change = Some(PendingScopeChange { next, message });
    inner.wake();
}

impl AppInner {
    pub(crate) async fn bootstrap(self: &Arc<Self>) {
        if let Err(error) = self.auth.restore().await {
            self.state().error = Some(error.message);
        }
        let settings = self.settings();
        let base = if settings.api_base_url.is_empty() {
            photox_core::DEFAULT_API_BASE_URL.to_string()
        } else {
            settings.api_base_url.clone()
        };
        self.api.set_base_url(base);
        if self.auth.is_signed_in() {
            self.prune_scope().await;
            let permission = self.media.ensure_permission().await;
            {
                let mut state = self.state();
                state.permission = permission;
                state.route = Route::Shell(Tab::Library);
            }
            self.wake();
            self.load_library_first_page();
            if !self.settings().paused {
                self.spawn_sync();
            }
        } else {
            self.state().route = Route::Login;
            self.wake();
        }
    }

    async fn prune_scope(self: &Arc<Self>) {
        let settings = self.settings();
        if settings.upload_all_folders || settings.upload_folder_ids.is_empty() {
            return;
        }
        let Ok(folders) = self.media.folders().await else {
            return;
        };
        let kept = prune_missing_folders(&settings.upload_folder_ids, &folders);
        if kept != settings.upload_folder_ids {
            let mut next = settings;
            next.upload_folder_ids = kept;
            apply_settings(self, next, true);
        }
    }

    pub(crate) fn spawn_sync(self: &Arc<Self>) {
        if !self.auth.is_signed_in() {
            return;
        }
        if self.sync_running.swap(true, Ordering::SeqCst) {
            self.sync_again.store(true, Ordering::SeqCst);
            return;
        }
        let inner = self.clone();
        self.rt.spawn(async move {
            loop {
                inner.sync_again.store(false, Ordering::SeqCst);
                let generation = inner.account_generation.load(Ordering::SeqCst);
                {
                    let mut state = inner.state();
                    state.syncing = true;
                    state.error = None;
                    state.discovering = false;
                }
                inner.wake();
                let ctx = inner.sync_context();
                let discovery_inner = inner.clone();
                let report =
                    sync::run_sync_pass(&ctx, sync::SyncOptions::foreground(), &|discovering| {
                        discovery_inner.state().discovering = discovering;
                        discovery_inner.wake();
                    })
                    .await;
                inner.finish_sync(report, generation);
                if inner.auth.is_signed_in() && inner.sync_again.load(Ordering::SeqCst) {
                    continue;
                }
                inner.sync_running.store(false, Ordering::SeqCst);
                if inner.auth.is_signed_in()
                    && inner.sync_again.swap(false, Ordering::SeqCst)
                    && !inner.sync_running.swap(true, Ordering::SeqCst)
                {
                    continue;
                }
                break;
            }
        });
    }

    fn finish_sync(self: &Arc<Self>, report: crate::model::SyncReport, generation: u64) {
        if generation != self.account_generation.load(Ordering::SeqCst) {
            self.state().syncing = false;
            return;
        }
        let mut state = self.state();
        state.syncing = false;
        state.discovering = false;
        if report.already_running {
            return;
        }
        state.permission = report.permission;
        state.auth_required = report.auth_required;
        if let Some(error) = report.error.as_ref()
            && !error.is_empty()
        {
            state.error = Some(error.clone());
        }
        state.last_report = Some(report);
        drop(state);
        self.wake();
    }

    fn ensure_library_loaded(self: &Arc<Self>) {
        let route = self.state().route.clone();
        let should_load = matches!(route, Route::Shell(Tab::Library));
        if !should_load {
            return;
        }
        let state = self.state();
        let empty = state.library.device.is_empty()
            && state.library.server.is_empty()
            && !state.library.device_loading
            && !state.library.server_loading;
        drop(state);
        if empty {
            self.load_library_first_page();
        }
    }

    fn ensure_albums_loaded(self: &Arc<Self>) {
        if self.state().albums_loaded || self.state().albums.loading {
            return;
        }
        self.load_albums();
    }

    pub(crate) fn load_library_first_page(self: &Arc<Self>) {
        let folder_id = self.state().library.folder_id.clone();
        {
            let mut state = self.state();
            state.library.device.clear();
            state.library.server.clear();
            state.library.device_loading = true;
            state.library.server_loading = folder_id.is_none();
            state.library.loading_more = false;
            state.library.device_total = 0;
            state.library.server_offset = 0;
            state.library.server_total = 0;
            state.library.server_available = true;
            state.library.server_error = None;
            state.library.error = None;
            state.library.has_more_device = false;
            state.library.has_more_server = false;
            state.mark_library_changed();
        }
        self.load_device_page(0, true, folder_id.clone());
        if folder_id.is_none() {
            self.load_server_page(0, true);
        }
        self.wake();
    }

    pub(crate) fn load_device_page(
        self: &Arc<Self>,
        offset: u64,
        replace: bool,
        folder_id: Option<String>,
    ) {
        self.spawn_scoped("library.device", move |inner, ticket| async move {
            let page = inner
                .media
                .page(offset, DEVICE_PAGE_SIZE, folder_id.as_deref())
                .await;
            let count = inner.media.library_count(folder_id.as_deref()).await;
            if !inner.scope.is_current(&ticket) {
                return;
            }
            let mut state = inner.state();
            state.library.device_loading = false;
            state.library.loading_more = false;
            match page {
                Ok(batch) => {
                    if replace {
                        state.library.device.clear();
                    }
                    let received = batch.len() as u64;
                    for candidate in batch {
                        if !state
                            .library
                            .device
                            .iter()
                            .any(|existing| existing.local_id == candidate.local_id)
                        {
                            state.library.device.push(candidate);
                        }
                    }
                    match count {
                        Ok(total) => state.library.device_total = total,
                        Err(_) => {
                            state.library.device_total = state
                                .library
                                .device_total
                                .max(state.library.device.len() as u64);
                        }
                    }
                    let loaded = state.library.device.len() as u64;
                    state.library.has_more_device = received == DEVICE_PAGE_SIZE
                        && (state.library.device_total == 0 || loaded < state.library.device_total);
                    state.library.error = None;
                }
                Err(error) => {
                    state.library.error = Some(error);
                    state.library.has_more_device = false;
                }
            }
            state.mark_library_changed();
            drop(state);
            inner.wake();
        });
    }

    pub(crate) fn load_server_page(self: &Arc<Self>, offset: u64, replace: bool) {
        self.spawn_scoped("library.server", move |inner, ticket| async move {
            let result = authed_api!(inner.auth, |token| {
                inner.api.list_assets(&token, offset, SERVER_PAGE_LIMIT)
            })
            .await;
            if !inner.scope.is_current(&ticket) {
                return;
            }
            let mut state = inner.state();
            state.library.server_loading = false;
            state.library.loading_more = false;
            match result {
                Ok(page) => {
                    if replace {
                        state.library.server.clear();
                        state.library.server_offset = 0;
                    }
                    let received = page.items.len() as u64;
                    for dto in page.items {
                        let asset = ServerAsset::from_dto(dto);
                        if !state.library.server.iter().any(|s| s.id == asset.id) {
                            state.library.server.push(asset);
                        }
                    }
                    state.library.server_offset = offset + received;
                    state.library.server_total = page.total;
                    state.library.has_more_server =
                        received > 0 && state.library.server_offset < state.library.server_total;
                    state.library.server_available = true;
                    state.library.server_error = None;
                    state.auth_required = false;
                }
                Err(error) => {
                    if error.is_auth_error() {
                        state.auth_required = true;
                    }
                    if replace {
                        state.library.server_available = false;
                    }
                    state.library.server_error = Some(error.message);
                    state.library.has_more_server = false;
                }
            }
            state.mark_library_changed();
            drop(state);
            inner.wake();
        });
    }

    pub(crate) fn load_albums(self: &Arc<Self>) {
        {
            let mut state = self.state();
            state.albums.loading = true;
            state.albums.error = None;
        }
        self.wake();
        self.spawn_scoped("albums", |inner, ticket| async move {
            let folders_result = inner.media.folders().await;
            if !inner.scope.is_current(&ticket) {
                return;
            }
            match folders_result {
                Err(error) => {
                    let mut state = inner.state();
                    state.albums.loading = false;
                    state.albums.error = Some(error);
                    drop(state);
                    inner.wake();
                }
                Ok(folders) => {
                    {
                        let mut state = inner.state();
                        state.albums.folders = folders.clone();
                        state.albums.loading = false;
                        state.albums.error = None;
                        state.albums.progress.clear();
                        state.albums_loaded = true;
                        state.mark_library_changed();
                    }
                    inner.wake();
                    for folder in folders {
                        let progress = album_progress(&inner, &folder.id).await;
                        if !inner.scope.is_current(&ticket) {
                            break;
                        }
                        inner.state().albums.progress.insert(folder.id, progress);
                        inner.wake();
                    }
                }
            }
        });
    }
}

async fn album_progress(inner: &Arc<AppInner>, folder_id: &str) -> AlbumProgress {
    let expected = inner
        .media
        .library_count(Some(folder_id))
        .await
        .unwrap_or(0);
    if expected == 0 {
        return AlbumProgress {
            backed_up: 0,
            total: 0,
            partial: false,
        };
    }
    let settings = inner.settings();
    let cap = expected.min(ALBUM_PROGRESS_MAX_ASSETS);
    let mut backed_up = 0u32;
    let mut total = 0u64;
    while total < cap {
        let limit = ALBUM_PROGRESS_PAGE_SIZE.min(cap - total);
        let batch = inner
            .media
            .page(total, limit, Some(folder_id))
            .await
            .unwrap_or_default();
        if batch.is_empty() {
            break;
        }
        let ids: Vec<String> = batch.iter().map(|a| a.local_id.clone()).collect();
        let states = queue::states_for(&inner.store, &ids);
        for asset in &batch {
            if resolve_backup_status(
                states.get(&asset.local_id).copied(),
                asset,
                &settings,
                MediaFilter,
            ) == BackupStatus::BackedUp
            {
                backed_up += 1;
            }
        }
        total += batch.len() as u64;
        if (batch.len() as u64) < limit {
            break;
        }
    }
    AlbumProgress {
        backed_up,
        total: total as u32,
        partial: total >= cap && expected > cap,
    }
}

async fn sign_in_task(inner: Arc<AppInner>, email: String, password: String, server_url: String) {
    let Some(target) = normalize_server_url(&server_url) else {
        let mut state = inner.state();
        state.busy = false;
        state.error = Some("Use a full http:// or https:// address.".into());
        drop(state);
        inner.wake();
        return;
    };
    inner.api.set_base_url(target.clone());
    if let Err(error) = inner.auth.sign_in(&email, &password).await {
        let mut state = inner.state();
        state.busy = false;
        state.error = Some(error.message);
        drop(state);
        inner.wake();
        return;
    }
    inner.store.mutate(|s| s.settings.api_base_url = target);
    inner.wipe_account_data();
    let settings = inner.settings();
    let schedule_error = inner
        .scheduler
        .update_settings(settings)
        .await
        .err()
        .map(|e| format!("Signed in, but background sync could not be scheduled: {e}"));
    {
        let mut state = inner.state();
        state.busy = false;
        state.auth_required = false;
        state.error = schedule_error;
        state.permission = PhotoPermission::NotDetermined;
        state.route = Route::Shell(Tab::Library);
        state.last_tab = Tab::Library;
    }
    inner.wake();
    inner.load_library_first_page();
    if !inner.settings().paused {
        inner.spawn_sync();
    }
}

async fn sign_out_task(inner: Arc<AppInner>) {
    let had_error = inner.auth.sign_out().await.err();
    let _ = inner.scheduler.cancel_all().await;
    inner.wipe_account_data();
    let mut state = inner.state();
    state.busy = false;
    state.route = Route::Login;
    state.auth_required = false;
    state.error = had_error.map(|_| "Could not sign out. Try again.".to_string());
    drop(state);
    inner.wake();
}

impl AppInner {
    fn wipe_account_data(self: &Arc<Self>) {
        self.account_generation.fetch_add(1, Ordering::SeqCst);
        self.scope.cancel_all();
        queue::wipe_account_data(&self.store);
        let current = self.settings();
        let mut next = current;
        next.paused = false;
        next.folder_albums.clear();
        self.store.mutate(|s| s.settings = next);
        clear_upload_spool(&self.spool_dir);
        if let Ok(mut progress) = self.transfer.lock() {
            progress.reset();
        }
        let mut state = self.state();
        state.library = Default::default();
        state.mark_library_changed();
        state.albums = Default::default();
        state.albums_loaded = false;
        state.viewer = None;
        state.folder_sheet = None;
        state.server_albums.clear();
        state.server_albums_loaded = false;
        state.thumbs.clear();
        state.thumb_order.clear();
        state.thumb_inflight = 0;
        state.previews.clear();
        state.pending_scope_change = None;
        state.playheads.clear();
        state.last_report = None;
        state.permission = PhotoPermission::NotDetermined;
        state.auth_required = false;
        state.error = None;
        state.syncing = false;
        state.discovering = false;
        state.folder_sheet_busy = false;
    }
}

fn refresh_permission(inner: &Arc<AppInner>) {
    let inner2 = inner.clone();
    inner.rt.spawn(async move {
        let permission = inner2.media.ensure_permission().await;
        inner2.state().permission = permission;
        inner2.wake();
    });
}

fn back_up_now(inner: &Arc<AppInner>, local_ids: &[String]) {
    if local_ids.is_empty() {
        return;
    }
    let settings = inner.settings();
    let mut candidates: Vec<AssetCandidate> = Vec::new();
    {
        let state = inner.state();
        for item in &state.library.device {
            if local_ids.contains(&item.local_id)
                && MediaFilter.is_supported(item, settings.include_videos)
            {
                candidates.push(item.clone());
            }
        }
        if let Some(viewer) = &state.viewer {
            for item in &viewer.items {
                if let Some(device) = &item.device
                    && local_ids.contains(&device.local_id)
                    && MediaFilter.is_supported(device, settings.include_videos)
                    && !candidates.iter().any(|c| c.local_id == device.local_id)
                {
                    candidates.push(device.clone());
                }
            }
        }
    }
    if candidates.is_empty() {
        return;
    }
    let now = inner.clock.now();
    queue::enqueue_all(&inner.store, &candidates, now);
    let ids: Vec<String> = candidates.iter().map(|c| c.local_id.clone()).collect();
    queue::requeue_now(&inner.store, &ids);
    inner.wake();
    inner.spawn_sync();
}

fn load_more_library(inner: &Arc<AppInner>) {
    let (folder_id, device_offset, load_more_device, server_offset, load_more_server) = {
        let mut state = inner.state();
        if state.library.device_loading
            || state.library.server_loading
            || state.library.loading_more
        {
            return;
        }
        let load_device = state.library.has_more_device;
        let load_server = state.library.folder_id.is_none() && state.library.has_more_server;
        if !load_device && !load_server {
            return;
        }
        state.library.loading_more = true;
        if load_device {
            state.library.device_loading = true;
        }
        if load_server {
            state.library.server_loading = true;
        }
        state.mark_library_changed();
        (
            state.library.folder_id.clone(),
            state.library.device.len() as u64,
            load_device,
            state.library.server_offset,
            load_server,
        )
    };
    inner.wake();
    if load_more_device {
        inner.load_device_page(device_offset, false, folder_id);
    }
    if load_more_server {
        inner.load_server_page(server_offset, false);
    }
}

fn decode_image(bytes: &[u8]) -> Option<DecodedImage> {
    let image = image::load_from_memory(bytes).ok()?;
    let rgba = image.to_rgba8();
    let width = rgba.width() as usize;
    let height = rgba.height() as usize;
    if width == 0 || height == 0 {
        return None;
    }
    Some(DecodedImage::new(width, height, rgba.into_raw()))
}

fn request_image(inner: &Arc<AppInner>, key: String, request: ThumbRequest, preview: bool) {
    {
        let mut state = inner.state();
        if preview {
            if state.previews.contains_key(&key) {
                return;
            }
            state.previews.insert(key.clone(), ThumbState::Loading);
        } else {
            if state.thumbs.contains_key(&key) || state.thumb_inflight >= THUMB_FETCH_CONCURRENCY {
                return;
            }
            state.thumbs.insert(key.clone(), ThumbState::Loading);
            state.thumb_inflight += 1;
            state.remember_thumb(&key);
        }
    }
    inner.wake();
    let inner2 = inner.clone();
    let generation = inner.account_generation.load(Ordering::SeqCst);
    inner.rt.spawn(async move {
        let bytes: Option<Vec<u8>> = match request {
            ThumbRequest::Device { local_id, size } => inner2
                .media
                .thumbnail_for(&local_id, size)
                .await
                .unwrap_or(None),
            ThumbRequest::Server { file_id } => authed_api!(inner2.auth, |token| {
                inner2.api.file_bytes(&token, &file_id)
            })
            .await
            .ok(),
        };
        let decoded = match bytes {
            Some(bytes) if !bytes.is_empty() => {
                tokio::task::spawn_blocking(move || decode_image(&bytes))
                    .await
                    .ok()
                    .flatten()
            }
            _ => None,
        };
        if generation != inner2.account_generation.load(Ordering::SeqCst) {
            let mut state = inner2.state();
            if !preview {
                state.thumb_inflight = state.thumb_inflight.saturating_sub(1);
            }
            return;
        }
        {
            let mut state = inner2.state();
            if !preview {
                state.thumb_inflight = state.thumb_inflight.saturating_sub(1);
            }
            let map = if preview {
                &mut state.previews
            } else {
                &mut state.thumbs
            };
            if matches!(map.get(&key), Some(ThumbState::Loading)) {
                let next = match decoded {
                    Some(image) => ThumbState::Ready(Arc::new(image)),
                    None => ThumbState::Failed,
                };
                map.insert(key.clone(), next);
                if !preview {
                    state.remember_thumb(&key);
                }
            }
        }
        inner2.wake();
    });
}

fn open_viewer(inner: &Arc<AppInner>, key: &str) {
    let items = {
        let state = inner.state();
        inner.viewer_items_from_library(&state)
    };
    let Some(index) = items.iter().position(|item| item.key == key) else {
        return;
    };
    let position = inner.state().playheads.get(key).copied().unwrap_or(0.0);
    {
        let mut state = inner.state();
        state.previews.clear();
        state.viewer = Some(ViewerView {
            items,
            index,
            playing: false,
            position_secs: position,
            duration_secs: None,
            error: None,
        });
    }
    load_viewer_preview(inner);
    inner.wake();
}

fn load_viewer_preview(inner: &Arc<AppInner>) {
    let item = inner
        .state()
        .viewer
        .as_ref()
        .and_then(|v| v.current().cloned());
    let Some(item) = item else {
        return;
    };
    if item.preview_key.is_empty() {
        return;
    }
    let request = if let Some(device) = &item.device {
        ThumbRequest::Device {
            local_id: device.local_id.clone(),
            size: crate::model::VIEWER_PREVIEW_SIZE,
        }
    } else if let Some(server) = &item.server {
        match &server.thumbnail_file_id {
            Some(file_id) => ThumbRequest::Server {
                file_id: file_id.clone(),
            },
            None => return,
        }
    } else {
        return;
    };
    request_image(inner, item.preview_key, request, true);
}

fn save_viewer_playhead(state: &mut AppState) {
    if let Some(viewer) = state.viewer.as_ref()
        && let Some(item) = viewer.current()
    {
        state
            .playheads
            .insert(item.key.clone(), viewer.position_secs);
    }
}

fn close_viewer(inner: &Arc<AppInner>) {
    {
        let mut state = inner.state();
        save_viewer_playhead(&mut state);
        state.viewer = None;
        state.previews.clear();
    }
    let inner2 = inner.clone();
    inner.rt.spawn(async move {
        let _ = inner2.player.stop().await;
        let _ = inner2.wakelock.set_awake(false).await;
    });
    inner.wake();
}

fn viewer_step(inner: &Arc<AppInner>, delta: i32) {
    {
        let mut state = inner.state();
        save_viewer_playhead(&mut state);
        let playheads = state.playheads.clone();
        let Some(viewer) = state.viewer.as_mut() else {
            return;
        };
        let next_index = viewer.index as i32 + delta;
        if next_index < 0 || next_index >= viewer.items.len() as i32 {
            return;
        }
        let old_preview = viewer.current().map(|item| item.preview_key.clone());
        viewer.index = next_index as usize;
        viewer.playing = false;
        viewer.duration_secs = None;
        viewer.error = None;
        let key = viewer.items[viewer.index].key.clone();
        viewer.position_secs = playheads.get(&key).copied().unwrap_or(0.0);
        let new_preview = viewer.current().map(|item| item.preview_key.clone());
        if let Some(old_preview) = old_preview
            && new_preview.as_deref() != Some(old_preview.as_str())
        {
            state.previews.remove(&old_preview);
        }
    }
    let inner2 = inner.clone();
    inner.rt.spawn(async move {
        let _ = inner2.player.stop().await;
        let _ = inner2.wakelock.set_awake(false).await;
    });
    load_viewer_preview(inner);
    inner.wake();
}

fn viewer_play(inner: &Arc<AppInner>) {
    let item = inner
        .state()
        .viewer
        .as_ref()
        .and_then(|v| v.current().cloned());
    let Some(item) = item else {
        return;
    };
    if !item.is_video {
        return;
    }
    let Some(device) = item.device.clone() else {
        if let Some(viewer) = inner.state().viewer.as_mut() {
            viewer.error = Some("Not on this phone.".into());
        }
        inner.wake();
        return;
    };
    let position = inner
        .state()
        .playheads
        .get(&item.key)
        .copied()
        .unwrap_or(0.0);
    if let Some(viewer) = inner.state().viewer.as_mut() {
        viewer.error = None;
    }
    let inner2 = inner.clone();
    inner.rt.spawn(async move {
        match inner2.media.playable_video(&device.local_id).await {
            Ok(Some(source)) => {
                if let Err(error) = inner2.player.load(source).await {
                    set_viewer_error(&inner2, error);
                    return;
                }
                if position > 0.0 {
                    let _ = inner2.player.seek(position).await;
                }
                match inner2.player.play().await {
                    Ok(()) => {
                        let _ = inner2.wakelock.set_awake(true).await;
                        if let Some(viewer) = inner2.state().viewer.as_mut() {
                            viewer.playing = true;
                            viewer.error = None;
                        }
                    }
                    Err(error) => set_viewer_error(&inner2, error),
                }
            }
            Ok(None) => set_viewer_error(
                &inner2,
                "Could not read this video from this device.".into(),
            ),
            Err(error) => set_viewer_error(&inner2, error),
        }
        inner2.wake();
    });
}

fn set_viewer_error(inner: &AppInner, error: String) {
    if let Some(viewer) = inner.state().viewer.as_mut() {
        viewer.error = Some(error);
        viewer.playing = false;
    }
    inner.wake();
}

fn viewer_pause(inner: &Arc<AppInner>) {
    {
        let mut state = inner.state();
        save_viewer_playhead(&mut state);
        if let Some(viewer) = state.viewer.as_mut() {
            viewer.playing = false;
        }
    }
    let inner2 = inner.clone();
    inner.rt.spawn(async move {
        let _ = inner2.player.pause().await;
        let _ = inner2.wakelock.set_awake(false).await;
    });
    inner.wake();
}

fn viewer_seek(inner: &Arc<AppInner>, position: f64) {
    let clamped = {
        let mut state = inner.state();
        save_viewer_playhead(&mut state);
        let Some(viewer) = state.viewer.as_mut() else {
            return;
        };
        let mut pos = position.max(0.0);
        if let Some(duration) = viewer.duration_secs {
            pos = pos.min(duration);
        }
        viewer.position_secs = pos;
        if let Some(item) = viewer.current().cloned() {
            state.playheads.insert(item.key.clone(), pos);
        }
        pos
    };
    let inner2 = inner.clone();
    inner.rt.spawn(async move {
        let _ = inner2.player.seek(clamped).await;
    });
    inner.wake();
}

fn refresh_server_albums(inner: &Arc<AppInner>) {
    inner.spawn_scoped("server_albums", |inner, ticket| async move {
        let result = authed_api!(inner.auth, |token| inner.api.list_albums(&token)).await;
        if !inner.scope.is_current(&ticket) {
            return;
        }
        match result {
            Ok(albums) => {
                let albums: Vec<ServerAlbum> = albums.into_iter().map(ServerAlbum::from).collect();
                let mut state = inner.state();
                state.server_albums = albums.clone();
                state.server_albums_loaded = true;
                if let Some(sheet) = state.folder_sheet.as_mut() {
                    sheet.server_albums = albums;
                    sheet.server_albums_loaded = true;
                    sheet.error = None;
                }
                drop(state);
            }
            Err(error) => {
                let mut state = inner.state();
                if let Some(sheet) = state.folder_sheet.as_mut() {
                    sheet.error = Some(error.message);
                } else {
                    state.error = Some(error.message);
                }
                drop(state);
            }
        }
        inner.wake();
    });
}

fn set_folder_album(inner: &Arc<AppInner>, folder_id: String, album_id: Option<String>) {
    {
        let mut state = inner.state();
        if let Some(sheet) = state.folder_sheet.as_mut() {
            if sheet.busy {
                return;
            }
            if sheet.selected_album_id == album_id {
                state.folder_sheet = None;
                drop(state);
                inner.wake();
                return;
            }
            sheet.busy = true;
            sheet.error = None;
        }
        state.folder_sheet_busy = true;
    }
    inner.wake();
    let inner2 = inner.clone();
    inner.rt.spawn(async move {
        let result = set_folder_album_task(&inner2, &folder_id, album_id.as_deref()).await;
        let mut state = inner2.state();
        state.folder_sheet_busy = false;
        if let Some(sheet) = state.folder_sheet.as_mut() {
            sheet.busy = false;
        }
        match result {
            Ok(()) => {
                state.folder_sheet = None;
            }
            Err(error) => {
                if let Some(sheet) = state.folder_sheet.as_mut() {
                    sheet.error = Some(error.message);
                } else {
                    state.error = Some(error.message);
                }
            }
        }
        drop(state);
        inner2.wake();
    });
}

async fn set_folder_album_task(
    inner: &Arc<AppInner>,
    folder_id: &str,
    album_id: Option<&str>,
) -> Result<(), ApiError> {
    let current = inner.settings();
    let next = current.with_folder_album(folder_id, album_id);
    inner.store.mutate(|s| s.settings = next.clone());
    let _ = inner.scheduler.update_settings(next).await;
    queue::forget_folder_album(&inner.store, folder_id);
    let ctx = inner.sync_context();
    let _ = sync::adopt_folder(&ctx, folder_id).await;
    inner.spawn_sync();
    Ok(())
}

fn create_server_album(
    inner: &Arc<AppInner>,
    folder_id: String,
    name: String,
    hidden_from_timeline: bool,
) {
    let name = name.trim().to_string();
    if name.is_empty() {
        return;
    }
    {
        let mut state = inner.state();
        if let Some(sheet) = state.folder_sheet.as_mut() {
            if sheet.busy {
                return;
            }
            sheet.busy = true;
            sheet.error = None;
        }
    }
    inner.wake();
    let inner2 = inner.clone();
    inner.rt.spawn(async move {
        let result = authed_api!(inner2.auth, |token| {
            let request = CreateAlbumRequest {
                name: &name,
                description: None,
                hidden_from_timeline,
            };
            inner2.api.create_album(&token, request)
        })
        .await;
        match result {
            Ok(album) => {
                let album = ServerAlbum::from(album);
                {
                    let mut state = inner2.state();
                    if !state.server_albums.iter().any(|a| a.id == album.id) {
                        state.server_albums.insert(0, album.clone());
                    }
                    state.server_albums_loaded = true;
                    if let Some(sheet) = state.folder_sheet.as_mut() {
                        if !sheet.server_albums.iter().any(|a| a.id == album.id) {
                            sheet.server_albums.insert(0, album.clone());
                        }
                        sheet.selected_album_id = Some(album.id.clone());
                    }
                }
                let map_result = set_folder_album_task(&inner2, &folder_id, Some(&album.id)).await;
                let mut state = inner2.state();
                if let Some(sheet) = state.folder_sheet.as_mut() {
                    sheet.busy = false;
                }
                match map_result {
                    Ok(()) => {
                        state.folder_sheet = None;
                    }
                    Err(error) => {
                        if let Some(sheet) = state.folder_sheet.as_mut() {
                            sheet.error = Some(error.message);
                        }
                    }
                }
                drop(state);
            }
            Err(error) => {
                let mut state = inner2.state();
                if let Some(sheet) = state.folder_sheet.as_mut() {
                    sheet.busy = false;
                    sheet.error = Some(error.message);
                }
                drop(state);
            }
        }
        inner2.wake();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_image_reports_rgba_dimensions() {
        let mut pixels = image::RgbaImage::new(2, 1);
        pixels.put_pixel(0, 0, image::Rgba([255, 0, 0, 255]));
        let mut bytes = Vec::new();
        image::DynamicImage::ImageRgba8(pixels)
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        let decoded = decode_image(&bytes).expect("png decodes");
        assert_eq!((decoded.width, decoded.height), (2, 1));
        assert_eq!(decoded.pixels.len(), 8);
        assert_eq!(&decoded.pixels[0..4], &[255, 0, 0, 255]);
        assert!(decode_image(b"not an image").is_none());
    }
}
