//! End-to-end scenarios against a real PhotoX core.
//!
//! These are the 15 scenarios from the Flutter `integration_test` suite,
//! preserved 1:1 at the controller/pipeline level. Set `PHOTOX_E2E_API_URL`
//! (canonical runner: `scripts/e2e.sh`) — a missing variable is a hard failure,
//! never a skip.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use chrono::{Duration as ChronoDuration, Utc};
use photox_mobile::app::auth::AuthManager;
use photox_mobile::app::queue;
use photox_mobile::app::sync::{self, SyncContext, SyncOptions};
use photox_mobile::app::uploader::Uploader;
use photox_mobile::app::{App, AppDeps};
use photox_mobile::infra::http::ReqwestApi;
use photox_mobile::infra::store::Store;
use photox_mobile::model::{
    Action, AppSettings, AssetCandidate, AuthTokens, MediaFolder, MediaKind, PlatformHints,
    Provenance, Route, Tab, UploadProtocol, UploadState,
};
use photox_mobile::ports::{Api, Clock, TokenStore};
use photox_mobile::testkit::{
    FakeClock, FakeMedia, FakeNetwork, FakePlayer, FakeScheduler, FakeWakelock, MemoryTokenStore,
};
use reqwest::multipart::{Form, Part};
use serde_json::{Value, json};
use tempfile::TempDir;

const PASSWORD: &str = "password123";
static EMAIL_COUNTER: AtomicU64 = AtomicU64::new(1);

fn base_url() -> String {
    std::env::var("PHOTOX_E2E_API_URL")
        .unwrap_or_else(|_| panic!("PHOTOX_E2E_API_URL must point at a running core"))
        .trim_end_matches('/')
        .to_string()
}

fn fixture_bytes(name: &str) -> Vec<u8> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../e2e/fixtures");
    let path = root.join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("read fixture {}: {e}", path.display()))
}

fn large_jpeg() -> Vec<u8> {
    let mut bytes = fixture_bytes("photo.jpg");
    bytes.extend(std::iter::repeat_n(0u8, 24 * 1024 * 1024));
    bytes
}

fn fresh_email(prefix: &str) -> String {
    let n = EMAIL_COUNTER.fetch_add(1, Ordering::Relaxed);
    let micros = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_micros();
    format!("rust-e2e-{prefix}-{micros}-{n}@photox.test")
}

struct Server {
    base: String,
    http: reqwest::Client,
}

impl Server {
    fn new() -> Self {
        Self {
            base: base_url(),
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(120))
                .build()
                .unwrap(),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base, path)
    }

    async fn register(&self, email: &str) {
        let response = self
            .http
            .post(self.url("/api/v1/auth/register"))
            .json(&json!({
                "email": email,
                "password": PASSWORD,
                "displayName": "Mobile E2E",
            }))
            .send()
            .await
            .unwrap();
        let status = response.status().as_u16();
        let body = response.text().await.unwrap();
        assert!(
            status == 200 || status == 201,
            "register failed ({status}): {body}"
        );
    }

    async fn login_tokens(&self, email: &str) -> Value {
        let response = self
            .http
            .post(self.url("/api/v1/auth/login"))
            .json(&json!({"email": email, "password": PASSWORD}))
            .send()
            .await
            .unwrap();
        let status = response.status().as_u16();
        let value: Value = response.json().await.unwrap();
        assert_eq!(status, 200, "login failed: {value}");
        value
    }

    async fn get_json(&self, token: &str, path: &str) -> Value {
        let response = self
            .http
            .get(self.url(path))
            .bearer_auth(token)
            .send()
            .await
            .unwrap();
        let status = response.status().as_u16();
        let value: Value = response.json().await.unwrap();
        assert!(status < 300, "GET {path} failed ({status}): {value}");
        value
    }

    async fn post_json(&self, token: &str, path: &str, body: Value) -> (u16, Value) {
        let response = self
            .http
            .post(self.url(path))
            .bearer_auth(token)
            .json(&body)
            .send()
            .await
            .unwrap();
        let status = response.status().as_u16();
        let value = response.json().await.unwrap_or(Value::Null);
        (status, value)
    }

    async fn delete(&self, token: &str, path: &str) -> u16 {
        self.http
            .delete(self.url(path))
            .bearer_auth(token)
            .send()
            .await
            .unwrap()
            .status()
            .as_u16()
    }

    async fn create_album(&self, token: &str, name: &str, hidden: bool) -> String {
        let (status, body) = self
            .post_json(
                token,
                "/api/v1/albums",
                json!({"name": name, "hiddenFromTimeline": hidden}),
            )
            .await;
        assert!(status < 300, "create album failed: {status} {body}");
        body["id"].as_str().expect("album id").to_string()
    }

    async fn upload_api_file(&self, token: &str, name: &str, bytes: &[u8]) -> String {
        let part = Part::bytes(bytes.to_vec()).file_name(name.to_string());
        let form = Form::new().part("file", part);
        let response = self
            .http
            .post(self.url("/api/v1/files"))
            .bearer_auth(token)
            .multipart(form)
            .send()
            .await
            .unwrap();
        let status = response.status().as_u16();
        let body: Value = response.json().await.unwrap();
        assert!(status < 300, "API upload failed ({status}): {body}");
        body["id"].as_str().expect("asset id").to_string()
    }

    async fn timeline_asset_ids(&self, token: &str) -> Vec<String> {
        let body = self.get_json(token, "/api/v1/assets?limit=100").await;
        ids_from(&body)
    }

    async fn album_asset_ids(&self, token: &str, album_id: &str) -> Vec<String> {
        let body = self
            .get_json(
                token,
                &format!("/api/v1/albums/{album_id}/assets?limit=100"),
            )
            .await;
        ids_from(&body)
    }

    async fn album_scoped_timeline_ids(&self, token: &str, album_id: &str) -> Vec<String> {
        let body = self
            .get_json(
                token,
                &format!("/api/v1/assets?limit=100&albumId={album_id}"),
            )
            .await;
        ids_from(&body)
    }

    async fn asset_total(&self, token: &str) -> u64 {
        let body = self.get_json(token, "/api/v1/assets?limit=1").await;
        body["total"].as_u64().unwrap_or(0)
    }

    async fn expect_bytes_stored(&self, token: &str, sha256: &str, asset_id: Option<&str>) {
        let (status, body) = self
            .post_json(
                token,
                "/api/v1/files/exists",
                json!({"items": [{"checksumSha256": sha256}]}),
            )
            .await;
        assert_eq!(status, 200, "exists failed: {body}");
        let hit = &body["items"][0];
        assert_eq!(hit["exists"], true, "core has no file for {sha256}");
        if let Some(asset_id) = asset_id {
            assert_eq!(hit["existingAssetId"], asset_id);
        }
    }
}

