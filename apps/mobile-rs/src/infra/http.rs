use std::path::Path;
use std::sync::RwLock;
use std::time::Duration;

use chrono::{DateTime, Utc};
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, RETRY_AFTER};
use reqwest::multipart::{Form, Part};
use reqwest::{Client, Method, Response, StatusCode};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::model::AuthTokens;
use crate::ports::{Api, BoxFuture};
use photox_core::{
    AddAssetsRequest, AlbumDto, AlbumListResponse, ApiError, AssetDto, AssetListResponse,
    AssetSummary, AuthResponse, CreateAlbumRequest, CreateUploadSessionRequest,
    CreateUploadSessionResponse, FileExistsCheckHit, FileExistsCheckItem, FileExistsCheckRequest,
    FileExistsCheckResponse, LoginRequest, PATH_ALBUMS, PATH_ASSETS, PATH_FILES, PATH_FILES_EXISTS,
    PATH_LOGIN, PATH_LOGOUT, PATH_REFRESH, PATH_UPLOADS, RefreshRequest, UploadCompleteResponse,
    UploadSessionStatusResponse, api_url, parse_api_error,
};

pub struct ReqwestApi {
    client: Client,
    base_url: RwLock<String>,
}

impl ReqwestApi {
    pub fn new(base_url: impl Into<String>) -> Result<Self, String> {
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(600))
            .build()
            .map_err(|e| format!("build http client: {e}"))?;
        Ok(Self {
            client,
            base_url: RwLock::new(base_url.into().trim_end_matches('/').to_string()),
        })
    }

    fn url(&self, path: &str) -> String {
        let base = self
            .base_url
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        api_url(&base, path)
    }

    fn auth_header(&self, token: Option<&str>) -> Option<String> {
        token.map(|t| format!("Bearer {t}"))
    }

    async fn send(
        &self,
        method: Method,
        path: &str,
        token: Option<&str>,
        body: Option<reqwest::Body>,
        content_type: Option<&str>,
    ) -> Result<Response, ApiError> {
        let mut request = self.client.request(method, self.url(path));
        if let Some(auth) = self.auth_header(token) {
            request = request.header(AUTHORIZATION, auth);
        }
        if let Some(content_type) = content_type {
            request = request.header(CONTENT_TYPE, content_type);
        }
        if let Some(body) = body {
            request = request.body(body);
        }
        request.send().await.map_err(map_reqwest_error)
    }

    async fn send_json(
        &self,
        method: Method,
        path: &str,
        token: Option<&str>,
        body: Option<&impl Serialize>,
    ) -> Result<Response, ApiError> {
        let mut request = self.client.request(method, self.url(path));
        if let Some(auth) = self.auth_header(token) {
            request = request.header(AUTHORIZATION, auth);
        }
        if let Some(body) = body {
            request = request.json(body);
        }
        request.send().await.map_err(map_reqwest_error)
    }

    async fn parse_ok<T: DeserializeOwned>(&self, response: Response) -> Result<T, ApiError> {
        let status = response.status();
        let retry_after = parse_retry_after(&response);
        let bytes = response.bytes().await.map_err(map_reqwest_error)?;
        if !status.is_success() {
            let text = String::from_utf8_lossy(&bytes);
            return Err(api_error_from_response_with_retry(
                status,
                retry_after,
                &text,
            ));
        }
        serde_json::from_slice(&bytes).map_err(|e| {
            ApiError::new(
                Some(status.as_u16()),
                format!("Unexpected response shape: {e}"),
            )
        })
    }

    async fn check_ok(&self, response: Response) -> Result<(), ApiError> {
        let status = response.status();
        let retry_after = parse_retry_after(&response);
        let bytes = response.bytes().await.map_err(map_reqwest_error)?;
        if status.is_success() {
            return Ok(());
        }
        let text = String::from_utf8_lossy(&bytes);
        Err(api_error_from_response_with_retry(
            status,
            retry_after,
            &text,
        ))
    }
}

