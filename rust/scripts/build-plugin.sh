#!/usr/bin/env bash
# Build the Neutrafi Monitor Correction CLAP and wrap it as VST3, on macOS
# also as AUv2 (Audio Units exist on macOS only). Windows: run it in Git Bash.
#
# Layout after a successful run (relative to rust/):
#   target/bundled/Neutrafi Monitor Correction.clap
#   target/plugin-wrapper/bundled/Neutrafi Monitor Correction.vst3
#   target/plugin-wrapper/bundled/Neutrafi Monitor Correction.component  (macOS)
#
# Requirements: Rust, CMake >= 3.21, network access for the pinned clap-wrapper
# and SDK downloads, and a C++ compiler: Xcode or its Command Line Tools on
# macOS, MSVC (Visual Studio Build Tools) on Windows, GCC or Clang on Linux.
# Set CMAKE_BIN=/path/to/cmake if CMake is not on PATH.
#
# Outside macOS the VST3 does not hold the CLAP: it loads the installed one, so
# install both.
#
# APPLE_SIGNING_IDENTITY names a Developer ID identity to sign with; without it
# the macOS bundles are signed ad hoc. NF_LICENCES=1 puts the licence texts into
# each bundle, as a release must (needs cargo-about, see rust/scripts/licences.py).
#
# Usage:
#   rust/scripts/build-plugin.sh                 build, print paths
#   rust/scripts/build-plugin.sh --install       also copy into your plug-in folders
#   rust/scripts/build-plugin.sh --auval         macOS: install the AU temporarily and run auval
#   rust/scripts/build-plugin.sh --help
#
# --install copies to the per-user folders that the formats name:
#   CLAP (include/clap/entry.h of the CLAP SDK) and VST3 (VST 3 Developer
#   Portal, "Plug-in Locations")
#   macOS    ~/Library/Audio/Plug-Ins/{CLAP,VST3,Components}
#   Windows  %LOCALAPPDATA%\Programs\Common\{CLAP,VST3}
#   Linux    ~/.clap and ~/.vst3

set -euo pipefail

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
rust_root="$(cd "${script_dir}/.." && pwd)"
cd "${rust_root}"

plugin_name="Neutrafi Monitor Correction"
clap_bundle="${rust_root}/target/bundled/${plugin_name}.clap"
wrapper_dir="${rust_root}/target/plugin-wrapper"
vst3_bundle="${wrapper_dir}/bundled/${plugin_name}.vst3"
au_bundle="${wrapper_dir}/bundled/${plugin_name}.component"

cmake_bin="${CMAKE_BIN:-cmake}"
python_bin=python3

case "$(uname -s)" in
  Darwin) os=macos ;;
  Linux) os=linux ;;
  MINGW*|MSYS*)
    os=windows
    python_bin=python
    ;;
  *)
    echo "the plug-in is built on macOS, Windows and Linux only" >&2
    exit 1
    ;;
esac

run_auval=0
install=0
for arg in "$@"; do
  case "${arg}" in
    --auval) run_auval=1 ;;
    --install) install=1 ;;
    --help|-h)
      sed -n '2,/^$/p' "${script_dir}/build-plugin.sh" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    *)
      echo "unknown argument: ${arg}" >&2
      exit 2
      ;;
  esac
done

if [[ "${run_auval}" -eq 1 && "${os}" != macos ]]; then
  echo "--auval checks the Audio Unit, which exists on macOS only" >&2
  exit 2
fi

if ! command -v "${cmake_bin}" >/dev/null 2>&1; then
  cat >&2 <<EOF
CMake was not found ('${cmake_bin}').
Install CMake >= 3.21 (for example 'brew install cmake' or
'python3 -m pip install cmake') or set CMAKE_BIN=/path/to/cmake, then rerun.
The CLAP itself can still be built without CMake with:
  cd rust && cargo xtask bundle nf-plugin --release
EOF
  exit 1
fi

printf '\n== CLAP bundle ==\n'
cargo xtask bundle nf-plugin --release

# A folder on macOS, one file elsewhere.
if [[ ! -e "${clap_bundle}" ]]; then
  echo "expected CLAP bundle at '${clap_bundle}' but it does not exist" >&2
  exit 1
fi

printf '\n== Wrappers ==\n'
# macos_include_clap_in_bundle() is a PRE_BUILD command. If the bundle already
# exists and the wrapper itself is up to date, CMake will not rerun it, leaving
# a stale embedded .clap. Always rebuild the two bundles from scratch.
rm -rf "${vst3_bundle}" "${au_bundle}"
# The AU build helper bakes the CLAP descriptor ID into its generated Cocoa
# class headers. Regenerate it on every run so a renamed/re-ID'd CLAP cannot
# leave stale headers behind.
rm -f "${wrapper_dir}/neutrafi_monitor_correction_auv2-build-helper"
rm -rf "${wrapper_dir}/neutrafi_monitor_correction_auv2-build-helper-output"

