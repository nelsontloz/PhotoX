//! In-memory port implementations for unit and integration tests.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use chrono::{DateTime, Duration, Utc};
use photox_core::{
    AddAssetsRequest, AlbumDto, ApiError, AssetListResponse, AssetSummary, AuthResponse, AuthUser,
    CreateAlbumRequest, CreateUploadSessionRequest, CreateUploadSessionResponse,
    FileExistsCheckHit, UploadCompleteResponse, UploadSessionStatusResponse,
};

use crate::model::{
    AppSettings, AssetCandidate, AuthTokens, MediaFolder, MediaSource, PhotoPermission,
    ServerAlbum, ServerAsset,
};
use crate::ports::{
    Api, BackgroundScheduler, BoxFuture, Clock, MediaLibrary, NetworkStatus, PlayerApi, TokenStore,
    Wakelock,
};
use sha2::{Digest, Sha256};

pub struct FakeClock {
    now: Mutex<DateTime<Utc>>,
}

impl FakeClock {
    pub fn new(now: DateTime<Utc>) -> Self {
        Self {
            now: Mutex::new(now),
        }
    }

    pub fn advance(&self, duration: Duration) {
        let mut now = self.now.lock().unwrap();
        *now += duration;
    }
}

impl Clock for FakeClock {
    fn now(&self) -> DateTime<Utc> {
        *self.now.lock().unwrap()
    }
}

#[derive(Default)]
pub struct MemoryTokenStore {
    inner: Mutex<Option<AuthTokens>>,
}

impl TokenStore for MemoryTokenStore {
    fn read(&self) -> BoxFuture<'_, Result<Option<AuthTokens>, String>> {
        Box::pin(async { Ok(self.inner.lock().unwrap().clone()) })
    }

    fn write(&self, tokens: AuthTokens) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            *self.inner.lock().unwrap() = Some(tokens);
            Ok(())
        })
    }

    fn clear(&self) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async {
            *self.inner.lock().unwrap() = None;
            Ok(())
        })
    }
}

#[derive(Default)]
pub struct FakeNetwork {
    pub unmetered: AtomicBool,
    pub charging: AtomicBool,
}

impl FakeNetwork {
    pub fn new(unmetered: bool, charging: bool) -> Self {
        Self {
            unmetered: AtomicBool::new(unmetered),
            charging: AtomicBool::new(charging),
        }
    }
}

impl NetworkStatus for FakeNetwork {
    fn is_unmetered(&self) -> BoxFuture<'_, bool> {
        Box::pin(async { self.unmetered.load(Ordering::Relaxed) })
    }

    fn is_charging(&self) -> BoxFuture<'_, bool> {
        Box::pin(async { self.charging.load(Ordering::Relaxed) })
    }
}

#[derive(Default)]
pub struct FakeWakelock {
    pub awake: AtomicBool,
}

impl Wakelock for FakeWakelock {
    fn set_awake(&self, awake: bool) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            self.awake.store(awake, Ordering::Relaxed);
            Ok(())
        })
    }
}

#[derive(Default)]
pub struct FakeScheduler {
    pub last_settings: Mutex<Option<AppSettings>>,
    pub cancelled: AtomicBool,
}

impl BackgroundScheduler for FakeScheduler {
    fn init(&self, settings: AppSettings) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            *self.last_settings.lock().unwrap() = Some(settings);
            Ok(())
        })
    }

    fn update_settings(&self, settings: AppSettings) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            *self.last_settings.lock().unwrap() = Some(settings);
            Ok(())
        })
    }

    fn cancel_all(&self) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async {
            self.cancelled.store(true, Ordering::Relaxed);
            Ok(())
        })
    }
}

#[derive(Default)]
pub struct FakePlayer {
    pub source: Mutex<Option<MediaSource>>,
    pub playing: AtomicBool,
}

