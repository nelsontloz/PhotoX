use std::path::PathBuf;
use std::sync::Arc;

use chrono::{DateTime, Utc};

use crate::model::{AssetCandidate, MediaFolder, MediaSource, PhotoPermission};
use crate::ports::{BoxFuture, MediaLibrary};

/// iOS PhotoKit seam. The native bridge is tracked in `ios/README.md`; until it
/// lands these methods fail closed instead of pretending the library is empty.
pub struct IosMediaLibrary;

impl IosMediaLibrary {
    pub fn new() -> Self {
        Self
    }
}

impl Default for IosMediaLibrary {
    fn default() -> Self {
        Self::new()
    }
}

impl MediaLibrary for IosMediaLibrary {
    fn ensure_permission(&self) -> BoxFuture<'_, PhotoPermission> {
        Box::pin(async { PhotoPermission::NotDetermined })
    }

    fn folders(&self) -> BoxFuture<'_, Result<Vec<MediaFolder>, String>> {
        Box::pin(async { Err("iOS PhotoKit bridge is not implemented yet".into()) })
    }

    fn page<'a>(
        &'a self,
        _offset: u64,
        _limit: u64,
        _folder_id: Option<&'a str>,
    ) -> BoxFuture<'a, Result<Vec<AssetCandidate>, String>> {
        Box::pin(async { Err("iOS PhotoKit bridge is not implemented yet".into()) })
    }

    fn library_count<'a>(
        &'a self,
        _folder_id: Option<&'a str>,
    ) -> BoxFuture<'a, Result<u64, String>> {
        Box::pin(async { Err("iOS PhotoKit bridge is not implemented yet".into()) })
    }

    fn scan_new<'a>(
        &'a self,
        _since: Option<DateTime<Utc>>,
        _folder_ids: Option<Vec<String>>,
    ) -> BoxFuture<'a, Result<Vec<AssetCandidate>, String>> {
        Box::pin(async { Err("iOS PhotoKit bridge is not implemented yet".into()) })
    }

    fn file_for<'a>(
        &'a self,
        _local_id: &'a str,
    ) -> BoxFuture<'a, Result<Option<PathBuf>, String>> {
        Box::pin(async { Err("iOS PhotoKit bridge is not implemented yet".into()) })
    }

    fn thumbnail_for<'a>(
        &'a self,
        _local_id: &'a str,
        _size: u32,
    ) -> BoxFuture<'a, Result<Option<Vec<u8>>, String>> {
        Box::pin(async { Err("iOS PhotoKit bridge is not implemented yet".into()) })
    }

    fn playable_video<'a>(
        &'a self,
        _local_id: &'a str,
    ) -> BoxFuture<'a, Result<Option<MediaSource>, String>> {
        Box::pin(async { Err("iOS AVPlayer bridge is not implemented yet".into()) })
    }
}

pub fn platform_media() -> Arc<dyn MediaLibrary> {
    Arc::new(IosMediaLibrary::new())
}
