#[cfg(any(target_os = "android", target_os = "ios"))]
use crate::ui::shell::Shell;
#[cfg(any(target_os = "android", target_os = "ios"))]
use std::sync::Arc;

pub fn main_entry() {
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        photox_ffi::init_logging();
        let deps = crate::platform::build_deps();
        run_ui(deps, default_options());
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        eprintln!("PhotoX mobile targets Android and iOS only.");
        std::process::exit(2);
    }
}

#[cfg(target_os = "android")]
pub fn android_main_entry(app: android_activity::AndroidApp) {
    photox_ffi::init_logging();
    if let Err(error) = photox_ffi::android::init(&app) {
        log::error!("could not initialize Android bridge: {error}");
        return;
    }
    let _ = photox_ffi::android::dispatch("configureSystemBars", ["", "", "", ""]);
    #[cfg(feature = "e2e")]
    if let Some(dir) = photox_ffi::android::app_files_dir() {
        let dir = std::path::PathBuf::from(dir);
        if dir.join("e2e-request.json").exists() {
            crate::e2e::run_request_file(&dir);
            return;
        }
    }
    let deps = crate::platform::build_deps();
    let mut options = default_options();
    options.android_app = Some(app);
    run_ui(deps, options);
}

#[cfg(any(target_os = "android", target_os = "ios"))]
fn default_options() -> eframe::NativeOptions {
    eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("PhotoX")
            .with_inner_size([400.0, 800.0]),
        ..Default::default()
    }
}

#[cfg(any(target_os = "android", target_os = "ios"))]
fn run_ui(deps: crate::app::AppDeps, options: eframe::NativeOptions) {
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(error) => {
            log::error!("could not start tokio runtime: {error}");
            return;
        }
    };
    let handle = rt.handle().clone();
    let app = Arc::new(crate::app::App::new(deps, handle.clone()));
    app.spawn_bootstrap();
    #[cfg(target_os = "android")]
    {
        let app_for_insets = app.clone();
        handle.spawn(async move {
            let mut last = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                let Some((top, bottom, left, right)) =
                    tokio::task::spawn_blocking(photox_ffi::android::insets)
                        .await
                        .ok()
                        .flatten()
                else {
                    continue;
                };
                if (top, bottom, left, right) == last
                    || (top == 0.0 && bottom == 0.0 && left == 0.0 && right == 0.0)
                {
                    continue;
                }
                last = (top, bottom, left, right);
                log::info!("Android insets updated (dp): top={top} bottom={bottom} left={left} right={right}");
                let mut hints = app_for_insets.view().platform;
                hints.safe_top = top;
                hints.safe_bottom = bottom;
                hints.safe_left = left;
                hints.safe_right = right;
                app_for_insets.set_platform_hints(hints);
            }
        });
    }
    let app_for_shell = app.clone();
    let result = eframe::run_native(
        "PhotoX",
        options,
        Box::new(move |cc| {
            let ctx = cc.egui_ctx.clone();
            let ctx_for_waker = ctx.clone();
            app_for_shell.set_waker(Arc::new(move || ctx_for_waker.request_repaint()));
            Ok(Box::new(Shell::new(app_for_shell.clone(), ctx)))
        }),
    );
    if let Err(error) = result {
        log::error!("eframe failed: {error}");
    }
    drop(rt);
}