impl PlayerApi for FakePlayer {
    fn load(&self, source: MediaSource) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            *self.source.lock().unwrap() = Some(source);
            Ok(())
        })
    }

    fn play(&self) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async {
            self.playing.store(true, Ordering::Relaxed);
            Ok(())
        })
    }

    fn pause(&self) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async {
            self.playing.store(false, Ordering::Relaxed);
            Ok(())
        })
    }

    fn seek(&self, _position_secs: f64) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    fn stop(&self) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async {
            self.playing.store(false, Ordering::Relaxed);
            *self.source.lock().unwrap() = None;
            Ok(())
        })
    }

    fn position_secs(&self) -> Option<f64> {
        Some(0.0)
    }

    fn duration_secs(&self) -> Option<f64> {
        Some(60.0)
    }
}

struct MediaState {
    permission: PhotoPermission,
    folders: Vec<MediaFolder>,
    candidates: Vec<AssetCandidate>,
    files: BTreeMap<String, PathBuf>,
}

pub struct FakeMedia {
    state: Mutex<MediaState>,
}

impl FakeMedia {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(MediaState {
                permission: PhotoPermission::Authorized,
                folders: vec![MediaFolder {
                    id: "camera".into(),
                    name: "Camera".into(),
                    asset_count: 0,
                    is_camera: true,
                }],
                candidates: Vec::new(),
                files: BTreeMap::new(),
            }),
        }
    }

    pub fn set_permission(&self, permission: PhotoPermission) {
        self.state.lock().unwrap().permission = permission;
    }

    pub fn set_folders(&self, folders: Vec<MediaFolder>) {
        self.state.lock().unwrap().folders = folders;
    }

    pub fn add_asset(
        &self,
        candidate: AssetCandidate,
        bytes: &[u8],
        dir: &std::path::Path,
    ) -> PathBuf {
        let path = dir.join(format!("{}.bin", candidate.local_id.replace('/', "_")));
        std::fs::write(&path, bytes).unwrap();
        {
            let mut state = self.state.lock().unwrap();
            state.candidates.push(candidate.clone());
            state.files.insert(candidate.local_id.clone(), path.clone());
        }
        path
    }

    pub fn remove_asset(&self, local_id: &str) {
        let mut state = self.state.lock().unwrap();
        state.candidates.retain(|c| c.local_id != local_id);
        state.files.remove(local_id);
    }

    pub fn candidates(&self) -> Vec<AssetCandidate> {
        let state = self.state.lock().unwrap();
        let mut list = state.candidates.clone();
        list.sort_by_key(|c| Reverse(c.taken_at));
        list
    }
}

impl Default for FakeMedia {
    fn default() -> Self {
        Self::new()
    }
}