# CMAKE_POLICY_VERSION_MINIMUM keeps the VST3 SDK's older CMake files usable
# with CMake 4.x; it is ignored by 3.x.
"${cmake_bin}" \
  -S "${rust_root}/plugin-wrapper" \
  -B "${wrapper_dir}" \
  -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_POLICY_VERSION_MINIMUM=3.5 \
  -DCLAP_BUNDLE="${clap_bundle}"
"${cmake_bin}" --build "${wrapper_dir}" --config Release --parallel

if [[ -n "${NF_LICENCES:-}" ]]; then
  licences="${wrapper_dir}/licences.txt"
  "${python_bin}" -I "${script_dir}/licences.py" --plugin --target "$(rustc -vV | sed -n 's/^host: //p')" \
    --sdks "${wrapper_dir}" --out "${licences}"
fi

bundles=("${clap_bundle}" "${vst3_bundle}")
if [[ "${os}" == macos ]]; then
  bundles+=("${au_bundle}")
fi

# The macOS wrappers embed the CLAP and load it through CFBundle/dlopen. A
# signature is required on current macOS before auval/hosts will load the
# bundle, and the embedded CLAP is signed before the bundle around it.
identity="${APPLE_SIGNING_IDENTITY:--}"
sign=(codesign --force --sign "${identity}")
if [[ "${identity}" != "-" ]]; then
  # What notarization asks for.
  sign+=(--options runtime --timestamp)
fi
for bundle in "${bundles[@]}"; do
  # The CLAP outside macOS is one file and holds nothing else.
  [[ -d "${bundle}" ]] || continue
  if [[ -n "${NF_LICENCES:-}" ]]; then
    mkdir -p "${bundle}/Contents/Resources"
    cp "${licences}" "${bundle}/Contents/Resources/licences.txt"
  fi
  [[ "${os}" == macos ]] || continue
  for embedded in "${bundle}/Contents/PlugIns/"*.clap; do
    [[ -e "${embedded}" ]] && "${sign[@]}" "${embedded}"
  done
  "${sign[@]}" "${bundle}"
done

for bundle in "${bundles[@]}"; do
  if [[ ! -e "${bundle}" ]]; then
    echo "missing build output: '${bundle}'" >&2
    exit 1
  fi
done

printf '\nBuilt:\n'
printf '  %s\n' "${bundles[@]}"

if [[ "${install}" -eq 1 ]]; then
  printf '\n== Install ==\n'
  case "${os}" in
    macos)
      root="${HOME}/Library/Audio/Plug-Ins"
      folders=("${root}/CLAP" "${root}/VST3" "${root}/Components")
      ;;
    windows)
      root="$(cygpath -u "${LOCALAPPDATA:?}")/Programs/Common"
      folders=("${root}/CLAP" "${root}/VST3")
      ;;
    linux) folders=("${HOME}/.clap" "${HOME}/.vst3") ;;
  esac
  # Same order in both lists.
  for i in "${!bundles[@]}"; do
    mkdir -p "${folders[i]}"
    target="${folders[i]}/$(basename "${bundles[i]}")"
    rm -rf "${target}"
    cp -R "${bundles[i]}" "${target}"
    printf 'Installed %s\n' "${target}"
  done
fi

if [[ "${run_auval}" -eq 1 ]]; then
  if ! command -v auval >/dev/null 2>&1; then
    echo "--auval requested but auval is not available" >&2
    exit 1
  fi
  printf '\n== auval ==\n'
  components="${HOME}/Library/Audio/Plug-Ins/Components"
  installed="${components}/${plugin_name}.component"
  cleanup_installed=0
  if [[ ! -d "${installed}" ]]; then
    mkdir -p "${components}"
    cp -R "${au_bundle}" "${components}/"
    cleanup_installed=1
  elif [[ "${install}" -eq 0 ]]; then
    echo "auval would test the copy already in '${components}', not this build." >&2
    echo "Add --install to replace that copy first." >&2
    exit 1
  fi
  # Refresh the AudioComponent registrar so it notices the newly copied bundle.
  killall -9 AudioComponentRegistrar 2>/dev/null || true
  sleep 1
  status=0
  auval -v aufx mcor Ntrf || status=$?
  if [[ "${cleanup_installed}" -eq 1 ]]; then
    rm -rf "${installed}"
  fi
  exit "${status}"
fi
