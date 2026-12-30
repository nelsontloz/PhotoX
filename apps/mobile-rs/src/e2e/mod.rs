//! On-device e2e runner (Android/iOS builds with `--features e2e`).
//! Reads `files/e2e-request.json`, runs one preserved scenario against the
//! real platform ports + real core, writes `files/e2e-result.json`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use chrono::{Duration as ChronoDuration, Utc};
use photox_core::normalize_server_url;
use reqwest::multipart::{Form, Part};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::app::auth::AuthManager;
use crate::app::queue;
use crate::app::sync::{self, SyncContext, SyncOptions};
use crate::app::uploader::Uploader;
use crate::app::{App, AppDeps};
use crate::infra::http::ReqwestApi;
use crate::infra::store::Store;
use crate::model::{
    Action, AssetCandidate, AuthTokens, PlatformHints, Provenance, Route, Tab, UploadProtocol,
    UploadState,
};
use crate::ports::{
    Api, BackgroundScheduler, Clock, MediaLibrary, NetworkStatus, PlayerApi, TokenStore, Wakelock,
};

const PASSWORD: &str = "password123";
const SERVER_ONLY_JPEG: &[u8] = include_bytes!("../../../../e2e/fixtures/photo-text.jpg");
const SCENARIOS: [&str; 15] = [
    "auth_flow",
    "auth_protocol",
    "upload_paths",
    "upload_dedup",
    "upload_resume",
    "upload_token_expired",
    "upload_token_revoked",
    "folder_album_only",
    "folder_album_hidden",
    "folder_album_pre_mapping",
    "folder_album_dedup",
    "folder_album_repair",
    "folder_album_deleted",
    "library_merged_server_only",
    "library_merged_phone",
];

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct E2eRequest {
    pub scenario: String,
    pub api_base_url: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct E2eResult {
    scenario: String,
    status: &'static str,
    error: Option<String>,
}

pub fn run_request_file(dir: &Path) {
    let request_path = dir.join("e2e-request.json");
    let result_path = dir.join("e2e-result.json");
    let result = match std::fs::read_to_string(&request_path)
        .map_err(|e| format!("read e2e request: {e}"))
        .and_then(|raw| {
            serde_json::from_str::<E2eRequest>(&raw).map_err(|e| format!("parse e2e request: {e}"))
        }) {
        Ok(request) => {
            let scenario = request.scenario.clone();
            let rt = match tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
            {
                Ok(rt) => rt,
                Err(e) => {
                    let _ = write_result(&result_path, &scenario, Err(format!("tokio: {e}")));
                    std::process::exit(2);
                }
            };
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                rt.block_on(run_scenario(&request))
            }));
            let outcome = match outcome {
                Ok(value) => value,
                Err(_) => Err("scenario panicked".to_string()),
            };
            (scenario, outcome)
        }
        Err(error) => ("unknown".to_string(), Err(error)),
    };
    let _ = write_result(&result_path, &result.0, result.1);
    // Prevent an Activity recreation from re-running the same scenario.
    let _ = std::fs::remove_file(&request_path);
}

fn write_result(path: &Path, scenario: &str, outcome: Result<(), String>) -> Result<(), String> {
    let result = E2eResult {
        scenario: scenario.to_string(),
        status: if outcome.is_ok() { "passed" } else { "failed" },
        error: outcome.err(),
    };
    let raw = serde_json::to_string(&result).map_err(|e| e.to_string())?;
    std::fs::write(path, raw).map_err(|e| e.to_string())
}

struct Ctx {
    base: String,
    http: reqwest::Client,
    data_dir: PathBuf,
    store: Arc<Store>,
    api: Arc<ReqwestApi>,
    media: Arc<dyn MediaLibrary>,
    tokens: Arc<dyn TokenStore>,
    network: Arc<dyn NetworkStatus>,
    wakelock: Arc<dyn Wakelock>,
    scheduler: Arc<dyn BackgroundScheduler>,
    player: Arc<dyn PlayerApi>,
    clock: Arc<dyn Clock>,
    spool: PathBuf,
    platform: PlatformHints,
    email: String,
}

type R<T> = Result<T, String>;
type AppDepsFields = (
    Arc<dyn Api>,
    Arc<dyn TokenStore>,
    Arc<dyn MediaLibrary>,
    Arc<dyn NetworkStatus>,
    Arc<dyn Wakelock>,
    Arc<dyn BackgroundScheduler>,
    Arc<dyn PlayerApi>,
    Arc<dyn Clock>,
);

