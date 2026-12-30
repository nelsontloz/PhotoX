# iOS target — current state

`Info.plist` carries the keys the current Flutter app depends on (PhotoKit
usage string, ATS local networking for self-hosted `http://` core, background
modes, BGTaskScheduler identifiers). The Rust core, app controller and egui
screens are platform-neutral; `src/infra/ios_*.rs` and
`crates/photox-ffi/src/ios.rs` are the seam where the native PhotoKit,
Keychain, AVPlayer, Network and BGTaskScheduler bridge belongs.

The native iOS bridge and Xcode packaging are **not implemented yet** in this
pass; `src/infra/ios_*.rs` are explicit stubs so the target compiles while the
bridge is built on macOS. The Android
bridge (`android/src/main/java/.../AndroidHelpers.java` + `photox-ffi/src/android.rs`)
is the reference for the JNI/Java split and has been exercised on an emulator.