fn valid_mime(mime: &str) -> bool {
    mime.len() <= 127
        && !mime.chars().any(char::is_whitespace)
        && mime
            .split_once('/')
            .is_some_and(|(kind, sub)| !kind.is_empty() && !sub.is_empty())
}

fn map_reqwest_error(error: reqwest::Error) -> ApiError {
    if error.is_timeout() {
        ApiError::network("The server timed out")
    } else if error.is_connect() {
        ApiError::network("Could not reach the server")
    } else {
        ApiError::network(error.to_string())
    }
}

fn parse_retry_after(response: &Response) -> Option<Duration> {
    let raw = response.headers().get(RETRY_AFTER)?.to_str().ok()?.trim();
    if let Ok(secs) = raw.parse::<i64>() {
        return Some(Duration::from_secs(secs.max(0) as u64));
    }
    if let Ok(date) = DateTime::parse_from_rfc2822(raw) {
        let delta = date.with_timezone(&Utc) - Utc::now();
        let secs = delta.num_seconds().max(0) as u64;
        return Some(Duration::from_secs(secs));
    }
    None
}

fn api_error_from_response_with_retry(
    status: StatusCode,
    retry_after: Option<Duration>,
    body: &str,
) -> ApiError {
    parse_api_error(status.as_u16(), body, retry_after, None)
}

impl Api for ReqwestApi {
    fn set_base_url(&self, base_url: String) {
        *self.base_url.write().unwrap_or_else(|e| e.into_inner()) =
            base_url.trim_end_matches('/').to_string();
    }

