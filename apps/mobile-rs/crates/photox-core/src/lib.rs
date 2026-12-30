//! Pure PhotoX core API protocol: DTOs, paths, constants and error parsing.
//! No I/O and no platform code lives here.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::time::Duration;

pub const DEFAULT_API_BASE_URL: &str = "http://localhost:3000";
pub const SESSION_CHUNK_SIZE_BYTES: u64 = 8 * 1024 * 1024;
pub const SINGLE_UPLOAD_THRESHOLD_BYTES: u64 = SESSION_CHUNK_SIZE_BYTES;
pub const MAX_UPLOAD_SIZE_BYTES: u64 = 4 * 1024 * 1024 * 1024;
pub const REFRESH_SKEW_SECONDS: i64 = 60;
pub const ASSET_PAGE_LIMIT: u64 = 100;
pub const ALBUM_PAGE_LIMIT: u64 = 1000;
pub const ALBUM_ADD_BATCH: usize = 100;
pub const DEDUP_BATCH_LIMIT: usize = 100;

pub const PATH_LOGIN: &str = "/api/v1/auth/login";
pub const PATH_REFRESH: &str = "/api/v1/auth/refresh";
pub const PATH_LOGOUT: &str = "/api/v1/auth/logout";
pub const PATH_FILES: &str = "/api/v1/files";
pub const PATH_FILES_EXISTS: &str = "/api/v1/files/exists";
pub const PATH_UPLOADS: &str = "/api/v1/uploads";
pub const PATH_ASSETS: &str = "/api/v1/assets";
pub const PATH_ALBUMS: &str = "/api/v1/albums";

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AuthUser {
    pub id: String,
    pub email: String,
    pub role: String,
    pub display_name: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthResponse {
    pub access_token: String,
    pub access_token_expires_in: i64,
    pub refresh_token: String,
    pub user: AuthUser,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginRequest<'a> {
    pub email: &'a str,
    pub password: &'a str,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RefreshRequest<'a> {
    pub refresh_token: &'a str,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetThumbnail {
    #[serde(default)]
    pub size: String,
    pub file_id: String,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default)]
    pub bytes: u64,
    #[serde(default)]
    pub created_at: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetDto {
    pub id: String,
    #[serde(default)]
    pub user_id: Option<String>,
    #[serde(default)]
    pub kind: String,
    pub file_id: String,
    #[serde(default)]
    pub uploaded_at: Option<String>,
    #[serde(default)]
    pub taken_at: Option<String>,
    #[serde(default)]
    pub original_name: Option<String>,
    #[serde(default)]
    pub thumbnails: Vec<AssetThumbnail>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetSummary {
    pub id: String,
    pub file_id: String,
}

impl From<AssetDto> for AssetSummary {
    fn from(asset: AssetDto) -> Self {
        Self {
            id: asset.id,
            file_id: asset.file_id,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetListResponse {
    #[serde(default)]
    pub items: Vec<AssetDto>,
    #[serde(default)]
    pub total: u64,
    #[serde(default)]
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileExistsCheckItem<'a> {
    pub checksum_sha256: &'a str,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileExistsCheckRequest<'a> {
    pub items: Vec<FileExistsCheckItem<'a>>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FileExistsCheckHit {
    pub checksum_sha256: String,
    pub exists: bool,
    #[serde(default)]
    pub existing_file_id: Option<String>,
    #[serde(default)]
    pub existing_asset_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileExistsCheckResponse {
    #[serde(default)]
    pub items: Vec<FileExistsCheckHit>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateUploadSessionRequest<'a> {
    pub size_bytes: u64,
    pub original_name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checksum_sha256: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub taken_at: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<&'a str>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateUploadSessionResponse {
    pub upload_id: String,
    pub chunk_size_bytes: u64,
    pub total_parts: u32,
    #[serde(default)]
    pub expires_at: Option<String>,
    #[serde(default)]
    pub status: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadSessionStatusResponse {
    pub status: String,
    pub chunk_size_bytes: u64,
    pub total_parts: u32,
    #[serde(default)]
    pub received_parts: Vec<u32>,
    #[serde(default)]
    pub received_bytes: u64,
    #[serde(default)]
    pub expires_at: Option<String>,
    #[serde(default)]
    pub asset_id: Option<String>,
    #[serde(default)]
    pub file_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadCompleteResponse {
    pub asset: AssetDto,
    #[serde(default)]
    pub deduplicated: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumDto {
    pub id: String,
    #[serde(default)]
    pub user_id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub hidden_from_timeline: bool,
    #[serde(default)]
    pub asset_count: u64,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumListResponse {
    #[serde(default)]
    pub items: Vec<AlbumDto>,
    #[serde(default)]
    pub total: u64,
    #[serde(default)]
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateAlbumRequest<'a> {
    pub name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<&'a str>,
    pub hidden_from_timeline: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddAssetsRequest<'a> {
    pub asset_ids: &'a [String],
}

#[derive(Debug, Clone)]
pub struct ApiError {
    pub status_code: Option<u16>,
    pub code: Option<String>,
    pub message: String,
    pub retry_after: Option<Duration>,
    pub received_parts: Option<Vec<u32>>,
    pub existing_asset_id: Option<String>,
    pub existing_file_id: Option<String>,
}

impl ApiError {
    pub fn new(status_code: Option<u16>, message: impl Into<String>) -> Self {
        Self {
            status_code,
            code: None,
            message: message.into(),
            retry_after: None,
            received_parts: None,
            existing_asset_id: None,
            existing_file_id: None,
        }
    }

    pub fn network(message: impl Into<String>) -> Self {
        Self::new(None, message)
    }

    pub fn with_code(mut self, code: impl Into<String>) -> Self {
        self.code = Some(code.into());
        self
    }

    pub fn is_auth_error(&self) -> bool {
        self.status_code == Some(401) || self.code.as_deref() == Some("AUTH_REQUIRED")
    }

    pub fn is_retryable(&self) -> bool {
        matches!(self.status_code, None | Some(408 | 429) | Some(500..=599))
    }

    pub fn is_parts_missing(&self) -> bool {
        self.status_code == Some(409)
            && (self.code.as_deref() == Some("PARTS_MISSING") || self.received_parts.is_some())
    }

    pub fn is_session_gone(&self) -> bool {
        matches!(self.status_code, Some(404 | 410))
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.status_code, &self.code) {
            (Some(status), Some(code)) => {
                write!(f, "ApiError ({status}) [{code}]: {}", self.message)
            }
            (Some(status), None) => write!(f, "ApiError ({status}): {}", self.message),
            (None, Some(code)) => write!(f, "ApiError [{code}]: {}", self.message),
            (None, None) => write!(f, "ApiError: {}", self.message),
        }
    }
}

impl std::error::Error for ApiError {}

/// Parse the core error envelope. `fallback_message` is used for non-JSON bodies.
pub fn parse_api_error(
    status: u16,
    body: &str,
    retry_after_header: Option<Duration>,
    fallback_message: Option<&str>,
) -> ApiError {
    let parsed: Option<serde_json::Value> = serde_json::from_str(body).ok();
    let mut error = ApiError::new(Some(status), "");

    if let Some(value) = parsed.as_ref().and_then(serde_json::Value::as_object) {
        if let Some(code) = value.get("code").and_then(serde_json::Value::as_str) {
            error.code = Some(code.to_string());
        }
        if let Some(message) = value.get("message") {
            if let Some(text) = message.as_str() {
                error.message = text.to_string();
            } else if let Some(list) = message.as_array() {
                error.message = list
                    .iter()
                    .filter_map(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join("; ");
            }
        }
        if let Some(secs) = value
            .get("retryAfterSec")
            .and_then(serde_json::Value::as_u64)
        {
            error.retry_after = Some(Duration::from_secs(secs));
        }
        if let Some(parts) = value
            .get("receivedParts")
            .and_then(serde_json::Value::as_array)
        {
            let indices = parts
                .iter()
                .filter_map(serde_json::Value::as_u64)
                .filter_map(|v| u32::try_from(v).ok())
                .collect();
            error.received_parts = Some(indices);
        }
        error.existing_asset_id = value
            .get("existingAssetId")
            .and_then(serde_json::Value::as_str)
            .map(str::to_string);
        error.existing_file_id = value
            .get("existingFileId")
            .and_then(serde_json::Value::as_str)
            .map(str::to_string);
        if let Some(body_status) = value
            .get("statusCode")
            .and_then(serde_json::Value::as_u64)
            .and_then(|v| u16::try_from(v).ok())
        {
            error.status_code = Some(body_status);
        }
    }

    if error.message.is_empty() {
        error.message = fallback_message
            .or_else(|| body.trim().is_empty().then_some(None).flatten())
            .unwrap_or("Request failed")
            .to_string();
    }
    if retry_after_header.is_some() {
        error.retry_after = retry_after_header;
    }
    error
}

/// Trim and validate an http(s) server base URL, removing trailing slashes.
pub fn normalize_server_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed = url::Url::parse(trimmed).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return None;
    }
    Some(trimmed.trim_end_matches('/').to_string())
}

pub fn insecure_server_warning(raw: &str) -> Option<&'static str> {
    let normalized = normalize_server_url(raw)?;
    if normalized.starts_with("http://") {
        Some(
            "Not encrypted: anyone on this network can read your password. Use \
             https:// outside your home network.",
        )
    } else {
        None
    }
}

pub fn api_url(base: &str, path: &str) -> String {
    format!(
        "{}/{}",
        base.trim_end_matches('/'),
        path.trim_start_matches('/')
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_server_urls() {
        assert_eq!(
            normalize_server_url("  http://192.168.1.4:3000// "),
            Some("http://192.168.1.4:3000".into())
        );
        assert_eq!(
            normalize_server_url("https://photos.example/"),
            Some("https://photos.example".into())
        );
        assert_eq!(normalize_server_url("ftp://example"), None);
        assert_eq!(normalize_server_url("not a url"), None);
        assert_eq!(normalize_server_url(""), None);
    }

    #[test]
    fn warns_only_for_plain_http() {
        assert!(insecure_server_warning("http://localhost:3000").is_some());
        assert!(insecure_server_warning("https://example.com").is_none());
        assert!(insecure_server_warning("bad").is_none());
    }

    #[test]
    fn parses_error_envelopes() {
        let error = parse_api_error(
            409,
            r#"{"statusCode":409,"code":"PARTS_MISSING","message":"Upload is missing parts","receivedParts":[1,3]}"#,
            None,
            None,
        );
        assert_eq!(error.code.as_deref(), Some("PARTS_MISSING"));
        assert_eq!(error.received_parts, Some(vec![1, 3]));
        assert!(error.is_parts_missing());

        let error = parse_api_error(
            401,
            r#"{"statusCode":401,"code":"UNAUTHENTICATED","message":["bad","token"]}"#,
            Some(Duration::from_secs(7)),
            None,
        );
        assert_eq!(error.message, "bad; token");
        assert!(error.is_auth_error());
        assert_eq!(error.retry_after, Some(Duration::from_secs(7)));

        let error = parse_api_error(500, "oops", None, Some("Server failed"));
        assert_eq!(error.message, "Server failed");
        assert!(error.is_retryable());
    }

    #[test]
    fn parses_wire_shapes() {
        let auth: AuthResponse = serde_json::from_str(
            r#"{"accessToken":"a","accessTokenExpiresIn":1800,"refreshToken":"r","user":{"id":"u","email":"e","role":"user","displayName":"n","createdAt":"c","updatedAt":"u"}}"#,
        )
        .unwrap();
        assert_eq!(auth.access_token, "a");
        let complete: UploadCompleteResponse =
            serde_json::from_str(r#"{"asset":{"id":"a","fileId":"f"},"deduplicated":true}"#)
                .unwrap();
        assert_eq!(complete.asset.id, "a");
        assert!(complete.deduplicated);
    }
}
