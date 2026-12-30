use std::sync::Arc;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
use crate::model::{AssetCandidate, MediaFolder, MediaSource, PhotoPermission};
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use crate::ports::BoxFuture;
use crate::ports::MediaLibrary;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use chrono::{DateTime, Utc};
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use std::path::PathBuf;

pub fn platform_media() -> Arc<dyn MediaLibrary> {
    #[cfg(target_os = "android")]
    {
        Arc::new(crate::infra::android_media::AndroidMediaLibrary::new())
    }
    #[cfg(target_os = "ios")]
    {
        Arc::new(crate::infra::ios_media::IosMediaLibrary::new())
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        Arc::new(UnsupportedMediaLibrary)
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
struct UnsupportedMediaLibrary;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
impl MediaLibrary for UnsupportedMediaLibrary {
    fn ensure_permission(&self) -> BoxFuture<'_, PhotoPermission> {
        Box::pin(async { PhotoPermission::Denied })
    }

    fn folders(&self) -> BoxFuture<'_, Result<Vec<MediaFolder>, String>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn page<'a>(
        &'a self,
        _offset: u64,
        _limit: u64,
        _folder_id: Option<&'a str>,
    ) -> BoxFuture<'a, Result<Vec<AssetCandidate>, String>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn library_count<'a>(
        &'a self,
        _folder_id: Option<&'a str>,
    ) -> BoxFuture<'a, Result<u64, String>> {
        Box::pin(async { Ok(0) })
    }

    fn scan_new<'a>(
        &'a self,
        _since: Option<DateTime<Utc>>,
        _folder_ids: Option<Vec<String>>,
    ) -> BoxFuture<'a, Result<Vec<AssetCandidate>, String>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn file_for<'a>(
        &'a self,
        _local_id: &'a str,
    ) -> BoxFuture<'a, Result<Option<PathBuf>, String>> {
        Box::pin(async { Ok(None) })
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
        _local_id: &'a str,
    ) -> BoxFuture<'a, Result<Option<MediaSource>, String>> {
        Box::pin(async { Ok(None) })
    }
}