fn ids_from(body: &Value) -> Vec<String> {
    body["items"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item["id"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

struct Fixture {
    dir: TempDir,
    base: String,
    api: Arc<ReqwestApi>,
    media: Arc<FakeMedia>,
    tokens: Arc<MemoryTokenStore>,
    store: Arc<Store>,
    clock: Arc<FakeClock>,
    auth: Arc<AuthManager>,
    spool_dir: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        Self::with_tokens(Arc::new(MemoryTokenStore::default()))
    }

    fn with_tokens(tokens: Arc<MemoryTokenStore>) -> Self {
        let base = base_url();
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("store.json")).unwrap();
        store.mutate(|state| {
            state.settings.api_base_url = base.clone();
            state.settings.wifi_only = false;
        });
        let api = Arc::new(ReqwestApi::new(base.clone()).unwrap());
        let clock = Arc::new(FakeClock::new(Utc::now()));
        let auth = Arc::new(AuthManager::new(api.clone(), tokens.clone(), clock.clone()));
        Self {
            spool_dir: dir.path().join("spool"),
            dir,
            base,
            api,
            media: Arc::new(FakeMedia::new()),
            tokens,
            store,
            clock,
            auth,
        }
    }

    fn folders_with_album(&self) {
        self.media.set_folders(vec![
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
    }

    fn seed(&self, name: &str, bytes: &[u8], folder: Option<&str>) -> AssetCandidate {
        let local_id = format!("asset-{name}");
        let taken = Utc::now() - ChronoDuration::days(30);
        let candidate = AssetCandidate {
            local_id,
            platform: "android".into(),
            kind: MediaKind::Photo,
            file_name: name.to_string(),
            mime_type: "image/jpeg".into(),
            size_bytes: bytes.len() as u64,
            taken_at: Some(taken),
            modified_at: Some(Utc::now()),
            folder_id: Some(folder.unwrap_or("camera").to_string()),
        };
        self.media
            .add_asset(candidate.clone(), bytes, self.dir.path());
        candidate
    }

    fn uploader(&self, auth: Arc<AuthManager>) -> Uploader {
        Uploader::new(
            self.api.clone(),
            auth.clone(),
            self.media.clone(),
            self.store.clone(),
            self.clock.clone(),
            self.spool_dir.clone(),
        )
    }

    fn sync_context_with(&self, auth: Arc<AuthManager>, store: Arc<Store>) -> SyncContext {
        let uploader = Uploader::new(
            self.api.clone(),
            auth.clone(),
            self.media.clone(),
            store.clone(),
            self.clock.clone(),
            self.spool_dir.clone(),
        );
        SyncContext {
            api: self.api.clone(),
            auth,
            media: self.media.clone(),
            network: Arc::new(FakeNetwork::new(true, true)),
            store,
            uploader: Arc::new(uploader),
            retry: photox_mobile::app::retry::RetryPolicy::deterministic(),
            clock: self.clock.clone(),
            filter: Default::default(),
        }
    }

    fn sync_context(&self) -> SyncContext {
        self.sync_context_with(self.auth.clone(), self.store.clone())
    }

    async fn sign_in(&self, email: &str) {
        self.auth.sign_in(email, PASSWORD).await.unwrap();
    }

    async fn run_pass(&self) -> photox_mobile::model::SyncReport {
        let ctx = self.sync_context();
        sync::run_sync_pass(&ctx, SyncOptions::foreground(), &|_| {}).await
    }

    fn reset_queue(&self) {
        self.store.mutate(|state| {
            state.rows.clear();
            state.parts.clear();
            state.meta.clear();
        });
    }

    fn save_settings(&self, scope: &[&str], folder_albums: &[(&str, &str)]) {
        self.store.mutate(|state| {
            state.settings.upload_all_folders = false;
            state.settings.upload_folder_ids = scope.iter().map(|s| (*s).to_string()).collect();
            state.settings.folder_albums = folder_albums
                .iter()
                .map(|(f, a)| ((*f).to_string(), (*a).to_string()))
                .collect();
        });
    }

    async fn token(&self) -> String {
        self.auth.ensure_access_token().await.unwrap()
    }

    fn app(&self) -> App {
        let deps = AppDeps {
            store: self.store.clone(),
            api: self.api.clone(),
            token_store: self.tokens.clone(),
            media: self.media.clone(),
            network: Arc::new(FakeNetwork::new(true, true)),
            wakelock: Arc::new(FakeWakelock::default()),
            scheduler: Arc::new(FakeScheduler::default()),
            player: Arc::new(FakePlayer::default()),
            clock: self.clock.clone(),
            spool_dir: self.spool_dir.clone(),
            platform: PlatformHints {
                supports_device_backup: true,
                supports_background: true,
                has_back_button: true,
                ..Default::default()
            },
        };
        App::new(deps, tokio::runtime::Handle::current())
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
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

async fn app_sign_in(app: &App, server: &Server, email: &str) {
    app.apply_action(Action::SignIn {
        email: email.to_string(),
        password: PASSWORD.to_string(),
        server_url: server.base.clone(),
    });
    assert!(
        wait_until(Duration::from_secs(20), || {
            let view = app.view();
            view.signed_in && matches!(view.route, Route::Shell(Tab::Library))
        })
        .await,
        "sign-in did not reach the shell"
    );
}

// ==========================================================================
// auth_flow_test.dart — one scenario
// ==========================================================================

#[tokio::test(flavor = "multi_thread")]
async fn auth_flow_connect_reject_bad_password_sign_in_sign_out_sign_in() {
    let server = Server::new();
    let email = fresh_email("flow");
    server.register(&email).await;
    let fixture = Fixture::new();
    let app = fixture.app();
    app.bootstrap().await;
    assert_eq!(app.view().route, Route::Login);

    app.apply_action(Action::SignIn {
        email: email.clone(),
        password: "wrong".into(),
        server_url: server.base.clone(),
    });
    assert!(
        wait_until(Duration::from_secs(15), || {
            let view = app.view();
            !view.busy && view.error.is_some()
        })
        .await
    );
    assert!(
        app.view()
            .error
            .as_deref()
            .is_some_and(|e| e.contains("Invalid credentials")),
        "unexpected login error: {:?}",
        app.view().error
    );
    assert_eq!(app.view().route, Route::Login);

    app_sign_in(&app, &server, &email).await;
    let _ = app.wait_until_idle(Duration::from_secs(20)).await;

    app.apply_action(Action::SignOut);
    assert!(
        wait_until(Duration::from_secs(15), || {
            let view = app.view();
            !view.signed_in && view.route == Route::Login && !view.busy
        })
        .await
    );

    app_sign_in(&app, &server, &email).await;

    // Fresh app graph over the same persisted storage keeps the session.
    let store = fixture.store.clone();
    let tokens = fixture.tokens.clone();
    let fixture2 = Fixture {
        dir: tempfile::tempdir().unwrap(),
        base: fixture.base.clone(),
        api: fixture.api.clone(),
        media: fixture.media.clone(),
        tokens,
        store,
        clock: fixture.clock.clone(),
        auth: fixture.auth.clone(),
        spool_dir: fixture.spool_dir.clone(),
    };
    let app2 = fixture2.app();
    app2.bootstrap().await;
    let view = app2.view();
    assert!(view.signed_in, "persisted session was not restored");
    assert!(matches!(view.route, Route::Shell(Tab::Library)));
}

// ==========================================================================
// auth_protocol_test.dart — one scenario
// ==========================================================================

#[tokio::test(flavor = "multi_thread")]
async fn auth_protocol_rotates_tokens_revokes_on_reuse_and_signs_out() {
    let server = Server::new();
    let email = fresh_email("proto");
    server.register(&email).await;

    let fixture = Fixture::new();
    fixture.sign_in(&email).await;
    assert!(fixture.auth.is_signed_in());
    let first = fixture.token().await;
    fixture.auth.force_refresh().await.unwrap();
    let rotated = fixture.token().await;
    assert_ne!(rotated, first);

    let me = server.get_json(&rotated, "/api/v1/assets?limit=1").await;
    assert_eq!(me["total"].as_u64(), Some(0));

    // Rotated-out refresh token is a replay: core revokes that family.
    let raw_login = server.login_tokens(&email).await;
    let old_refresh = raw_login["refreshToken"].as_str().unwrap().to_string();
    let response = server
        .http
        .post(server.url("/api/v1/auth/refresh"))
        .json(&json!({"refreshToken": old_refresh}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status().as_u16(), 200);
    let new_refresh = response.json::<Value>().await.unwrap()["refreshToken"]
        .as_str()
        .unwrap()
        .to_string();

    for token in [&old_refresh, &new_refresh] {
        let response = server
            .http
            .post(server.url("/api/v1/auth/refresh"))
            .json(&json!({"refreshToken": token}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status().as_u16(), 401, "replayed token accepted");
    }

    fixture.auth.sign_out().await.unwrap();
    assert!(!fixture.auth.is_signed_in());
    assert!(fixture.auth.ensure_access_token().await.is_err());
}

// ==========================================================================
// upload_paths_test.dart — one scenario
// ==========================================================================

#[tokio::test(flavor = "multi_thread")]
async fn upload_paths_small_photo_single_post_large_photo_session() {
    let server = Server::new();
    let email = fresh_email("paths");
    server.register(&email).await;
    let fixture = Fixture::new();
    fixture.seed("e2e-small.jpg", &fixture_bytes("photo.jpg"), None);
    fixture.seed("e2e-large.jpg", &large_jpeg(), None);
    fixture.sign_in(&email).await;

    let report = fixture.run_pass().await;
    assert_eq!(report.error, None, "{report:?}");
    assert!(!report.auth_required, "{report:?}");
    assert_eq!(report.failed, 0, "{report:?}");
    assert!(report.uploaded >= 2, "{report:?}");

    let small = queue::by_local_id(&fixture.store, "asset-e2e-small.jpg").unwrap();
    assert!(small.size_bytes <= 8 * 1024 * 1024);
    assert_eq!(small.protocol, Some(UploadProtocol::Single));
    assert_eq!(small.state, UploadState::Uploaded);
    assert_eq!(small.part_count, None);

    let large = queue::by_local_id(&fixture.store, "asset-e2e-large.jpg").unwrap();
    assert!(large.size_bytes > 3 * 8 * 1024 * 1024);
    assert_eq!(large.protocol, Some(UploadProtocol::Session));
    assert_eq!(large.state, UploadState::Uploaded);
    assert_eq!(
        large.part_count,
        Some(large.size_bytes.div_ceil(8 * 1024 * 1024) as u32)
    );
    assert!(large.upload_id.is_some());

    let token = fixture.token().await;
    server
        .expect_bytes_stored(
            &token,
            small.sha256.as_deref().unwrap(),
            small.server_asset_id.as_deref(),
        )
        .await;
    server
        .expect_bytes_stored(
            &token,
            large.sha256.as_deref().unwrap(),
            large.server_asset_id.as_deref(),
        )
        .await;
    assert!(server.asset_total(&token).await >= 2);
}

// ==========================================================================
// upload_dedup_test.dart — one scenario
// ==========================================================================

#[tokio::test(flavor = "multi_thread")]
async fn upload_dedup_second_device_adds_no_asset() {
    let server = Server::new();
    let email = fresh_email("dedup");
    server.register(&email).await;
    let fixture = Fixture::new();
    let small_bytes = fixture_bytes("photo.jpg");
    fixture.seed("e2e-small.jpg", &small_bytes, None);
    fixture.sign_in(&email).await;

    let first = fixture.run_pass().await;
    assert_eq!(first.error, None, "{first:?}");
    assert!(first.uploaded >= 1, "{first:?}");
    let token = fixture.token().await;
    let total_after_first = server.asset_total(&token).await;
    let before = queue::by_local_id(&fixture.store, "asset-e2e-small.jpg").unwrap();
    let digest = before.sha256.clone().unwrap();
    let asset_id = before.server_asset_id.clone();

    fixture.reset_queue();
    assert!(queue::by_local_id(&fixture.store, "asset-e2e-small.jpg").is_none());

    let second = fixture.run_pass().await;
    assert_eq!(second.error, None, "{second:?}");
    assert_eq!(second.failed, 0, "{second:?}");
    assert!(second.uploaded + second.duplicates >= 1, "{second:?}");
    assert_eq!(server.asset_total(&token).await, total_after_first);
    let row = queue::by_local_id(&fixture.store, "asset-e2e-small.jpg").unwrap();
    assert_eq!(row.state, UploadState::Uploaded);
    assert_eq!(row.server_asset_id, asset_id);
    assert_eq!(row.sha256.as_deref(), Some(digest.as_str()));
}

// ==========================================================================
// upload_resume_test.dart — one scenario
// ==========================================================================

#[tokio::test(flavor = "multi_thread")]
async fn upload_resume_interrupted_session_continues_same_session() {
    let server = Server::new();
    let email = fresh_email("resume");
    server.register(&email).await;
    let fixture = Fixture::new();
    let large = fixture.seed("e2e-large.jpg", &large_jpeg(), None);
    fixture.sign_in(&email).await;
    let now = fixture.clock.now();
    queue::enqueue_all(&fixture.store, std::slice::from_ref(&large), now);

    let throttled = fixture.uploader(fixture.auth.clone());
    let row = queue::by_local_id(&fixture.store, &large.local_id).unwrap();
    let error = throttled.process(&row, None, 1).await.unwrap_err();
    assert_eq!(error.code.as_deref(), Some("PARTS_PENDING"));

    let partial = queue::by_local_id(&fixture.store, &large.local_id).unwrap();
    assert_ne!(partial.state, UploadState::Uploaded);
    let upload_id = partial.upload_id.clone().expect("session must be kept");
    let receipts = queue::parts_for(&fixture.store, &upload_id);
    assert_eq!(receipts.len(), 1, "one acknowledged part");
    let status = fixture
        .api
        .session_status(&fixture.token().await, &upload_id)
        .await
        .unwrap();
    assert_eq!(status.received_parts.len(), 1);
    assert!(status.total_parts > 3);
    assert!(partial.sha256.is_some());
    fixture.store.flush().unwrap();

    // Restart: new store handle over the same file, new auth/uploader graph,
    // same token store and media directory.
    let store2 = Store::open(fixture.dir.path().join("store.json")).unwrap();
    let tokens = fixture.tokens.clone();
    let clock = fixture.clock.clone();
    let api = fixture.api.clone();
    let auth2 = Arc::new(AuthManager::new(api.clone(), tokens, clock.clone()));
    auth2.restore().await.unwrap();
    assert!(auth2.is_signed_in());

    let ctx = fixture.sync_context_with(auth2.clone(), store2.clone());
    let report = sync::run_sync_pass(&ctx, SyncOptions::foreground(), &|_| {}).await;
    assert_eq!(report.error, None, "{report:?}");
    assert!(!report.auth_required, "{report:?}");
    assert!(report.uploaded >= 1, "{report:?}");
    let done = queue::by_local_id(&store2, &large.local_id).unwrap();
    assert_eq!(done.state, UploadState::Uploaded);
    assert_eq!(done.upload_id.as_deref(), Some(upload_id.as_str()));
    let token = auth2.ensure_access_token().await.unwrap();
    server
        .expect_bytes_stored(
            &token,
            done.sha256.as_deref().unwrap(),
            done.server_asset_id.as_deref(),
        )
        .await;
}

// ==========================================================================
// upload_token_test.dart — two scenarios
// ==========================================================================

#[tokio::test(flavor = "multi_thread")]
async fn upload_token_expired_access_token_refreshes_and_uploads() {
    let server = Server::new();
    let email = fresh_email("token-expired");
    server.register(&email).await;
    let fixture = Fixture::new();
    let small = fixture.seed("e2e-small.jpg", &fixture_bytes("photo.jpg"), None);
    fixture.sign_in(&email).await;
    let before = fixture.tokens.read().await.unwrap().unwrap();

    fixture
        .tokens
        .write(AuthTokens {
            access_token: before.access_token.clone(),
            refresh_token: before.refresh_token.clone(),
            access_expires_at: Utc::now() - ChronoDuration::minutes(5),
            user: before.user.clone(),
        })
        .await
        .unwrap();
    let restarted = Arc::new(AuthManager::new(
        fixture.api.clone(),
        fixture.tokens.clone(),
        fixture.clock.clone(),
    ));
    restarted.restore().await.unwrap();
    let now = fixture.clock.now();
    queue::enqueue_all(&fixture.store, &[small], now);
    let ctx = fixture.sync_context_with(restarted.clone(), fixture.store.clone());
    let report = sync::run_sync_pass(&ctx, SyncOptions::foreground(), &|_| {}).await;
    assert_eq!(report.error, None, "{report:?}");
    assert!(!report.auth_required, "{report:?}");
    assert!(report.uploaded >= 1, "{report:?}");

    let after = fixture.tokens.read().await.unwrap().unwrap();
    assert_ne!(
        after.refresh_token, before.refresh_token,
        "the expired access token was not refreshed before upload"
    );
    let assets = server
        .get_json(&after.access_token, "/api/v1/assets?limit=1")
        .await;
    assert!(assets["total"].as_u64().unwrap_or(0) >= 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn upload_token_revoked_session_stops_pass_without_retries() {
    let server = Server::new();
    let email = fresh_email("token-revoked");
    server.register(&email).await;
    let fixture = Fixture::new();
    let small = fixture.seed("e2e-small.jpg", &fixture_bytes("photo.jpg"), None);
    fixture.sign_in(&email).await;
    let tokens = fixture.tokens.read().await.unwrap().unwrap();

    let response = server
        .http
        .post(server.url("/api/v1/auth/logout"))
        .json(&json!({"refreshToken": tokens.refresh_token}))
        .send()
        .await
        .unwrap();
    assert!(
        response.status().as_u16() == 200 || response.status().as_u16() == 204,
        "logout status {}",
        response.status()
    );
    assert!(fixture.auth.is_signed_in(), "client-side state");

    let report = fixture.run_pass().await;
    assert!(report.auth_required, "{report:?}");
    assert_eq!(report.uploaded, 0, "{report:?}");
    assert!(
        !fixture.auth.is_signed_in(),
        "a 401 the refresh cannot fix must drop the session"
    );
    let row = queue::by_local_id(&fixture.store, &small.local_id).unwrap();
    assert_ne!(row.state, UploadState::Uploaded);
    assert!(row.attempts <= 1, "dead session scheduled retries: {row:?}");
}

// ==========================================================================
// library_merged_test.dart — two scenarios
// ==========================================================================

#[tokio::test(flavor = "multi_thread")]
async fn library_merged_server_only_asset_is_online_only_and_read_only() {
    let server = Server::new();
    let email = fresh_email("merged-server");
    server.register(&email).await;
    let fixture = Fixture::new();
    fixture.sign_in(&email).await;
    let token = fixture.token().await;
    let asset_id = server
        .upload_api_file(&token, "server-only.jpg", &fixture_bytes("photo-text.jpg"))
        .await;

    let app = fixture.app();
    app.bootstrap().await;
    assert!(
        wait_until(Duration::from_secs(20), || {
            let view = app.view();
            view.signed_in
                && view.library.items.iter().any(|item| {
                    item.provenance == Provenance::OnlineOnly
                        && item.server.as_ref().is_some_and(|s| s.id == asset_id)
                })
        })
        .await,
        "server-only asset did not load: {:?}",
        app.view().library
    );
    let view = app.view();
    let online = view
        .library
        .items
        .iter()
        .find(|item| item.server.as_ref().is_some_and(|s| s.id == asset_id))
        .unwrap();
    assert_eq!(online.key(), format!("server:{asset_id}"));
    assert_eq!(online.title(), "server-only.jpg");

    let key = online.key();
    app.apply_action(Action::OpenViewer { key: key.clone() });
    let view = app.view();
    let viewer = view.viewer.as_ref().expect("viewer opened");
    let current = viewer.current().expect("current page");
    assert!(current.device.is_none());
    assert_eq!(current.title, "server-only.jpg");
    assert!(current.backup_status.is_none());
    // Back-up-now is a no-op for server-only rows, and selection refuses it.
    app.apply_action(Action::ViewerBackUpNow);
    assert!(app.view().library.states.is_empty());
    app.apply_action(Action::CloseViewer);
    assert!(app.view().viewer.is_none());
    app.apply_action(Action::ToggleSelect {
        local_id: key.clone(),
    });
    assert!(!app.view().library.selected.contains(&key));
}

#[tokio::test(flavor = "multi_thread")]
async fn library_merged_phone_backed_photo_flips_to_backed_up_mark() {
    let server = Server::new();
    let email = fresh_email("merged-phone");
    server.register(&email).await;
    let fixture = Fixture::new();
    fixture.seed("e2e-small.jpg", &fixture_bytes("photo.jpg"), None);
    fixture.sign_in(&email).await;

    let report = fixture.run_pass().await;
    assert_eq!(report.error, None, "{report:?}");
    assert!(!report.auth_required, "{report:?}");
    assert!(report.uploaded >= 1, "{report:?}");
    let row = queue::by_local_id(&fixture.store, "asset-e2e-small.jpg").unwrap();
    assert!(row.server_asset_id.is_some(), "{row:?}");

    let app = fixture.app();
    app.bootstrap().await;
    assert!(
        wait_until(Duration::from_secs(20), || {
            let view = app.view();
            view.signed_in
                && view.library.items.iter().any(|item| {
                    item.title() == "e2e-small.jpg" && item.provenance == Provenance::Both
                })
                && view.library.states.get("asset-e2e-small.jpg").copied()
                    == Some(UploadState::Uploaded)
        })
        .await,
        "phone-backed photo did not flip: {:?}",
        app.view().library
    );
    let view = app.view();
    let matching: Vec<_> = view
        .library
        .items
        .iter()
        .filter(|item| item.title() == "e2e-small.jpg")
        .collect();
    assert_eq!(matching.len(), 1, "claimed server row drew a second tile");
    assert_eq!(matching[0].provenance, Provenance::Both);
    assert!(
        !view.library.items.iter().any(
            |item| item.provenance == Provenance::OnlineOnly && item.title() == "e2e-small.jpg"
        )
    );
}

// ==========================================================================
// folder_album_test.dart — six scenarios
// ==========================================================================

#[tokio::test(flavor = "multi_thread")]
async fn folder_album_only_mapped_folder_uploads_join_album() {
    let server = Server::new();
    let email = fresh_email("album-only");
    server.register(&email).await;
    let fixture = Fixture::new();
    fixture.folders_with_album();
    fixture.seed(
        "e2e-album.jpg",
        &fixture_bytes("photo-text.jpg"),
        Some("E2EAlbum"),
    );
    fixture.seed("e2e-small.jpg", &fixture_bytes("photo.jpg"), Some("camera"));
    fixture.sign_in(&email).await;
    let token = fixture.token().await;
    let album_id = server.create_album(&token, "Trips", false).await;
    fixture.save_settings(&["E2EAlbum", "camera"], &[("E2EAlbum", &album_id)]);

    let report = fixture.run_pass().await;
    assert_eq!(report.error, None, "{report:?}");
    assert_eq!(report.failed, 0, "{report:?}");
    let album_asset = queue::by_local_id(&fixture.store, "asset-e2e-album.jpg").unwrap();
    let camera_asset = queue::by_local_id(&fixture.store, "asset-e2e-small.jpg").unwrap();
    assert!(album_asset.album_linked_at.is_some());
    assert!(camera_asset.album_linked_at.is_none());
    assert_eq!(
        server.album_asset_ids(&token, &album_id).await,
        vec![album_asset.server_asset_id.clone().unwrap()]
    );
    let timeline = server.timeline_asset_ids(&token).await;
    assert!(timeline.contains(&album_asset.server_asset_id.unwrap()));
    assert!(timeline.contains(&camera_asset.server_asset_id.unwrap()));
}

#[tokio::test(flavor = "multi_thread")]
async fn folder_album_hidden_album_keeps_uploads_off_timeline() {
    let server = Server::new();
    let email = fresh_email("album-hidden");
    server.register(&email).await;
    let fixture = Fixture::new();
    fixture.folders_with_album();
    fixture.seed(
        "e2e-album.jpg",
        &fixture_bytes("photo-text.jpg"),
        Some("E2EAlbum"),
    );
    fixture.sign_in(&email).await;
    let token = fixture.token().await;
    let album_id = server.create_album(&token, "Private", true).await;
    fixture.save_settings(&["E2EAlbum"], &[("E2EAlbum", &album_id)]);

    let report = fixture.run_pass().await;
    assert_eq!(report.error, None, "{report:?}");
    let row = queue::by_local_id(&fixture.store, "asset-e2e-album.jpg").unwrap();
    assert_eq!(row.state, UploadState::Uploaded);
    let asset_id = row.server_asset_id.clone().unwrap();
    assert!(row.album_linked_at.is_some());
    assert!(server.timeline_asset_ids(&token).await.is_empty());
    assert_eq!(
        server.album_asset_ids(&token, &album_id).await,
        vec![asset_id.clone()]
    );
    assert_eq!(
        server.album_scoped_timeline_ids(&token, &album_id).await,
        vec![asset_id]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn folder_album_pre_mapping_backup_joins_after_adopt_folder() {
    let server = Server::new();
    let email = fresh_email("album-adopt");
    server.register(&email).await;
    let fixture = Fixture::new();
    fixture.folders_with_album();
    fixture.seed(
        "e2e-album.jpg",
        &fixture_bytes("photo-text.jpg"),
        Some("E2EAlbum"),
    );
    fixture.sign_in(&email).await;
    let token = fixture.token().await;
    fixture.save_settings(&["E2EAlbum"], &[]);

    let first = fixture.run_pass().await;
    assert_eq!(first.error, None, "{first:?}");
    let row = queue::by_local_id(&fixture.store, "asset-e2e-album.jpg").unwrap();
    let asset_id = row.server_asset_id.clone().unwrap();
    assert!(row.album_linked_at.is_none());
    assert_eq!(
        server.timeline_asset_ids(&token).await,
        vec![asset_id.clone()]
    );

    let album_id = server.create_album(&token, "Later", true).await;
    fixture.save_settings(&["E2EAlbum"], &[("E2EAlbum", &album_id)]);
    let ctx = fixture.sync_context();
    sync::adopt_folder(&ctx, "E2EAlbum").await;
    let second = fixture.run_pass().await;
    assert_eq!(second.error, None, "{second:?}");
    assert_eq!(
        server.album_asset_ids(&token, &album_id).await,
        vec![asset_id.clone()]
    );
    assert!(server.timeline_asset_ids(&token).await.is_empty());
    assert_eq!(
        queue::by_local_id(&fixture.store, &row.local_id)
            .unwrap()
            .server_asset_id,
        Some(asset_id)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn folder_album_dedup_hit_still_lands_in_album() {
    let server = Server::new();
    let email = fresh_email("album-dedup");
    server.register(&email).await;
    let fixture = Fixture::new();
    fixture.folders_with_album();
    let bytes = fixture_bytes("photo-text.jpg");
    fixture.seed("e2e-album.jpg", &bytes, Some("E2EAlbum"));
    fixture.sign_in(&email).await;
    let token = fixture.token().await;
    let album_id = server.create_album(&token, "Private", true).await;
    fixture.save_settings(&["E2EAlbum"], &[("E2EAlbum", &album_id)]);

    let first = fixture.run_pass().await;
    assert_eq!(first.error, None, "{first:?}");
    let asset_id = queue::by_local_id(&fixture.store, "asset-e2e-album.jpg")
        .unwrap()
        .server_asset_id
        .unwrap();

    fixture.reset_queue();
    let second = fixture.run_pass().await;
    assert_eq!(second.error, None, "{second:?}");
    assert!(second.uploaded + second.duplicates >= 1, "{second:?}");
    assert_eq!(
        server.album_asset_ids(&token, &album_id).await,
        vec![asset_id]
    );
    let row = queue::by_local_id(&fixture.store, "asset-e2e-album.jpg").unwrap();
    assert_eq!(row.state, UploadState::Uploaded);
    assert!(row.album_linked_at.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn folder_album_pass_repairs_link_it_never_made() {
    let server = Server::new();
    let email = fresh_email("album-repair");
    server.register(&email).await;
    let fixture = Fixture::new();
    fixture.folders_with_album();
    fixture.seed(
        "e2e-album.jpg",
        &fixture_bytes("photo-text.jpg"),
        Some("E2EAlbum"),
    );
    fixture.sign_in(&email).await;
    let token = fixture.token().await;
    let album_id = server.create_album(&token, "Private", true).await;
    fixture.save_settings(&["E2EAlbum"], &[("E2EAlbum", &album_id)]);

    let first = fixture.run_pass().await;
    assert_eq!(first.error, None, "{first:?}");
    let asset_id = queue::by_local_id(&fixture.store, "asset-e2e-album.jpg")
        .unwrap()
        .server_asset_id
        .unwrap();

    queue::forget_folder_album(&fixture.store, "E2EAlbum");
    assert!(
        queue::by_local_id(&fixture.store, "asset-e2e-album.jpg")
            .unwrap()
            .album_linked_at
            .is_none()
    );
    let repair = fixture.run_pass().await;
    assert_eq!(repair.error, None, "{repair:?}");
    assert_eq!(
        server.album_asset_ids(&token, &album_id).await,
        vec![asset_id]
    );
    assert!(
        queue::by_local_id(&fixture.store, "asset-e2e-album.jpg")
            .unwrap()
            .album_linked_at
            .is_some()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn folder_album_deleted_album_drops_mapping() {
    let server = Server::new();
    let email = fresh_email("album-deleted");
    server.register(&email).await;
    let fixture = Fixture::new();
    fixture.folders_with_album();
    fixture.seed(
        "e2e-album.jpg",
        &fixture_bytes("photo-text.jpg"),
        Some("E2EAlbum"),
    );
    fixture.sign_in(&email).await;
    let token = fixture.token().await;
    let album_id = server.create_album(&token, "Gone", true).await;
    fixture.save_settings(&["E2EAlbum"], &[("E2EAlbum", &album_id)]);

    let first = fixture.run_pass().await;
    assert_eq!(first.error, None, "{first:?}");
    let asset_id = queue::by_local_id(&fixture.store, "asset-e2e-album.jpg")
        .unwrap()
        .server_asset_id
        .unwrap();
    assert!(server.timeline_asset_ids(&token).await.is_empty());

    assert_eq!(
        server
            .delete(&token, &format!("/api/v1/albums/{album_id}"))
            .await,
        204
    );
    fixture.reset_queue();
    let after = fixture.run_pass().await;
    assert_eq!(after.error, None, "{after:?}");
    assert_eq!(after.failed, 0, "{after:?}");
    let settings: AppSettings = fixture.store.read(|s| s.settings.clone());
    assert!(settings.folder_albums.is_empty(), "dead mapping kept");
    assert_eq!(server.asset_total(&token).await, 1);
    assert_eq!(server.timeline_asset_ids(&token).await, vec![asset_id]);

    let third = fixture.run_pass().await;
    assert_eq!(third.error, None, "{third:?}");
}
