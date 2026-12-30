//! The only crate allowed to contain `unsafe` platform glue.
//!
//! The Rust app crate keeps `#![forbid(unsafe_code)]`; Android JNI, iOS
//! Objective-C and any native rendering glue live here behind safe Rust
//! functions.

#![deny(unsafe_op_in_unsafe_fn)]

#[cfg(target_os = "android")]
pub mod android;
#[cfg(target_os = "ios")]
pub mod ios;

/// Initialize platform logging once per process.
pub fn init_logging() {
    #[cfg(target_os = "android")]
    {
        android_logger::init_once(
            android_logger::Config::default().with_max_level(log::LevelFilter::Info),
        );
    }
}

/// Returns whether a native platform helper layer is compiled in.
pub const fn has_native_bridge() -> bool {
    cfg!(any(target_os = "android", target_os = "ios"))
}