impl MediaLibrary for FakeMedia {
    fn ensure_permission(&self) -> BoxFuture<'_, PhotoPermission> {
        Box::pin(async { self.state.lock().unwrap().permission })
    }

    fn folders(&self) -> BoxFuture<'_, Result<Vec<MediaFolder>, String>> {
        Box::pin(async { Ok(self.state.lock().unwrap().folders.clone()) })
    }

    fn page<'a>(
        &'a self,
        offset: u64,
        limit: u64,
        folder_id: Option<&'a str>,
    ) -> BoxFuture<'a, Result<Vec<AssetCandidate>, String>> {
        Box::pin(async move {
            let state = self.state.lock().unwrap();
            let mut list: Vec<AssetCandidate> = state
                .candidates
                .iter()
                .filter(|c| folder_id.is_none() || c.folder_id.as_deref() == folder_id)
                .cloned()
                .collect();
            list.sort_by_key(|c| Reverse(c.taken_at));
            Ok(list
                .into_iter()
                .skip(offset as usize)
                .take(limit as usize)
                .collect())
        })
    }

    fn library_count<'a>(
        &'a self,
        folder_id: Option<&'a str>,
    ) -> BoxFuture<'a, Result<u64, String>> {
        Box::pin(async move {
            let state = self.state.lock().unwrap();
            Ok(state
                .candidates
                .iter()
                .filter(|c| folder_id.is_none() || c.folder_id.as_deref() == folder_id)
                .count() as u64)
        })
    }

    fn scan_new<'a>(
        &'a self,
        since: Option<DateTime<Utc>>,
        folder_ids: Option<Vec<String>>,
    ) -> BoxFuture<'a, Result<Vec<AssetCandidate>, String>> {
        Box::pin(async move {
            let state = self.state.lock().unwrap();
            let mut list: Vec<AssetCandidate> = state
                .candidates
                .iter()
                .filter(|c| {
                    folder_ids.as_ref().is_none_or(|folders| {
                        folders.is_empty()
                            || c.folder_id
                                .as_ref()
                                .is_some_and(|folder| folders.contains(folder))
                    })
                })
                .filter(|c| since.is_none_or(|w| c.modified_at.is_some_and(|m| m > w)))
                .cloned()
                .collect();
            list.sort_by_key(|a| a.modified_at);
            Ok(list)
        })
    }

    fn file_for<'a>(&'a self, local_id: &'a str) -> BoxFuture<'a, Result<Option<PathBuf>, String>> {
        Box::pin(async move { Ok(self.state.lock().unwrap().files.get(local_id).cloned()) })
    }

    fn thumbnail_for<'a>(
        &'a self,
        _local_id: &'a str,
        _size: u32,
    ) -> BoxFuture<'a, Result<Option<Vec<u8>>, String>> {
        Box::pin(async { Ok(None) })
    }

    fn playable_video<'a>(
        &'a self,
        local_id: &'a str,
    ) -> BoxFuture<'a, Result<Option<MediaSource>, String>> {
        Box::pin(async move {
            let state = self.state.lock().unwrap();
            Ok(state.files.get(local_id).map(|path| MediaSource {
                uri: path.to_string_lossy().to_string(),
                mime_type: Some("video/mp4".into()),
            }))
        })
    }
}

#[derive(Default)]
struct FakeServer {
    assets: Vec<(AssetSummary, String, AssetListResponse)>,
    files: BTreeMap<String, AssetSummary>, // checksum -> asset
    thumbnails: BTreeMap<String, Vec<u8>>,
    albums: BTreeMap<String, FakeAlbum>,
    sessions: BTreeMap<String, FakeSession>,
    next_id: u64,
    upload_file_calls: u32,
    create_session_calls: u32,
    put_part_calls: u32,
    complete_calls: u32,
    refresh_calls: u32,
    logout_calls: u32,
    upload_exists_calls: u32,
    fail_next_upload_file: Option<ApiError>,
    fail_next_put_part: Option<ApiError>,
    fail_next_complete: Option<ApiError>,
    revoke_uploads: bool,
}

struct FakeAlbum {
    dto: AlbumDto,
    asset_ids: Vec<String>,
}

#[derive(Clone)]
struct FakeSession {
    status: String,
    total_parts: u32,
    chunk_size: u64,
    checksum: Option<String>,
    size: u64,
    name: String,
    parts: BTreeMap<u32, Vec<u8>>,
    asset: Option<AssetSummary>,
}

pub struct FakeApi {
    base_url: Mutex<String>,
    server: Mutex<FakeServer>,
}

impl FakeApi {
    pub fn new() -> Self {
        Self {
            base_url: Mutex::new("http://localhost:3000".into()),
            server: Mutex::new(FakeServer::default()),
        }
    }

    pub fn add_server_asset(&self, name: &str, kind: &str) -> String {
        let mut server = self.server.lock().unwrap();
        server.next_id += 1;
        let id = format!("asset-{}", server.next_id);
        let file_id = format!("file-{}", server.next_id);
        let summary = AssetSummary {
            id: id.clone(),
            file_id: file_id.clone(),
        };
        // Keep a minimal wire DTO for list_assets responses.
        let dto_json = serde_json::json!({
            "id": id,
            "fileId": file_id,
            "kind": kind,
            "uploadedAt": "2025-01-01T00:00:00Z",
            "originalName": name,
            "thumbnails": [],
        });
        let dto: crate::core::AssetDto = serde_json::from_value(dto_json).unwrap();
        server.assets.push((
            summary,
            id.clone(),
            AssetListResponse {
                items: vec![dto],
                total: 1,
                next_cursor: None,
            },
        ));
        id
    }

