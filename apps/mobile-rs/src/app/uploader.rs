use std::io::SeekFrom;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use photox_core::{
    ApiError, CreateUploadSessionRequest, FileExistsCheckHit, SINGLE_UPLOAD_THRESHOLD_BYTES,
};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

use crate::app::auth::{AuthManager, authed_api};
use crate::app::queue;
use crate::infra::store::Store;
use crate::model::{MediaFilter, TransferPhase, TransferProgress, UploadProtocol, UploadState};
use crate::ports::{Api, Clock, MediaLibrary};

#[derive(Debug, Clone)]
pub struct PreparedUpload {
    pub local_id: String,
    pub sha256: String,
    pub spool_path: PathBuf,
    pub size_bytes: u64,
    pub protocol: UploadProtocol,
    pub file_name: String,
    pub mime_type: Option<String>,
}

#[derive(Debug, Clone)]
pub struct UploadOutcome {
    pub state: UploadState,
    pub server_asset_id: Option<String>,
    pub server_file_id: Option<String>,
}

impl UploadOutcome {
    pub fn succeeded(&self) -> bool {
        matches!(self.state, UploadState::Uploaded | UploadState::Duplicate)
    }
}

#[derive(Debug, Clone)]
pub struct UploadFailure {
    pub message: String,
    pub retryable: bool,
    pub code: Option<String>,
    pub retry_after: Option<std::time::Duration>,
    pub terminal_state: Option<UploadState>,
    pub status_code: Option<u16>,
}

impl UploadFailure {
    pub fn is_auth_error(&self) -> bool {
        self.status_code == Some(401) || self.code.as_deref() == Some("AUTH_REQUIRED")
    }

    fn from_api(error: ApiError) -> Self {
        let status = error.status_code;
        if error.is_auth_error() || status == Some(401) {
            return Self {
                message: error.message,
                retryable: false,
                code: Some("AUTH_REQUIRED".into()),
                retry_after: error.retry_after,
                terminal_state: None,
                status_code: Some(status.unwrap_or(401)),
            };
        }
        if status == Some(409) && error.code.as_deref() == Some("SESSION_LIMIT") {
            return Self {
                message: error.message,
                retryable: true,
                code: Some("SESSION_LIMIT".into()),
                retry_after: error.retry_after,
                terminal_state: None,
                status_code: status,
            };
        }
        if status == Some(413) {
            let quota = error.code.as_deref() == Some("QUOTA_EXCEEDED");
            return Self {
                message: error.message,
                retryable: false,
                code: error.code.or_else(|| Some("HTTP_413".into())),
                retry_after: error.retry_after,
                terminal_state: Some(if quota {
                    UploadState::SkippedQuota
                } else {
                    UploadState::FailedPermanent
                }),
                status_code: status,
            };
        }
        if matches!(status, Some(400 | 404 | 422)) {
            return Self {
                message: error.message,
                retryable: false,
                code: error.code.or_else(|| status.map(|s| format!("HTTP_{s}"))),
                retry_after: error.retry_after,
                terminal_state: Some(UploadState::FailedPermanent),
                status_code: status,
            };
        }
        if error.is_retryable() {
            let code = error.code.unwrap_or_else(|| match status {
                Some(s) => format!("HTTP_{s}"),
                None => "HTTP_NETWORK".into(),
            });
            return Self {
                message: error.message,
                retryable: true,
                code: Some(code),
                retry_after: error.retry_after,
                terminal_state: None,
                status_code: status,
            };
        }
        Self {
            message: error.message,
            retryable: false,
            code: error.code.or_else(|| {
                Some(match status {
                    Some(s) => format!("HTTP_{s}"),
                    None => "HTTP_UNKNOWN".into(),
                })
            }),
            retry_after: error.retry_after,
            terminal_state: Some(UploadState::FailedPermanent),
            status_code: status,
        }
    }

    fn retryable(message: impl Into<String>, code: &str) -> Self {
        Self {
            message: message.into(),
            retryable: true,
            code: Some(code.into()),
            retry_after: None,
            terminal_state: None,
            status_code: None,
        }
    }

    fn auth(error: ApiError) -> Self {
        let status = error.status_code.or(Some(401));
        Self {
            message: error.message,
            retryable: false,
            code: Some("AUTH_REQUIRED".into()),
            retry_after: error.retry_after,
            terminal_state: None,
            status_code: status,
        }
    }
}

