//! iOS Objective-C / AVFoundation / PhotoKit bridge.

pub fn app_support_dir() -> Option<String> {
    None
}

pub fn keychain_read() -> Result<Option<String>, String> {
    Err("iOS Keychain bridge is not initialized".into())
}

pub fn keychain_write(_raw: &str) -> Result<(), String> {
    Err("iOS Keychain bridge is not initialized".into())
}

pub fn keychain_clear() -> Result<(), String> {
    Err("iOS Keychain bridge is not initialized".into())
}
