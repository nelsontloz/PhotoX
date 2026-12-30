#!/usr/bin/env bash
# Hand-built Android APK: no Gradle. Compiles the Rust cdylib with the NDK,
# the Java helper with javac, dexes with d8, links with aapt2, aligns and signs.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

SDK="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Android/Sdk}}"
NDK_DIR="${ANDROID_NDK_HOME:-$(ls -d "$SDK"/ndk/* 2>/dev/null | sort -V | tail -1)}"
[ -n "$NDK_DIR" ] && [ -d "$NDK_DIR" ] || { echo "Android NDK not found (set ANDROID_NDK_HOME)" >&2; exit 1; }
BUILD_TOOLS="${ANDROID_BUILD_TOOLS:-$(ls -d "$SDK"/build-tools/* 2>/dev/null | sort -V | tail -1)}"
[ -d "$BUILD_TOOLS" ] || { echo "Android build-tools not found" >&2; exit 1; }
PLATFORM_JAR="$(ls -d "$SDK"/platforms/android-* 2>/dev/null | sort -V | tail -1)/android.jar"
[ -f "$PLATFORM_JAR" ] || { echo "android.jar not found" >&2; exit 1; }
TOOLCHAIN="$NDK_DIR/toolchains/llvm/prebuilt/linux-x86_64/bin"
[ -d "$TOOLCHAIN" ] || TOOLCHAIN="$NDK_DIR/toolchains/llvm/prebuilt/darwin-x86_64/bin"
API="${ANDROID_API_LEVEL:-35}"
ABIS="${ANDROID_ABIS:-arm64-v8a x86_64}"

OUT="$ROOT/target/android-build"
rm -rf "$OUT"
mkdir -p "$OUT/classes" "$OUT/dex" "$OUT/apk-root/lib" "$OUT/gen" "$ROOT/build"

# 1. Java helper classes + dex
find android/src/main/java -name '*.java' -print0 | xargs -0 \
  javac --release 8 -Xlint:-options -classpath "$PLATFORM_JAR" -d "$OUT/classes" 2>"$OUT/javac.log" ||
  { cat "$OUT/javac.log" >&2; exit 1; }
"$BUILD_TOOLS/d8" --release --min-api 29 --lib "$PLATFORM_JAR" \
  --output "$OUT/dex" $(find "$OUT/classes" -name '*.class')

# 2. Rust cdylibs (one per ABI)

for abi in $ABIS; do
  case "$abi" in
    arm64-v8a) target="aarch64-linux-android"; clang="$TOOLCHAIN/aarch64-linux-android${API}-clang" ;;
    armeabi-v7a) target="armv7-linux-androideabi"; clang="$TOOLCHAIN/armv7a-linux-androideabi${API}-clang" ;;
    x86_64) target="x86_64-linux-android"; clang="$TOOLCHAIN/x86_64-linux-android${API}-clang" ;;
    x86) target="i686-linux-android"; clang="$TOOLCHAIN/i686-linux-android${API}-clang" ;;
    *) echo "unsupported ABI: $abi" >&2; exit 1 ;;
  esac
  [ -x "$clang" ] || { echo "clang not found: $clang" >&2; exit 1; }
  env_key="$(echo "$target" | tr '-' '_')"
  FEATURES=()
  if [ "${ANDROID_E2E:-0}" = "1" ]; then FEATURES=(--features e2e); fi
  env "CC_${env_key}=$clang" \
      "AR_${env_key}=$TOOLCHAIN/llvm-ar" \
      "CARGO_TARGET_$(echo "$target" | tr '[:lower:]' '[:upper:]' | tr '-' '_')_LINKER=$clang" \
      cargo build --release --target "$target" -p photox-android "${FEATURES[@]}"
  mkdir -p "$OUT/apk-root/lib/$abi"
  cp "$ROOT/target/$target/release/libphotox_mobile_native.so" \
     "$OUT/apk-root/lib/$abi/libphotox_mobile_native.so"
done

# 3. Link manifest + resources -> base APK
RES_ARGS=()
if [ -d android/res ]; then
  "$BUILD_TOOLS/aapt2" compile --dir android/res -o "$OUT/res.zip" 2>"$OUT/aapt2-compile.log" ||
    { cat "$OUT/aapt2-compile.log" >&2; exit 1; }
  RES_ARGS=("$OUT/res.zip")
fi
"$BUILD_TOOLS/aapt2" link \
  -o "$OUT/base.apk" \
  --manifest android/AndroidManifest.xml \
  -I "$PLATFORM_JAR" \
  --min-sdk-version 29 \
  --target-sdk-version 35 \
  "${RES_ARGS[@]}" \
  --java "$OUT/gen" 2>"$OUT/aapt2.log" ||
  { cat "$OUT/aapt2.log" >&2; exit 1; }

# 4. Add classes.dex and native libs
cp "$OUT/dex/classes.dex" "$OUT/apk-root/classes.dex"
cp "$OUT/base.apk" "$OUT/unaligned.apk"
(cd "$OUT/apk-root" && zip -q -r "$OUT/unaligned.apk" classes.dex lib)

# 5. Align + sign with a local debug key
KEYSTORE="$ROOT/build/debug.keystore"
[ -f "$KEYSTORE" ] || keytool -genkeypair -v -keystore "$KEYSTORE" -storepass android -keypass android \
  -alias androiddebugkey -keyalg RSA -keysize 2048 -validity 10000 \
  -dname "CN=Android Debug,O=Android,C=US" >/dev/null 2>&1
"$BUILD_TOOLS/zipalign" -f 4 "$OUT/unaligned.apk" "$OUT/aligned.apk"
"$BUILD_TOOLS/apksigner" sign --ks "$KEYSTORE" --ks-pass pass:android \
  --key-pass pass:android --out "$ROOT/build/photox-mobile-debug.apk" "$OUT/aligned.apk"
"$BUILD_TOOLS/apksigner" verify "$ROOT/build/photox-mobile-debug.apk"

echo "Built $ROOT/build/photox-mobile-debug.apk"