enum SessionErr {
    Gone,
    PartsRemain,
    Failure(UploadFailure),
}

pub struct Uploader {
    pub api: Arc<dyn Api>,
    pub auth: Arc<AuthManager>,
    pub media: Arc<dyn MediaLibrary>,
    pub store: Arc<Store>,
    pub clock: Arc<dyn Clock>,
    pub spool_dir: PathBuf,
    pub threshold_bytes: u64,
    pub max_parts_per_pass: u32,
    pub filter: MediaFilter,
    pub progress: Option<Arc<Mutex<TransferProgress>>>,
    pub wake: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl Uploader {
    pub fn new(
        api: Arc<dyn Api>,
        auth: Arc<AuthManager>,
        media: Arc<dyn MediaLibrary>,
        store: Arc<Store>,
        clock: Arc<dyn Clock>,
        spool_dir: PathBuf,
    ) -> Self {
        Self {
            api,
            auth,
            media,
            store,
            clock,
            spool_dir,
            threshold_bytes: SINGLE_UPLOAD_THRESHOLD_BYTES,
            max_parts_per_pass: 8,
            filter: MediaFilter,
            progress: None,
            wake: None,
        }
    }

    pub fn with_progress(
        mut self,
        progress: Arc<Mutex<TransferProgress>>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        self.progress = Some(progress);
        self.wake = Some(wake);
        self
    }

    fn progress_begin(&self, local_id: &str, file_name: &str, total: u64, phase: TransferPhase) {
        if let Some(progress) = &self.progress {
            if let Ok(mut p) = progress.lock() {
                p.begin(local_id, file_name, total, phase);
            }
            self.wake();
        }
    }

    fn progress_advance(&self, sent: u64) {
        if let Some(progress) = &self.progress {
            if let Ok(mut p) = progress.lock() {
                p.advance(sent);
            }
            self.wake();
        }
    }

    fn progress_finish(&self) {
        if let Some(progress) = &self.progress {
            if let Ok(mut p) = progress.lock() {
                p.finish();
            }
            self.wake();
        }
    }

    fn wake(&self) {
        if let Some(wake) = &self.wake {
            wake();
        }
    }

    /// Copies the exact original bytes to a stable spool and hashes them.
    /// Every state change is persisted before the next network attempt.
    pub async fn prepare(
        &self,
        item: &crate::model::QueueRow,
    ) -> Result<PreparedUpload, UploadFailure> {
        if let Some(prepared) = self.reusable_prepared(item).await {
            return Ok(prepared);
        }

        queue::update_row(&self.store, &item.local_id, |row| {
            row.state = UploadState::Hashing;
            row.last_attempt_at = Some(self.clock.now());
        });

        let source = self
            .media
            .file_for(&item.local_id)
            .await
            .map_err(|e| UploadFailure::retryable(e, "ASSET_UNAVAILABLE"))?
            .ok_or_else(|| {
                UploadFailure::retryable("asset bytes are not available", "ASSET_UNAVAILABLE")
            })?;

        let file_name = item
            .file_name
            .clone()
            .unwrap_or_else(|| item.local_id.clone());
        self.progress_begin(
            &item.local_id,
            &file_name,
            item.size_bytes,
            TransferPhase::Preparing,
        );

        let result = self.spool_and_hash(item, &source).await;
        self.progress_finish();
        result
    }

    async fn spool_and_hash(
        &self,
        item: &crate::model::QueueRow,
        source: &Path,
    ) -> Result<PreparedUpload, UploadFailure> {
        tokio::fs::create_dir_all(&self.spool_dir)
            .await
            .map_err(|e| {
                UploadFailure::retryable(format!("create spool dir: {e}"), "ASSET_UNAVAILABLE")
            })?;
        let spool_path = self.spool_path_for(&item.local_id);
        let tmp = spool_path.with_extension(format!("tmp.{}", std::process::id()));
        let _ = tokio::fs::remove_file(&tmp).await;

        let copy_result: Result<(u64, String), std::io::Error> = async {
            let mut input = tokio::fs::File::open(source).await?;
            let mut output = tokio::fs::File::create(&tmp).await?;
            let mut hasher = Sha256::new();
            let mut buf = vec![0u8; 256 * 1024];
            let mut total = 0u64;
            loop {
                let read = input.read(&mut buf).await?;
                if read == 0 {
                    break;
                }
                hasher.update(&buf[..read]);
                output.write_all(&buf[..read]).await?;
                total += read as u64;
                self.progress_advance(total);
            }
            output.flush().await?;
            output.sync_all().await?;
            Ok((total, format!("{:x}", hasher.finalize())))
        }
        .await;

        let (length, sha256) = match copy_result {
            Ok(value) => value,
            Err(e) => {
                let _ = tokio::fs::remove_file(&tmp).await;
                return Err(UploadFailure::retryable(
                    format!("could not prepare asset bytes: {e}"),
                    "ASSET_UNAVAILABLE",
                ));
            }
        };
        if tokio::fs::metadata(&spool_path).await.is_ok() {
            let _ = tokio::fs::remove_file(&spool_path).await;
        }
        if let Err(e) = tokio::fs::rename(&tmp, &spool_path).await {
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err(UploadFailure::retryable(
                format!("could not finalize spool: {e}"),
                "ASSET_UNAVAILABLE",
            ));
        }

        let protocol = self.protocol_for(length);
        let file_name = item
            .file_name
            .clone()
            .unwrap_or_else(|| item.local_id.clone());
        let mime_type = item.mime_type.clone().filter(|m| !m.trim().is_empty());
        let spool_path_str = spool_path.to_string_lossy().to_string();
        queue::update_row(&self.store, &item.local_id, |row| {
            row.state = UploadState::Pending;
            row.sha256 = Some(sha256.clone());
            row.spool_path = Some(spool_path_str);
            row.protocol = Some(protocol);
            row.size_bytes = length;
        });
        Ok(PreparedUpload {
            local_id: item.local_id.clone(),
            sha256,
            spool_path,
            size_bytes: length,
            protocol,
            file_name,
            mime_type,
        })
    }

    async fn reusable_prepared(&self, item: &crate::model::QueueRow) -> Option<PreparedUpload> {
        let sha256 = item.sha256.clone()?;
        let spool_path = PathBuf::from(item.spool_path.clone()?);
        let metadata = tokio::fs::metadata(&spool_path).await.ok()?;
        if metadata.len() != item.size_bytes {
            return None;
        }
        // Length proves nothing about content; re-hash so a damaged spool is
        // copied from the library instead of uploaded as-is.
        let digest = sha256_file(&spool_path).await.ok()?;
        if digest != sha256 {
            return None;
        }
        let file_name = item
            .file_name
            .clone()
            .unwrap_or_else(|| item.local_id.clone());
        let mime_type = item.mime_type.clone().filter(|m| !m.trim().is_empty());
        Some(PreparedUpload {
            local_id: item.local_id.clone(),
            sha256,
            spool_path,
            size_bytes: metadata.len(),
            protocol: self.protocol_for(metadata.len()),
            file_name,
            mime_type,
        })
    }

    fn protocol_for(&self, size_bytes: u64) -> UploadProtocol {
        if size_bytes <= self.threshold_bytes {
            UploadProtocol::Single
        } else {
            UploadProtocol::Session
        }
    }

    fn spool_path_for(&self, local_id: &str) -> PathBuf {
        let mut hasher = Sha256::new();
        hasher.update(local_id.as_bytes());
        self.spool_dir.join(format!("{:x}", hasher.finalize()))
    }

    pub async fn process(
        &self,
        item: &crate::model::QueueRow,
        prechecked: Option<FileExistsCheckHit>,
        max_parts: u32,
    ) -> Result<UploadOutcome, UploadFailure> {
        let prepared = self.prepare(item).await?;
        self.process_prepared(item, prepared, prechecked, max_parts)
            .await
    }

    pub async fn process_prepared(
        &self,
        item: &crate::model::QueueRow,
        prepared: PreparedUpload,
        prechecked: Option<FileExistsCheckHit>,
        max_parts: u32,
    ) -> Result<UploadOutcome, UploadFailure> {
        if let Some(hit) = prechecked
            && hit.exists
            && hit.existing_asset_id.is_some()
        {
            let outcome = UploadOutcome {
                state: UploadState::Uploaded,
                server_asset_id: hit.existing_asset_id.clone(),
                server_file_id: hit.existing_file_id.clone(),
            };
            self.mark_uploaded(
                &item.local_id,
                &prepared,
                outcome.server_asset_id.clone(),
                outcome.server_file_id.clone(),
            );
            return Ok(outcome);
        }

        self.progress_begin(
            &item.local_id,
            &prepared.file_name,
            prepared.size_bytes,
            TransferPhase::Uploading,
        );
        let result = if prepared.size_bytes <= self.threshold_bytes {
            self.process_single(item, &prepared).await
        } else {
            let limit = if max_parts == 0 { u32::MAX } else { max_parts };
            self.process_session(item, &prepared, limit).await
        };
        self.progress_finish();
        result
    }

    async fn process_single(
        &self,
        item: &crate::model::QueueRow,
        prepared: &PreparedUpload,
    ) -> Result<UploadOutcome, UploadFailure> {
        queue::update_row(&self.store, &item.local_id, |row| {
            row.state = UploadState::Uploading;
            row.protocol = Some(UploadProtocol::Single);
            row.last_attempt_at = Some(self.clock.now());
        });

        let result = authed_api!(self.auth, |token| {
            self.api.upload_file(
                &token,
                &prepared.spool_path,
                &prepared.file_name,
                prepared.mime_type.as_deref(),
                item.taken_at,
            )
        })
        .await;

        match result {
            Ok(asset) => {
                self.progress_advance(prepared.size_bytes);
                let outcome = UploadOutcome {
                    state: UploadState::Uploaded,
                    server_asset_id: Some(asset.id.clone()),
                    server_file_id: Some(asset.file_id.clone()),
                };
                self.mark_uploaded(
                    &item.local_id,
                    prepared,
                    outcome.server_asset_id.clone(),
                    outcome.server_file_id.clone(),
                );
                Ok(outcome)
            }
            Err(error) if error.status_code == Some(409) => {
                queue::update_row(&self.store, &item.local_id, |row| {
                    row.state = UploadState::Duplicate;
                    row.server_asset_id = error.existing_asset_id.clone();
                    row.server_file_id = error.existing_file_id.clone();
                });
                let _ = tokio::fs::remove_file(&prepared.spool_path).await;
                Ok(UploadOutcome {
                    state: UploadState::Duplicate,
                    server_asset_id: error.existing_asset_id,
                    server_file_id: error.existing_file_id,
                })
            }
            Err(error) => {
                let failure = UploadFailure::from_api(error);
                self.persist_if_terminal(&item.local_id, &failure, Some(prepared), None)
                    .await;
                Err(failure)
            }
        }
    }

    async fn process_session(
        &self,
        item: &crate::model::QueueRow,
        prepared: &PreparedUpload,
        max_parts: u32,
    ) -> Result<UploadOutcome, UploadFailure> {
        let mut row = item.clone();
        let mut may_recreate = true;
        let mut may_fill_gap = true;
        let mut force_create = false;

        loop {
            let status = if force_create || row.upload_id.is_none() {
                match self.create_session(&row, prepared).await {
                    Ok((fresh_row, created)) => {
                        row = fresh_row;
                        force_create = false;
                        photox_core::UploadSessionStatusResponse {
                            status: created.status.clone(),
                            chunk_size_bytes: created.chunk_size_bytes,
                            total_parts: created.total_parts,
                            received_parts: Vec::new(),
                            received_bytes: 0,
                            expires_at: created.expires_at.clone(),
                            asset_id: None,
                            file_id: None,
                        }
                    }
                    Err(error) => {
                        self.persist_if_terminal(&row.local_id, &error, Some(prepared), None)
                            .await;
                        return Err(error);
                    }
                }
            } else {
                let upload_id = row.upload_id.clone().unwrap_or_default();
                queue::update_row(&self.store, &row.local_id, |r| {
                    r.state = UploadState::Uploading;
                    r.protocol = Some(UploadProtocol::Session);
                    r.upload_id = Some(upload_id);
                });
                match self.get_status(&row).await {
                    Ok(status) => status,
                    Err(SessionErr::Gone) => {
                        if let Some(outcome) = self
                            .handle_expired(&row, prepared, &mut may_recreate, &mut force_create)
                            .await?
                        {
                            return Ok(outcome);
                        }
                        continue;
                    }
                    Err(SessionErr::Failure(failure)) => {
                        self.persist_if_terminal(
                            &row.local_id,
                            &failure,
                            Some(prepared),
                            row.upload_id.as_deref(),
                        )
                        .await;
                        return Err(failure);
                    }
                    Err(SessionErr::PartsRemain) => unreachable!(),
                }
            };

            if status.status == "completed" {
                let outcome = UploadOutcome {
                    state: UploadState::Uploaded,
                    server_asset_id: status.asset_id.clone(),
                    server_file_id: status.file_id.clone(),
                };
                self.mark_uploaded(
                    &row.local_id,
                    prepared,
                    outcome.server_asset_id.clone(),
                    outcome.server_file_id.clone(),
                );
                return Ok(outcome);
            }
            if status.status == "failed" {
                let failure = UploadFailure {
                    message: "upload session failed on the server".into(),
                    retryable: false,
                    code: Some("UNSUPPORTED_TYPE".into()),
                    retry_after: None,
                    terminal_state: Some(UploadState::FailedPermanent),
                    status_code: None,
                };
                self.persist_if_terminal(
                    &row.local_id,
                    &failure,
                    Some(prepared),
                    row.upload_id.as_deref(),
                )
                .await;
                return Err(failure);
            }

            self.mark_uploading(&row.local_id, status.chunk_size_bytes, status.total_parts);
            let missing = missing_parts(status.total_parts, &status.received_parts);
            if !missing.is_empty() {
                match self
                    .put_parts(
                        &row.local_id,
                        row.upload_id.as_deref().unwrap_or_default(),
                        prepared,
                        &missing,
                        status.chunk_size_bytes,
                        max_parts,
                    )
                    .await
                {
                    Ok(()) => {}
                    Err(SessionErr::PartsRemain) => {
                        return Err(UploadFailure {
                            message: "parts remain".into(),
                            retryable: true,
                            code: Some("PARTS_PENDING".into()),
                            retry_after: None,
                            terminal_state: None,
                            status_code: None,
                        });
                    }
                    Err(SessionErr::Gone) => {
                        if let Some(outcome) = self
                            .handle_expired(&row, prepared, &mut may_recreate, &mut force_create)
                            .await?
                        {
                            return Ok(outcome);
                        }
                        continue;
                    }
                    Err(SessionErr::Failure(failure)) => {
                        self.persist_if_terminal(
                            &row.local_id,
                            &failure,
                            Some(prepared),
                            row.upload_id.as_deref(),
                        )
                        .await;
                        return Err(failure);
                    }
                }
            }

            match self.finish_session(&row, prepared).await {
                Ok(outcome) => return Ok(outcome),
                Err(SessionErr::Gone) => {
                    if let Some(outcome) = self
                        .handle_expired(&row, prepared, &mut may_recreate, &mut force_create)
                        .await?
                    {
                        return Ok(outcome);
                    }
                    continue;
                }
                Err(SessionErr::PartsRemain) => {
                    if !may_fill_gap {
                        let failure = UploadFailure {
                            message: "parts remain after refill".into(),
                            retryable: false,
                            code: Some("PARTS_MISSING".into()),
                            retry_after: None,
                            terminal_state: Some(UploadState::FailedPermanent),
                            status_code: Some(409),
                        };
                        self.persist_if_terminal(
                            &row.local_id,
                            &failure,
                            Some(prepared),
                            row.upload_id.as_deref(),
                        )
                        .await;
                        return Err(failure);
                    }
                    may_fill_gap = false;
                    // Re-read server status and fill the fresh gaps.
                    continue;
                }
                Err(SessionErr::Failure(failure)) => {
                    self.persist_if_terminal(
                        &row.local_id,
                        &failure,
                        Some(prepared),
                        row.upload_id.as_deref(),
                    )
                    .await;
                    return Err(failure);
                }
            }
        }
    }

    async fn handle_expired(
        &self,
        row: &crate::model::QueueRow,
        prepared: &PreparedUpload,
        may_recreate: &mut bool,
        force_create: &mut bool,
    ) -> Result<Option<UploadOutcome>, UploadFailure> {
        if !*may_recreate {
            let failure = UploadFailure {
                message: "upload session expired and cannot be recreated".into(),
                retryable: false,
                code: Some("SESSION_EXPIRED".into()),
                retry_after: None,
                terminal_state: Some(UploadState::FailedPermanent),
                status_code: None,
            };
            self.persist_if_terminal(
                &row.local_id,
                &failure,
                Some(prepared),
                row.upload_id.as_deref(),
            )
            .await;
            return Err(failure);
        }
        *may_recreate = false;
        if let Some(previous) = row.upload_id.as_deref() {
            queue::clear_parts(&self.store, previous);
        }
        *force_create = true;
        Ok(None)
    }

    async fn create_session(
        &self,
        row: &crate::model::QueueRow,
        prepared: &PreparedUpload,
    ) -> Result<
        (
            crate::model::QueueRow,
            photox_core::CreateUploadSessionResponse,
        ),
        UploadFailure,
    > {
        queue::update_row(&self.store, &row.local_id, |r| {
            r.state = UploadState::Creating;
            r.protocol = Some(UploadProtocol::Session);
            r.last_attempt_at = Some(self.clock.now());
        });
        let taken_at = row
            .taken_at
            .map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Secs, true));
        let request = CreateUploadSessionRequest {
            size_bytes: prepared.size_bytes,
            original_name: &prepared.file_name,
            checksum_sha256: Some(&prepared.sha256),
            taken_at: taken_at.as_deref(),
            title: None,
            description: None,
        };
        let created = authed_api!(self.auth, |token| {
            self.api.create_session(
                &token,
                CreateUploadSessionRequest {
                    size_bytes: request.size_bytes,
                    original_name: request.original_name,
                    checksum_sha256: request.checksum_sha256,
                    taken_at: request.taken_at,
                    title: request.title,
                    description: request.description,
                },
            )
        })
        .await
        .map_err(UploadFailure::from_api)?;
        let fresh = queue::update_row(&self.store, &row.local_id, |r| {
            r.state = UploadState::Uploading;
            r.protocol = Some(UploadProtocol::Session);
            r.upload_id = Some(created.upload_id.clone());
            r.part_size = Some(created.chunk_size_bytes);
            r.part_count = Some(created.total_parts);
        });
        Ok((fresh.unwrap_or_else(|| row.clone()), created))
    }

    async fn get_status(
        &self,
        row: &crate::model::QueueRow,
    ) -> Result<photox_core::UploadSessionStatusResponse, SessionErr> {
        let upload_id = row.upload_id.clone().unwrap_or_default();
        let result = authed_api!(self.auth, |token| {
            self.api.session_status(&token, &upload_id)
        })
        .await;
        match result {
            Ok(status) => Ok(status),
            Err(error) if error.is_session_gone() => Err(SessionErr::Gone),
            Err(error) => Err(SessionErr::Failure(map_session_error(error))),
        }
    }

    fn mark_uploading(&self, local_id: &str, part_size: u64, part_count: u32) {
        queue::update_row(&self.store, local_id, |row| {
            row.state = UploadState::Uploading;
            row.protocol = Some(UploadProtocol::Session);
            row.part_size = Some(part_size);
            row.part_count = Some(part_count);
            row.last_attempt_at = Some(self.clock.now());
        });
    }

    async fn put_parts(
        &self,
        _local_id: &str,
        upload_id: &str,
        prepared: &PreparedUpload,
        missing: &[u32],
        part_size: u64,
        max_parts: u32,
    ) -> Result<(), SessionErr> {
        if part_size == 0 {
            return Err(SessionErr::Failure(UploadFailure::retryable(
                "server reported an invalid part size",
                "INVALID_PART_SIZE",
            )));
        }
        let mut file = tokio::fs::File::open(&prepared.spool_path)
            .await
            .map_err(|e| {
                SessionErr::Failure(UploadFailure::retryable(
                    format!("could not open spool: {e}"),
                    "ASSET_UNAVAILABLE",
                ))
            })?;
        let mut sent_count = 0u32;
        let mut progress_sent = 0u64;
        let acknowledged_before = queue::parts_for(&self.store, upload_id)
            .iter()
            .map(|p| p.bytes)
            .sum::<u64>();
        progress_sent += acknowledged_before;
        for &index in missing {
            if max_parts > 0 && sent_count >= max_parts {
                return Err(SessionErr::PartsRemain);
            }
            let start = index as u64 * part_size;
            if start >= prepared.size_bytes {
                break;
            }
            let length = part_size.min(prepared.size_bytes - start) as usize;
            file.seek(SeekFrom::Start(start)).await.map_err(|e| {
                SessionErr::Failure(UploadFailure::retryable(
                    format!("could not read spool: {e}"),
                    "ASSET_UNAVAILABLE",
                ))
            })?;
            let mut bytes = vec![0u8; length];
            file.read_exact(&mut bytes).await.map_err(|e| {
                SessionErr::Failure(UploadFailure::retryable(
                    format!("could not read spool: {e}"),
                    "ASSET_UNAVAILABLE",
                ))
            })?;
            let mut hasher = Sha256::new();
            hasher.update(&bytes);
            let digest = format!("{:x}", hasher.finalize());
            let result = authed_api!(self.auth, |token| {
                self.api.put_part(&token, upload_id, index, &bytes, &digest)
            })
            .await;
            match result {
                Ok(()) => {
                    queue::record_part_ack(
                        &self.store,
                        upload_id,
                        index,
                        bytes.len() as u64,
                        Some(digest),
                        self.clock.now(),
                    );
                    sent_count += 1;
                    progress_sent += bytes.len() as u64;
                    self.progress_advance(progress_sent);
                }
                Err(error) if error.is_session_gone() => return Err(SessionErr::Gone),
                Err(error) => return Err(SessionErr::Failure(map_session_error(error))),
            }
        }
        Ok(())
    }

    async fn finish_session(
        &self,
        row: &crate::model::QueueRow,
        prepared: &PreparedUpload,
    ) -> Result<UploadOutcome, SessionErr> {
        queue::update_row(&self.store, &row.local_id, |r| {
            r.state = UploadState::Completing;
            r.protocol = Some(UploadProtocol::Session);
        });
        let upload_id = row.upload_id.clone().unwrap_or_default();
        let result = authed_api!(self.auth, |token| {
            self.api.complete_session(&token, &upload_id)
        })
        .await;
        match result {
            Ok(completed) => {
                queue::clear_parts(&self.store, &upload_id);
                let outcome = UploadOutcome {
                    state: UploadState::Uploaded,
                    server_asset_id: Some(completed.asset.id.clone()),
                    server_file_id: Some(completed.asset.file_id.clone()),
                };
                self.mark_uploaded(
                    &row.local_id,
                    prepared,
                    outcome.server_asset_id.clone(),
                    outcome.server_file_id.clone(),
                );
                Ok(outcome)
            }
            Err(error) if error.is_parts_missing() => Err(SessionErr::PartsRemain),
            Err(error) if error.is_session_gone() => Err(SessionErr::Gone),
            Err(error) => Err(SessionErr::Failure(map_session_error(error))),
        }
    }

    fn mark_uploaded(
        &self,
        local_id: &str,
        prepared: &PreparedUpload,
        server_asset_id: Option<String>,
        server_file_id: Option<String>,
    ) {
        queue::update_row(&self.store, local_id, |row| {
            row.state = UploadState::Uploaded;
            row.server_asset_id = server_asset_id;
            row.server_file_id = server_file_id;
        });
        let spool = prepared.spool_path.clone();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                let _ = tokio::fs::remove_file(spool).await;
            });
        } else {
            let _ = std::fs::remove_file(spool);
        }
    }

    async fn persist_if_terminal(
        &self,
        local_id: &str,
        failure: &UploadFailure,
        prepared: Option<&PreparedUpload>,
        upload_id: Option<&str>,
    ) {
        if failure.retryable {
            return;
        }
        if let Some(state) = failure.terminal_state {
            queue::update_row(&self.store, local_id, |row| {
                row.state = state;
                row.last_error = Some(failure.message.clone());
                row.error_code = failure.code.clone();
            });
            if let Some(upload_id) = upload_id {
                let upload_id = upload_id.to_string();
                let _ = authed_api!(self.auth, |token| {
                    self.api.abort_session(&token, &upload_id)
                })
                .await;
            }
            if let Some(prepared) = prepared {
                let _ = tokio::fs::remove_file(&prepared.spool_path).await;
            }
        }
    }
}

fn map_session_error(error: ApiError) -> UploadFailure {
    if error.is_auth_error() {
        UploadFailure::auth(error)
    } else {
        UploadFailure::from_api(error)
    }
}

fn missing_parts(total_parts: u32, received: &[u32]) -> Vec<u32> {
    if total_parts == 0 {
        return Vec::new();
    }
    (0..total_parts)
        .filter(|index| !received.contains(index))
        .collect()
}

async fn sha256_file(path: &Path) -> Result<String, std::io::Error> {
    let mut file = tokio::fs::File::open(path).await?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let read = file.read(&mut buf).await?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

/// Best-effort removal of every spooled upload copy.
pub fn clear_upload_spool(spool_dir: &Path) {
    if let Err(error) = std::fs::remove_dir_all(spool_dir)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        log::warn!(
            "could not clear upload spool {}: {error}",
            spool_dir.display()
        );
    }
}
