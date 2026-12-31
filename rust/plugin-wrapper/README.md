# VST3 and AUv2 wrappers

This directory contains only the `clap-wrapper` build. The plugin itself is
`rust/crates/nf-plugin`, a nice-plug CLAP.

```sh
cd ..
export CARGO_HOME=/tmp/nf-cargo
cargo xtask bundle nf-plugin --release
scripts/build-plugin.sh
```

`CMakeLists.txt`:

- fetches `clap-wrapper` v0.17.0 with `FetchContent`;
- lets clap-wrapper pin VST3 SDK `v3.8.0_build_66` (MIT) and AudioUnitSDK
  `AudioUnitSDK-1.1.0` (Apache-2.0) through its documented
  `CLAP_WRAPPER_DOWNLOAD_DEPENDENCIES` path;
- builds the VST3 wrapper with the stable TUID
  `5c5a931807ae36c78b2c9f1a2a7fa12e`;
- builds an **effect** AUv2 (`aufx`, subtype `mcor`, manufacturer `Ntrf`), not
  the instrument type clap-wrapper's top-level default uses;
- on macOS embeds the `.clap` in each bundle's `Contents/PlugIns`, so the
  wrappers are self-contained while still falling back to the standard CLAP
  paths;
- builds no AUv2 on Windows and Linux: Audio Units exist on macOS only;
- writes the bundles to `target/plugin-wrapper/bundled`.

## Windows and Linux

The VST3 is the folder bundle of the VST3 specification
(`Contents/x86_64-win` or `Contents/x86_64-linux`), with the class id of the
macOS one. It does not hold the CLAP: when a DAW opens it, clap-wrapper loads
the `.clap` of the same name from the CLAP folders (`/usr/lib/clap`,
`~/.clap`; `%CommonProgramFiles%\CLAP`, `%LOCALAPPDATA%\Programs\Common\CLAP`)
or from `CLAP_PATH`. Linking the CLAP in would need nice-plug built as a static
library; run-time loading keeps the one validated binary. So the two ship and
install together.

The wrapper has no window of its own, and the VST3 SDK is built without VSTGUI,
so it needs no system package on Linux beyond a C++ compiler and CMake.

## macOS signing

The wrapper host loads the same-named `.clap` through its CLAP search paths;
`Contents/PlugIns` is one of those paths on macOS. Deep ad-hoc signing is
required before hosts and `auval` load the bundles:

```sh
codesign --force --deep --sign - "target/plugin-wrapper/bundled/Neutrafi Monitor Correction.vst3"
codesign --force --deep --sign - "target/plugin-wrapper/bundled/Neutrafi Monitor Correction.component"
```

`rust/scripts/build-plugin.sh` does the build and signing, with optional
`--install` and `--auval`.

## Licensing

- clap-wrapper — MIT
- VST3 SDK ≥ 3.8.0 — MIT
- AudioUnitSDK — Apache-2.0
- CLAP — MIT

See [`../crates/nf-plugin/THIRD_PARTY_NOTICES.md`](../crates/nf-plugin/THIRD_PARTY_NOTICES.md).
"VST" is a trademark of Steinberg Media Technologies GmbH; it is used only as a
descriptive format name and no VST logo is used.
