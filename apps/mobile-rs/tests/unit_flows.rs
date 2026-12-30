#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Duration;

use chrono::{Duration as ChronoDuration, TimeZone, Utc};
use photox_mobile::app::auth::AuthManager;
use photox_mobile::app::queue;
use photox_mobile::app::sync::{self, SyncContext, SyncOptions};
use photox_mobile::app::uploader::Uploader;
use photox_mobile::app::{App, AppDeps};
use photox_mobile::infra::store::Store;
use photox_mobile::model::{
    Action, AppSettings, AssetCandidate, AuthTokens, AuthUser, MediaFolder, MediaKind,
    PlatformHints, Provenance, Route, ServerAlbum, Tab, ThumbRequest, ThumbState, UploadState,
};
use photox_mobile::ports::{Clock, TokenStore};
use photox_mobile::testkit::{
    FakeApi, FakeClock, FakeMedia, FakeNetwork, FakePlayer, FakeScheduler, FakeWakelock,
    MemoryTokenStore, sha256_hex,
};
use tempfile::TempDir;

struct Fixture {
    _dir: TempDir,
    api: Arc<FakeApi>,
    media: Arc<FakeMedia>,
    tokens: Arc<MemoryTokenStore>,
    store: Arc<Store>,
    clock: Arc<FakeClock>,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("store.json")).unwrap();
        Self {
            _dir: dir,
            api: Arc::new(FakeApi::new()),
            media: Arc::new(FakeMedia::new()),
            tokens: Arc::new(MemoryTokenStore::default()),
            store,
            clock: Arc::new(FakeClock::new(
                Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap(),
            )),
        }
    }

    fn candidate(&self, id: &str, size: u64, folder: Option<&str>) -> AssetCandidate {
        let now = Utc.with_ymd_and_hms(2025, 6, 1, 12, 0, 0).unwrap();
        AssetCandidate {
            local_id: id.into(),
            platform: "android".into(),
            kind: MediaKind::Photo,
            file_name: format!("{id}.jpg"),
            mime_type: "image/jpeg".into(),
            size_bytes: size,
            taken_at: Some(now),
            modified_at: Some(now),
            folder_id: Some(folder.unwrap_or("camera").to_string()),
        }
    }

    fn add_asset(&self, id: &str, size: u64, folder: Option<&str>) -> Vec<u8> {
        let bytes = vec![0xABu8; size as usize];
        let candidate = self.candidate(id, size, folder);
        self.media.add_asset(candidate, &bytes, self._dir.path());
        bytes
    }

    fn auth(&self) -> Arc<AuthManager> {
        Arc::new(AuthManager::new(
            self.api.clone(),
            self.tokens.clone(),
            self.clock.clone(),
        ))
    }

    fn uploader(&self) -> Uploader {
        Uploader::new(
            self.api.clone(),
            self.auth(),
            self.media.clone(),
            self.store.clone(),
            self.clock.clone(),
            self._dir.path().join("spool"),
        )
    }

    fn sync_context(&self, uploader: Uploader) -> SyncContext {
        SyncContext {
            api: self.api.clone(),
            auth: self.auth(),
            media: self.media.clone(),
            network: Arc::new(FakeNetwork::new(true, true)),
            store: self.store.clone(),
            uploader: Arc::new(uploader),
            retry: photox_mobile::app::retry::RetryPolicy::deterministic(),
            clock: self.clock.clone(),
            filter: Default::default(),
        }
    }

    fn deps(&self) -> AppDeps {
        AppDeps {
            store: self.store.clone(),
            api: self.api.clone(),
            token_store: self.tokens.clone(),
            media: self.media.clone(),
            network: Arc::new(FakeNetwork::new(true, true)),
            wakelock: Arc::new(FakeWakelock::default()),
            scheduler: Arc::new(FakeScheduler::default()),
            player: Arc::new(FakePlayer::default()),
            clock: self.clock.clone(),
            spool_dir: self._dir.path().join("spool"),
            platform: PlatformHints {
                supports_device_backup: true,
                supports_background: true,
                has_back_button: true,
                ..Default::default()
            },
        }
    }

    fn test_app(&self) -> App {
        App::new(self.deps(), tokio::runtime::Handle::current())
    }
}

