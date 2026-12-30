use std::collections::BTreeMap;

use chrono::{DateTime, Local, Utc};

use crate::core::AssetDto;
use crate::{
    AppSettings, AssetCandidate, MediaFilter, MediaFolder, MediaKind, PhotoPermission, UploadState,
};

#[derive(Debug, Clone)]
pub struct ServerAsset {
    pub id: String,
    pub kind: MediaKind,
    pub uploaded_at: Option<DateTime<Utc>>,
    pub taken_at: Option<DateTime<Utc>>,
    pub thumbnail_file_id: Option<String>,
    pub title: Option<String>,
}

impl ServerAsset {
    pub fn from_dto(dto: AssetDto) -> Self {
        let kind = MediaKind::from_wire(&dto.kind).unwrap_or(MediaKind::Photo);
        let thumbnails = dto.thumbnails;
        let preferred = if kind == MediaKind::Video { "lg" } else { "xl" };
        let thumbnail_file_id = thumbnails
            .iter()
            .find(|t| t.size == preferred)
            .or_else(|| thumbnails.first())
            .map(|t| t.file_id.clone());
        Self {
            id: dto.id,
            kind,
            uploaded_at: parse_iso(dto.uploaded_at.as_deref()),
            taken_at: parse_iso(dto.taken_at.as_deref()),
            thumbnail_file_id,
            title: dto.original_name,
        }
    }

    pub fn is_video(&self) -> bool {
        self.kind == MediaKind::Video
    }

    pub fn date(&self) -> Option<DateTime<Utc>> {
        self.taken_at.or(self.uploaded_at)
    }

    pub fn local_date(&self) -> Option<DateTime<Local>> {
        self.date().map(|d| d.with_timezone(&Local))
    }
}

fn parse_iso(raw: Option<&str>) -> Option<DateTime<Utc>> {
    let raw = raw?.trim();
    if raw.is_empty() {
        return None;
    }
    DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|dt| dt.with_timezone(&Utc))
}

#[derive(Debug, Clone)]
pub struct ServerAssetPage {
    pub items: Vec<ServerAsset>,
    pub total: u64,
}