    pub fn add_server_asset_with_thumb(&self, name: &str, thumb: Vec<u8>) -> String {
        let id = self.add_server_asset(name, "photo");
        let mut server = self.server.lock().unwrap();
        let file_id = format!("thumb-{}", server.next_id);
        server.thumbnails.insert(file_id.clone(), thumb);
        // rebuild last dto with thumbnail
        if let Some(last) = server.assets.last_mut() {
            let dto = &mut last.2.items[0];
            dto.thumbnails.push(crate::core::AssetThumbnail {
                size: "xl".into(),
                file_id,
                width: 1,
                height: 1,
                bytes: 1,
                created_at: String::new(),
            });
        }
        id
    }

    pub fn delete_album(&self, album_id: &str) {
        self.server.lock().unwrap().albums.remove(album_id);
    }

    pub fn revoke_uploads(&self, value: bool) {
        self.server.lock().unwrap().revoke_uploads = value;
    }

    pub fn fail_next_put_part(&self, error: ApiError) {
        self.server.lock().unwrap().fail_next_put_part = Some(error);
    }

    pub fn fail_next_upload_file(&self, error: ApiError) {
        self.server.lock().unwrap().fail_next_upload_file = Some(error);
    }

    pub fn fail_next_complete(&self, error: ApiError) {
        self.server.lock().unwrap().fail_next_complete = Some(error);
    }

    pub fn upload_file_calls(&self) -> u32 {
        self.server.lock().unwrap().upload_file_calls
    }

    pub fn create_session_calls(&self) -> u32 {
        self.server.lock().unwrap().create_session_calls
    }

    pub fn put_part_calls(&self) -> u32 {
        self.server.lock().unwrap().put_part_calls
    }

    pub fn refresh_calls(&self) -> u32 {
        self.server.lock().unwrap().refresh_calls
    }

    pub fn album_asset_ids(&self, album_id: &str) -> Vec<String> {
        self.server
            .lock()
            .unwrap()
            .albums
            .get(album_id)
            .map(|a| a.asset_ids.clone())
            .unwrap_or_default()
    }

    pub fn asset_total(&self) -> u64 {
        self.server.lock().unwrap().assets.len() as u64
    }

    pub fn assets(&self) -> Vec<AssetSummary> {
        self.server
            .lock()
            .unwrap()
            .assets
            .iter()
            .map(|(summary, _, _)| summary.clone())
            .collect()
    }

    pub fn create_album_direct(&self, name: &str) -> String {
        let mut server = self.server.lock().unwrap();
        server.next_id += 1;
        let id = format!("album-{}", server.next_id);
        server.albums.insert(
            id.clone(),
            FakeAlbum {
                dto: AlbumDto {
                    id: id.clone(),
                    user_id: None,
                    name: name.into(),
                    description: None,
                    hidden_from_timeline: false,
                    asset_count: 0,
                    created_at: String::new(),
                    updated_at: String::new(),
                },
                asset_ids: Vec::new(),
            },
        );
        id
    }

    fn auth_response(&self, server: &mut FakeServer, access: &str, refresh: &str) -> AuthResponse {
        let _ = server;
        AuthResponse {
            access_token: access.into(),
            access_token_expires_in: 1800,
            refresh_token: refresh.into(),
            user: AuthUser {
                id: "user-1".into(),
                email: "user@photox.test".into(),
                role: "user".into(),
                display_name: "Test User".into(),
                created_at: String::new(),
                updated_at: String::new(),
            },
        }
    }

    fn check_token(&self, token: &str) -> Result<(), ApiError> {
        if token.is_empty() {
            return Err(ApiError::new(Some(401), "Missing token").with_code("UNAUTHENTICATED"));
        }
        Ok(())
    }
}

impl Default for FakeApi {
    fn default() -> Self {
        Self::new()
    }
}

impl Api for FakeApi {
    fn set_base_url(&self, base_url: String) {
        *self.base_url.lock().unwrap() = base_url;
    }

