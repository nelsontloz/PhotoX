# PhotoX Mobile (Rust / egui) — Android + iOS

Rust rewrite of `apps/mobile` (Flutter). Targets Android + iOS only; the
requested stack is tokio + reqwest (rustls) + egui/eframe 0.38 glow + `image`
+ `sha2` + `serde`/`serde_json` + `jiff`-class date handling (`chrono`).

## Layout (enforced by `scripts/check-architecture.sh`)

```text
src/
  main.rs launch.rs platform.rs lib.rs   # wiring only
  ui/        shell.rs (only file touching App), screens.rs, library.rs, viewer.rs
  app/       App, actions, auth, queue, sync, uploader, retry, RequestScope
  ports/     Api, TokenStore, MediaLibrary, NetworkStatus, Wakelock,
             BackgroundScheduler, PlayerApi, Clock
  infra/     http (reqwest), store (JSON single-writer), platform_android/ios,
             player_android/ios
  model/     AppView/StoreView views, queue rows, settings, library/album rules
crates/photox-core/    pure wire DTOs, endpoint constants, error envelope
crates/photox-ffi/     the only crate containing unsafe (JNI/Java + iOS seam)
crates/photox-android/ cdylib entry point (android_main)
android/               AndroidManifest.xml + hand-compiled Java helper
ios/                   Info.plist + native bridge status
scripts/               build-android.sh, e2e.sh, verify.sh, check-architecture.sh
```

Key design points carried over from the plan:
- UI is presentation only; screens read `AppView` snapshots and emit `Action`s.
  `ui/shell.rs` is the sole reader of `App` (`apply_action`, `tick`, `view`).
- `App::apply_action` is the controller; `App::tick(now, frame)` advances player
  state and repaint scheduling.
- Per-screen `RequestScope`/`RequestSlot` with monotonic tickets: route changes
  cancel in-flight reads and stale responses are ignored.
- Persistence is a single `Store` JSON document behind a mutex with a dedicated
  `StoreWriter` thread (coalesced snapshots, tmp → fsync → rename).
- Platform differences sit behind `ports`/`PlatformHints`; `cfg(target_os)`
  stays in `infra/**` and root files. `#![forbid(unsafe_code)]` on the app crate;
  FFI lives in `photox-ffi`.
- Upload/retry/dedup/resume/session/album-link algorithms mirror the Flutter
  client (8 MiB single threshold/session part, 4 GiB max, persisted receipts,
  retry-after honoured, auth refresh single-flight).

## Verification

```bash
cd apps/mobile-rs
cargo test --features testkit          # 22+ unit tests + 14 pipeline/app flow tests
./scripts/check-architecture.sh
./scripts/verify.sh                    # fmt + clippy -D warnings + tests + arch + e2e
./scripts/e2e.sh                       # boot compose stack + 15 core e2e scenarios (host)
./scripts/e2e-android.sh               # same 15 scenarios inside an Android AVD/device
./scripts/build-android.sh             # hand-built debug APK (arm64-v8a + x86_64)
```

`scripts/e2e.sh` runs the 15 scenarios from the Flutter `integration_test`
suite 1:1 against real core (auth flow/protocol, upload paths/dedup/resume/
token, merged library, six folder→album cases). No scenario is skipped or
ignored; `PHOTOX_E2E_API_URL` is required by the test binary and the script
boots the compose stack when it is unset.

`scripts/e2e-android.sh` builds the `e2e`-feature APK, boots a compose stack,
seeds MediaStore fixtures (`DCIM/Camera` + `DCIM/E2EAlbum`), sets up
`adb reverse`, and runs all 15 scenarios inside the app on the Android
emulator (verified 15/15 on an Android 15 x86_64 AVD). Results are exchanged
via `files/e2e-request.json` / `files/e2e-result.json`; `MOBILE_E2E_AVD`
defaults to `photox` (override, e.g. `MOBILE_E2E_AVD=yttv-mobile-35`).

## Android build (no Gradle)

`scripts/build-android.sh`:
1. `javac --release 8` + `d8` for `AndroidHelpers.java` (MediaStore query,
   exact-byte spool, JPEG thumbnails, Keystore AES-GCM session storage,
   connectivity/charging/keep-awake).
2. NDK clang cross-compiles `photox-android` (cdylib `libphotox_mobile_native.so`).
3. `aapt2 link`, zip classes.dex + `.so`, `zipalign`, `apksigner` with the
   debug key at `build/debug.keystore`.

Verified on an Android 15 x86_64 emulator: package installs, NativeActivity
starts, the Rust eframe/glow surface renders, the Java helper bridge loads
through the app class loader, and all 15 e2e scenarios pass via
`scripts/e2e-android.sh`. Min SDK 29. Set `ANDROID_E2E=1` to build the
`e2e`-feature APK used by the runner.

## Known gaps (this pass)

- **iOS native bridge + packaging**: `ios/README.md` / `src/infra/ios_*.rs` are
  stubs; the Rust core/UI compile path is there, but PhotoKit, Keychain,
  AVPlayer, local-network/battery, BGTaskScheduler and an Xcode build script are
  not implemented or tested (no macOS/Xcode on this host).
- **Playback**: `PlayerApi` seam is wired; Android Media3/ExoPlayer JNI and iOS
  AVPlayer implementations are not complete yet (`load` returns an explicit
  error; the viewer shows it instead of pretending playback works). Desktop
  libmpv was dropped with the desktop target.
- **Background sync**: Android/iOS schedulers are no-ops in this pass; the
  foreground/app-open pass is the guaranteed path (same contract as before).
- **NativeActivity IME**: the requested `android-native-activity` backend has
  limited soft-keyboard support; the login screen works with pre-granted
  permissions and hardware/emulator text input, but production IME support
  needs a custom Activity/InputConnection or the game-activity backend.
- **Cutover**: `apps/mobile` (Flutter) is kept in place until the iOS bridge
  and playback are complete; this crate is built in parallel under
  `apps/mobile-rs`. Android API+on-device e2e parity is green.