impl From<crate::core::AssetListResponse> for ServerAssetPage {
    fn from(page: crate::core::AssetListResponse) -> Self {
        let total = page.total;
        Self {
            items: page.items.into_iter().map(ServerAsset::from_dto).collect(),
            total,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ServerAlbum {
    pub id: String,
    pub name: String,
    pub asset_count: u64,
    pub hidden_from_timeline: bool,
}

impl From<crate::core::AlbumDto> for ServerAlbum {
    fn from(album: crate::core::AlbumDto) -> Self {
        Self {
            id: album.id,
            name: album.name,
            asset_count: album.asset_count,
            hidden_from_timeline: album.hidden_from_timeline,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupStatus {
    BackedUp,
    Uploading,
    Queued,
    Failed,
    Excluded,
    Unknown,
}

#[derive(Debug, Clone)]
pub struct BackupDetail {
    pub status: BackupStatus,
    pub error: Option<String>,
}

pub fn resolve_backup_status(
    state: Option<UploadState>,
    asset: &AssetCandidate,
    settings: &AppSettings,
    filter: MediaFilter,
) -> BackupStatus {
    match state {
        None => {
            if filter.is_supported(asset, settings.include_videos) {
                BackupStatus::Unknown
            } else {
                BackupStatus::Excluded
            }
        }
        Some(UploadState::Uploaded | UploadState::Duplicate) => BackupStatus::BackedUp,
        Some(
            UploadState::Hashing
            | UploadState::Creating
            | UploadState::Uploading
            | UploadState::Completing,
        ) => BackupStatus::Uploading,
        Some(UploadState::Discovered | UploadState::Pending | UploadState::FailedRetryable) => {
            BackupStatus::Queued
        }
        Some(UploadState::FailedPermanent | UploadState::SkippedQuota) => BackupStatus::Failed,
        Some(UploadState::Excluded) => BackupStatus::Excluded,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provenance {
    Both,
    DeviceOnly,
    OnlineOnly,
}

#[derive(Debug, Clone)]
pub struct LibraryItem {
    pub provenance: Provenance,
    pub device: Option<AssetCandidate>,
    pub server: Option<ServerAsset>,
}

impl LibraryItem {
    pub fn device_only(device: AssetCandidate) -> Self {
        Self {
            provenance: Provenance::DeviceOnly,
            device: Some(device),
            server: None,
        }
    }

    pub fn backed_up(device: AssetCandidate, server: Option<ServerAsset>) -> Self {
        Self {
            provenance: Provenance::Both,
            device: Some(device),
            server,
        }
    }

    pub fn online_only(server: ServerAsset) -> Self {
        Self {
            provenance: Provenance::OnlineOnly,
            device: None,
            server: Some(server),
        }
    }

    pub fn date(&self) -> Option<DateTime<Utc>> {
        if let Some(device) = &self.device {
            device.taken_at.or(device.modified_at)
        } else {
            self.server.as_ref().and_then(ServerAsset::date)
        }
    }

    pub fn key(&self) -> String {
        match (&self.device, &self.server) {
            (Some(device), _) => device.local_id.clone(),
            (None, Some(server)) => format!("server:{}", server.id),
            (None, None) => String::new(),
        }
    }

    pub fn title(&self) -> String {
        self.device
            .as_ref()
            .map(|d| d.file_name.clone())
            .or_else(|| self.server.as_ref().and_then(|s| s.title.clone()))
            .unwrap_or_else(|| "Photo".to_string())
    }

    pub fn is_video(&self) -> bool {
        if let Some(device) = &self.device {
            device.kind == MediaKind::Video
        } else {
            self.server.as_ref().is_some_and(ServerAsset::is_video)
        }
    }
}

/// Merges device and server rows into one newest-first timeline.
pub fn merge_library_items(items: Vec<LibraryItem>) -> Vec<LibraryItem> {
    let mut sorted = items;
    sorted.sort_by(|a, b| match (a.date(), b.date()) {
        (None, None) => a.key().cmp(&b.key()),
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (Some(_), None) => std::cmp::Ordering::Less,
        (Some(left), Some(right)) => {
            let by_date = right.cmp(&left);
            if by_date != std::cmp::Ordering::Equal {
                return by_date;
            }
            match (a.device.is_some(), b.device.is_some()) {
                (true, false) => std::cmp::Ordering::Less,
                (false, true) => std::cmp::Ordering::Greater,
                _ => a.key().cmp(&b.key()),
            }
        }
    });
    sorted
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AlbumScope {
    pub all: bool,
    pub uses_default: bool,
}

impl AlbumScope {
    pub fn of(settings: &AppSettings) -> Self {
        Self {
            all: settings.upload_all_folders,
            uses_default: !settings.upload_all_folders && settings.upload_folder_ids.is_empty(),
        }
    }

    pub fn is_partial(&self, settings: &AppSettings) -> bool {
        !self.all && !settings.upload_folder_ids.is_empty()
    }

    pub fn includes(&self, settings: &AppSettings, folder: &MediaFolder) -> bool {
        if self.all {
            return true;
        }
        if settings.upload_folder_ids.iter().any(|id| id == &folder.id) {
            return true;
        }
        self.uses_default && folder.is_camera
    }
}

pub fn album_scope_label(settings: &AppSettings) -> String {
    if settings.upload_all_folders {
        return "All albums".to_string();
    }
    if settings.upload_folder_ids.len() > 1 {
        format!("{} albums", settings.upload_folder_ids.len())
    } else {
        "Camera album".to_string()
    }
}

pub fn with_album_in_scope(
    current: &AppSettings,
    album: &MediaFolder,
    include: bool,
    folders: &[MediaFolder],
) -> AppSettings {
    let mut next = current.clone();
    if include {
        if current.upload_all_folders {
            return next;
        }
        if current.upload_folder_ids.is_empty() {
            if album.is_camera {
                return next;
            }
            let mut ids = Vec::new();
            if let Some(camera) = folders.iter().find(|f| f.is_camera) {
                ids.push(camera.id.clone());
            }
            ids.push(album.id.clone());
            next.upload_folder_ids = ids;
            return next;
        }
        if current.upload_folder_ids.contains(&album.id) {
            return next;
        }
        next.upload_folder_ids.push(album.id.clone());
        return next;
    }

    if current.upload_all_folders {
        let rest: Vec<String> = folders
            .iter()
            .filter(|f| f.id != album.id)
            .map(|f| f.id.clone())
            .collect();
        if rest.is_empty() {
            return next;
        }
        next.upload_all_folders = false;
        next.upload_folder_ids = rest;
        return next;
    }

    if current.upload_folder_ids.is_empty() {
        if !album.is_camera {
            return next;
        }
        let rest: Vec<String> = folders
            .iter()
            .filter(|f| !f.is_camera)
            .map(|f| f.id.clone())
            .collect();
        if rest.is_empty() {
            return next;
        }
        next.upload_folder_ids = rest;
        return next;
    }

    if !current.upload_folder_ids.contains(&album.id) {
        return next;
    }
    let rest: Vec<String> = current
        .upload_folder_ids
        .iter()
        .filter(|id| *id != &album.id)
        .cloned()
        .collect();
    if rest.is_empty() {
        return next;
    }
    next.upload_folder_ids = rest;
    next
}

pub fn only_album_in_scope(
    current: &AppSettings,
    album: &MediaFolder,
    covers_whole_library: bool,
) -> AppSettings {
    let mut next = current.clone();
    if covers_whole_library {
        next.upload_all_folders = true;
        next.upload_folder_ids.clear();
    } else if album.is_camera {
        next.upload_all_folders = false;
        next.upload_folder_ids.clear();
    } else {
        next.upload_all_folders = false;
        next.upload_folder_ids = vec![album.id.clone()];
    }
    next
}

pub fn prune_missing_folders(stored: &[String], live: &[MediaFolder]) -> Vec<String> {
    if stored.is_empty() {
        return Vec::new();
    }
    stored
        .iter()
        .filter(|id| live.iter().any(|f| &f.id == *id))
        .cloned()
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AlbumProgress {
    pub backed_up: u32,
    pub total: u32,
    pub partial: bool,
}

/// Lightweight count-only helpers are tested with this small async-friendly
/// wrapper; the app computes album progress with per-page state lookups.
pub async fn tally_album_progress_with<CountFut, PageFut, StatesFuture, StatesCall>(
    count: impl FnOnce() -> CountFut,
    mut page: impl FnMut(u64, u64) -> PageFut,
    mut states: StatesCall,
    settings: &AppSettings,
    page_size: u64,
    max_assets: u64,
) -> AlbumProgress
where
    CountFut: std::future::Future<Output = u64>,
    PageFut: std::future::Future<Output = Vec<AssetCandidate>>,
    StatesFuture: std::future::Future<Output = BTreeMap<String, UploadState>>,
    StatesCall: FnMut(Vec<String>) -> StatesFuture,
{
    let expected = count().await;
    if expected == 0 {
        return AlbumProgress {
            backed_up: 0,
            total: 0,
            partial: false,
        };
    }
    let cap = expected.min(max_assets);
    let mut backed_up = 0u32;
    let mut total = 0u64;
    let filter = MediaFilter;
    while total < cap {
        let limit = page_size.min(cap - total);
        let batch = page(total, limit).await;
        if batch.is_empty() {
            break;
        }
        let ids: Vec<String> = batch.iter().map(|a| a.local_id.clone()).collect();
        let found = states(ids).await;
        for asset in &batch {
            let state = found.get(&asset.local_id).copied();
            if resolve_backup_status(state, asset, settings, filter) == BackupStatus::BackedUp {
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

pub fn permission_can_read(permission: PhotoPermission) -> bool {
    permission.can_read()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn folder(id: &str, camera: bool) -> MediaFolder {
        MediaFolder {
            id: id.into(),
            name: id.into(),
            asset_count: 0,
            is_camera: camera,
        }
    }

    #[test]
    fn scope_rules_match_flutter() {
        let camera = folder("cam", true);
        let other = folder("other", false);
        let all = vec![camera.clone(), other.clone()];
        let default = AppSettings::default();
        assert!(AlbumScope::of(&default).includes(&default, &camera));
        assert!(!AlbumScope::of(&default).includes(&default, &other));

        let next = with_album_in_scope(&default, &other, true, &all);
        assert_eq!(next.upload_folder_ids, vec!["cam", "other"]);

        let next = with_album_in_scope(&default, &camera, false, &all);
        assert_eq!(next.upload_folder_ids, vec!["other"]);

        let next = with_album_in_scope(
            &AppSettings {
                upload_all_folders: true,
                ..Default::default()
            },
            &camera,
            false,
            &all,
        );
        assert!(!next.upload_all_folders);
        assert_eq!(next.upload_folder_ids, vec!["other"]);

        let next = only_album_in_scope(&default, &camera, true);
        assert!(next.upload_all_folders);
        assert!(next.upload_folder_ids.is_empty());
    }

    #[test]
    fn merge_orders_newest_first_with_device_tie_break() {
        let dt = |day: u32| Utc.with_ymd_and_hms(2025, 1, day, 0, 0, 0).unwrap();
        let device = AssetCandidate {
            local_id: "dev".into(),
            platform: "android".into(),
            kind: MediaKind::Photo,
            file_name: "a.jpg".into(),
            mime_type: "image/jpeg".into(),
            size_bytes: 1,
            taken_at: Some(dt(2)),
            modified_at: None,
            folder_id: None,
        };
        let server = ServerAsset {
            id: "srv".into(),
            kind: MediaKind::Photo,
            uploaded_at: Some(dt(2)),
            taken_at: Some(dt(2)),
            thumbnail_file_id: None,
            title: None,
        };
        let merged = merge_library_items(vec![
            LibraryItem::online_only(server),
            LibraryItem::device_only(device),
        ]);
        assert_eq!(merged[0].key(), "dev");
        assert_eq!(merged[1].key(), "server:srv");
    }

    #[test]
    fn backup_status_maps_every_state() {
        let asset = AssetCandidate {
            local_id: "a".into(),
            platform: "android".into(),
            kind: MediaKind::Photo,
            file_name: "a.jpg".into(),
            mime_type: "image/jpeg".into(),
            size_bytes: 1,
            taken_at: None,
            modified_at: None,
            folder_id: None,
        };
        let settings = AppSettings::default();
        for (state, expected) in [
            (None, BackupStatus::Unknown),
            (Some(UploadState::Uploaded), BackupStatus::BackedUp),
            (Some(UploadState::Uploading), BackupStatus::Uploading),
            (Some(UploadState::Pending), BackupStatus::Queued),
            (Some(UploadState::SkippedQuota), BackupStatus::Failed),
            (Some(UploadState::Excluded), BackupStatus::Excluded),
        ] {
            assert_eq!(
                resolve_backup_status(state, &asset, &settings, MediaFilter),
                expected
            );
        }
    }
}
