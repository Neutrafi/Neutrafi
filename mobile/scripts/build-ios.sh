#!/usr/bin/env bash
# Archive the iOS app and export the .ipa for App Store Connect. Needs a Mac with Xcode and
# CocoaPods (`pod`).
#
#   APPLE_TEAM_ID       the developer team
#   ASC_KEY_PATH        App Store Connect API key file (AuthKey_<id>.p8)
#   ASC_KEY_ID          its key ID
#   ASC_ISSUER_ID       the issuer ID of the team's keys
#   NEUTRAFI_BUILD      optional, 1 to 99: another upload of the same version
#
# `--unsigned` stops after an unsigned Release archive and needs none of the above.
set -euo pipefail

unsigned=
case "${1:-}" in
  --unsigned) unsigned=1 ;;
  '') : "${APPLE_TEAM_ID:?}" "${ASC_KEY_PATH:?}" "${ASC_KEY_ID:?}" "${ASC_ISSUER_ID:?}"
    ASC_KEY_PATH=$(cd "$(dirname "$ASC_KEY_PATH")" && pwd)/$(basename "$ASC_KEY_PATH")
    [ -f "$ASC_KEY_PATH" ] || { echo "No API key at $ASC_KEY_PATH" >&2; exit 1; } ;;
  *) echo "usage: $0 [--unsigned]" >&2; exit 2 ;;
esac
command -v pod >/dev/null || { echo "CocoaPods (pod) is not on the PATH" >&2; exit 1; }

cd "$(dirname "$0")/.."
# A store build always uses the real transport.
unset EXPO_PUBLIC_NEUTRAFI_TRANSPORT
npm ci
npx expo prebuild --platform ios --no-install --clean
(cd ios && pod install)

out=build/ios
rm -rf "$out"
archive=$out/NeutrafiRemote.xcarchive
build=(xcodebuild -workspace ios/NeutrafiRemote.xcworkspace -scheme NeutrafiRemote
  -configuration Release -destination generic/platform=iOS -archivePath "$archive")

if [ -n "$unsigned" ]; then
  "${build[@]}" CODE_SIGNING_ALLOWED=NO -quiet archive
  echo "Unsigned archive: mobile/$archive"
  exit 0
fi

sign=(-allowProvisioningUpdates -authenticationKeyPath "$ASC_KEY_PATH"
  -authenticationKeyID "$ASC_KEY_ID" -authenticationKeyIssuerID "$ASC_ISSUER_ID")
"${build[@]}" "${sign[@]}" DEVELOPMENT_TEAM="$APPLE_TEAM_ID" CODE_SIGN_STYLE=Automatic -quiet archive

cat > "$out/ExportOptions.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>method</key><string>app-store-connect</string>
  <key>destination</key><string>export</string>
  <key>signingStyle</key><string>automatic</string>
  <key>teamID</key><string>$APPLE_TEAM_ID</string>
  <key>manageAppVersionAndBuildNumber</key><false/>
</dict>
</plist>
PLIST
xcodebuild -exportArchive -archivePath "$archive" -exportPath "$out/export" \
  -exportOptionsPlist "$out/ExportOptions.plist" "${sign[@]}"
echo "Exported: mobile/$out/export"
