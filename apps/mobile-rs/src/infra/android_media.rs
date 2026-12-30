use std::path::PathBuf;

use chrono::{DateTime, Utc};

use crate::model::{AssetCandidate, MediaFolder, MediaKind, MediaSource, PhotoPermission};
use crate::ports::{BoxFuture, MediaLibrary};

pub struct AndroidMediaLibrary;

impl AndroidMediaLibrary {
    pub fn new() -> Self {
        Self
    }
}

impl Default for AndroidMediaLibrary {
    fn default() -> Self {
        Self::new()
    }
}

async fn call(request: &'static str, args: [String; 4]) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        photox_ffi::android::dispatch(
            request,
            [
                args[0].as_str(),
                args[1].as_str(),
                args[2].as_str(),
                args[3].as_str(),
            ],
        )
    })
    .await
    .map_err(|e| format!("android helper task: {e}"))?
}

fn millis_to_datetime(value: Option<&serde_json::Value>) -> Option<DateTime<Utc>> {
    let millis = value?.as_i64()?;
    if millis <= 0 {
        return None;
    }
    DateTime::from_timestamp_millis(millis)
}

fn parse_candidates(raw: &str) -> Result<Vec<AssetCandidate>, String> {
    let value: serde_json::Value =
        serde_json::from_str(raw).map_err(|e| format!("media JSON: {e}"))?;
    let array = value
        .as_array()
        .ok_or_else(|| "media response is not an array".to_string())?;
    let mut out = Vec::with_capacity(array.len());
    for item in array {
        let local_id = item
            .get("localId")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "candidate missing localId".to_string())?
            .to_string();
        let kind = match item.get("kind").and_then(|v| v.as_str()) {
            Some("video") => MediaKind::Video,
            _ => MediaKind::Photo,
        };
        out.push(AssetCandidate {
            local_id,
            platform: "android".into(),
            kind,
            file_name: item
                .get("fileName")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            mime_type: item
                .get("mimeType")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            size_bytes: item.get("sizeBytes").and_then(|v| v.as_u64()).unwrap_or(0),
            taken_at: millis_to_datetime(item.get("takenAt")),
            modified_at: millis_to_datetime(item.get("modifiedAt")),
            folder_id: item
                .get("folderId")
                .and_then(|v| v.as_str())
                .map(str::to_string),
        });
    }
    Ok(out)
}

fn parse_folders(raw: &str) -> Result<Vec<MediaFolder>, String> {
    let value: serde_json::Value =
        serde_json::from_str(raw).map_err(|e| format!("folders JSON: {e}"))?;
    let array = value
        .as_array()
        .ok_or_else(|| "folders response is not an array".to_string())?;
    let mut out = Vec::with_capacity(array.len());
    for item in array {
        let Some(id) = item.get("id").and_then(|v| v.as_str()) else {
            continue;
        };
        out.push(MediaFolder {
            id: id.to_string(),
            name: item
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("Album")
                .to_string(),
            asset_count: item.get("assetCount").and_then(|v| v.as_u64()).unwrap_or(0),
            is_camera: item
                .get("isCamera")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
        });
    }
    Ok(out)
}

fn parse_permission(raw: &str) -> PhotoPermission {
    match raw.trim() {
        "authorized" => PhotoPermission::Authorized,
        "limited" => PhotoPermission::Limited,
        "denied" => PhotoPermission::Denied,
        "restricted" => PhotoPermission::Restricted,
        _ => PhotoPermission::NotDetermined,
    }
}

