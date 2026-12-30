use crate::model::MediaSource;
use crate::ports::{BoxFuture, PlayerApi};

/// iOS AVPlayer seam; native bridge pending.
pub struct IosPlayer;

impl IosPlayer {
    pub fn new() -> Self {
        Self
    }
}

impl Default for IosPlayer {
    fn default() -> Self {
        Self::new()
    }
}

impl PlayerApi for IosPlayer {
    fn load(&self, _source: MediaSource) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Err("iOS AVPlayer bridge is not implemented yet".into()) })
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
