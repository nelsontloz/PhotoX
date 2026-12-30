use std::sync::Arc;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
use crate::model::MediaSource;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use crate::ports::BoxFuture;
use crate::ports::PlayerApi;

pub fn platform_player() -> Arc<dyn PlayerApi> {
    #[cfg(target_os = "android")]
    {
        Arc::new(crate::infra::android_player::AndroidPlayer::new())
    }
    #[cfg(target_os = "ios")]
    {
        Arc::new(crate::infra::ios_player::IosPlayer::new())
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        Arc::new(StubPlayer)
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
struct StubPlayer;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
impl PlayerApi for StubPlayer {
    fn load(&self, _source: MediaSource) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Err("Playback is unavailable on this target".into()) })
    }
    fn play(&self) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
    fn pause(&self) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
    fn seek(&self, _position_secs: f64) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
    fn stop(&self) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
    fn position_secs(&self) -> Option<f64> {
        None
    }
    fn duration_secs(&self) -> Option<f64> {
        None
    }
}
