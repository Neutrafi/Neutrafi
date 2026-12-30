#!/usr/bin/env bash
# The macOS steps of a release. Every step also works without secrets: the
# result is then signed ad hoc, not notarized, and marked as unsigned.
#
#   macos-release.sh keychain    import the certificate into a keychain for this run
#   macos-release.sh app DIR     bundle, notarize and copy the app and .dmg to DIR
#                                (after `tauri build --no-bundle`)
#   macos-release.sh plugin DIR  build, notarize and zip the plug-ins into DIR
#
# Secrets, all optional, as RELEASING.md lists them: APPLE_CERTIFICATE_BASE64,
# APPLE_CERTIFICATE_PASSWORD and APPLE_TEAM_ID for `keychain`; APPLE_API_KEY
# (the .p8 text), APPLE_API_KEY_ID and APPLE_API_ISSUER_ID for notarization;
# TAURI_SIGNING_PRIVATE_KEY for the updater's archive.
set -euo pipefail

rust="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "${work}"' EXIT

keychain() {
  if [[ -z "${APPLE_CERTIFICATE_BASE64:-}" ]]; then
    echo "No certificate: macOS files are signed ad hoc."
    return
  fi
  local file="${RUNNER_TEMP:?}/signing.keychain-db" password identity
  password="$(openssl rand -base64 24)"
  base64 --decode <<<"${APPLE_CERTIFICATE_BASE64}" >"${work}/certificate.p12"
  security create-keychain -p "${password}" "${file}"
  security set-keychain-settings -lut 21600 "${file}"
  security unlock-keychain -p "${password}" "${file}"
  security import "${work}/certificate.p12" -k "${file}" -P "${APPLE_CERTIFICATE_PASSWORD:?}" \
    -T /usr/bin/codesign
  security set-key-partition-list -S apple-tool:,apple: -s -k "${password}" "${file}" >/dev/null
  security list-keychains -d user -s "${file}" login.keychain-db
  identity="$(security find-identity -v -p codesigning "${file}" |
    sed -n 's/.*"\(Developer ID Application: .*\)"$/\1/p' | grep -F "${APPLE_TEAM_ID:-}" | head -n 1 || true)"
  if [[ -z "${identity}" ]]; then
    echo "The certificate holds no Developer ID Application identity for the team." >&2
    exit 1
  fi
  echo "APPLE_SIGNING_IDENTITY=${identity}" >>"${GITHUB_ENV:?}"
}

# True when this run signs with Developer ID and can notarize.
notarizes() {
  [[ -n "${APPLE_SIGNING_IDENTITY:-}" && -n "${APPLE_API_KEY:-}" ]]
}

# Sends one file to Apple and waits for the answer.
notarize() {
  xcrun notarytool submit "$1" --key "${work}/key.p8" --key-id "${APPLE_API_KEY_ID:?}" \
    --issuer "${APPLE_API_ISSUER_ID:?}" --wait --output-format json | tee "${work}/notary.json"
  grep -q '"status" *: *"Accepted"' "${work}/notary.json"
}

app() {
  local out="$1" config=(--config tauri.release.conf.json) flags=()
  if [[ -n "${TAURI_SIGNING_PRIVATE_KEY:-}" ]]; then
    config+=(--config '{"bundle":{"createUpdaterArtifacts":true}}')
  fi
  if notarizes; then
    printf '%s' "${APPLE_API_KEY}" >"${work}/key.p8"
  else
    flags+=(--unsigned)
  fi
  (
    cd "${rust}/apps/desktop"
    # Tauri notarizes and staples the .app itself, and reads the key's id in
    # APPLE_API_KEY. An empty variable counts as set, so unset what is missing.
    if notarizes; then
      export APPLE_API_KEY_PATH="${work}/key.p8" APPLE_API_ISSUER="${APPLE_API_ISSUER_ID:?}"
      export APPLE_API_KEY="${APPLE_API_KEY_ID:?}"
    else
      unset APPLE_API_KEY
    fi
    CI=true "${rust}/ui/node_modules/.bin/tauri" bundle --bundles app,dmg "${config[@]}"
  )
  if notarizes; then
    local dmg
    dmg="$(ls "${rust}"/target/release/bundle/dmg/*.dmg)"
    notarize "${dmg}"
    xcrun stapler staple "${dmg}"
  fi
  python3 -I "${rust}/scripts/release.py" collect --os macos --out "${out}" ${flags[@]+"${flags[@]}"}
}

plugin() {
  local out version name stage="${work}/plugin" bundle
  mkdir -p "$1" "${stage}"
  out="$(cd "$1" && pwd)"
  # Compiling runs third-party build scripts, which get no secrets.
  env -u APPLE_API_KEY -u APPLE_API_KEY_ID -u APPLE_API_ISSUER_ID NF_LICENCES=1 \
    "${rust}/scripts/build-plugin.sh"
  name="Neutrafi Monitor Correction"
  cp -R "${rust}/target/bundled/${name}.clap" "${rust}/target/plugin-wrapper/bundled/${name}".{vst3,component} "${stage}/"
  version="$(sed -n 's/^version = "\(.*\)"$/\1/p' "${rust}/Cargo.toml" | head -n 1)"
  local zip="${out}/Neutrafi_${version}_macos_aarch64_plugin.zip"
  # No extended attributes: other unzip tools write them out as `._` files,
  # which break the signatures.
  local pack=(ditto -c -k --norsrc --noextattr --noacl)
  "${pack[@]}" "${stage}" "${zip}"
  if notarizes; then
    # A zip holds no ticket, so staple each bundle and zip them again.
    printf '%s' "${APPLE_API_KEY}" >"${work}/key.p8"
    notarize "${zip}"
    for bundle in "${stage}"/*; do
      xcrun stapler staple "${bundle}"
    done
    rm "${zip}"
    "${pack[@]}" "${stage}" "${zip}"
  else
    : >"${out}/macos.unsigned"
  fi
  echo "${zip}"
}

case "${1:-}" in
  keychain) keychain ;;
  app) app "${2:?usage: macos-release.sh app DIR}" ;;
  plugin) plugin "${2:?usage: macos-release.sh plugin DIR}" ;;
  *)
    sed -n '2,14p' "${BASH_SOURCE[0]}" >&2
    exit 2
    ;;
esac
