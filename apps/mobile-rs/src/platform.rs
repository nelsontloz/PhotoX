#[cfg(any(target_os = "android", target_os = "ios"))]
pub fn build_deps() -> crate::app::AppDeps {
    use std::sync::Arc;

    use crate::app::AppDeps;
    use crate::infra::http::ReqwestApi;
    use crate::model::PlatformHints;
    use crate::ports::{
        Api, BackgroundScheduler, Clock, MediaLibrary, NetworkStatus, PlayerApi, SystemClock,
        TokenStore, Wakelock,
    };

    let api: Arc<dyn Api> = match ReqwestApi::new(photox_core::DEFAULT_API_BASE_URL) {
        Ok(api) => Arc::new(api),
        Err(error) => panic!("could not build HTTP client: {error}"),
    };
    let data_dir = app_data_dir();
    let store = match crate::infra::store::Store::open(data_dir.join("photox-store.json")) {
        Ok(store) => store,
        Err(error) => panic!("could not open store {}: {error}", data_dir.display()),
    };
    let token_store: Arc<dyn TokenStore> =
        crate::infra::platform_store::platform_token_store(&data_dir);
    let media: Arc<dyn MediaLibrary> = crate::infra::platform_media::platform_media();
    let network: Arc<dyn NetworkStatus> = crate::infra::platform_net::platform_network();
    let wakelock: Arc<dyn Wakelock> = crate::infra::platform_net::platform_wakelock();
    let scheduler: Arc<dyn BackgroundScheduler> = crate::infra::platform_net::platform_scheduler();
    let player: Arc<dyn PlayerApi> = crate::infra::platform_player::platform_player();
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    #[cfg(target_os = "android")]
    let (safe_top, safe_bottom, safe_left, safe_right) =
        photox_ffi::android::insets().unwrap_or((0.0, 0.0, 0.0, 0.0));
    #[cfg(target_os = "android")]
    log::info!(
        "Android system insets (dp): top={safe_top} bottom={safe_bottom} left={safe_left} right={safe_right}"
    );
    #[cfg(not(target_os = "android"))]
    let (safe_top, safe_bottom, safe_left, safe_right) = (0.0, 0.0, 0.0, 0.0);

    AppDeps {
        store,
        api,
        token_store,
        media,
        network,
        wakelock,
        scheduler,
        player,
        clock,
        spool_dir: data_dir.join("upload-spool"),
        platform: PlatformHints {
            safe_top,
            safe_bottom,
            safe_left,
            safe_right,
            ime_bottom: 0.0,
            has_back_button: cfg!(target_os = "android"),
            supports_device_backup: true,
            supports_background: true,
        },
    }
}

/// Sends the Android task to the background (the root-screen Back behavior).
pub fn move_task_to_back() {
    #[cfg(target_os = "android")]
    {
        if let Err(error) = photox_ffi::android::dispatch("moveTaskToBack", ["", "", "", ""]) {
            log::warn!("moveTaskToBack: {error}");
        }
    }
}

/// Positions the native Android video surface over the viewer canvas, or
/// hides it when `rect` is `None`. Physical pixels relative to the window.
pub fn set_video_surface_rect(rect: Option<(i32, i32, i32, i32)>) {
    #[cfg(target_os = "android")]
    {
        let result = match rect {
            Some((x, y, width, height)) => {
                let xs = x.to_string();
                let ys = y.to_string();
                let ws = width.to_string();
                let hs = height.to_string();
                photox_ffi::android::dispatch(
                    "videoRect",
                    [xs.as_str(), ys.as_str(), ws.as_str(), hs.as_str()],
                )
            }
            None => photox_ffi::android::dispatch("videoHide", ["", "", "", ""]),
        };
        if let Err(error) = result {
            log::warn!("video overlay: {error}");
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = rect;
    }
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub fn app_data_dir() -> std::path::PathBuf {
    #[cfg(target_os = "android")]
    {
        photox_ffi::android::app_files_dir()
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from("."))
    }
    #[cfg(target_os = "ios")]
    {
        photox_ffi::ios::app_support_dir()
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from("."))
    }
}
