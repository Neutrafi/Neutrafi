# Building Neutrafi

Everything lives under `rust/` (workspace, Tauri desktop app, React UI, plugin, sync server) and `mobile/` (phone companion). Requirements: a current stable Rust toolchain, Node 22+ and npm. On macOS, you need Xcode or Command Line Tools, and the live system-audio path needs macOS 14.2+. On Windows 11, you need the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/#windows), and the live system-audio path needs the effect that the [installer](#windows-installer) sets up. On Linux, the live system-audio path and room measurement need PipeWire. If `~/.cargo` is not writable, set `CARGO_HOME` to a writable directory.

## Rust workspace and desktop app

```sh
cd rust/ui
npm ci
npm run build            # first: the desktop app embeds this bundle
npm run typecheck && npm run lint && npm test
(cd .. && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace)
npm run tauri:dev        # desktop app in development
npm run tauri:build      # release program, rust/target/release/neutrafi
npm run tauri:build -- --bundles app   # macOS: Neutrafi.app in rust/target/release/bundle/macos
```

`rust/scripts/test-all.sh` runs the full local gate: the UI bundle, format, clippy, Rust tests, TypeScript, lint, component tests, Playwright E2E and a Tauri build. Install the browser once with `cd rust/ui && npx playwright install chromium`. `npm run dev` runs the UI in a browser against an in-memory mock, without Tauri.

Starting live processing on macOS asks for System Audio Recording permission. The app bundle's `Info.plist` is `rust/apps/desktop/Info.plist`. A development build is not Developer ID signed and not notarized, and macOS may ask again for permission after a rebuild. On Windows and Linux, Neutrafi asks no permission for system audio or the microphone.

## Sync server

`rust/apps/sync-server` is `neutrafi-sync`, the server for [sync](docs/protocol/SYNC.md). The messages, encryption and merging that it shares with the app are in `rust/crates/nf-sync`. The workspace checks above build and test both. To test them alone and to run a server on this computer:

```sh
cd rust
cargo test -p nf-sync -p neutrafi-sync
export PUBLIC_URL=http://localhost:8080 DATA_DIR=/tmp/neutrafi-sync
cargo run -p neutrafi-sync -- serve
cargo run -p neutrafi-sync -- invite mira   # second terminal, same two variables
```

Open the printed link to choose a password, then enter `http://localhost:8080` in Settings › Sync. Plain `http://` works only on the same computer. `cargo run -p neutrafi-sync -- --help` lists every setting.

The tests in `rust/apps/desktop/src/sync/tests` run the app's sync against this server in one process. The load check takes about 40 seconds: `cargo test --release -p neutrafi-sync --test load -- --ignored --nocapture`.

`docker build -f apps/sync-server/Dockerfile -t neutrafi-sync .` in `rust/` makes the image, and `compose.yaml` beside the Dockerfile adds HTTPS, as the [server guide](https://neutrafi.com/docs/guide/sync-server/) describes. The server has the version of the workspace, and publishing a release publishes its image.

## Linux packages

```sh
cd rust/apps/desktop
../../ui/node_modules/.bin/tauri build --bundles deb,rpm,appimage
```

They land in `rust/target/release/bundle`. `tauri.linux.conf.json` names what they depend on and the files in `packaging/linux`. On a system newer than the AppImage tools, such as Arch, set `NO_STRIP=true`.

## Licence texts

A release carries the licence texts of its libraries; a copy built by hand does not, and Settings › About says so. To include them, install `cargo install cargo-about --version 0.9.3 --locked --features cli` and run from the repository root:

```sh
python3 -I rust/scripts/licences.py --target <target triple> --out rust/apps/desktop/licences/licences.txt
```

Then add `--config tauri.release.conf.json` to the `tauri build` command. Such a copy also offers to replace itself with a newer release.

## Windows installer

Neutrafi changes the sound on Windows through an effect on each output, and the installer sets that effect up. Build it on Windows after `npm ci` in `rust/ui`:

```powershell
powershell -ExecutionPolicy Bypass -File rust\scripts\build-windows-installer.ps1
```

The installer lands in `rust\target\release\bundle\nsis`. It asks for administrator rights. It is code-signed only with a certificate (RELEASING.md, "Windows signing"), and SmartScreen warns about an unsigned one the first time.

## Plugin (CLAP, VST3, AU)

```sh
cd rust
cargo xtask bundle nf-plugin --release     # CLAP
scripts/build-plugin.sh                    # also VST3, on macOS AUv2 (CMake 3.21+, network)
scripts/build-plugin.sh --install          # copy into your plug-in folders
```

Outputs land in `rust/target/bundled` and `rust/target/plugin-wrapper/bundled`. On Windows, run the script in Git Bash. See `rust/crates/nf-plugin/README.md`.

## Mobile companion

```sh
cd mobile
npm ci
npm run typecheck && npm test
npx expo run:android   # or run:ios, on a Mac with Xcode and CocoaPods
```

`npx expo start` in Expo Go can only show the demo desktop: the real transport needs the native module, which `expo run` builds in. A store build is made with `mobile/scripts/build-android.sh` or `mobile/scripts/build-ios.sh`; see [RELEASING.md](RELEASING.md#phone-app). See also `mobile/README.md`.

## Offline audio fixture helper

`rust/scripts/audio-verification.py` generates and measures bounded WAV fixtures without opening audio devices. Run its tests with `python3 -I rust/scripts/test_audio_verification.py`.
