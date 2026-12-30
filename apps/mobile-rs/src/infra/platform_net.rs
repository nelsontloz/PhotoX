use std::sync::Arc;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
use crate::model::AppSettings;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use crate::ports::BoxFuture;
use crate::ports::{BackgroundScheduler, NetworkStatus, Wakelock};

pub fn platform_network() -> Arc<dyn NetworkStatus> {
    #[cfg(target_os = "android")]
    {
        Arc::new(crate::infra::android_net::AndroidNetwork)
    }
    #[cfg(target_os = "ios")]
    {
        Arc::new(crate::infra::ios_net::IosNetwork)
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        Arc::new(DefaultNetwork)
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
struct DefaultNetwork;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
impl NetworkStatus for DefaultNetwork {
    fn is_unmetered(&self) -> BoxFuture<'_, bool> {
        Box::pin(async { true })
    }
    fn is_charging(&self) -> BoxFuture<'_, bool> {
        Box::pin(async { true })
    }
}

pub fn platform_wakelock() -> Arc<dyn Wakelock> {
    #[cfg(target_os = "android")]
    {
        Arc::new(crate::infra::android_net::AndroidWakelock)
    }
    #[cfg(target_os = "ios")]
    {
        Arc::new(crate::infra::ios_net::IosWakelock)
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        Arc::new(NoopWakelock)
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
struct NoopWakelock;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
impl Wakelock for NoopWakelock {
    fn set_awake(&self, _awake: bool) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
}

pub fn platform_scheduler() -> Arc<dyn BackgroundScheduler> {
    #[cfg(target_os = "android")]
    {
        Arc::new(crate::infra::android_net::AndroidScheduler)
    }
    #[cfg(target_os = "ios")]
    {
        Arc::new(crate::infra::ios_net::IosScheduler)
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        Arc::new(NoopScheduler)
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
struct NoopScheduler;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
impl BackgroundScheduler for NoopScheduler {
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
