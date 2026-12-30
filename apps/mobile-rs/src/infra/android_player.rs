use crate::model::MediaSource;
use crate::ports::{BoxFuture, PlayerApi};

/// Android playback seam. Media3's Java surface integration is still pending;
/// this implementation keeps the UI state machine honest about that instead
/// of pretending playback succeeded.
pub struct AndroidPlayer;

impl AndroidPlayer {
    pub fn new() -> Self {
        Self
    }
}

impl Default for AndroidPlayer {
    fn default() -> Self {
        Self::new()
    }
}

impl PlayerApi for AndroidPlayer {
    fn load(&self, _source: MediaSource) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Err("Video playback is not wired on Android yet".into()) })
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
