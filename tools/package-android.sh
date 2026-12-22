#!/usr/bin/env bash
# Builds dist/Recoon-android.apk, for phones (arm64, arm) and for emulators (x86-64).
#
# It needs the Android SDK and NDK, a JDK and rustup, and no Gradle. Set KEYSTORE and KEYSTORE_PASS
# to sign with a key of your own. Without them it makes a new key, and Android then takes the
# next version only after this one is uninstalled.
#
#   tools/package-android.sh           the app
#   tools/package-android.sh signal    build/Signal.apk too, which the tests record
set -euo pipefail
cd "$(dirname "$0")/.."
sdk=${ANDROID_HOME:?set ANDROID_HOME}
ndk=${ANDROID_NDK_HOME:?set ANDROID_NDK_HOME}
api=35
jar=$sdk/platforms/android-$api/android.jar
[ -f "$jar" ] || yes | "$sdk"/cmdline-tools/latest/bin/sdkmanager "platforms;android-$api" >/dev/null
tools=$(ls -d "$sdk"/build-tools/3[5-9]* | sort -V | tail -1)
clang=$(ls -d "$ndk"/toolchains/llvm/prebuilt/*/bin)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' core/Cargo.toml | head -1)
IFS=. read -r a b c <<< "$version"
out=build/android
rm -rf $out && mkdir -p $out dist

if [ -z "${KEYSTORE:-}" ]; then
  KEYSTORE=$out/key.p12 KEYSTORE_PASS=$(openssl rand -hex 16)
  keytool -genkeypair -keystore $KEYSTORE -storetype PKCS12 -storepass "$KEYSTORE_PASS" -alias recoon -keyalg EC -validity 10000 -dname "CN=Recoon, O=Velofy" 2>/dev/null
fi
export KEYSTORE_PASS

engine() { # Rust's target, clang's, Android's folder
  rustup target add "$1" >/dev/null
  (cd core && cargo build --quiet --release --lib --target "$1")
  mkdir -p "$out/app/lib/$3"
  "$clang/$2-clang" -shared -fPIC -O2 -s -Wall -Werror -ISources/CRecoon/include -Wl,-z,max-page-size=16384 -Wl,--gc-sections \
    -Wl,--exclude-libs,ALL -Wl,-z,defs android/jni/engine.c "core/target/$1/release/librecoon_core.a" -lm -ldl -o "$out/app/lib/$3/librecoon.so"
}

package() { # the sources' folder, a name for the work, where the APK goes
  local work=$out/$2 res=()
  mkdir -p "$work"/{gen,classes}
  if [ -d "$1/res" ]; then "$tools/aapt2" compile --dir "$1/res" -o "$work/res.zip"; res=("$work/res.zip"); fi
  "$tools/aapt2" link -o "$work/base.apk" -I "$jar" --manifest "$1/AndroidManifest.xml" --java "$work/gen" --min-sdk-version 29 --target-sdk-version $api \
    --version-name "$version" --version-code $((a * 10000 + b * 100 + c)) "${res[@]}"
  javac -Xlint:all,-options,-deprecation,-serial -Werror -source 8 -target 8 -bootclasspath "$jar:$tools/core-lambda-stubs.jar" -d "$work/classes" \
    $(find "$1/src" "$work/gen" -name '*.java')
  "$tools/d8" --release --min-api 29 --lib "$jar" --output "$work" $(find "$work/classes" -name '*.class')
  (cd "$work" && zip -q base.apk classes.dex && if [ -d lib ]; then zip -q -r base.apk lib; fi)
  "$tools/zipalign" -f -p 4 "$work/base.apk" "$work/aligned.apk"
  "$tools/apksigner" sign --ks "$KEYSTORE" --ks-pass env:KEYSTORE_PASS --out "$3" "$work/aligned.apk"
  rm -f "$3.idsig"
}

engine aarch64-linux-android aarch64-linux-android29 arm64-v8a
engine armv7-linux-androideabi armv7a-linux-androideabi29 armeabi-v7a
engine x86_64-linux-android x86_64-linux-android29 x86_64
package android app dist/Recoon-android.apk
if [ "${1:-}" = signal ]; then package android/signal signal build/Signal.apk; fi
"$tools/apksigner" verify --print-certs dist/Recoon-android.apk
"$tools/aapt2" dump badging dist/Recoon-android.apk | grep -E "^(package|uses-permission|native-code|targetSdk|minSdk|sdkVersion)"
ls -l dist/Recoon-android.apk
