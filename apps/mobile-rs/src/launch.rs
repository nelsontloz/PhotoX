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
    let app = Arc::new(crate::app::App::new(deps, handle));
    app.spawn_bootstrap();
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
