use crate::model::AppSettings;
use crate::ports::{BackgroundScheduler, BoxFuture, NetworkStatus, Wakelock};

pub struct IosNetwork;
pub struct IosWakelock;
pub struct IosScheduler;

impl NetworkStatus for IosNetwork {
    fn is_unmetered(&self) -> BoxFuture<'_, bool> {
        Box::pin(async { false })
    }

    fn is_charging(&self) -> BoxFuture<'_, bool> {
        Box::pin(async { false })
    }
}

impl Wakelock for IosWakelock {
    fn set_awake(&self, _awake: bool) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Err("iOS idle-timer bridge is not implemented yet".into()) })
    }
}

impl BackgroundScheduler for IosScheduler {
    fn init(&self, _settings: AppSettings) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    fn update_settings(&self, _settings: AppSettings) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    fn cancel_all(&self) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
}
