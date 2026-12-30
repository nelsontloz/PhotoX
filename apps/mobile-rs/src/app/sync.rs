use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use photox_core::{AddAssetsRequest, ApiError};

use crate::app::auth::{AuthManager, authed_api};
use crate::app::queue;
use crate::app::retry::RetryPolicy;
use crate::app::uploader::{UploadFailure, Uploader};
use crate::infra::store::Store;
use crate::model::{
    AssetCandidate, MediaFilter, PhotoPermission, QueueStats, SyncReport, UploadState,
};
use crate::ports::{Api, Clock, MediaLibrary, NetworkStatus};

pub struct SyncContext {
    pub api: Arc<dyn Api>,
    pub auth: Arc<AuthManager>,
    pub media: Arc<dyn MediaLibrary>,
    pub network: Arc<dyn NetworkStatus>,
    pub store: Arc<Store>,
    pub uploader: Arc<Uploader>,
    pub retry: RetryPolicy,
    pub clock: Arc<dyn Clock>,
    pub filter: MediaFilter,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SyncOptions {
    pub batch_size: usize,
    pub budget: Option<Duration>,
}

impl SyncOptions {
    pub fn foreground() -> Self {
        Self {
            batch_size: 20,
            budget: None,
        }
    }
}

pub async fn run_sync_pass(
    ctx: &SyncContext,
    options: SyncOptions,
    on_discovery: &(dyn Fn(bool) + Send + Sync),
) -> SyncReport {
    let mut report = SyncReport {
        permission: PhotoPermission::NotDetermined,
        ..Default::default()
    };
    queue::reset_interrupted(&ctx.store);
    let settings = ctx.store.read(|s| s.settings.clone());

    if settings.paused {
        report.paused = true;
        report.remaining = queue::stats(&ctx.store).pending;
        return report;
    }

    let permission = ctx.media.ensure_permission().await;
    report.permission = permission;
    if !permission.can_read() {
        report.remaining = queue::stats(&ctx.store).pending;
        return report;
    }

    let watermark = queue::scan_watermark(&ctx.store);
    let folder_ids = scan_scope(ctx, &settings).await;

    on_discovery(true);
    let scan_result = ctx.media.scan_new(watermark, folder_ids).await;
    on_discovery(false);
    let scanned: Vec<AssetCandidate> = match scan_result {
        Ok(scanned) => scanned,
        Err(error) => {
            report.error = Some(error);
            report.remaining = queue::stats(&ctx.store).pending;
            return report;
        }
    };
    report.scanned = scanned.len();

    let supported: Vec<AssetCandidate> = scanned
        .into_iter()
        .filter(|candidate| ctx.filter.is_supported(candidate, settings.include_videos))
        .collect();
    let now = ctx.clock.now();
    report.enqueued = queue::enqueue_all(&ctx.store, &supported, now);

    if let Some(newest) = newest_modified(&supported, ctx.clock.now())
        && watermark.is_none_or(|current| newest > current)
    {
        queue::set_scan_watermark(&ctx.store, newest);
    }

    let mut links: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    if !settings.wifi_only || allows_upload(ctx).await {
        collect_unlinked(ctx, &settings, &mut links);
    }

    let started = ctx.clock.now();
    let mut stop = false;
    while !stop {
        if budget_exhausted(started, options.budget, ctx.clock.now()) {
            break;
        }
        let current_settings = ctx.store.read(|s| s.settings.clone());
        if current_settings.paused {
            report.paused = true;
            break;
        }
        if current_settings.wifi_only && !allows_upload(ctx).await {
            report.waiting_for_wifi = true;
            break;
        }
        let batch = queue::next_batch(&ctx.store, options.batch_size.max(1), ctx.clock.now());
        if batch.is_empty() {
            break;
        }
        for item in batch {
            if budget_exhausted(started, options.budget, ctx.clock.now()) {
                stop = true;
                break;
            }
            let current = ctx.store.read(|s| s.settings.clone());
            if current.paused {
                report.paused = true;
                stop = true;
                break;
            }
            let prepared = match ctx.uploader.prepare(&item).await {
                Ok(prepared) => prepared,
                Err(failure) => {
                    if handle_failure(ctx, &item, failure, &mut report) {
                        stop = true;
                        break;
                    }
                    continue;
                }
            };
            let prechecked = match precheck(ctx, &prepared.sha256, &mut report).await {
                Ok(hit) => hit,
                Err(()) => {
                    stop = true;
                    break;
                }
            };
            if report.auth_required {
                stop = true;
                break;
            }
            let max_parts = if options.budget.is_some() {
                ctx.uploader.max_parts_per_pass
            } else {
                0
            };
            match ctx
                .uploader
                .process_prepared(&item, prepared, prechecked, max_parts)
                .await
            {
                Ok(outcome) => {
                    match outcome.state {
                        UploadState::Uploaded => report.uploaded += 1,
                        UploadState::Duplicate => report.duplicates += 1,
                        _ => {}
                    }
                    if let Some(asset_id) = outcome.server_asset_id
                        && let Some(album_id) = item
                            .folder_id
                            .as_deref()
                            .and_then(|f| current.folder_albums.get(f))
                    {
                        links
                            .entry(album_id.clone())
                            .or_default()
                            .insert(item.local_id.clone(), asset_id);
                    }
                }
                Err(failure) => {
                    if handle_failure(ctx, &item, failure, &mut report) {
                        stop = true;
                        break;
                    }
                }
            }
        }
    }

    flush_links(ctx, links, &mut report).await;

    report.remaining = queue::stats(&ctx.store).pending;
    report
}

fn newest_modified(candidates: &[AssetCandidate], now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    candidates
        .iter()
        .filter_map(|c| c.modified_at)
        .map(|modified| if modified > now { now } else { modified })
        .max()
}

async fn scan_scope(
    ctx: &SyncContext,
    settings: &crate::model::AppSettings,
) -> Option<Vec<String>> {
    if settings.upload_all_folders {
        return None;
    }
    if !settings.upload_folder_ids.is_empty() {
        return Some(settings.upload_folder_ids.clone());
    }
    match ctx.media.folders().await {
        Ok(folders) => folders
            .iter()
            .find(|f| f.is_camera)
            .map(|f| vec![f.id.clone()]),
        Err(_) => None,
    }
}

async fn allows_upload(ctx: &SyncContext) -> bool {
    ctx.network.is_unmetered().await
}

fn budget_exhausted(started: DateTime<Utc>, budget: Option<Duration>, now: DateTime<Utc>) -> bool {
    let Some(budget) = budget else {
        return false;
    };
    let elapsed = (now - started).to_std().unwrap_or(Duration::ZERO);
    elapsed >= budget
}

fn collect_unlinked(
    ctx: &SyncContext,
    settings: &crate::model::AppSettings,
    links: &mut BTreeMap<String, BTreeMap<String, String>>,
) {
    for row in queue::unlinked_uploaded(&ctx.store, 100) {
        let Some(asset_id) = row.server_asset_id else {
            continue;
        };
        let Some(album_id) = row
            .folder_id
            .as_deref()
            .and_then(|folder| settings.folder_albums.get(folder))
        else {
            continue;
        };
        links
            .entry(album_id.clone())
            .or_default()
            .insert(row.local_id, asset_id);
    }
}

async fn precheck(
    ctx: &SyncContext,
    sha256: &str,
    report: &mut SyncReport,
) -> Result<Option<photox_core::FileExistsCheckHit>, ()> {
    let checksums = vec![sha256.to_string()];
    match authed_api!(ctx.auth, |token| {
        ctx.api.upload_exists(&token, &checksums)
    })
    .await
    {
        Ok(hits) => Ok(hits.into_iter().find(|hit| hit.checksum_sha256 == sha256)),
        Err(error) if error.is_auth_error() => {
            report.auth_required = true;
            report.error = Some(error.message);
            Err(())
        }
        Err(_) => Ok(None),
    }
}

fn handle_failure(
    ctx: &SyncContext,
    item: &crate::model::QueueRow,
    failure: UploadFailure,
    report: &mut SyncReport,
) -> bool {
    if failure.is_auth_error() {
        report.auth_required = true;
        queue::update_row(&ctx.store, &item.local_id, |row| {
            row.state = UploadState::Pending;
            row.last_error = Some(failure.message.clone());
            row.error_code = failure.code.clone();
        });
        return true;
    }
    if failure.code.as_deref() == Some("PARTS_PENDING") {
        queue::mark_parts_pending(&ctx.store, &item.local_id);
        return false;
    }
    if failure.retryable {
        let attempt = item.attempts.saturating_add(1);
        let delay = ctx.retry.delay_for(attempt, failure.retry_after);
        let next = ctx.clock.now()
            + chrono::Duration::from_std(delay).unwrap_or(chrono::Duration::seconds(15 * 60));
        queue::update_row(&ctx.store, &item.local_id, |row| {
            row.state = UploadState::FailedRetryable;
            row.attempts = attempt;
            row.next_attempt_at = Some(next);
            row.last_error = Some(failure.message.clone());
            row.error_code = failure.code.clone();
        });
        return false;
    }
    let terminal = failure
        .terminal_state
        .unwrap_or(UploadState::FailedPermanent);
    queue::update_row(&ctx.store, &item.local_id, |row| {
        row.state = terminal;
        row.last_error = Some(failure.message.clone());
        row.error_code = failure.code.clone();
    });
    if terminal == UploadState::SkippedQuota {
        report.skipped += 1;
    } else {
        report.failed += 1;
    }
    false
}

async fn flush_links(
    ctx: &SyncContext,
    links: BTreeMap<String, BTreeMap<String, String>>,
    report: &mut SyncReport,
) {
    if links.is_empty() {
        return;
    }
    let mut gone = BTreeSet::new();
    for (album_id, rows) in links {
        if rows.is_empty() {
            continue;
        }
        let asset_ids: Vec<String> = rows.values().cloned().collect();
        let result = add_assets_chunked(ctx, &album_id, &asset_ids).await;
        match result {
            Ok(()) => {
                let local_ids: Vec<String> = rows.keys().cloned().collect();
                queue::mark_album_linked(&ctx.store, &local_ids, ctx.clock.now());
                report.linked += rows.len();
                continue;
            }
            Err(error) if error.status_code != Some(404) => continue,
            Err(_) => {}
        }
        match authed_api!(ctx.auth, |token| ctx.api.album_exists(&token, &album_id)).await {
            Ok(false) => {
                gone.insert(album_id);
                let local_ids: Vec<String> = rows.keys().cloned().collect();
                queue::mark_album_linked(&ctx.store, &local_ids, ctx.clock.now());
            }
            Ok(true) => {
                for (local_id, asset_id) in rows {
                    let ids = vec![asset_id];
                    match add_assets_chunked(ctx, &album_id, &ids).await {
                        Ok(()) => {
                            queue::mark_album_linked(&ctx.store, &[local_id], ctx.clock.now());
                            report.linked += 1;
                        }
                        Err(error) if error.status_code == Some(404) => {
                            queue::mark_album_linked(&ctx.store, &[local_id], ctx.clock.now());
                        }
                        Err(_) => break,
                    }
                }
            }
            Err(_) => {}
        }
    }
    if !gone.is_empty() {
        let current = ctx.store.read(|s| s.settings.clone());
        let mut next = current.clone();
        next.folder_albums.retain(|_, album| !gone.contains(album));
        if next.folder_albums.len() != current.folder_albums.len() {
            ctx.store.mutate(|state| {
                state.settings.folder_albums = next.folder_albums;
            });
        }
    }
}

async fn add_assets_chunked(
    ctx: &SyncContext,
    album_id: &str,
    asset_ids: &[String],
) -> Result<(), ApiError> {
    for chunk in asset_ids.chunks(photox_core::ALBUM_ADD_BATCH) {
        let ids = chunk.to_vec();
        authed_api!(ctx.auth, |token| {
            let request = AddAssetsRequest { asset_ids: &ids };
            ctx.api.add_album_assets(&token, album_id, request)
        })
        .await?;
    }
    Ok(())
}

/// Gives already-backed-up photos in a folder the folder attribution, so a
/// mapping added after their upload can still link them.
pub async fn adopt_folder(ctx: &SyncContext, folder_id: &str) -> usize {
    let settings = ctx.store.read(|s| s.settings.clone());
    let scanned = match ctx
        .media
        .scan_new(None, Some(vec![folder_id.to_string()]))
        .await
    {
        Ok(scanned) => scanned,
        Err(_) => return 0,
    };
    let supported: Vec<AssetCandidate> = scanned
        .into_iter()
        .filter(|candidate| ctx.filter.is_supported(candidate, settings.include_videos))
        .collect();
    queue::enqueue_all(&ctx.store, &supported, ctx.clock.now())
}

pub fn stats_snapshot(store: &Store) -> QueueStats {
    queue::stats(store)
}
