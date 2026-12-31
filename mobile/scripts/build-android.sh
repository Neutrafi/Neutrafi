#!/usr/bin/env bash
# Build the signed Android App Bundle for Google Play.
#
#   NEUTRAFI_KEYSTORE           path to the upload keystore
#   NEUTRAFI_KEYSTORE_PASSWORD  its password
#   NEUTRAFI_KEY_ALIAS          the key in it
#   NEUTRAFI_KEY_PASSWORD       the key's password
#   NEUTRAFI_BUILD              optional, 1 to 99: another upload of the same version
#   ANDROID_HOME, JAVA_HOME     the Android SDK and a JDK 17
set -euo pipefail

: "${NEUTRAFI_KEYSTORE:?set NEUTRAFI_KEYSTORE to the upload keystore}"
: "${NEUTRAFI_KEYSTORE_PASSWORD:?}" "${NEUTRAFI_KEY_ALIAS:?}" "${NEUTRAFI_KEY_PASSWORD:?}"
: "${ANDROID_HOME:?set ANDROID_HOME to the Android SDK}"
[ -f "$NEUTRAFI_KEYSTORE" ] || { echo "No keystore at $NEUTRAFI_KEYSTORE" >&2; exit 1; }
# Gradle resolves a relative path against android/app.
NEUTRAFI_KEYSTORE=$(cd "$(dirname "$NEUTRAFI_KEYSTORE")" && pwd)/$(basename "$NEUTRAFI_KEYSTORE")
export NEUTRAFI_KEYSTORE

cd "$(dirname "$0")/.."
# A store build always uses the real transport.
unset EXPO_PUBLIC_NEUTRAFI_TRANSPORT
npm ci
npx expo prebuild --platform android --no-install --clean
(cd android && ./gradlew -I ../scripts/strip-home.gradle :app:bundleRelease --no-daemon)

bundle=android/app/build/outputs/bundle/release/app-release.aab
# jarsigner prints "jar is unsigned." and still succeeds.
jarsigner -verify "$bundle" | grep -q "jar verified" || { echo "$bundle is not signed" >&2; exit 1; }
[ "$(unzip -p "$bundle" | grep -acF "$HOME")" = 0 ] || { echo "$bundle names $HOME" >&2; exit 1; }
echo "Signed bundle: mobile/$bundle"