    fn base_url(&self) -> String {
        self.base_url.lock().unwrap().clone()
    }

    fn sign_in<'a>(
        &'a self,
        email: &'a str,
        password: &'a str,
    ) -> BoxFuture<'a, Result<AuthResponse, ApiError>> {
        Box::pin(async move {
            if email.trim().is_empty() || password.is_empty() {
                return Err(ApiError::new(Some(400), "Email and password are required"));
            }
            if password == "wrong" {
                return Err(ApiError::new(Some(401), "Invalid credentials"));
            }
            let mut server = self.server.lock().unwrap();
            let response = self.auth_response(&mut server, "access-1", "refresh-1");
            Ok(AuthResponse {
                user: AuthUser {
                    id: "user-1".into(),
                    email: email.to_string(),
                    role: "user".into(),
                    display_name: "Test User".into(),
                    created_at: String::new(),
                    updated_at: String::new(),
                },
                ..response
            })
        })
    }

    fn refresh<'a>(
        &'a self,
        refresh_token: &'a str,
    ) -> BoxFuture<'a, Result<AuthResponse, ApiError>> {
        Box::pin(async move {
            if refresh_token.is_empty() {
                return Err(ApiError::new(Some(401), "Invalid refresh token"));
            }
            let mut server = self.server.lock().unwrap();
            server.refresh_calls += 1;
            let call = server.refresh_calls;
            let response = self.auth_response(
                &mut server,
                &format!("access-{}", call + 1),
                &format!("refresh-{}", call + 1),
            );
            Ok(response)
        })
    }

    fn logout<'a>(&'a self, _refresh_token: &'a str) -> BoxFuture<'a, Result<(), ApiError>> {
        Box::pin(async move {
            self.server.lock().unwrap().logout_calls += 1;
            Ok(())
        })
    }

    fn upload_exists<'a>(
        &'a self,
        access_token: &'a str,
        checksums: &'a [String],
    ) -> BoxFuture<'a, Result<Vec<FileExistsCheckHit>, ApiError>> {
        Box::pin(async move {
            self.check_token(access_token)?;
            let mut server = self.server.lock().unwrap();
            server.upload_exists_calls += 1;
            if server.revoke_uploads {
                return Err(
                    ApiError::new(Some(401), "Session revoked").with_code("UNAUTHENTICATED")
                );
            }
            Ok(checksums
                .iter()
                .map(|checksum| match server.files.get(checksum) {
                    Some(asset) => FileExistsCheckHit {
                        checksum_sha256: checksum.clone(),
                        exists: true,
                        existing_file_id: Some(asset.file_id.clone()),
                        existing_asset_id: Some(asset.id.clone()),
                    },
                    None => FileExistsCheckHit {
                        checksum_sha256: checksum.clone(),
                        exists: false,
                        existing_file_id: None,
                        existing_asset_id: None,
                    },
                })
                .collect())
        })
    }

    fn upload_file<'a>(
        &'a self,
        access_token: &'a str,
        path: &'a std::path::Path,
        original_name: &'a str,
        _mime_type: Option<&'a str>,
        _taken_at: Option<DateTime<Utc>>,
    ) -> BoxFuture<'a, Result<AssetSummary, ApiError>> {
        Box::pin(async move {
            self.check_token(access_token)?;
            let bytes = tokio::fs::read(path)
                .await
                .map_err(|e| ApiError::network(format!("could not read upload fixture: {e}")))?;
            let mut hasher = Sha256::new();
            hasher.update(&bytes);
            let checksum = format!("{:x}", hasher.finalize());
            let mut server = self.server.lock().unwrap();
            server.upload_file_calls += 1;
            if server.revoke_uploads {
                return Err(
                    ApiError::new(Some(401), "Session revoked").with_code("UNAUTHENTICATED")
                );
            }
            if let Some(error) = server.fail_next_upload_file.take() {
                return Err(error);
            }
            if let Some(existing) = server.files.get(&checksum) {
                return Ok(existing.clone());
            }
            server.next_id += 1;
            let summary = AssetSummary {
                id: format!("asset-{}", server.next_id),
                file_id: format!("file-{}", server.next_id),
            };
            server.files.insert(checksum, summary.clone());
            let dto_json = serde_json::json!({
                "id": summary.id,
                "fileId": summary.file_id,
                "kind": "photo",
                "uploadedAt": "2025-01-01T00:00:00Z",
                "originalName": original_name,
                "thumbnails": [],
            });
            let dto: crate::core::AssetDto = serde_json::from_value(dto_json).unwrap();
            server.assets.push((
                summary.clone(),
                original_name.to_string(),
                AssetListResponse {
                    items: vec![dto],
                    total: 1,
                    next_cursor: None,
                },
            ));
            Ok(summary)
        })
    }

    fn create_session<'a>(
        &'a self,
        access_token: &'a str,
        request: CreateUploadSessionRequest<'a>,
    ) -> BoxFuture<'a, Result<CreateUploadSessionResponse, ApiError>> {
        Box::pin(async move {
            self.check_token(access_token)?;
            let mut server = self.server.lock().unwrap();
            server.create_session_calls += 1;
            if server.revoke_uploads {
                return Err(
                    ApiError::new(Some(401), "Session revoked").with_code("UNAUTHENTICATED")
                );
            }
            server.next_id += 1;
            let upload_id = format!("upload-{}", server.next_id);
            let chunk_size = photox_core::SESSION_CHUNK_SIZE_BYTES;
            let total_parts = request.size_bytes.div_ceil(chunk_size).max(1) as u32;
            server.sessions.insert(
                upload_id.clone(),
                FakeSession {
                    status: "pending".into(),
                    total_parts,
                    chunk_size,
                    checksum: request.checksum_sha256.map(str::to_string),
                    size: request.size_bytes,
                    name: request.original_name.to_string(),
                    parts: BTreeMap::new(),
                    asset: None,
                },
            );
            Ok(CreateUploadSessionResponse {
                upload_id,
                chunk_size_bytes: chunk_size,
                total_parts,
                expires_at: None,
                status: "pending".into(),
            })
        })
    }

    fn session_status<'a>(
        &'a self,
        access_token: &'a str,
        upload_id: &'a str,
    ) -> BoxFuture<'a, Result<UploadSessionStatusResponse, ApiError>> {
        Box::pin(async move {
            self.check_token(access_token)?;
            let server = self.server.lock().unwrap();
            let session = server.sessions.get(upload_id).ok_or_else(|| {
                ApiError::new(Some(404), "Upload session not found").with_code("NOT_FOUND")
            })?;
            Ok(UploadSessionStatusResponse {
                status: session.status.clone(),
                chunk_size_bytes: session.chunk_size,
                total_parts: session.total_parts,
                received_parts: session.parts.keys().copied().collect(),
                received_bytes: session.parts.values().map(|b| b.len() as u64).sum(),
                expires_at: None,
                asset_id: session.asset.as_ref().map(|a| a.id.clone()),
                file_id: session.asset.as_ref().map(|a| a.file_id.clone()),
            })
        })
    }

    fn put_part<'a>(
        &'a self,
        access_token: &'a str,
        upload_id: &'a str,
        part_index: u32,
        bytes: &'a [u8],
        sha256_hex: &'a str,
    ) -> BoxFuture<'a, Result<(), ApiError>> {
        Box::pin(async move {
            self.check_token(access_token)?;
            let mut hasher = Sha256::new();
            hasher.update(bytes);
            let digest = format!("{:x}", hasher.finalize());
            if digest != sha256_hex {
                return Err(
                    ApiError::new(Some(409), "Part digest mismatch").with_code("PART_CONFLICT")
                );
            }
            let mut server = self.server.lock().unwrap();
            server.put_part_calls += 1;
            if server.revoke_uploads {
                return Err(
                    ApiError::new(Some(401), "Session revoked").with_code("UNAUTHENTICATED")
                );
            }
            if let Some(error) = server.fail_next_put_part.take() {
                return Err(error);
            }
            let session = server.sessions.get_mut(upload_id).ok_or_else(|| {
                ApiError::new(Some(404), "Upload session not found").with_code("NOT_FOUND")
            })?;
            session.parts.insert(part_index, bytes.to_vec());
            Ok(())
        })
    }

    fn complete_session<'a>(
        &'a self,
        access_token: &'a str,
        upload_id: &'a str,
    ) -> BoxFuture<'a, Result<UploadCompleteResponse, ApiError>> {
        Box::pin(async move {
            self.check_token(access_token)?;
            let mut server = self.server.lock().unwrap();
            server.complete_calls += 1;
            if server.revoke_uploads {
                return Err(
                    ApiError::new(Some(401), "Session revoked").with_code("UNAUTHENTICATED")
                );
            }
            if let Some(error) = server.fail_next_complete.take() {
                return Err(error);
            }
            let (total_parts, checksum, size, name) = {
                let session = server.sessions.get(upload_id).ok_or_else(|| {
                    ApiError::new(Some(404), "Upload session not found").with_code("NOT_FOUND")
                })?;
                let missing: Vec<u32> = (0..session.total_parts)
                    .filter(|index| !session.parts.contains_key(index))
                    .collect();
                if !missing.is_empty() {
                    return Err(photox_core::parse_api_error(
                        409,
                        &serde_json::json!({
                            "statusCode": 409,
                            "code": "PARTS_MISSING",
                            "message": "Upload is missing parts",
                            "receivedParts": missing,
                        })
                        .to_string(),
                        None,
                        None,
                    ));
                }
                (
                    session.total_parts,
                    session.checksum.clone().unwrap_or_default(),
                    session.size,
                    session.name.clone(),
                )
            };
            let _ = total_parts;
            let (asset, deduplicated) = if let Some(existing) = server.files.get(&checksum) {
                (existing.clone(), true)
            } else if size > 0 {
                server.next_id += 1;
                let summary = AssetSummary {
                    id: format!("asset-{}", server.next_id),
                    file_id: format!("file-{}", server.next_id),
                };
                server.files.insert(checksum, summary.clone());
                let dto_json = serde_json::json!({
                    "id": summary.id,
                    "fileId": summary.file_id,
                    "kind": "photo",
                    "uploadedAt": "2025-01-01T00:00:00Z",
                    "originalName": name,
                    "thumbnails": [],
                });
                let dto: crate::core::AssetDto = serde_json::from_value(dto_json).unwrap();
                server.assets.push((
                    summary.clone(),
                    name,
                    AssetListResponse {
                        items: vec![dto],
                        total: 1,
                        next_cursor: None,
                    },
                ));
                (summary, false)
            } else {
                return Err(ApiError::new(Some(400), "Empty upload"));
            };
            let session = server.sessions.get_mut(upload_id).unwrap();
            session.status = "completed".into();
            session.asset = Some(asset.clone());
            let dto_json = serde_json::json!({
                "id": asset.id,
                "fileId": asset.file_id,
            });
            let dto: crate::core::AssetDto = serde_json::from_value(dto_json).unwrap();
            Ok(UploadCompleteResponse {
                asset: dto,
                deduplicated,
            })
        })
    }

    fn abort_session<'a>(
        &'a self,
        access_token: &'a str,
        upload_id: &'a str,
    ) -> BoxFuture<'a, Result<(), ApiError>> {
        Box::pin(async move {
            self.check_token(access_token)?;
            self.server.lock().unwrap().sessions.remove(upload_id);
            Ok(())
        })
    }

    fn list_assets<'a>(
        &'a self,
        access_token: &'a str,
        offset: u64,
        limit: u64,
    ) -> BoxFuture<'a, Result<AssetListResponse, ApiError>> {
        Box::pin(async move {
            self.check_token(access_token)?;
            let server = self.server.lock().unwrap();
            let mut items: Vec<crate::core::AssetDto> = Vec::new();
            for (_, _, page) in &server.assets {
                items.extend(page.items.clone());
            }
            items.reverse();
            let total = items.len() as u64;
            let items: Vec<_> = items
                .into_iter()
                .skip(offset as usize)
                .take(limit as usize)
                .collect();
            Ok(AssetListResponse {
                items,
                total,
                next_cursor: None,
            })
        })
    }

    fn file_bytes<'a>(
        &'a self,
        access_token: &'a str,
        file_id: &'a str,
    ) -> BoxFuture<'a, Result<Vec<u8>, ApiError>> {
        Box::pin(async move {
            self.check_token(access_token)?;
            let server = self.server.lock().unwrap();
            server
                .thumbnails
                .get(file_id)
                .cloned()
                .ok_or_else(|| ApiError::new(Some(404), "File not found").with_code("NOT_FOUND"))
        })
    }

    fn list_albums<'a>(
        &'a self,
        access_token: &'a str,
    ) -> BoxFuture<'a, Result<Vec<AlbumDto>, ApiError>> {
        Box::pin(async move {
            self.check_token(access_token)?;
            let server = self.server.lock().unwrap();
            Ok(server.albums.values().map(|a| a.dto.clone()).collect())
        })
    }

    fn create_album<'a>(
        &'a self,
        access_token: &'a str,
        request: CreateAlbumRequest<'a>,
    ) -> BoxFuture<'a, Result<AlbumDto, ApiError>> {
        Box::pin(async move {
            self.check_token(access_token)?;
            let mut server = self.server.lock().unwrap();
            server.next_id += 1;
            let id = format!("album-{}", server.next_id);
            let dto = AlbumDto {
                id: id.clone(),
                user_id: None,
                name: request.name.to_string(),
                description: request.description.map(str::to_string),
                hidden_from_timeline: request.hidden_from_timeline,
                asset_count: 0,
                created_at: String::new(),
                updated_at: String::new(),
            };
            server.albums.insert(
                id,
                FakeAlbum {
                    dto: dto.clone(),
                    asset_ids: Vec::new(),
                },
            );
            Ok(dto)
        })
    }

    fn album_exists<'a>(
        &'a self,
        access_token: &'a str,
        album_id: &'a str,
    ) -> BoxFuture<'a, Result<bool, ApiError>> {
        Box::pin(async move {
            self.check_token(access_token)?;
            Ok(self.server.lock().unwrap().albums.contains_key(album_id))
        })
    }

    fn add_album_assets<'a>(
        &'a self,
        access_token: &'a str,
        album_id: &'a str,
        request: AddAssetsRequest<'a>,
    ) -> BoxFuture<'a, Result<(), ApiError>> {
        Box::pin(async move {
            self.check_token(access_token)?;
            let mut server = self.server.lock().unwrap();
            let known_assets: Vec<String> = server.files.values().map(|a| a.id.clone()).collect();
            if !server.albums.contains_key(album_id)
                || request
                    .asset_ids
                    .iter()
                    .any(|id| !known_assets.contains(id))
            {
                return Err(
                    ApiError::new(Some(404), "Album or asset not found").with_code("NOT_FOUND")
                );
            }
            let album = server.albums.get_mut(album_id).unwrap();
            for id in request.asset_ids {
                if !album.asset_ids.contains(id) {
                    album.asset_ids.push(id.clone());
                }
            }
            album.dto.asset_count = album.asset_ids.len() as u64;
            Ok(())
        })
    }
}

pub fn folder(id: &str, name: &str, camera: bool, count: u64) -> MediaFolder {
    MediaFolder {
        id: id.into(),
        name: name.into(),
        asset_count: count,
        is_camera: camera,
    }
}

pub fn album(id: &str, name: &str) -> ServerAlbum {
    ServerAlbum {
        id: id.into(),
        name: name.into(),
        asset_count: 0,
        hidden_from_timeline: false,
    }
}

pub fn server_asset(id: &str) -> ServerAsset {
    ServerAsset {
        id: id.into(),
        kind: crate::model::MediaKind::Photo,
        uploaded_at: Some(Utc::now()),
        taken_at: None,
        thumbnail_file_id: None,
        title: Some("server.jpg".into()),
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

pub fn next_test_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}
