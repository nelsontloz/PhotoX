#!/usr/bin/env bash
# Android AVD/device e2e runner: boots a fresh compose core stack, builds the
# `e2e`-feature APK, seeds MediaStore fixtures, and runs all 15 scenarios
# inside the app on the Android device/emulator through adb reverse.
#
#   MOBILE_E2E_AVD=<id>       AVD to boot (default: photox; ignored if an emulator is running)
#   MOBILE_E2E_HEADLESS=1     boot emulator without a window (default 1)
#   MOBILE_E2E_KEEP=1         leave stack/emulator running
#   MOBILE_E2E_NO_BUILD=1     reuse build/photox-mobile-debug.apk
#   MOBILE_E2E_ABIS=x86_64    ABI(s) passed to build-android (default x86_64)
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
MOBILE="$ROOT/apps/mobile-rs"
PACKAGE="com.photox.photox_mobile"
SDK="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Android/Sdk}}"
ADB="${ADB:-$SDK/platform-tools/adb}"
EMULATOR="$SDK/emulator/emulator"
AVD="${MOBILE_E2E_AVD:-photox}"
LOG_DIR="${TMPDIR:-/tmp}/photox-mobile-rs-e2e"
mkdir -p "$LOG_DIR"

die() { echo "ERROR: $*" >&2; exit 1; }
[ -x "$ADB" ] || die "adb not found at $ADB"

pick_port() { node -e "const s=require('net').createServer(); s.listen(0,'127.0.0.1',()=>{console.log(s.address().port); s.close()})"; }
CORE_PORT="${MOBILE_E2E_CORE_PORT:-$(pick_port)}"
export MOBILE_E2E_CORE_PORT="$CORE_PORT"
PROJECT="${MOBILE_E2E_PROJECT:-photox-mobile-rs-android-$$-$RANDOM}"
COMPOSE=(docker compose -p "$PROJECT" -f "$ROOT/docker-compose.yml" -f "$ROOT/docker-compose.e2e.yml" -f "$ROOT/docker-compose.mobile-e2e.yml")
DEVICE_PORT=38080
APP_URL="http://127.0.0.1:${DEVICE_PORT}"
STARTED_EMU=0
SERIAL=""

cleanup() {
  local status=$?
  if [ "${MOBILE_E2E_KEEP:-0}" = "1" ]; then
    echo "MOBILE_E2E_KEEP=1: stack $PROJECT core=127.0.0.1:$CORE_PORT, emulator=${SERIAL:-none}"
    return 0
  fi
  "${COMPOSE[@]}" down -v --remove-orphans >/dev/null 2>&1 || true
  if [ "$STARTED_EMU" = "1" ] && [ -n "$SERIAL" ]; then
    "$ADB" -s "$SERIAL" emu kill >/dev/null 2>&1 || true
  fi
  exit "$status"
}
trap cleanup EXIT

# 1. fresh core stack
"${COMPOSE[@]}" down -v --remove-orphans >/dev/null 2>&1 || true
if [ "${MOBILE_E2E_BUILD:-0}" = "1" ]; then
  "${COMPOSE[@]}" up -d --build
else
  "${COMPOSE[@]}" up -d
fi
echo "Waiting for core on 127.0.0.1:${CORE_PORT}..."
for i in $(seq 1 180); do
  if curl -sf "http://127.0.0.1:${CORE_PORT}/health" >/dev/null 2>&1; then break; fi
  [ "$i" -eq 180 ] && { "${COMPOSE[@]}" logs --tail=40; die "core not ready"; }
  sleep 1
done

# 2. emulator/device
SERIAL="$("$ADB" devices | awk '$2=="device" && $1 ~ /^emulator-/ {print $1; exit}')"
if [ -z "$SERIAL" ]; then
  [ -x "$EMULATOR" ] || die "no emulator running and emulator binary missing at $EMULATOR"
  EMU_ARGS=(-avd "$AVD" -no-audio -no-snapshot)
  if [ "${MOBILE_E2E_HEADLESS:-1}" = "1" ]; then
    EMU_ARGS+=(-no-window -no-boot-anim -gpu swiftshader_indirect)
  else
    EMU_ARGS+=(-gpu auto)
  fi
  echo "Booting AVD $AVD..."
  nohup "$EMULATOR" "${EMU_ARGS[@]}" >"$LOG_DIR/emulator.log" 2>&1 &
  STARTED_EMU=1
  for i in $(seq 1 90); do
    SERIAL="$("$ADB" devices | awk '$2=="device" && $1 ~ /^emulator-/ {print $1; exit}')"
    [ -n "$SERIAL" ] && break
    sleep 2
  done
  [ -n "$SERIAL" ] || { tail -20 "$LOG_DIR/emulator.log" >&2; die "emulator $AVD did not appear"; }