impl Ctx {
    fn new(req: &E2eRequest, scenario: &str) -> R<Self> {
        let base = normalize_server_url(&req.api_base_url).ok_or("invalid apiBaseUrl")?;
        let dir = photox_ffi::android::app_files_dir()
            .map(PathBuf::from)
            .ok_or("no app files dir")?;
        let deps = crate::platform::build_deps();
        deps.api.set_base_url(base.clone());
        let micros = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_micros())
            .unwrap_or(0);
        let email = format!("rust-android-{scenario}-{micros}@photox.test");
        let ctx = Self {
            base: base.clone(),
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(120))
                .build()
                .map_err(|e| e.to_string())?,
            data_dir: dir,
            store: deps.store,
            api: Arc::new(ReqwestApi::new(base).map_err(|e| e.to_string())?),
            media: deps.media,
            tokens: deps.token_store,
            network: deps.network,
            wakelock: deps.wakelock,
            scheduler: deps.scheduler,
            player: deps.player,
            clock: deps.clock,
            spool: deps.spool_dir,
            platform: deps.platform,
            email,
        };
        ctx.store.mutate(|s| {
            s.settings.api_base_url = ctx.base.clone();
            s.settings.wifi_only = false;
        });
        debug_assert_eq!(SCENARIOS.len(), 15);
        Ok(ctx)
    }

    fn deps_parts(&self) -> AppDepsFields {
        (
            self.api.clone(),
            self.tokens.clone(),
            self.media.clone(),
            self.network.clone(),
            self.wakelock.clone(),
            self.scheduler.clone(),
            self.player.clone(),
            self.clock.clone(),
        )
    }

    fn app_deps(&self, store: Arc<Store>) -> AppDeps {
        let (api, token_store, media, network, wakelock, scheduler, player, clock) =
            self.deps_parts();
        AppDeps {
            store,
            api,
            token_store,
            media,
            network,
            wakelock,
            scheduler,
            player,
            clock,
            spool_dir: self.spool.clone(),
            platform: self.platform,
        }
    }

    fn app(&self, store: Arc<Store>) -> App {
        App::new(self.app_deps(store), tokio::runtime::Handle::current())
    }

    fn auth(&self) -> Arc<AuthManager> {
        Arc::new(AuthManager::new(
            self.api.clone(),
            self.tokens.clone(),
            self.clock.clone(),
        ))
    }

    async fn sign_in(&self, auth: &AuthManager) -> R<()> {
        auth.sign_in(&self.email, PASSWORD)
            .await
            .map_err(|e| format!("sign in: {e}"))
    }

    fn sync_context(&self, auth: Arc<AuthManager>, store: Arc<Store>) -> SyncContext {
        let uploader = Uploader::new(
            self.api.clone(),
            auth.clone(),
            self.media.clone(),
            store.clone(),
            self.clock.clone(),
            self.spool.clone(),
        );
        SyncContext {
            api: self.api.clone(),
            auth,
            media: self.media.clone(),
            network: self.network.clone(),
            store,
            uploader: Arc::new(uploader),
            retry: crate::app::retry::RetryPolicy::deterministic(),
            clock: self.clock.clone(),
            filter: Default::default(),
        }
    }

    async fn run_pass(
        &self,
        auth: Arc<AuthManager>,
        store: Arc<Store>,
    ) -> crate::model::SyncReport {
        let ctx = self.sync_context(auth, store);
        sync::run_sync_pass(&ctx, SyncOptions::foreground(), &|_| {}).await
    }

    fn save_scope(&self, store: &Store, scope: &[String], folders: &[(&str, &str)]) {
        store.mutate(|state| {
            state.settings.upload_folder_ids = scope.to_vec();
            state.settings.upload_all_folders = false;
            state.settings.folder_albums = folders
                .iter()
                .map(|(f, a)| ((*f).to_string(), (*a).to_string()))
                .collect();
        });
    }

    fn reset_queue(&self, store: &Store) {
        store.mutate(|state| {
            state.rows.clear();
            state.parts.clear();
            state.meta.clear();
        });
    }

    fn fresh_store(&self) -> R<Arc<Store>> {
        self.store.flush().ok();
        Store::open(self.data_dir.join("photox-store.json"))
            .map_err(|e| format!("reopen store: {e}"))
    }

    async fn register(&self) -> R<()> {
        let response = self
            .http
            .post(format!("{}/api/v1/auth/register", self.base))
            .json(&json!({
                "email": self.email,
                "password": PASSWORD,
                "displayName": "Rust Android E2E",
            }))
            .send()
            .await
            .map_err(|e| e.to_string())?;
        let status = response.status().as_u16();
        let body = response.text().await.unwrap_or_default();
        if status == 200 || status == 201 {
            Ok(())
        } else {
            Err(format!("register failed ({status}): {body}"))
        }
    }

    async fn token(&self, auth: &AuthManager) -> R<String> {
        auth.ensure_access_token()
            .await
            .map_err(|e| format!("token: {e}"))
    }

    async fn get_json(&self, token: &str, path: &str) -> R<Value> {
        let response = self
            .http
            .get(format!("{}{}", self.base, path))
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        let status = response.status().as_u16();
        let value: Value = response.json().await.unwrap_or(Value::Null);
        if status < 300 {
            Ok(value)
        } else {
            Err(format!("GET {path} ({status}): {value}"))
        }
    }

    async fn post_json(&self, token: &str, path: &str, body: Value) -> R<(u16, Value)> {
        let response = self
            .http
            .post(format!("{}{}", self.base, path))
            .bearer_auth(token)
            .json(&body)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        let status = response.status().as_u16();
        let value = response.json().await.unwrap_or(Value::Null);
        Ok((status, value))
    }

    async fn create_album(&self, token: &str, name: &str, hidden: bool) -> R<String> {
        let (status, body) = self
            .post_json(
                token,
                "/api/v1/albums",
                json!({"name": name, "hiddenFromTimeline": hidden}),
            )
            .await?;
        if status >= 300 {
            return Err(format!("create album ({status}): {body}"));
        }
        body["id"]
            .as_str()
            .map(str::to_string)
            .ok_or("album id missing".into())
    }

    async fn delete_album(&self, token: &str, album_id: &str) -> R<()> {
        let response = self
            .http
            .delete(format!("{}/api/v1/albums/{album_id}", self.base))
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if response.status().as_u16() == 204 {
            Ok(())
        } else {
            Err(format!("delete album {}", response.status().as_u16()))
        }
    }

    async fn upload_api_file(&self, token: &str, name: &str, bytes: Vec<u8>) -> R<String> {
        let part = Part::bytes(bytes).file_name(name.to_string());
        let form = Form::new().part("file", part);
        let response = self
            .http
            .post(format!("{}/api/v1/files", self.base))
            .bearer_auth(token)
            .multipart(form)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        let status = response.status().as_u16();
        let body: Value = response.json().await.map_err(|e| e.to_string())?;
        if status >= 300 {
            return Err(format!("api upload ({status}): {body}"));
        }
        body["id"]
            .as_str()
            .map(str::to_string)
            .ok_or("asset id missing".into())
    }

    fn ids(body: &Value) -> Vec<String> {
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

    async fn timeline_ids(&self, token: &str) -> R<Vec<String>> {
        Ok(Self::ids(
            &self.get_json(token, "/api/v1/assets?limit=100").await?,
        ))
    }

    async fn album_ids(&self, token: &str, album_id: &str) -> R<Vec<String>> {
        Ok(Self::ids(
            &self
                .get_json(
                    token,
                    &format!("/api/v1/albums/{album_id}/assets?limit=100"),
                )
                .await?,
        ))
    }

    async fn album_scoped_ids(&self, token: &str, album_id: &str) -> R<Vec<String>> {
        Ok(Self::ids(
            &self
                .get_json(
                    token,
                    &format!("/api/v1/assets?limit=100&albumId={album_id}"),
                )
                .await?,
        ))
    }

    async fn asset_total(&self, token: &str) -> R<u64> {
        Ok(
            self.get_json(token, "/api/v1/assets?limit=1").await?["total"]
                .as_u64()
                .unwrap_or(0),
        )
    }

    async fn expect_stored(&self, token: &str, sha: &str, asset_id: Option<&str>) -> R<()> {
        let (status, body) = self
            .post_json(
                token,
                "/api/v1/files/exists",
                json!({"items": [{"checksumSha256": sha}]}),
            )
            .await?;
        if status != 200 {
            return Err(format!("exists ({status}): {body}"));
        }
        if body["items"][0]["exists"] != true {
            return Err(format!("core has no file for {sha}"));
        }
        if let Some(asset_id) = asset_id
            && body["items"][0]["existingAssetId"] != asset_id
        {
            return Err(format!("stored asset mismatch: {body}"));
        }
        Ok(())
    }

    async fn candidate(&self, name: &str) -> R<AssetCandidate> {
        for _ in 0..60 {
            let found = self
                .media
                .scan_new(None, None)
                .await
                .map_err(|e| format!("scan_new: {e}"))?;
            if let Some(candidate) = found.into_iter().find(|c| c.file_name == name) {
                return Ok(candidate);
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        Err(format!("{name} is not in the emulator library"))
    }

    async fn folder(&self, name: Option<&str>) -> R<String> {
        let folders = self
            .media
            .folders()
            .await
            .map_err(|e| format!("folders: {e}"))?;
        if let Some(name) = name {
            folders
                .into_iter()
                .find(|f| f.name == name)
                .map(|f| f.id)
                .ok_or_else(|| format!("folder {name} not found"))
        } else {
            folders
                .into_iter()
                .find(|f| f.is_camera)
                .map(|f| f.id)
                .ok_or_else(|| "camera folder not found".into())
        }
    }
}

async fn wait_until(mut condition: impl FnMut() -> bool, timeout: Duration) -> bool {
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

macro_rules! ensure {
    ($cond:expr, $($arg:tt)*) => {
        if !$cond { return Err(format!($($arg)*)); }
    };
}

async fn run_scenario(req: &E2eRequest) -> R<()> {
    let scenario = req.scenario.as_str();
    if !SCENARIOS.contains(&scenario) {
        return Err(format!("unknown scenario {scenario}"));
    }
    let ctx = Ctx::new(req, scenario)?;
    match scenario {
        "auth_flow" => scenario_auth_flow(&ctx).await,
        "auth_protocol" => scenario_auth_protocol(&ctx).await,
        "upload_paths" => scenario_upload_paths(&ctx).await,
        "upload_dedup" => scenario_upload_dedup(&ctx).await,
        "upload_resume" => scenario_upload_resume(&ctx).await,
        "upload_token_expired" => scenario_token_expired(&ctx).await,
        "upload_token_revoked" => scenario_token_revoked(&ctx).await,
        "folder_album_only" => scenario_folder_album(&ctx, FolderAlbumCase::Only).await,
        "folder_album_hidden" => scenario_folder_album(&ctx, FolderAlbumCase::Hidden).await,
        "folder_album_pre_mapping" => {
            scenario_folder_album(&ctx, FolderAlbumCase::PreMapping).await
        }
        "folder_album_dedup" => scenario_folder_album(&ctx, FolderAlbumCase::Dedup).await,
        "folder_album_repair" => scenario_folder_album(&ctx, FolderAlbumCase::Repair).await,
        "folder_album_deleted" => scenario_folder_album(&ctx, FolderAlbumCase::Deleted).await,
        "library_merged_server_only" => scenario_library_server_only(&ctx).await,
        "library_merged_phone" => scenario_library_phone(&ctx).await,
        _ => unreachable!(),
    }
}

async fn scenario_auth_flow(ctx: &Ctx) -> R<()> {
    ctx.register().await?;
    ctx.save_scope(&ctx.store, &["__empty__".into()], &[]);
    let app = ctx.app(ctx.store.clone());
    app.bootstrap().await;
    ensure!(app.view().route == Route::Login, "initial route not login");

    app.apply_action(Action::SignIn {
        email: ctx.email.clone(),
        password: "wrong".into(),
        server_url: ctx.base.clone(),
    });
    ensure!(
        wait_until(
            || {
                let v = app.view();
                !v.busy && v.error.is_some()
            },
            Duration::from_secs(30)
        )
        .await,
        "bad password did not surface an error"
    );
    ensure!(
        app.view()
            .error
            .as_deref()
            .is_some_and(|e| e.contains("Invalid credentials")),
        "unexpected login error: {:?}",
        app.view().error
    );

    app.apply_action(Action::SignIn {
        email: ctx.email.clone(),
        password: PASSWORD.into(),
        server_url: ctx.base.clone(),
    });
    ensure!(
        wait_until(
            || {
                let v = app.view();
                v.signed_in && matches!(v.route, Route::Shell(Tab::Library))
            },
            Duration::from_secs(30)
        )
        .await,
        "sign in did not reach shell"
    );
    app.apply_action(Action::SignOut);
    ensure!(
        wait_until(
            || {
                let v = app.view();
                !v.signed_in && v.route == Route::Login && !v.busy
            },
            Duration::from_secs(30)
        )
        .await,
        "sign out did not return to login"
    );
    app.apply_action(Action::SignIn {
        email: ctx.email.clone(),
        password: PASSWORD.into(),
        server_url: ctx.base.clone(),
    });
    ensure!(
        wait_until(
            || {
                let v = app.view();
                v.signed_in && matches!(v.route, Route::Shell(Tab::Library))
            },
            Duration::from_secs(30)
        )
        .await,
        "second sign in failed"
    );
    let fresh = ctx.app(ctx.fresh_store()?);
    fresh.bootstrap().await;
    ensure!(fresh.view().signed_in, "fresh graph lost persisted session");
    Ok(())
}

async fn scenario_auth_protocol(ctx: &Ctx) -> R<()> {
    ctx.register().await?;
    let auth = ctx.auth();
    ctx.sign_in(&auth).await?;
    let first = ctx.token(&auth).await?;
    auth.force_refresh().await.map_err(|e| e.to_string())?;
    let rotated = ctx.token(&auth).await?;
    ensure!(rotated != first, "refresh did not rotate access token");
    let me = ctx.get_json(&rotated, "/api/v1/assets?limit=1").await?;
    ensure!(me["total"].as_u64() == Some(0), "assets not empty: {me}");

    let response = ctx
        .http
        .post(format!("{}/api/v1/auth/login", ctx.base))
        .json(&json!({"email": ctx.email, "password": PASSWORD}))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let raw_login: Value = response.json().await.map_err(|e| e.to_string())?;
    let old_refresh = raw_login["refreshToken"].as_str().unwrap().to_string();
    let response = ctx
        .http
        .post(format!("{}/api/v1/auth/refresh", ctx.base))
        .json(&json!({"refreshToken": old_refresh}))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    ensure!(response.status().as_u16() == 200, "raw refresh failed");
    let new_refresh = response.json::<Value>().await.unwrap()["refreshToken"]
        .as_str()
        .unwrap()
        .to_string();
    for token in [&old_refresh, &new_refresh] {
        let response = ctx
            .http
            .post(format!("{}/api/v1/auth/refresh", ctx.base))
            .json(&json!({"refreshToken": token}))
            .send()
            .await
            .map_err(|e| e.to_string())?;
        ensure!(
            response.status().as_u16() == 401,
            "replayed refresh token accepted"
        );
    }
    auth.sign_out().await.map_err(|e| e.to_string())?;
    ensure!(!auth.is_signed_in(), "still signed in after sign out");
    ensure!(
        auth.ensure_access_token().await.is_err(),
        "token after sign out"
    );
    Ok(())
}

async fn scenario_upload_paths(ctx: &Ctx) -> R<()> {
    ctx.register().await?;
    let auth = ctx.auth();
    ctx.sign_in(&auth).await?;
    let small = ctx.candidate("e2e-small.jpg").await?;
    let large = ctx.candidate("e2e-large.jpg").await?;
    let report = ctx.run_pass(auth.clone(), ctx.store.clone()).await;
    ensure!(report.error.is_none(), "report error: {:?}", report.error);
    ensure!(!report.auth_required, "auth required");
    ensure!(report.failed == 0, "failed: {}", report.failed);
    ensure!(report.uploaded >= 2, "uploaded {}", report.uploaded);

    let small_row = queue::by_local_id(&ctx.store, &small.local_id).ok_or("small row missing")?;
    ensure!(
        small_row.size_bytes <= 8 * 1024 * 1024,
        "small fixture too large"
    );
    ensure!(
        small_row.protocol == Some(UploadProtocol::Single),
        "small not single"
    );
    ensure!(
        small_row.state == UploadState::Uploaded,
        "small not uploaded"
    );
    ensure!(small_row.part_count.is_none(), "single has parts");

    let large_row = queue::by_local_id(&ctx.store, &large.local_id).ok_or("large row missing")?;
    ensure!(
        large_row.size_bytes > 3 * 8 * 1024 * 1024,
        "large fixture too small"
    );
    ensure!(
        large_row.protocol == Some(UploadProtocol::Session),
        "large not session"
    );
    ensure!(
        large_row.state == UploadState::Uploaded,
        "large not uploaded"
    );
    ensure!(
        large_row.part_count == Some(large_row.size_bytes.div_ceil(8 * 1024 * 1024) as u32),
        "part count mismatch"
    );
    ensure!(large_row.upload_id.is_some(), "large upload id missing");

    let token = ctx.token(&auth).await?;
    ctx.expect_stored(
        &token,
        small_row.sha256.as_deref().ok_or("small sha")?,
        small_row.server_asset_id.as_deref(),
    )
    .await?;
    ctx.expect_stored(
        &token,
        large_row.sha256.as_deref().ok_or("large sha")?,
        large_row.server_asset_id.as_deref(),
    )
    .await?;
    ensure!(ctx.asset_total(&token).await? >= 2, "asset total too small");
    Ok(())
}

async fn scenario_upload_dedup(ctx: &Ctx) -> R<()> {
    ctx.register().await?;
    let auth = ctx.auth();
    ctx.sign_in(&auth).await?;
    let small = ctx.candidate("e2e-small.jpg").await?;
    let first = ctx.run_pass(auth.clone(), ctx.store.clone()).await;
    ensure!(
        first.error.is_none() && first.uploaded >= 1,
        "first pass: {first:?}"
    );
    let token = ctx.token(&auth).await?;
    let total = ctx.asset_total(&token).await?;
    let before = queue::by_local_id(&ctx.store, &small.local_id).ok_or("small row")?;
    let asset_id = before.server_asset_id.clone();

    ctx.reset_queue(&ctx.store);
    ensure!(
        queue::by_local_id(&ctx.store, &small.local_id).is_none(),
        "queue not reset"
    );
    let second = ctx.run_pass(auth.clone(), ctx.store.clone()).await;
    ensure!(
        second.error.is_none() && second.failed == 0,
        "second pass: {second:?}"
    );
    ensure!(
        second.uploaded + second.duplicates >= 1,
        "dedup precheck did not answer"
    );
    ensure!(
        ctx.asset_total(&token).await? == total,
        "dedup created an asset"
    );
    let row = queue::by_local_id(&ctx.store, &small.local_id).ok_or("second row")?;
    ensure!(row.state == UploadState::Uploaded, "dedup row state");
    ensure!(row.server_asset_id == asset_id, "dedup asset id changed");
    Ok(())
}

async fn scenario_upload_resume(ctx: &Ctx) -> R<()> {
    ctx.register().await?;
    let auth = ctx.auth();
    ctx.sign_in(&auth).await?;
    let large = ctx.candidate("e2e-large.jpg").await?;
    queue::enqueue_all(&ctx.store, std::slice::from_ref(&large), ctx.clock.now());
    let uploader = Uploader::new(
        ctx.api.clone(),
        auth.clone(),
        ctx.media.clone(),
        ctx.store.clone(),
        ctx.clock.clone(),
        ctx.spool.clone(),
    );
    let row = queue::by_local_id(&ctx.store, &large.local_id).ok_or("row missing")?;
    match uploader.process(&row, None, 1).await {
        Err(failure) if failure.code.as_deref() == Some("PARTS_PENDING") => {}
        Err(failure) => return Err(format!("partial process: {}", failure.message)),
        Ok(_) => return Err("expected PARTS_PENDING after one part".into()),
    }

    let partial = queue::by_local_id(&ctx.store, &large.local_id).ok_or("partial row")?;
    ensure!(
        partial.state != UploadState::Uploaded,
        "partial already uploaded"
    );
    let upload_id = partial.upload_id.clone().ok_or("upload id disappeared")?;
    ensure!(
        queue::parts_for(&ctx.store, &upload_id).len() == 1,
        "one part receipt expected"
    );
    // Restart over the same persisted store/token/media.
    ctx.store.flush().ok();
    let store2 = ctx.fresh_store()?;
    let auth2 = ctx.auth();
    auth2.restore().await.map_err(|e| e.to_string())?;
    ensure!(auth2.is_signed_in(), "tokens not persisted");
    let report = ctx.run_pass(auth2.clone(), store2.clone()).await;
    ensure!(
        report.error.is_none() && !report.auth_required,
        "resume pass: {report:?}"
    );
    ensure!(report.uploaded >= 1, "resume did not upload");
    let done = queue::by_local_id(&store2, &large.local_id).ok_or("done row")?;
    ensure!(
        done.state == UploadState::Uploaded,
        "not uploaded after resume"
    );
    ensure!(
        done.upload_id.as_deref() == Some(upload_id.as_str()),
        "new session opened"
    );
    let token = ctx.token(&auth2).await?;
    ctx.expect_stored(
        &token,
        done.sha256.as_deref().ok_or("done sha")?,
        done.server_asset_id.as_deref(),
    )
    .await?;
    Ok(())
}

async fn scenario_token_expired(ctx: &Ctx) -> R<()> {
    ctx.register().await?;
    let auth = ctx.auth();
    ctx.sign_in(&auth).await?;
    let before = ctx
        .tokens
        .read()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("no tokens")?;
    ctx.tokens
        .write(AuthTokens {
            access_token: before.access_token.clone(),
            refresh_token: before.refresh_token.clone(),
            access_expires_at: Utc::now() - ChronoDuration::minutes(5),
            user: before.user.clone(),
        })
        .await
        .map_err(|e| e.to_string())?;
    let restarted = ctx.auth();
    restarted.restore().await.map_err(|e| e.to_string())?;
    ctx.save_scope(&ctx.store, &["__empty__".into()], &[]);
    let small = ctx.candidate("e2e-small.jpg").await?;
    queue::enqueue_all(&ctx.store, &[small], ctx.clock.now());
    let report = ctx.run_pass(restarted.clone(), ctx.store.clone()).await;
    ensure!(
        report.error.is_none() && !report.auth_required,
        "expired pass: {report:?}"
    );
    ensure!(report.uploaded >= 1, "expired token did not upload");
    let after = ctx
        .tokens
        .read()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("no tokens")?;
    ensure!(
        after.refresh_token != before.refresh_token,
        "access token was not refreshed"
    );
    let assets = ctx
        .get_json(&after.access_token, "/api/v1/assets?limit=1")
        .await?;
    ensure!(
        assets["total"].as_u64().unwrap_or(0) >= 1,
        "no asset after refresh"
    );
    Ok(())
}

async fn scenario_token_revoked(ctx: &Ctx) -> R<()> {
    ctx.register().await?;
    let auth = ctx.auth();
    ctx.sign_in(&auth).await?;
    let tokens = ctx
        .tokens
        .read()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("no tokens")?;
    let response = ctx
        .http
        .post(format!("{}/api/v1/auth/logout", ctx.base))
        .json(&json!({"refreshToken": tokens.refresh_token}))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = response.status().as_u16();
    ensure!(status == 200 || status == 204, "logout status {status}");
    ensure!(auth.is_signed_in(), "client state lost early");
    ctx.save_scope(&ctx.store, &["__empty__".into()], &[]);
    let small = ctx.candidate("e2e-small.jpg").await?;
    queue::enqueue_all(&ctx.store, std::slice::from_ref(&small), ctx.clock.now());
    let report = ctx.run_pass(auth.clone(), ctx.store.clone()).await;
    ensure!(
        report.auth_required,
        "revoked pass not auth-required: {report:?}"
    );
    ensure!(report.uploaded == 0, "revoked pass uploaded");
    ensure!(!auth.is_signed_in(), "dead session still signed in");
    let row = queue::by_local_id(&ctx.store, &small.local_id).ok_or("row")?;
    ensure!(row.state != UploadState::Uploaded, "revoked row uploaded");
    ensure!(row.attempts <= 1, "revoked retried: {}", row.attempts);
    Ok(())
}

#[derive(Clone, Copy)]
enum FolderAlbumCase {
    Only,
    Hidden,
    PreMapping,
    Dedup,
    Repair,
    Deleted,
}

async fn scenario_folder_album(ctx: &Ctx, case: FolderAlbumCase) -> R<()> {
    ctx.register().await?;
    let auth = ctx.auth();
    ctx.sign_in(&auth).await?;
    let token = ctx.token(&auth).await?;
    let album_folder = ctx.folder(Some("E2EAlbum")).await?;
    let camera = ctx.folder(None).await?;
    let album_photo = ctx.candidate("e2e-album.jpg").await?;
    let small = ctx.candidate("e2e-small.jpg").await?;
    let album_id = ctx
        .create_album(&token, "Rust E2E", !matches!(case, FolderAlbumCase::Only))
        .await?;

    match case {
        FolderAlbumCase::Only => {
            ctx.save_scope(
                &ctx.store,
                &[album_folder.clone(), camera.clone()],
                &[(&album_folder, &album_id)],
            );
            let report = ctx.run_pass(auth.clone(), ctx.store.clone()).await;
            ensure!(
                report.error.is_none() && report.failed == 0,
                "pass: {report:?}"
            );
            let album_row =
                queue::by_local_id(&ctx.store, &album_photo.local_id).ok_or("album row")?;
            let camera_row = queue::by_local_id(&ctx.store, &small.local_id).ok_or("camera row")?;
            ensure!(album_row.album_linked_at.is_some(), "album row not linked");
            ensure!(camera_row.album_linked_at.is_none(), "camera row linked");
            ensure!(
                ctx.album_ids(&token, &album_id).await?
                    == vec![album_row.server_asset_id.clone().unwrap()],
                "album assets mismatch"
            );
            let timeline = ctx.timeline_ids(&token).await?;
            ensure!(
                timeline.contains(&album_row.server_asset_id.unwrap())
                    && timeline.contains(&camera_row.server_asset_id.unwrap()),
                "timeline missing uploaded assets"
            );
        }
        FolderAlbumCase::Hidden => {
            ctx.save_scope(
                &ctx.store,
                std::slice::from_ref(&album_folder),
                &[(&album_folder, &album_id)],
            );
            let report = ctx.run_pass(auth.clone(), ctx.store.clone()).await;
            ensure!(report.error.is_none(), "pass: {report:?}");
            let row = queue::by_local_id(&ctx.store, &album_photo.local_id).ok_or("album row")?;
            ensure!(
                row.state == UploadState::Uploaded && row.album_linked_at.is_some(),
                "row state"
            );
            let id = row.server_asset_id.clone().unwrap();
            ensure!(
                ctx.timeline_ids(&token).await?.is_empty(),
                "hidden album leaked to timeline"
            );
            ensure!(
                ctx.album_ids(&token, &album_id).await? == vec![id.clone()],
                "album read"
            );
            ensure!(
                ctx.album_scoped_ids(&token, &album_id).await? == vec![id],
                "album scoped timeline"
            );
        }
        FolderAlbumCase::PreMapping => {
            ctx.save_scope(&ctx.store, std::slice::from_ref(&album_folder), &[]);
            let first = ctx.run_pass(auth.clone(), ctx.store.clone()).await;
            ensure!(first.error.is_none(), "first: {first:?}");
            let row = queue::by_local_id(&ctx.store, &album_photo.local_id).ok_or("row")?;
            let asset = row.server_asset_id.clone().unwrap();
            ensure!(row.album_linked_at.is_none(), "linked before mapping");
            ensure!(
                ctx.timeline_ids(&token).await? == vec![asset.clone()],
                "timeline before mapping"
            );
            ctx.save_scope(
                &ctx.store,
                std::slice::from_ref(&album_folder),
                &[(&album_folder, &album_id)],
            );
            let sync_ctx = ctx.sync_context(auth.clone(), ctx.store.clone());
            sync::adopt_folder(&sync_ctx, &album_folder).await;
            let second = ctx.run_pass(auth.clone(), ctx.store.clone()).await;
            ensure!(second.error.is_none(), "second: {second:?}");
            ensure!(
                ctx.album_ids(&token, &album_id).await? == vec![asset.clone()],
                "album after adopt"
            );
            ensure!(
                ctx.timeline_ids(&token).await?.is_empty(),
                "hidden timeline not empty"
            );
            ensure!(
                queue::by_local_id(&ctx.store, &row.local_id)
                    .unwrap()
                    .server_asset_id
                    == Some(asset),
                "re-uploaded asset"
            );
        }
        FolderAlbumCase::Dedup => {
            ctx.save_scope(
                &ctx.store,
                std::slice::from_ref(&album_folder),
                &[(&album_folder, &album_id)],
            );
            let first = ctx.run_pass(auth.clone(), ctx.store.clone()).await;
            ensure!(first.error.is_none(), "first: {first:?}");
            let asset = queue::by_local_id(&ctx.store, &album_photo.local_id)
                .ok_or("row")?
                .server_asset_id
                .unwrap();
            ctx.reset_queue(&ctx.store);
            let second = ctx.run_pass(auth.clone(), ctx.store.clone()).await;
            ensure!(second.error.is_none(), "second: {second:?}");
            ensure!(
                second.uploaded + second.duplicates >= 1,
                "dedup did not answer"
            );
            ensure!(
                ctx.album_ids(&token, &album_id).await? == vec![asset],
                "album lost on dedup"
            );
            let row = queue::by_local_id(&ctx.store, &album_photo.local_id).ok_or("dedup row")?;
            ensure!(
                row.state == UploadState::Uploaded && row.album_linked_at.is_some(),
                "dedup row state"
            );
        }
        FolderAlbumCase::Repair => {
            ctx.save_scope(
                &ctx.store,
                std::slice::from_ref(&album_folder),
                &[(&album_folder, &album_id)],
            );
            let first = ctx.run_pass(auth.clone(), ctx.store.clone()).await;
            ensure!(first.error.is_none(), "first: {first:?}");
            let asset = queue::by_local_id(&ctx.store, &album_photo.local_id)
                .ok_or("row")?
                .server_asset_id
                .unwrap();
            queue::forget_folder_album(&ctx.store, &album_folder);
            ensure!(
                queue::by_local_id(&ctx.store, &album_photo.local_id)
                    .unwrap()
                    .album_linked_at
                    .is_none(),
                "forget did not clear link"
            );
            let repair = ctx.run_pass(auth.clone(), ctx.store.clone()).await;
            ensure!(repair.error.is_none(), "repair: {repair:?}");
            ensure!(
                ctx.album_ids(&token, &album_id).await? == vec![asset],
                "repair did not link"
            );
            ensure!(
                queue::by_local_id(&ctx.store, &album_photo.local_id)
                    .unwrap()
                    .album_linked_at
                    .is_some(),
                "repair row not linked"
            );
        }
        FolderAlbumCase::Deleted => {
            ctx.save_scope(
                &ctx.store,
                std::slice::from_ref(&album_folder),
                &[(&album_folder, &album_id)],
            );
            let first = ctx.run_pass(auth.clone(), ctx.store.clone()).await;
            ensure!(first.error.is_none(), "first: {first:?}");
            let asset = queue::by_local_id(&ctx.store, &album_photo.local_id)
                .ok_or("row")?
                .server_asset_id
                .unwrap();
            ensure!(
                ctx.timeline_ids(&token).await?.is_empty(),
                "hidden timeline"
            );
            ctx.delete_album(&token, &album_id).await?;
            ctx.reset_queue(&ctx.store);
            let after = ctx.run_pass(auth.clone(), ctx.store.clone()).await;
            ensure!(
                after.error.is_none() && after.failed == 0,
                "after delete: {after:?}"
            );
            ensure!(
                ctx.store.read(|s| s.settings.folder_albums.is_empty()),
                "dead mapping kept"
            );
            ensure!(
                ctx.asset_total(&token).await? == 1,
                "deleted album duplicated asset"
            );
            ensure!(
                ctx.timeline_ids(&token).await? == vec![asset],
                "deleted album hid asset"
            );
            let third = ctx.run_pass(auth.clone(), ctx.store.clone()).await;
            ensure!(third.error.is_none(), "third pass: {third:?}");
        }
    }
    Ok(())
}

async fn scenario_library_server_only(ctx: &Ctx) -> R<()> {
    ctx.register().await?;
    let auth = ctx.auth();
    ctx.sign_in(&auth).await?;
    let token = ctx.token(&auth).await?;
    let asset_id = ctx
        .upload_api_file(&token, "server-only.jpg", SERVER_ONLY_JPEG.to_vec())
        .await?;
    ctx.store.mutate(|s| {
        s.settings.paused = true;
        s.settings.upload_folder_ids.clear();
    });
    let app = ctx.app(ctx.store.clone());
    app.bootstrap().await;
    ensure!(
        wait_until(
            || {
                let v = app.view();
                v.signed_in
                    && v.library.items.iter().any(|item| {
                        item.provenance == Provenance::OnlineOnly
                            && item.server.as_ref().is_some_and(|s| s.id == asset_id)
                    })
            },
            Duration::from_secs(30)
        )
        .await,
        "server-only asset did not load"
    );
    let view = app.view();
    let online = view
        .library
        .items
        .iter()
        .find(|item| item.server.as_ref().is_some_and(|s| s.id == asset_id))
        .ok_or("online row missing")?;
    let key = online.key();
    ensure!(online.title() == "server-only.jpg", "title mismatch");
    app.apply_action(Action::OpenViewer { key: key.clone() });
    let view = app.view();
    let viewer = view.viewer.as_ref().ok_or("viewer did not open")?;
    let current = viewer.current().ok_or("viewer has no current page")?;
    ensure!(current.device.is_none(), "server-only page has device");
    ensure!(current.title == "server-only.jpg", "viewer title mismatch");
    ensure!(
        current.backup_status.is_none(),
        "server-only has backup status"
    );
    app.apply_action(Action::ViewerBackUpNow);
    ensure!(
        app.view().library.states.is_empty(),
        "back up now queued something"
    );
    app.apply_action(Action::CloseViewer);
    ensure!(app.view().viewer.is_none(), "viewer did not close");
    app.apply_action(Action::ToggleSelect {
        local_id: key.clone(),
    });
    ensure!(
        !app.view().library.selected.contains(&key),
        "server-only selected"
    );
    Ok(())
}

async fn scenario_library_phone(ctx: &Ctx) -> R<()> {
    ctx.register().await?;
    let auth = ctx.auth();
    ctx.sign_in(&auth).await?;
    ctx.save_scope(&ctx.store, &["__empty__".into()], &[]);
    let small = ctx.candidate("e2e-small.jpg").await?;
    queue::enqueue_all(&ctx.store, std::slice::from_ref(&small), ctx.clock.now());
    let report = ctx.run_pass(auth.clone(), ctx.store.clone()).await;
    ensure!(
        report.error.is_none() && !report.auth_required && report.uploaded >= 1,
        "pass: {report:?}"
    );
    let row = queue::by_local_id(&ctx.store, &small.local_id).ok_or("row")?;
    ensure!(row.server_asset_id.is_some(), "no server asset id");
    ctx.store.mutate(|s| {
        s.settings.paused = true;
        s.settings.upload_folder_ids.clear();
    });
    let app = ctx.app(ctx.store.clone());
    app.bootstrap().await;
    ensure!(
        wait_until(
            || {
                let v = app.view();
                v.signed_in
                    && v.library.items.iter().any(|item| {
                        item.title() == "e2e-small.jpg" && item.provenance == Provenance::Both
                    })
                    && v.library.states.get(&small.local_id).copied() == Some(UploadState::Uploaded)
            },
            Duration::from_secs(30)
        )
        .await,
        "phone-backed photo did not flip"
    );
    let view = app.view();
    let matching: Vec<_> = view
        .library
        .items
        .iter()
        .filter(|item| item.title() == "e2e-small.jpg")
        .collect();
    ensure!(
        matching.len() == 1,
        "claimed row duplicated: {}",
        matching.len()
    );
    ensure!(
        matching[0].provenance == Provenance::Both,
        "not both provenance"
    );
    ensure!(
        !view.library.items.iter().any(|item| {
            item.provenance == Provenance::OnlineOnly && item.title() == "e2e-small.jpg"
        }),
        "server-only duplicate drawn"
    );
    Ok(())
}
