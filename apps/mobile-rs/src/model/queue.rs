use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UploadProtocol {
    Single,
    Session,
}

impl UploadProtocol {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Single => "single",
            Self::Session => "session",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UploadState {
    Discovered,
    Hashing,
    Pending,
    Creating,
    Uploading,
    Completing,
    Uploaded,
    Duplicate,
    FailedRetryable,
    FailedPermanent,
    Excluded,
    SkippedQuota,
}

impl UploadState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Discovered => "discovered",
            Self::Hashing => "hashing",
            Self::Pending => "pending",
            Self::Creating => "creating",
            Self::Uploading => "uploading",
            Self::Completing => "completing",
            Self::Uploaded => "uploaded",
            Self::Duplicate => "duplicate",
            Self::FailedRetryable => "failedRetryable",
            Self::FailedPermanent => "failedPermanent",
            Self::Excluded => "excluded",
            Self::SkippedQuota => "skippedQuota",
        }
    }

    pub fn from_wire(value: &str) -> Option<Self> {
        Some(match value {
            "discovered" => Self::Discovered,
            "hashing" => Self::Hashing,
            "pending" => Self::Pending,
            "creating" => Self::Creating,
            "uploading" => Self::Uploading,
            "completing" => Self::Completing,
            "uploaded" => Self::Uploaded,
            "duplicate" => Self::Duplicate,
            "failedRetryable" => Self::FailedRetryable,
            "failedPermanent" => Self::FailedPermanent,
            "excluded" => Self::Excluded,
            "skippedQuota" => Self::SkippedQuota,
            _ => return None,
        })
    }

    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Uploaded
                | Self::Duplicate
                | Self::FailedPermanent
                | Self::Excluded
                | Self::SkippedQuota
        )
    }

    pub fn is_interrupted(self) -> bool {
        matches!(self, Self::Creating | Self::Uploading | Self::Completing)
    }

    pub fn is_pending(self) -> bool {
        !self.is_terminal()
    }

    pub fn is_failed(self) -> bool {
        matches!(self, Self::FailedPermanent | Self::SkippedQuota)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueRow {
    pub local_id: String,
    pub platform: String,
    pub kind: crate::MediaKind,
    pub size_bytes: u64,
    pub taken_at: Option<DateTime<Utc>>,
    pub sha256: Option<String>,
    pub upload_id: Option<String>,
    pub part_size: Option<u64>,
    pub part_count: Option<u32>,
    pub state: UploadState,
    pub attempts: u32,
    pub next_attempt_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    pub server_asset_id: Option<String>,
    pub file_name: Option<String>,
    pub mime_type: Option<String>,
    pub modified_at: Option<DateTime<Utc>>,
    pub spool_path: Option<String>,
    pub protocol: Option<UploadProtocol>,
    pub error_code: Option<String>,
    pub server_file_id: Option<String>,
    pub discovered_at: Option<DateTime<Utc>>,
    pub last_attempt_at: Option<DateTime<Utc>>,
    pub folder_id: Option<String>,
    pub album_linked_at: Option<DateTime<Utc>>,
}

impl QueueRow {
    pub fn new(candidate: &crate::AssetCandidate, now: DateTime<Utc>) -> Self {
        Self {
            local_id: candidate.local_id.clone(),
            platform: candidate.platform.clone(),
            kind: candidate.kind,
            size_bytes: candidate.size_bytes,
            taken_at: candidate.taken_at,
            sha256: None,
            upload_id: None,
            part_size: None,
            part_count: None,
            state: UploadState::Discovered,
            attempts: 0,
            next_attempt_at: None,
            last_error: None,
            server_asset_id: None,
            file_name: Some(candidate.file_name.clone()),
            mime_type: Some(candidate.mime_type.clone()),
            modified_at: candidate.modified_at,
            spool_path: None,
            protocol: None,
            error_code: None,
            server_file_id: None,
            discovered_at: Some(now),
            last_attempt_at: None,
            folder_id: candidate.folder_id.clone(),
            album_linked_at: None,
        }
    }

    pub fn reset_for_new_content(&mut self, candidate: &crate::AssetCandidate, now: DateTime<Utc>) {
        self.platform = candidate.platform.clone();
        self.kind = candidate.kind;
        self.size_bytes = known_size(candidate.size_bytes, self.size_bytes);
        self.taken_at = candidate.taken_at;
        self.modified_at = candidate.modified_at;
        self.file_name = Some(candidate.file_name.clone());
        self.mime_type = Some(candidate.mime_type.clone());
        if candidate.folder_id.is_some() {
            self.folder_id = candidate.folder_id.clone();
        }
        self.state = UploadState::Discovered;
        self.sha256 = None;
        self.spool_path = None;
        self.upload_id = None;
        self.part_size = None;
        self.part_count = None;
        self.protocol = None;
        self.attempts = 0;
        self.next_attempt_at = None;
        self.last_error = None;
        self.error_code = None;
        self.server_asset_id = None;
        self.server_file_id = None;
        self.album_linked_at = None;
        self.discovered_at = Some(now);
    }
}

pub fn content_changed(previous: &QueueRow, candidate: &crate::AssetCandidate) -> bool {
    size_changed(previous.size_bytes, candidate.size_bytes)
        || !same_stored_instant(previous.modified_at, candidate.modified_at)
}

pub fn size_changed(stored: u64, candidate: u64) -> bool {
    candidate > 0 && stored > 0 && stored != candidate
}

pub fn known_size(candidate: u64, stored: u64) -> u64 {
    if candidate > 0 { candidate } else { stored }
}

pub fn same_stored_instant(left: Option<DateTime<Utc>>, right: Option<DateTime<Utc>>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(a), Some(b)) => a.timestamp() == b.timestamp(),
        _ => false,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartReceipt {
    pub upload_id: String,
    pub part_index: u32,
    pub bytes: u64,
    pub sha256: Option<String>,
    pub acknowledged_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct QueueStats {
    pub pending: u32,
    pub uploaded: u32,
    pub duplicate: u32,
    pub failed: u32,
    pub photos: u32,
    pub videos: u32,
}

impl QueueStats {
    pub fn total(self) -> u32 {
        self.photos + self.videos
    }

    pub fn pending(self) -> u32 {
        self.pending
    }

    pub fn completed(self) -> u32 {
        self.uploaded + self.duplicate
    }

    pub fn fraction(self) -> f32 {
        let total = self.total();
        if total == 0 {
            0.0
        } else {
            (self.completed() as f32 / total as f32).clamp(0.0, 1.0)
        }
    }
}

pub fn queue_stats_in(state: &crate::StoreState) -> QueueStats {
    let mut stats = QueueStats::default();
    for row in state.rows.values() {
        if row.state.is_pending() {
            stats.pending += 1;
        }
        match row.state {
            UploadState::Uploaded => stats.uploaded += 1,
            UploadState::Duplicate => stats.duplicate += 1,
            UploadState::FailedPermanent | UploadState::SkippedQuota => stats.failed += 1,
            _ => {}
        }
        match row.kind {
            crate::MediaKind::Photo => stats.photos += 1,
            crate::MediaKind::Video => stats.videos += 1,
        }
    }
    stats
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TransferPhase {
    #[default]
    Idle,
    Preparing,
    Uploading,
}

#[derive(Debug, Clone, Default)]
pub struct TransferProgress {
    pub phase: TransferPhase,
    pub local_id: Option<String>,
    pub file_name: Option<String>,
    pub total_bytes: u64,
    pub sent_bytes: u64,
    pub speed_bytes_per_second: f64,
    pub completed_transfers: u32,
    started_at: Option<std::time::Instant>,
    revision: u64,
}

impl TransferProgress {
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn begin(
        &mut self,
        local_id: impl Into<String>,
        file_name: impl Into<String>,
        total_bytes: u64,
        phase: TransferPhase,
    ) {
        self.revision = self.revision.wrapping_add(1);
        self.local_id = Some(local_id.into());
        self.file_name = Some(file_name.into());
        self.total_bytes = total_bytes;
        self.sent_bytes = 0;
        self.speed_bytes_per_second = 0.0;
        self.phase = phase;
        self.started_at = Some(std::time::Instant::now());
    }

    pub fn advance(&mut self, sent_bytes: u64) {
        if self.phase == TransferPhase::Idle {
            return;
        }
        self.revision = self.revision.wrapping_add(1);
        self.sent_bytes = sent_bytes;
        if let Some(started) = self.started_at {
            let secs = started.elapsed().as_secs_f64();
            if secs >= 0.2 && sent_bytes > 0 {
                self.speed_bytes_per_second = sent_bytes as f64 / secs;
            }
        }
    }

    pub fn finish(&mut self) {
        if self.phase == TransferPhase::Idle {
            return;
        }
        self.revision = self.revision.wrapping_add(1);
        self.phase = TransferPhase::Idle;
        self.speed_bytes_per_second = 0.0;
        self.completed_transfers = self.completed_transfers.saturating_add(1);
        self.started_at = None;
    }

    pub fn reset(&mut self) {
        let revision = self.revision.wrapping_add(1);
        *self = Self::default();
        self.revision = revision;
    }

    pub fn active(&self) -> bool {
        self.phase != TransferPhase::Idle
    }

    pub fn fraction(&self) -> f32 {
        if self.total_bytes == 0 {
            0.0
        } else {
            (self.sent_bytes as f64 / self.total_bytes as f64).clamp(0.0, 1.0) as f32
        }
    }
}
