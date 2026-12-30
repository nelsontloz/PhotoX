//! cdylib entry point for Android's NativeActivity glue.

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "Rust" fn android_main(app: android_activity::AndroidApp) {
    photox_mobile::launch::android_main_entry(app);
}