fi
for i in $(seq 1 180); do
  [ "$("$ADB" -s "$SERIAL" shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = "1" ] && break
  [ "$i" -eq 180 ] && die "emulator $SERIAL did not boot"
  sleep 2
done
echo "Using device $SERIAL"

# 3. build e2e APK
if [ "${MOBILE_E2E_NO_BUILD:-0}" != "1" ]; then
  echo "Building e2e APK..."
  (cd "$MOBILE" && ANDROID_E2E=1 ANDROID_ABIS="${MOBILE_E2E_ABIS:-x86_64}" ./scripts/build-android.sh) \
    >"$LOG_DIR/build.log" 2>&1 || { tail -40 "$LOG_DIR/build.log" >&2; die "android build failed"; }
fi
APK="$MOBILE/build/photox-mobile-debug.apk"
[ -f "$APK" ] || die "missing APK $APK"
"$ADB" -s "$SERIAL" install -r -g "$APK" >/dev/null || die "APK install failed"

# 4. seed MediaStore fixtures (Camera + E2EAlbum)
FIX="$LOG_DIR/fixtures"
mkdir -p "$FIX"
cp "$ROOT/e2e/fixtures/photo.jpg" "$FIX/e2e-small.jpg"
cp "$ROOT/e2e/fixtures/photo-text.jpg" "$FIX/e2e-album.jpg"
if [ ! -s "$FIX/e2e-large.jpg" ]; then
  { cat "$ROOT/e2e/fixtures/photo.jpg"; head -c $((24 * 1024 * 1024)) /dev/zero; } >"$FIX/e2e-large.jpg"
fi
for entry in Camera/e2e-small.jpg Camera/e2e-large.jpg E2EAlbum/e2e-album.jpg; do
  folder="DCIM/${entry%/*}"; name="${entry##*/}"
  "$ADB" -s "$SERIAL" shell content delete --uri content://media/external/images/media \
    --where "_display_name='$name'" >/dev/null 2>&1 || true
  "$ADB" -s "$SERIAL" shell rm -f "/sdcard/$folder/$name" >/dev/null 2>&1 || true
  "$ADB" -s "$SERIAL" shell mkdir -p "/sdcard/$folder" >/dev/null 2>&1 || true
  "$ADB" -s "$SERIAL" push "$FIX/$name" "/sdcard/$folder/$name" >/dev/null ||
    die "could not push $name"
  "$ADB" -s "$SERIAL" shell am broadcast -a android.intent.action.MEDIA_SCANNER_SCAN_FILE \
    -d "file:///sdcard/$folder/$name" >/dev/null 2>&1 || true
done
sleep 2

# 5. per-scenario run
"$ADB" -s "$SERIAL" reverse tcp:${DEVICE_PORT} tcp:${CORE_PORT} >/dev/null
SCENARIOS=(
  auth_flow auth_protocol upload_paths upload_dedup upload_resume
  upload_token_expired upload_token_revoked
  folder_album_only folder_album_hidden folder_album_pre_mapping
  folder_album_dedup folder_album_repair folder_album_deleted
  library_merged_server_only library_merged_phone
)
FAILED=0
for scenario in "${SCENARIOS[@]}"; do
  echo "=== $scenario ==="
  "$ADB" -s "$SERIAL" shell pm clear "$PACKAGE" >/dev/null 2>&1 || true
  for perm in READ_MEDIA_IMAGES READ_MEDIA_VIDEO READ_MEDIA_VISUAL_USER_SELECTED ACCESS_MEDIA_LOCATION; do
    "$ADB" -s "$SERIAL" shell pm grant "$PACKAGE" "android.permission.$perm" >/dev/null 2>&1 || true
  done
  printf '{"scenario":"%s","apiBaseUrl":"%s"}' "$scenario" "$APP_URL" | \
    "$ADB" -s "$SERIAL" shell "run-as $PACKAGE sh -c 'mkdir -p files && cat > files/e2e-request.json'" || {
      echo "FAIL $scenario (could not write request)"; FAILED=1; continue;
    }
  "$ADB" -s "$SERIAL" logcat -c >/dev/null 2>&1 || true
  "$ADB" -s "$SERIAL" shell am start -n "$PACKAGE/android.app.NativeActivity" >/dev/null || {
    echo "FAIL $scenario (launch)"; FAILED=1; continue;
  }
  result=""
  for i in $(seq 1 600); do
    result="$("$ADB" -s "$SERIAL" shell "run-as $PACKAGE cat files/e2e-result.json 2>/dev/null" 2>/dev/null | tr -d '\r' || true)"
    [ -n "$result" ] && break
    sleep 0.5
  done
  if echo "$result" | grep -q '"status":"passed"'; then
    echo "PASS $scenario"
  else
    echo "FAIL $scenario: ${result:-no result (timeout)}"
    "$ADB" -s "$SERIAL" logcat -d | grep -E "FATAL|AndroidRuntime|photox|panicked" | tail -20 || true
    FAILED=1
  fi
  "$ADB" -s "$SERIAL" shell am force-stop "$PACKAGE" >/dev/null 2>&1 || true
done
[ "$FAILED" -eq 0 ] || die "android e2e failed"
echo "Android e2e passed (${#SCENARIOS[@]}/15)."