impl MediaLibrary for AndroidMediaLibrary {
    fn ensure_permission(&self) -> BoxFuture<'_, PhotoPermission> {
        Box::pin(async {
            let status = call(
                "permissionStatus",
                ["".into(), "".into(), "".into(), "".into()],
            )
            .await
            .unwrap_or_default();
            let permission = parse_permission(&status);
            if permission.can_read() {
                return permission;
            }
            match call(
                "requestPermissions",
                ["".into(), "".into(), "".into(), "".into()],
            )
            .await
            {
                Ok(_) => {
                    let after = call(
                        "permissionStatus",
                        ["".into(), "".into(), "".into(), "".into()],
                    )
                    .await
                    .unwrap_or_default();
                    parse_permission(&after)
                }
                Err(error) => {
                    log::warn!("requestPermissions failed: {error}");
                    permission
                }
            }
        })
    }

    fn folders(&self) -> BoxFuture<'_, Result<Vec<MediaFolder>, String>> {
        Box::pin(async {
            let raw = call("folders", ["".into(), "".into(), "".into(), "".into()]).await?;
            parse_folders(&raw)
        })
    }

    fn page<'a>(
        &'a self,
        offset: u64,
        limit: u64,
        folder_id: Option<&'a str>,
    ) -> BoxFuture<'a, Result<Vec<AssetCandidate>, String>> {
        Box::pin(async move {
            let raw = call(
                "page",
                [
                    folder_id.unwrap_or("").to_string(),
                    offset.to_string(),
                    limit.to_string(),
                    String::new(),
                ],
            )
            .await?;
            parse_candidates(&raw)
        })
    }

    fn library_count<'a>(
        &'a self,
        folder_id: Option<&'a str>,
    ) -> BoxFuture<'a, Result<u64, String>> {
        Box::pin(async move {
            let raw = call(
                "count",
                [
                    folder_id.unwrap_or("").to_string(),
                    String::new(),
                    String::new(),
                    String::new(),
                ],
            )
            .await?;
            raw.trim()
                .parse::<u64>()
                .map_err(|e| format!("count response: {e}"))
        })
    }

    fn scan_new<'a>(
        &'a self,
        since: Option<DateTime<Utc>>,
        folder_ids: Option<Vec<String>>,
    ) -> BoxFuture<'a, Result<Vec<AssetCandidate>, String>> {
        Box::pin(async move {
            let folders = folder_ids.unwrap_or_default().join(",");
            let since_millis = since
                .map(|dt| dt.timestamp_millis().to_string())
                .unwrap_or_else(|| "-1".to_string());
            let raw = call(
                "scanNew",
                [folders, since_millis, String::new(), String::new()],
            )
            .await?;
            parse_candidates(&raw)
        })
    }

    fn file_for<'a>(&'a self, local_id: &'a str) -> BoxFuture<'a, Result<Option<PathBuf>, String>> {
        Box::pin(async move {
            let raw = call(
                "fileFor",
                [
                    local_id.to_string(),
                    String::new(),
                    String::new(),
                    String::new(),
                ],
            )
            .await?;
            if raw.trim().is_empty() {
                Ok(None)
            } else {
                Ok(Some(PathBuf::from(raw)))
            }
        })
    }

    fn thumbnail_for<'a>(
        &'a self,
        local_id: &'a str,
        size: u32,
    ) -> BoxFuture<'a, Result<Option<Vec<u8>>, String>> {
        Box::pin(async move {
            let raw = call(
                "thumbnailFor",
                [
                    local_id.to_string(),
                    size.to_string(),
                    String::new(),
                    String::new(),
                ],
            )
            .await?;
            if raw.trim().is_empty() {
                return Ok(None);
            }
            match tokio::fs::read(&raw).await {
                Ok(bytes) => Ok(Some(bytes)),
                Err(_) => Ok(None),
            }
        })
    }

    fn playable_video<'a>(
        &'a self,
        local_id: &'a str,
    ) -> BoxFuture<'a, Result<Option<MediaSource>, String>> {
        Box::pin(async move {
            let raw = call(
                "playableUri",
                [
                    local_id.to_string(),
                    String::new(),
                    String::new(),
                    String::new(),
                ],
            )
            .await?;
            if raw.trim().is_empty() {
                Ok(None)
            } else {
                Ok(Some(MediaSource {
                    uri: raw,
                    mime_type: Some("video/*".into()),
                }))
            }
        })
    }
}