async fn wait_until(timeout: Duration, mut condition: impl FnMut() -> bool) -> bool {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        if condition() {
            return true;
        }
        if tokio::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn upload_paths_single_and_session() {
    let fixture = Fixture::new();
    fixture.add_asset("small", 1024, None);
    fixture.add_asset("large", 9 * 1024 * 1024, None);
    let auth = fixture.auth();
    auth.sign_in("user@photox.test", "password123")
        .await
        .unwrap();
    let ctx = fixture.sync_context(fixture.uploader());
    let report = sync::run_sync_pass(&ctx, SyncOptions::foreground(), &|_| {}).await;

    assert_eq!(report.error, None);
    assert!(!report.auth_required);
    assert_eq!(report.failed, 0);
    assert_eq!(report.uploaded, 2);
    assert_eq!(fixture.api.upload_file_calls(), 1);
    assert_eq!(fixture.api.create_session_calls(), 1);
    assert!(fixture.api.put_part_calls() >= 2);
    assert_eq!(fixture.api.asset_total(), 2);

    let small = queue::by_local_id(&fixture.store, "small").unwrap();
    assert_eq!(small.state, UploadState::Uploaded);
    assert!(small.protocol.is_some());
    assert!(small.server_asset_id.is_some());
    let large = queue::by_local_id(&fixture.store, "large").unwrap();
    assert_eq!(large.state, UploadState::Uploaded);
    assert_eq!(large.part_count, Some(2));
    assert!(large.upload_id.is_some());
}

#[tokio::test]
async fn dedup_second_device_adds_no_asset() {
    let fixture = Fixture::new();
    let bytes = fixture.add_asset("photo", 2048, None);
    fixture.add_asset("other", 2048, None);
    let auth = fixture.auth();
    auth.sign_in("user@photox.test", "password123")
        .await
        .unwrap();
    let ctx = fixture.sync_context(fixture.uploader());
    let report = sync::run_sync_pass(&ctx, SyncOptions::foreground(), &|_| {}).await;
    assert_eq!(report.uploaded, 2);
    let total = fixture.api.asset_total();
    let uploads_before = fixture.api.upload_file_calls();

    // Second device: new store and media containing the same bytes.
    let fixture2 = Fixture::new();
    fixture2.media.add_asset(
        fixture2.candidate("photo", bytes.len() as u64, None),
        &bytes,
        fixture2._dir.path(),
    );
    // Share the same server but give the second device its own token store.
    let auth2 = Arc::new(AuthManager::new(
        fixture.api.clone(),
        fixture2.tokens.clone(),
        fixture2.clock.clone(),
    ));
    auth2
        .sign_in("user@photox.test", "password123")
        .await
        .unwrap();
    let uploader2 = Uploader::new(
        fixture.api.clone(),
        auth2.clone(),
        fixture2.media.clone(),
        fixture2.store.clone(),
        fixture2.clock.clone(),
        fixture2._dir.path().join("spool"),
    );
    let ctx2 = SyncContext {
        api: fixture.api.clone(),
        auth: auth2,
        media: fixture2.media.clone(),
        network: Arc::new(FakeNetwork::new(true, true)),
        store: fixture2.store.clone(),
        uploader: Arc::new(uploader2),
        retry: photox_mobile::app::retry::RetryPolicy::deterministic(),
        clock: fixture2.clock.clone(),
        filter: Default::default(),
    };
    let report2 = sync::run_sync_pass(&ctx2, SyncOptions::foreground(), &|_| {}).await;
    assert_eq!(report2.failed, 0);
    assert_eq!(fixture.api.asset_total(), total);
    assert_eq!(fixture.api.upload_file_calls(), uploads_before);
    let row = queue::by_local_id(&fixture2.store, "photo").unwrap();
    assert_eq!(row.state, UploadState::Uploaded);
    assert!(row.server_asset_id.is_some());
}

#[tokio::test]
async fn interrupted_session_resumes_same_session() {
    let fixture = Fixture::new();
    fixture.add_asset("large", 9 * 1024 * 1024, None);
    let auth = fixture.auth();
    auth.sign_in("user@photox.test", "password123")
        .await
        .unwrap();
    let uploader = fixture.uploader();
    let ctx = fixture.sync_context(Uploader::new(
        fixture.api.clone(),
        auth.clone(),
        fixture.media.clone(),
        fixture.store.clone(),
        fixture.clock.clone(),
        fixture._dir.path().join("spool"),
    ));
    // Discovery queues the row without uploading.
    let report = sync::run_sync_pass(
        &ctx,
        SyncOptions {
            batch_size: 20,
            budget: Some(Duration::ZERO),
        },
        &|_| {},
    )
    .await;
    assert_eq!(report.enqueued, 1);
    let row = queue::by_local_id(&fixture.store, "large").unwrap();

    let error = uploader.process(&row, None, 1).await.unwrap_err();
    assert_eq!(error.code.as_deref(), Some("PARTS_PENDING"));
    queue::mark_parts_pending(&fixture.store, "large");
    let partial = queue::by_local_id(&fixture.store, "large").unwrap();
    assert_eq!(partial.state, UploadState::Pending);
    assert!(partial.upload_id.is_some());
    assert_eq!(
        partial.sha256,
        Some(sha256_hex(&vec![0xAB; 9 * 1024 * 1024]))
    );
    let receipts = queue::parts_for(&fixture.store, partial.upload_id.as_deref().unwrap());
    assert_eq!(receipts.len(), 1);
    assert_eq!(fixture.api.create_session_calls(), 1);

    // Fresh uploader over the same store resumes the same session.
    let resumed = fixture.uploader();
    let outcome = resumed.process(&partial, None, 0).await.unwrap();
    assert_eq!(outcome.state, UploadState::Uploaded);
    assert_eq!(fixture.api.create_session_calls(), 1);
    assert!(fixture.api.put_part_calls() >= 2);
}

#[tokio::test]
async fn revoked_session_stops_pass_as_auth_required() {
    let fixture = Fixture::new();
    fixture.add_asset("photo", 1024, None);
    let auth = fixture.auth();
    auth.sign_in("user@photox.test", "password123")
        .await
        .unwrap();
    fixture.api.revoke_uploads(true);
    let ctx = fixture.sync_context(fixture.uploader());
    let report = sync::run_sync_pass(&ctx, SyncOptions::foreground(), &|_| {}).await;
    assert!(report.auth_required);
    assert_eq!(report.uploaded, 0);
    let row = queue::by_local_id(&fixture.store, "photo").unwrap();
    assert_ne!(row.state, UploadState::Uploaded);
}

#[tokio::test]
async fn expired_access_token_refreshes_before_upload() {
    let fixture = Fixture::new();
    fixture.add_asset("photo", 1024, None);
    let now = fixture.clock.now();
    fixture
        .tokens
        .write(AuthTokens {
            access_token: "expired".into(),
            refresh_token: "refresh-1".into(),
            access_expires_at: now - ChronoDuration::seconds(10),
            user: AuthUser {
                id: "user-1".into(),
                email: "user@photox.test".into(),
                role: "user".into(),
                display_name: "Test".into(),
            },
        })
        .await
        .unwrap();
    let _auth = fixture.auth();
    let ctx = fixture.sync_context(fixture.uploader());
    let report = sync::run_sync_pass(&ctx, SyncOptions::foreground(), &|_| {}).await;
    assert_eq!(report.uploaded, 1);
    assert!(fixture.api.refresh_calls() >= 1);
    let row = queue::by_local_id(&fixture.store, "photo").unwrap();
    assert_eq!(row.state, UploadState::Uploaded);
}

#[tokio::test]
async fn folder_album_linking_and_repairs() {
    let fixture = Fixture::new();
    fixture.media.set_folders(vec![
        MediaFolder {
            id: "camera".into(),
            name: "Camera".into(),
            asset_count: 0,
            is_camera: true,
        },
        MediaFolder {
            id: "E2EAlbum".into(),
            name: "E2EAlbum".into(),
            asset_count: 0,
            is_camera: false,
        },
    ]);
    fixture.add_asset("album-photo", 1024, Some("E2EAlbum"));
    let album_id = fixture.api.create_album_direct("E2E");
    fixture.store.mutate(|s| {
        s.settings.upload_folder_ids = vec!["E2EAlbum".into()];
        s.settings
            .folder_albums
            .insert("E2EAlbum".into(), album_id.clone());
    });
    let auth = fixture.auth();
    auth.sign_in("user@photox.test", "password123")
        .await
        .unwrap();
    let ctx = fixture.sync_context(fixture.uploader());
    let report = sync::run_sync_pass(&ctx, SyncOptions::foreground(), &|_| {}).await;
    assert_eq!(report.uploaded, 1);
    assert_eq!(report.linked, 1);
    let row = queue::by_local_id(&fixture.store, "album-photo").unwrap();
    assert!(row.album_linked_at.is_some());
    let asset_id = row.server_asset_id.clone().unwrap();
    assert_eq!(fixture.api.album_asset_ids(&album_id), vec![asset_id]);
}

#[tokio::test]
async fn pre_mapping_upload_is_backfilled_by_adopt_folder() {
    let fixture = Fixture::new();
    fixture.media.set_folders(vec![MediaFolder {
        id: "E2EAlbum".into(),
        name: "E2EAlbum".into(),
        asset_count: 1,
        is_camera: true,
    }]);
    fixture.add_asset("album-photo", 1024, Some("E2EAlbum"));
    let auth = fixture.auth();
    auth.sign_in("user@photox.test", "password123")
        .await
        .unwrap();
    let ctx = fixture.sync_context(fixture.uploader());
    let report = sync::run_sync_pass(&ctx, SyncOptions::foreground(), &|_| {}).await;
    assert_eq!(report.uploaded, 1);
    let row = queue::by_local_id(&fixture.store, "album-photo").unwrap();
    assert!(row.album_linked_at.is_none());
    let asset_id = row.server_asset_id.unwrap();

    let album_id = fixture.api.create_album_direct("E2E");
    fixture.store.mutate(|s| {
        s.settings
            .folder_albums
            .insert("E2EAlbum".into(), album_id.clone());
    });
    sync::adopt_folder(&ctx, "E2EAlbum").await;
    let report = sync::run_sync_pass(&ctx, SyncOptions::foreground(), &|_| {}).await;
    assert_eq!(report.linked, 1);
    assert_eq!(fixture.api.album_asset_ids(&album_id), vec![asset_id]);
}

#[tokio::test]
async fn dedup_hit_still_lands_in_album() {
    let fixture = Fixture::new();
    let bytes = fixture.add_asset("photo", 1024, None);
    let album_id = fixture.api.create_album_direct("E2E");
    let auth = fixture.auth();
    auth.sign_in("user@photox.test", "password123")
        .await
        .unwrap();
    // Upload once with no mapping.
    let ctx = fixture.sync_context(fixture.uploader());
    let _ = sync::run_sync_pass(&ctx, SyncOptions::foreground(), &|_| {}).await;
    let first = queue::by_local_id(&fixture.store, "photo").unwrap();
    let asset_id = first.server_asset_id.unwrap();

    // A second device with the same bytes sees a dedup hit and still links.
    fixture.store.mutate(|s| {
        s.rows.clear();
        s.parts.clear();
        s.meta.clear();
        s.settings
            .folder_albums
            .insert("camera".into(), album_id.clone());
    });
    fixture.media.remove_asset("photo");
    fixture.media.add_asset(
        fixture.candidate("photo2", bytes.len() as u64, None),
        &bytes,
        fixture._dir.path(),
    );
    let ctx = fixture.sync_context(fixture.uploader());
    let report = sync::run_sync_pass(&ctx, SyncOptions::foreground(), &|_| {}).await;
    assert_eq!(report.linked, 1);
    assert_eq!(fixture.api.album_asset_ids(&album_id), vec![asset_id]);
}

#[tokio::test]
async fn deleted_album_drops_mapping_instead_of_looping() {
    let fixture = Fixture::new();
    fixture.add_asset("photo", 1024, None);
    fixture.store.mutate(|s| {
        s.settings
            .folder_albums
            .insert("camera".into(), "missing-album".into());
    });
    let auth = fixture.auth();
    auth.sign_in("user@photox.test", "password123")
        .await
        .unwrap();
    let ctx = fixture.sync_context(fixture.uploader());
    let report = sync::run_sync_pass(&ctx, SyncOptions::foreground(), &|_| {}).await;
    assert_eq!(report.failed, 0);
    let settings = fixture.store.read(|s| s.settings.clone());
    assert!(!settings.folder_albums.contains_key("camera"));
    let row = queue::by_local_id(&fixture.store, "photo").unwrap();
    assert!(row.album_linked_at.is_some());
}

#[tokio::test]
async fn app_auth_flow_and_persisted_session() {
    let fixture = Fixture::new();
    let app = fixture.test_app();
    app.bootstrap().await;
    assert_eq!(app.view().route, Route::Login);

    app.apply_action(Action::SignIn {
        email: "user@photox.test".into(),
        password: "wrong".into(),
        server_url: "http://localhost:3000".into(),
    });
    assert!(
        wait_until(Duration::from_secs(5), || {
            let view = app.view();
            !view.busy && view.error.is_some()
        })
        .await
    );
    assert_eq!(app.view().route, Route::Login);

    app.apply_action(Action::SignIn {
        email: "user@photox.test".into(),
        password: "password123".into(),
        server_url: "http://localhost:3000".into(),
    });
    assert!(
        wait_until(Duration::from_secs(5), || {
            let view = app.view();
            view.signed_in && matches!(view.route, Route::Shell(Tab::Library))
        })
        .await
    );
    let _ = app.wait_until_idle(Duration::from_secs(5)).await;
    assert!(app.view().signed_in);

    app.apply_action(Action::SignOut);
    assert!(
        wait_until(Duration::from_secs(5), || {
            let view = app.view();
            !view.signed_in && view.route == Route::Login && !view.busy
        })
        .await
    );

    app.apply_action(Action::SignIn {
        email: "user@photox.test".into(),
        password: "password123".into(),
        server_url: "http://localhost:3000".into(),
    });
    assert!(
        wait_until(Duration::from_secs(5), || {
            let view = app.view();
            view.signed_in && matches!(view.route, Route::Shell(Tab::Library))
        })
        .await
    );

    // Fresh app graph over the same persisted storage keeps the session.
    let fixture2 = Fixture {
        _dir: fixture._dir,
        api: fixture.api.clone(),
        media: fixture.media.clone(),
        tokens: fixture.tokens.clone(),
        store: fixture.store.clone(),
        clock: fixture.clock.clone(),
    };
    let app2 = fixture2.test_app();
    app2.bootstrap().await;
    let view = app2.view();
    assert!(view.signed_in);
    assert!(matches!(view.route, Route::Shell(Tab::Library)));
}

#[tokio::test]
async fn app_library_merge_and_viewer_actions() {
    let fixture = Fixture::new();
    fixture.add_asset("small", 1024, None);
    fixture.api.add_server_asset("server-only.jpg", "photo");
    let app = fixture.test_app();
    app.bootstrap().await;
    app.apply_action(Action::SignIn {
        email: "user@photox.test".into(),
        password: "password123".into(),
        server_url: "http://localhost:3000".into(),
    });
    assert!(
        wait_until(Duration::from_secs(5), || {
            let view = app.view();
            view.signed_in
                && view
                    .library
                    .items
                    .iter()
                    .any(|item| item.provenance == Provenance::OnlineOnly)
                && view.library.items.iter().any(|item| item.device.is_some())
        })
        .await
    );
    let _ = app.wait_until_idle(Duration::from_secs(5)).await;
    let view = app.view();
    let online = view
        .library
        .items
        .iter()
        .find(|item| item.provenance == Provenance::OnlineOnly)
        .expect("server-only asset should be in merged library");
    let online_key = online.key();

    app.apply_action(Action::OpenViewer {
        key: online_key.clone(),
    });
    let view = app.view();
    let viewer = view.viewer.as_ref().unwrap();
    let current = viewer.current().unwrap();
    assert!(current.device.is_none());
    assert!(current.server.is_some());
    assert_eq!(current.title, "server-only.jpg");

    // Server-only item has no back-up-now action.
    app.apply_action(Action::ViewerBackUpNow);
    app.apply_action(Action::CloseViewer);
    assert!(app.view().viewer.is_none());

    // Sync uploads the device photo and flips its provenance to both.
    app.apply_action(Action::SyncNow);
    assert!(
        wait_until(Duration::from_secs(10), || {
            let view = app.view();
            !view.syncing
                && view.library.items.iter().any(|item| {
                    item.device.is_some()
                        && item.provenance == Provenance::Both
                        && view
                            .library
                            .states
                            .values()
                            .any(|state| *state == UploadState::Uploaded)
                })
        })
        .await
    );
    let expected = AppSettings {
        api_base_url: "http://localhost:3000".into(),
        ..Default::default()
    };
    assert_eq!(app.view().settings, expected);
}

#[tokio::test]
async fn app_folder_album_sheet_creates_and_maps() {
    let fixture = Fixture::new();
    fixture.media.set_folders(vec![
        MediaFolder {
            id: "camera".into(),
            name: "Camera".into(),
            asset_count: 0,
            is_camera: true,
        },
        MediaFolder {
            id: "E2EAlbum".into(),
            name: "E2EAlbum".into(),
            asset_count: 1,
            is_camera: false,
        },
    ]);
    fixture.add_asset("album-photo", 1024, Some("E2EAlbum"));
    fixture.store.mutate(|s| {
        s.settings.upload_folder_ids = vec!["E2EAlbum".into()];
    });
    let app = fixture.test_app();
    app.bootstrap().await;
    app.apply_action(Action::SignIn {
        email: "user@photox.test".into(),
        password: "password123".into(),
        server_url: "http://localhost:3000".into(),
    });
    assert!(
        wait_until(Duration::from_secs(5), || {
            let view = app.view();
            view.signed_in && !view.busy
        })
        .await
    );
    let _ = app.wait_until_idle(Duration::from_secs(5)).await;

    app.apply_action(Action::OpenFolderAlbumSheet {
        folder_id: "E2EAlbum".into(),
        folder_name: "E2EAlbum".into(),
    });
    assert!(
        wait_until(Duration::from_secs(5), || {
            app.view()
                .folder_sheet
                .as_ref()
                .is_some_and(|sheet| sheet.server_albums_loaded)
        })
        .await
    );
    app.apply_action(Action::CreateServerAlbum {
        folder_id: "E2EAlbum".into(),
        name: "Folder album".into(),
        hidden_from_timeline: true,
    });
    assert!(
        wait_until(Duration::from_secs(10), || {
            let view = app.view();
            view.folder_sheet.is_none() && view.settings.folder_albums.contains_key("E2EAlbum")
        })
        .await
    );
    let _ = app.wait_until_idle(Duration::from_secs(10)).await;
    let mapping = app
        .view()
        .settings
        .folder_albums
        .get("E2EAlbum")
        .cloned()
        .unwrap();
    assert!(mapping.starts_with("album-"));
    assert!(!app.view().server_albums.is_empty());

    // Sync links the mapped folder's uploaded asset.
    assert!(
        wait_until(Duration::from_secs(10), || {
            !app.view().syncing && !fixture.api.album_asset_ids(&mapping).is_empty()
        })
        .await
    );
}

#[tokio::test]
async fn pause_wifi_and_filters_in_settings() {
    let fixture = Fixture::new();
    fixture.add_asset("photo", 1024, None);
    let app = fixture.test_app();
    app.bootstrap().await;
    app.apply_action(Action::SignIn {
        email: "user@photox.test".into(),
        password: "password123".into(),
        server_url: "http://localhost:3000".into(),
    });
    assert!(
        wait_until(Duration::from_secs(5), || {
            let view = app.view();
            view.signed_in && !view.busy
        })
        .await
    );
    assert!(
        wait_until(Duration::from_secs(10), || {
            fixture.api.asset_total() == 1 && !app.view().syncing
        })
        .await
    );

    app.apply_action(Action::TogglePaused);
    assert!(app.view().settings.paused);
    app.apply_action(Action::TogglePaused);
    assert!(!app.view().settings.paused);

    app.apply_action(Action::SetWifiOnly(false));
    assert!(!app.view().settings.wifi_only);
    app.apply_action(Action::SetIncludeVideos(true));
    assert!(app.view().settings.include_videos);
    app.apply_action(Action::SetServerUrl("not-a-url".into()));
    assert_eq!(app.view().settings.api_base_url, "http://localhost:3000");
    app.apply_action(Action::SetServerUrl("https://photos.example/".into()));
    assert_eq!(app.view().settings.api_base_url, "https://photos.example");
}

#[tokio::test]
async fn app_view_library_cache_invalidation() {
    let fixture = Fixture::new();
    fixture.add_asset("cache-photo", 1024, None);
    let app = fixture.test_app();
    app.bootstrap().await;
    app.apply_action(Action::SignIn {
        email: "user@photox.test".into(),
        password: "password123".into(),
        server_url: "http://localhost:3000".into(),
    });
    assert!(
        wait_until(Duration::from_secs(5), || {
            let view = app.view();
            view.signed_in
                && !view.library.loading
                && view
                    .library
                    .items
                    .iter()
                    .any(|item| item.key() == "cache-photo")
        })
        .await
    );
    let first = app.view();
    let generation = first.library.generation;
    assert!(generation > 0);
    let second = app.view();
    assert!(Arc::ptr_eq(&first.library.items, &second.library.items));
    assert_eq!(second.library.generation, generation);

    // Thumbnail arrivals repaint and expose the new thumb, but must not
    // rebuild the library items snapshot.
    let revision = app.revision();
    let thumb_key = "dev:cache-photo:256".to_string();
    app.apply_action(Action::RequestThumb {
        key: thumb_key.clone(),
        request: ThumbRequest::Device {
            local_id: "cache-photo".into(),
            size: 256,
        },
    });
    assert!(
        wait_until(Duration::from_secs(5), || {
            let view = app.view();
            matches!(
                view.thumbs.get(&thumb_key),
                Some(ThumbState::Failed | ThumbState::Ready(_))
            )
        })
        .await
    );
    assert_ne!(app.revision(), revision);
    let after_thumb = app.view();
    assert_eq!(after_thumb.library.generation, generation);
    assert!(Arc::ptr_eq(
        &first.library.items,
        &after_thumb.library.items
    ));

    // Selection is cheap: fresh selected set, same cached items.
    app.apply_action(Action::ToggleSelect {
        local_id: "cache-photo".into(),
    });
    let selected = app.view();
    assert!(selected.library.selected.contains("cache-photo"));
    assert_eq!(selected.library.generation, generation);
    assert!(Arc::ptr_eq(&first.library.items, &selected.library.items));

    // Reloading the library invalidates the item snapshot.
    app.apply_action(Action::RefreshLibrary);
    assert!(
        wait_until(Duration::from_secs(5), || {
            let view = app.view();
            !view.library.loading && !view.library.items.is_empty()
        })
        .await
    );
    let reloaded = app.view();
    assert_ne!(reloaded.library.generation, generation);
    assert!(!Arc::ptr_eq(&first.library.items, &reloaded.library.items));
}

#[test]
fn server_album_helper_is_constructible() {
    // Keeps the public testkit helper types exercised without a runtime.
    let album = ServerAlbum {
        id: "a".into(),
        name: "A".into(),
        asset_count: 0,
        hidden_from_timeline: false,
    };
    assert_eq!(album.id, "a");
}

#[allow(dead_code)]
fn _unused_clock(_: &dyn Clock) {}