    fn base_url(&self) -> String {
        self.base_url
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn sign_in<'a>(
        &'a self,
        email: &'a str,
        password: &'a str,
    ) -> BoxFuture<'a, Result<AuthResponse, ApiError>> {
        Box::pin(async move {
            let response = self
                .send_json(
                    Method::POST,
                    PATH_LOGIN,
                    None,
                    Some(&LoginRequest { email, password }),
                )
                .await?;
            self.parse_ok(response).await
        })
    }

    fn refresh<'a>(
        &'a self,
        refresh_token: &'a str,
    ) -> BoxFuture<'a, Result<AuthResponse, ApiError>> {
        Box::pin(async move {
            let response = self
                .send_json(
                    Method::POST,
                    PATH_REFRESH,
                    None,
                    Some(&RefreshRequest { refresh_token }),
                )
                .await?;
            self.parse_ok(response).await
        })
    }

    fn logout<'a>(&'a self, refresh_token: &'a str) -> BoxFuture<'a, Result<(), ApiError>> {
        Box::pin(async move {
            let response = self
                .send_json(
                    Method::POST,
                    PATH_LOGOUT,
                    None,
                    Some(&RefreshRequest { refresh_token }),
                )
                .await?;
            self.check_ok(response).await
        })
    }

    fn upload_exists<'a>(
        &'a self,
        access_token: &'a str,
        checksums: &'a [String],
    ) -> BoxFuture<'a, Result<Vec<FileExistsCheckHit>, ApiError>> {
        Box::pin(async move {
            if checksums.len() > photox_core::DEDUP_BATCH_LIMIT {
                return Err(ApiError::new(
                    None,
                    "The core API accepts at most 100 checksums per request",
                ));
            }
            let items: Vec<FileExistsCheckItem<'_>> = checksums
                .iter()
                .map(|checksum| FileExistsCheckItem {
                    checksum_sha256: checksum.as_str(),
                })
                .collect();
            let response = self
                .send_json(
                    Method::POST,
                    PATH_FILES_EXISTS,
                    Some(access_token),
                    Some(&FileExistsCheckRequest { items }),
                )
                .await?;
            let parsed: FileExistsCheckResponse = self.parse_ok(response).await?;
            Ok(parsed.items)
        })
    }

    fn upload_file<'a>(
        &'a self,
        access_token: &'a str,
        path: &'a Path,
        original_name: &'a str,
        mime_type: Option<&'a str>,
        taken_at: Option<DateTime<Utc>>,
    ) -> BoxFuture<'a, Result<AssetSummary, ApiError>> {
        Box::pin(async move {
            let bytes = tokio::fs::read(path)
                .await
                .map_err(|e| ApiError::new(None, format!("Could not read upload file: {e}")))?;
            let part = Part::bytes(bytes).file_name(original_name.to_string());
            let part = if let Some(mime) = mime_type.filter(|m| valid_mime(m)) {
                part.mime_str(mime).expect("validated MIME type must parse")
            } else {
                part
            };
            let mut form = Form::new().part("file", part);
            if let Some(taken_at) = taken_at {
                form = form.text(
                    "takenAt",
                    taken_at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
                );
            }
            let url = self.url(PATH_FILES);
            let mut request = self.client.post(url).multipart(form);
            if let Some(auth) = self.auth_header(Some(access_token)) {
                request = request.header(AUTHORIZATION, auth);
            }
            let response = request.send().await.map_err(map_reqwest_error)?;
            let status = response.status();
            let retry_after = parse_retry_after(&response);
            let body = response.bytes().await.map_err(map_reqwest_error)?;
            if !status.is_success() {
                let text = String::from_utf8_lossy(&body);
                return Err(api_error_from_response_with_retry(
                    status,
                    retry_after,
                    &text,
                ));
            }
            let asset: AssetDto = serde_json::from_slice(&body).map_err(|e| {
                ApiError::new(
                    Some(status.as_u16()),
                    format!("POST /api/v1/files response has an unexpected shape: {e}"),
                )
            })?;
            Ok(asset.into())
        })
    }

    fn create_session<'a>(
        &'a self,
        access_token: &'a str,
        request: CreateUploadSessionRequest<'a>,
    ) -> BoxFuture<'a, Result<CreateUploadSessionResponse, ApiError>> {
        Box::pin(async move {
            let response = self
                .send_json(
                    Method::POST,
                    PATH_UPLOADS,
                    Some(access_token),
                    Some(&request),
                )
                .await?;
            self.parse_ok(response).await
        })
    }

    fn session_status<'a>(
        &'a self,
        access_token: &'a str,
        upload_id: &'a str,
    ) -> BoxFuture<'a, Result<UploadSessionStatusResponse, ApiError>> {
        Box::pin(async move {
            let path = format!("{PATH_UPLOADS}/{upload_id}");
            let response = self
                .send_json(
                    Method::GET,
                    &path,
                    Some(access_token),
                    None::<&serde_json::Value>,
                )
                .await?;
            self.parse_ok(response).await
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
            let path = format!("{PATH_UPLOADS}/{upload_id}/parts/{part_index}");
            let url = self.url(&path);
            let mut request = self
                .client
                .put(url)
                .header(CONTENT_TYPE, "application/octet-stream")
                .header("X-Part-Sha256", sha256_hex)
                .body(bytes.to_vec());
            if let Some(auth) = self.auth_header(Some(access_token)) {
                request = request.header(AUTHORIZATION, auth);
            }
            let response = request.send().await.map_err(map_reqwest_error)?;
            let status = response.status();
            let retry_after = parse_retry_after(&response);
            let body = response.bytes().await.map_err(map_reqwest_error)?;
            if status.is_success() {
                return Ok(());
            }
            let text = String::from_utf8_lossy(&body);
            Err(api_error_from_response_with_retry(
                status,
                retry_after,
                &text,
            ))
        })
    }

    fn complete_session<'a>(
        &'a self,
        access_token: &'a str,
        upload_id: &'a str,
    ) -> BoxFuture<'a, Result<UploadCompleteResponse, ApiError>> {
        Box::pin(async move {
            let path = format!("{PATH_UPLOADS}/{upload_id}/complete");
            let response = self
                .send_json(
                    Method::POST,
                    &path,
                    Some(access_token),
                    None::<&serde_json::Value>,
                )
                .await?;
            self.parse_ok(response).await
        })
    }

    fn abort_session<'a>(
        &'a self,
        access_token: &'a str,
        upload_id: &'a str,
    ) -> BoxFuture<'a, Result<(), ApiError>> {
        Box::pin(async move {
            let path = format!("{PATH_UPLOADS}/{upload_id}");
            let response = self
                .send(Method::DELETE, &path, Some(access_token), None, None)
                .await?;
            self.check_ok(response).await
        })
    }

    fn list_assets<'a>(
        &'a self,
        access_token: &'a str,
        offset: u64,
        limit: u64,
    ) -> BoxFuture<'a, Result<AssetListResponse, ApiError>> {
        Box::pin(async move {
            let path = format!("{PATH_ASSETS}?limit={limit}&offset={offset}");
            let response = self
                .send_json(
                    Method::GET,
                    &path,
                    Some(access_token),
                    None::<&serde_json::Value>,
                )
                .await?;
            self.parse_ok(response).await
        })
    }

    fn file_bytes<'a>(
        &'a self,
        access_token: &'a str,
        file_id: &'a str,
    ) -> BoxFuture<'a, Result<Vec<u8>, ApiError>> {
        Box::pin(async move {
            let path = format!("{PATH_FILES}/{file_id}/stream");
            let response = self
                .send(Method::GET, &path, Some(access_token), None, None)
                .await?;
            let status = response.status();
            let retry_after = parse_retry_after(&response);
            let bytes = response.bytes().await.map_err(map_reqwest_error)?;
            if status.is_success() {
                return Ok(bytes.to_vec());
            }
            let text = String::from_utf8_lossy(&bytes);
            Err(api_error_from_response_with_retry(
                status,
                retry_after,
                &text,
            ))
        })
    }

    fn list_albums<'a>(
        &'a self,
        access_token: &'a str,
    ) -> BoxFuture<'a, Result<Vec<AlbumDto>, ApiError>> {
        Box::pin(async move {
            let path = format!(
                "{PATH_ALBUMS}?limit={}&offset=0",
                photox_core::ALBUM_PAGE_LIMIT
            );
            let response = self
                .send_json(
                    Method::GET,
                    &path,
                    Some(access_token),
                    None::<&serde_json::Value>,
                )
                .await?;
            let parsed: AlbumListResponse = self.parse_ok(response).await?;
            Ok(parsed.items)
        })
    }

    fn create_album<'a>(
        &'a self,
        access_token: &'a str,
        request: CreateAlbumRequest<'a>,
    ) -> BoxFuture<'a, Result<AlbumDto, ApiError>> {
        Box::pin(async move {
            let response = self
                .send_json(
                    Method::POST,
                    PATH_ALBUMS,
                    Some(access_token),
                    Some(&request),
                )
                .await?;
            self.parse_ok(response).await
        })
    }

    fn album_exists<'a>(
        &'a self,
        access_token: &'a str,
        album_id: &'a str,
    ) -> BoxFuture<'a, Result<bool, ApiError>> {
        Box::pin(async move {
            let path = format!("{PATH_ALBUMS}/{album_id}");
            let response = self
                .send_json(
                    Method::GET,
                    &path,
                    Some(access_token),
                    None::<&serde_json::Value>,
                )
                .await?;
            if response.status() == StatusCode::NOT_FOUND {
                return Ok(false);
            }
            self.parse_ok::<AlbumDto>(response).await.map(|_| true)
        })
    }

    fn add_album_assets<'a>(
        &'a self,
        access_token: &'a str,
        album_id: &'a str,
        request: AddAssetsRequest<'a>,
    ) -> BoxFuture<'a, Result<(), ApiError>> {
        Box::pin(async move {
            let path = format!("{PATH_ALBUMS}/{album_id}/assets");
            let response = self
                .send_json(Method::POST, &path, Some(access_token), Some(&request))
                .await?;
            self.check_ok(response).await
        })
    }
}

/// Helper for auth callers in the app layer to convert a raw response into
/// stored tokens (kept here so all wire-shape parsing stays in `infra`).
pub fn tokens_from_auth_response(response: AuthResponse, now: DateTime<Utc>) -> AuthTokens {
    AuthTokens::from_response(response, now)
}
