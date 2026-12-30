use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;

use chrono::{DateTime, Utc};

use crate::model::{
    AppSettings, AssetCandidate, AuthTokens, MediaFolder, MediaSource, PhotoPermission,
};
use photox_core::{
    AddAssetsRequest, AlbumDto, ApiError, AssetListResponse, AssetSummary, AuthResponse,
    CreateAlbumRequest, CreateUploadSessionRequest, CreateUploadSessionResponse,
    FileExistsCheckHit, UploadCompleteResponse, UploadSessionStatusResponse,
};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub trait Api: Send + Sync {
    fn set_base_url(&self, base_url: String);
    fn base_url(&self) -> String;

    fn sign_in<'a>(
        &'a self,
        email: &'a str,
        password: &'a str,
    ) -> BoxFuture<'a, Result<AuthResponse, ApiError>>;
    fn refresh<'a>(
        &'a self,
        refresh_token: &'a str,
    ) -> BoxFuture<'a, Result<AuthResponse, ApiError>>;
    fn logout<'a>(&'a self, refresh_token: &'a str) -> BoxFuture<'a, Result<(), ApiError>>;

    fn upload_exists<'a>(
        &'a self,
        access_token: &'a str,
        checksums: &'a [String],
    ) -> BoxFuture<'a, Result<Vec<FileExistsCheckHit>, ApiError>>;
    fn upload_file<'a>(
        &'a self,
        access_token: &'a str,
        path: &'a Path,
        original_name: &'a str,
        mime_type: Option<&'a str>,
        taken_at: Option<DateTime<Utc>>,
    ) -> BoxFuture<'a, Result<AssetSummary, ApiError>>;
    fn create_session<'a>(
        &'a self,
        access_token: &'a str,
        request: CreateUploadSessionRequest<'a>,
    ) -> BoxFuture<'a, Result<CreateUploadSessionResponse, ApiError>>;
    fn session_status<'a>(
        &'a self,
        access_token: &'a str,
        upload_id: &'a str,
    ) -> BoxFuture<'a, Result<UploadSessionStatusResponse, ApiError>>;
    fn put_part<'a>(
        &'a self,
        access_token: &'a str,
        upload_id: &'a str,
        part_index: u32,
        bytes: &'a [u8],
        sha256_hex: &'a str,
    ) -> BoxFuture<'a, Result<(), ApiError>>;
    fn complete_session<'a>(
        &'a self,
        access_token: &'a str,
        upload_id: &'a str,
    ) -> BoxFuture<'a, Result<UploadCompleteResponse, ApiError>>;
    fn abort_session<'a>(
        &'a self,
        access_token: &'a str,
        upload_id: &'a str,
    ) -> BoxFuture<'a, Result<(), ApiError>>;

    fn list_assets<'a>(
        &'a self,
        access_token: &'a str,
        offset: u64,
        limit: u64,
    ) -> BoxFuture<'a, Result<AssetListResponse, ApiError>>;
    fn file_bytes<'a>(
        &'a self,
        access_token: &'a str,
        file_id: &'a str,
    ) -> BoxFuture<'a, Result<Vec<u8>, ApiError>>;
    fn list_albums<'a>(
        &'a self,
        access_token: &'a str,
    ) -> BoxFuture<'a, Result<Vec<AlbumDto>, ApiError>>;
    fn create_album<'a>(
        &'a self,
        access_token: &'a str,
        request: CreateAlbumRequest<'a>,
    ) -> BoxFuture<'a, Result<AlbumDto, ApiError>>;
    fn album_exists<'a>(
        &'a self,
        access_token: &'a str,
        album_id: &'a str,
    ) -> BoxFuture<'a, Result<bool, ApiError>>;
    fn add_album_assets<'a>(
        &'a self,
        access_token: &'a str,
        album_id: &'a str,
        request: AddAssetsRequest<'a>,
    ) -> BoxFuture<'a, Result<(), ApiError>>;
}

pub trait TokenStore: Send + Sync {
    fn read(&self) -> BoxFuture<'_, Result<Option<AuthTokens>, String>>;
    fn write(&self, tokens: AuthTokens) -> BoxFuture<'_, Result<(), String>>;
    fn clear(&self) -> BoxFuture<'_, Result<(), String>>;
}

pub trait MediaLibrary: Send + Sync {
    fn ensure_permission(&self) -> BoxFuture<'_, PhotoPermission>;
    fn folders(&self) -> BoxFuture<'_, Result<Vec<MediaFolder>, String>>;
    fn page<'a>(
        &'a self,
        offset: u64,
        limit: u64,
        folder_id: Option<&'a str>,
    ) -> BoxFuture<'a, Result<Vec<AssetCandidate>, String>>;
    fn library_count<'a>(
        &'a self,
        folder_id: Option<&'a str>,
    ) -> BoxFuture<'a, Result<u64, String>>;
    fn scan_new<'a>(
        &'a self,
        since: Option<DateTime<Utc>>,
        folder_ids: Option<Vec<String>>,
    ) -> BoxFuture<'a, Result<Vec<AssetCandidate>, String>>;
    fn file_for<'a>(&'a self, local_id: &'a str) -> BoxFuture<'a, Result<Option<PathBuf>, String>>;
    fn thumbnail_for<'a>(
        &'a self,
        local_id: &'a str,
        size: u32,
    ) -> BoxFuture<'a, Result<Option<Vec<u8>>, String>>;
    fn playable_video<'a>(
        &'a self,
        local_id: &'a str,
    ) -> BoxFuture<'a, Result<Option<MediaSource>, String>>;
}

pub trait NetworkStatus: Send + Sync {
    fn is_unmetered(&self) -> BoxFuture<'_, bool>;
    fn is_charging(&self) -> BoxFuture<'_, bool>;
}

pub trait Wakelock: Send + Sync {
    fn set_awake(&self, awake: bool) -> BoxFuture<'_, Result<(), String>>;
}

pub trait BackgroundScheduler: Send + Sync {
    fn init(&self, settings: AppSettings) -> BoxFuture<'_, Result<(), String>>;
    fn update_settings(&self, settings: AppSettings) -> BoxFuture<'_, Result<(), String>>;
    fn cancel_all(&self) -> BoxFuture<'_, Result<(), String>>;
}

pub trait PlayerApi: Send + Sync {
    fn load(&self, source: MediaSource) -> BoxFuture<'_, Result<(), String>>;
    fn play(&self) -> BoxFuture<'_, Result<(), String>>;
    fn pause(&self) -> BoxFuture<'_, Result<(), String>>;
    fn seek(&self, position_secs: f64) -> BoxFuture<'_, Result<(), String>>;
    fn stop(&self) -> BoxFuture<'_, Result<(), String>>;
    fn position_secs(&self) -> Option<f64>;
    fn duration_secs(&self) -> Option<f64>;
    fn last_error(&self) -> Option<String> {
        None
    }
}

pub trait Clock: Send + Sync {
    fn now(&self) -> DateTime<Utc>;
}

#[derive(Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}
