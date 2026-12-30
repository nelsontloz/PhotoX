use crate::model::AppSettings;
use crate::ports::{BackgroundScheduler, BoxFuture, NetworkStatus, Wakelock};

pub struct AndroidNetwork;
pub struct AndroidWakelock;
pub struct AndroidScheduler;

impl NetworkStatus for AndroidNetwork {
    fn is_unmetered(&self) -> BoxFuture<'_, bool> {
        Box::pin(async {
            tokio::task::spawn_blocking(|| {
                photox_ffi::android::dispatch("isUnmetered", ["", "", "", ""])
            })
            .await
            .ok()
            .and_then(Result::ok)
            .is_some_and(|value| value == "1")
        })
    }

    fn is_charging(&self) -> BoxFuture<'_, bool> {
        Box::pin(async {
            tokio::task::spawn_blocking(|| {
                photox_ffi::android::dispatch("isCharging", ["", "", "", ""])
            })
            .await
            .ok()
            .and_then(Result::ok)
            .is_some_and(|value| value == "1")
        })
    }
}

impl Wakelock for AndroidWakelock {
    fn set_awake(&self, awake: bool) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                photox_ffi::android::dispatch(
                    "setAwake",
                    [if awake { "1" } else { "0" }, "", "", ""],
                )
            })
            .await
            .map_err(|e| format!("android helper task: {e}"))?
            .map(|_| ())
        })
    }
}

impl BackgroundScheduler for AndroidScheduler {
    fn init(&self, _settings: AppSettings) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async {
            // Background execution is deferred; the foreground/resume pass is
            // the guaranteed sync path (same contract as the old client).
            Ok(())
        })
    }

    fn update_settings(&self, _settings: AppSettings) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    fn cancel_all(&self) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
}
