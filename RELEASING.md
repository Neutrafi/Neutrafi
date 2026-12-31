# Releasing

Before public release, complete the hardware matrix in DEVICE_COMPATIBILITY.md, confirm the final bundle ID, name and licence, and supply the signing identities and notarization profile for each platform. Do not add certificates or credentials to git.

## Versions

The desktop app, command line, Windows effect, plugin, sync server and phone app share one version, one tag and one changelog. `[workspace.package] version` in `rust/Cargo.toml` is the source, and CI checks that the other files match it. A release that changes nothing in the phone app is not sent to the app stores; the phone app then takes the next number later.

Versions are plain `MAJOR.MINOR.PATCH` numbers without a suffix, because the App Store accepts nothing else. Before 1.0.0, a new feature or a breaking change raises MINOR, and a release with only fixes raises PATCH. From 1.0.0 on, Semantic Versioning applies to the command line, the settings file, Profiles and the plugin state.

Every Windows build given to other people needs a new version: the installed effect file has the version in its name. The remote and sync protocols, Profiles and the plugin state keep their own version numbers.

## Make a release

1. Set the new version in `rust/Cargo.toml`, then run `python3 -I rust/scripts/check-version.py` and correct each file it names.
2. Run `cargo check --workspace` in `rust/`, and `npm install --package-lock-only` in `rust/ui` and `mobile/`, to update the lock files.
3. In CHANGELOG.md, move the `Unreleased` entries under a new `## [X.Y.Z] - YYYY-MM-DD` heading.
4. Commit and push to `main`, and wait for CI to pass.
5. Do a dry run: GitHub → Actions → Release → Run workflow. It builds everything and keeps the files as workflow artifacts, among them `release` with the checksums and the release text. It makes no release.
6. Tag the commit and push the tag: `git tag vX.Y.Z && git push origin vX.Y.Z`. The workflow checks the tag against the version and the changelog, builds, and makes a **draft** release.
7. Download the files from the draft, check them against `SHA256SUMS` (`sha256sum --check SHA256SUMS`) and test them on real machines: install, start, play sound, update from the last release, uninstall.
8. Sign the Windows files by hand (below) if the certificate is ready.
9. Publish the draft on GitHub. The workflow never does. The app's updater sees a release only once it is published. Publishing also publishes the [sync server image](#the-sync-server-image).
10. Do the steps under [After publishing](#after-publishing).

A draft whose text starts with "Not ready to publish" holds unsigned files. A wrong draft: delete it and the tag (`git push origin :vX.Y.Z`), fix, and tag again. Never reuse the number of a published release.

## What the workflow makes

`.github/workflows/release.yml` builds these, all named `Neutrafi_<version>_<os>_<arch>`:

| File | Needs | Signing |
|---|---|---|
| `_linux_x86_64.deb`, `.rpm`, `.AppImage` | glibc 2.39, PipeWire 0.3.49 and `pactl` 16 or newer: Ubuntu 24.04, Debian 13, Fedora 40, Arch or newer | none |
| `_macos_aarch64.dmg` (for people) and `.app.tar.gz` (for the updater) | macOS 14.2, Apple silicon | Developer ID, notarized, stapled |
| `_macos_aarch64_plugin.zip` (CLAP, VST3, AU) | macOS 11, Apple silicon | Developer ID, notarized, each bundle stapled |
| `_windows_x86_64.exe` | Windows 11, x86-64 | by hand |
| `_windows_x86_64_symbols.zip` | the maintainer only: [crash reports](#windows-crash-reports) | none |
| `_windows_x86_64_plugins.zip` (CLAP, VST3) | Windows, x86-64 | none |
| `_linux_x86_64_plugins.tar.gz` (CLAP, VST3) | glibc of Ubuntu 24.04 or newer, x86-64 | none |
| `latest.json`, `*.sig` | | the updater key |
| `SHA256SUMS` | | build provenance: `gh attestation verify <file> --repo Neutrafi/Neutrafi` |

The systems above are what the build needs, not a list of tested ones: DEVICE_COMPATIBILITY.md says what was tested. Ubuntu 22.04 is left out because its PipeWire is too old for the live engine.

On Windows and Linux the VST3 loads the CLAP from the CLAP folders, so these archives hold both and the user copies both.

The macOS plug-ins go in a zip rather than an installer package: a `.pkg` needs a second certificate (Developer ID Installer), and a zip of stapled bundles keeps the notarization tickets.

The desktop app looks for a new version in `latest.json` on the newest published release and installs it only on a click. `tauri.release.conf.json` marks a build as one that may replace itself: the macOS app, the Windows installer version and the AppImage. Every other copy, the `.deb`, `.rpm` and AUR packages among them, opens the release page instead.

Every program and plug-in bundle carries the licence texts of its libraries, which `rust/scripts/licences.py` collects during the release. It fails when a package has none: add the upstream licence file to `rust/scripts/licence-texts`.

## The sync server image

`.github/workflows/sync-image.yml` makes `ghcr.io/neutrafi/neutrafi-sync` for x86-64 and ARM, each built and tested on its own kind of runner.

- **Publishing a release** builds, tests and pushes the tags `X.Y.Z` and `latest`. A prerelease gets no `latest`, because `compose.yaml` uses it and servers would take the prerelease on their next update. A tag or a draft publishes nothing.
- **Dry run:** GitHub → Actions → Sync server image → Run workflow. It pushes nothing and keeps one compressed image for each architecture as a workflow artifact for 3 days. `docker load -i <file>` reads it.
- **Once, after the first push:** a new package on GitHub is private, and nobody else can pull it. Open the organisation's Packages → `neutrafi-sync` → Package settings → Change visibility → Public. Then try `docker pull ghcr.io/neutrafi/neutrafi-sync` without a login.

The image holds `LICENSE` and the licence texts of its libraries in `/usr/share/doc/neutrafi-sync`. `gh attestation verify oci://ghcr.io/neutrafi/neutrafi-sync:X.Y.Z --repo Neutrafi/Neutrafi` checks its build provenance.

## Signing secrets

All are optional. Without one, its step does nothing and the build still succeeds. Put them in GitHub → Settings → Environments → `release` → Environment secrets, never in the repository. Create that environment once, before the first run, and limit its deployment branches and tags to `main` and `v*`.

| Secret | What it is and where it comes from |
|---|---|
| `APPLE_CERTIFICATE_BASE64` | A "Developer ID Application" certificate with its private key. Create it in the Apple Developer account, export it from Keychain Access as `.p12`, then `base64 -i certificate.p12`. |
| `APPLE_CERTIFICATE_PASSWORD` | The password you gave the `.p12` export. |
| `APPLE_TEAM_ID` | The ten characters under Membership details in the Apple Developer account. |
| `APPLE_API_KEY` | The text of the `.p8` file of an App Store Connect API team key (Users and Access → Integrations). It downloads once. |
| `APPLE_API_KEY_ID` | The key ID beside that key. |
| `APPLE_API_ISSUER_ID` | The issuer ID above the list of keys. |
| `TAURI_SIGNING_PRIVATE_KEY` | The updater's private key, from `npx tauri signer generate` in `rust/ui`. Its public half is `plugins.updater.pubkey` in `tauri.conf.json`. Keep a copy offline: without it, installed apps refuse every later update. |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | The password of that key. |

A new Developer ID identity can change what macOS remembers about the app, such as its permissions.

## Windows signing

The certificate is Certum's open source code signing certificate, held in Certum's cloud (SimplySign). Certum offers no tool for CI: SimplySign Desktop logs in with a one-time code from a phone, and only then is the certificate usable. So the workflow builds Windows files unsigned, and they are signed on a Windows PC:

1. Once: get the certificate, install SimplySign Desktop, the Windows SDK and the [build tools](BUILDING.md), and `cargo install cargo-about --version 0.9.3 --locked --features cli`.
2. Log in to SimplySign Desktop. Set `WINDOWS_CERTIFICATE_THUMBPRINT` to the certificate's thumbprint (`certmgr.msc`), and `TAURI_SIGNING_PRIVATE_KEY` with its password so that the updater signature is made again.
3. Check out the tag, run `npm ci` in `rust/ui`, then `powershell -ExecutionPolicy Bypass -File rust\scripts\build-windows-installer.ps1 -Release`. `rust/scripts/sign-windows.ps1` signs the effect DLL, the app, the uninstaller and the installer.
4. Put the files into the draft in place of the unsigned ones, in Git Bash:

```sh
gh release download vX.Y.Z --dir files
python -I rust/scripts/release.py collect --os windows --out files
python -I rust/scripts/release.py finalize files --extra extra
gh release upload vX.Y.Z files/*_windows_x86_64.exe* files/*_windows_x86_64_symbols.zip files/latest.json files/SHA256SUMS --clobber
gh release edit vX.Y.Z --notes-file extra/notes.md
```

The provenance attestation does not cover a file replaced this way. `finalize` here does not know about other unsigned systems, so check that the draft did not name macOS.

Still missing for signing in CI: a self-hosted Windows runner with a logged-in SimplySign, or a certificate service that CI can use. No unofficial action is used for this.

## Windows crash reports

The Windows app ships no symbols, so a frame in its crash report is a module and an offset, such as `neutrafi.exe+0x1a2b3c`. Each release keeps `neutrafi.exe` and `neutrafi.pdb` in `_windows_x86_64_symbols.zip`; `release.py collect` writes it, with the builder's account name overwritten in the PDB. The program itself still names the builder's folders in some panic messages, as it did before. A build signed by hand is a different build, so its own zip must replace the one of the workflow.

To name the frames, unpack the zip of the report's version and run, with `llvm-symbolizer` from LLVM on any system:

```sh
grep -o 'neutrafi.exe+0x[0-9a-f]*' crash.txt | cut -d+ -f2 |
  llvm-symbolizer --obj=neutrafi.exe --relative-address
```

The `Build:` line of the report must match the program: it is the link time and the image size, as `llvm-readobj --file-headers neutrafi.exe` shows them (`TimeDateStamp`, `SizeOfImage`).

## After publishing

- **AUR.** The workflow's `release` artifact holds `extra/PKGBUILD` with the version and checksum filled in. In a clone of `ssh://aur@aur.archlinux.org/neutrafi-bin.git`: copy it, run `makepkg --printsrcinfo > .SRCINFO`, test with `makepkg -si`, commit and push. After signing Windows by hand, use the `PKGBUILD` that `finalize` wrote.
- **winget**, later: the first submission with `wingetcreate new <installer URL>`, then for each release `wingetcreate update Neutrafi.Neutrafi --version X.Y.Z --urls <installer URL> --submit`. Only for a signed installer.
- **Homebrew**, later: a tap repository `Neutrafi/homebrew-tap` with `Casks/neutrafi.rb` for the `.dmg`, then for each release `brew bump-cask-pr --version X.Y.Z neutrafi/tap/neutrafi`.

## Repository settings

The repository is public, so CI runs on push and pull request and Dependabot opens grouped weekly update pull requests for Cargo, the UI and mobile npm trees, and `github-actions`. Actions are pinned to full commit SHAs, and `actionlint` and `zizmor` check `.github/workflows`.

GitHub code security has secret scanning and push protection, Dependabot alerts and automated security fixes, and private vulnerability reporting enabled. CodeQL runs from `.github/workflows/codeql.yml`; its default setup stays off. `cargo deny check` runs in CI on every Rust change.

Still to set on GitHub:

1. Settings → Branches: protect `main`. Require a pull request and the CI checks (`test`, `frontend`, `workspace`, `msrv`, `deny`, `plugin IPC`, `mobile`). Allow administrators to bypass if you still push directly.
2. Settings → General → Social preview: upload `docs/assets/social-preview.png`.
3. Set the repository homepage once the site in `site/` is deployed.

## Plugin

`rust/scripts/build-plugin.sh` builds the CLAP and VST3, and on macOS the AUv2 bundles, which it signs ad hoc or with `APPLE_SIGNING_IDENTITY`. Before a release, run `auval` (`--auval`) and load the bundles in a host.

## Phone app

The phone app is built here, not by Expo's cloud service (EAS), and signed with the owner's Apple and Google accounts. Never commit signing keys. Both scripts run `npm ci` and generate `mobile/android` or `mobile/ios` afresh.

**Build number.** `android.versionCode` and `ios.buildNumber` follow the version: MAJOR × 1000000 + MINOR × 10000 + PATCH × 100, so 0.1.0 is 10000. The stores take each number once. To upload the same version again, set `NEUTRAFI_BUILD` to 1, then 2, up to 99.

**Google Play.** Needs JDK 17, the Android SDK (`ANDROID_HOME`) and the upload key:

```sh
NEUTRAFI_KEYSTORE=… NEUTRAFI_KEYSTORE_PASSWORD=… NEUTRAFI_KEY_ALIAS=… NEUTRAFI_KEY_PASSWORD=… \
  mobile/scripts/build-android.sh
```

The signed bundle is `mobile/android/app/build/outputs/bundle/release/app-release.aab`. Without `NEUTRAFI_KEYSTORE`, a release build is unsigned; it is never signed with the debug key.

**App Store.** Needs a Mac with Xcode, CocoaPods, and an App Store Connect API key with the right to manage signing. Xcode makes the certificate and profile itself:

```sh
APPLE_TEAM_ID=… ASC_KEY_PATH=…/AuthKey_….p8 ASC_KEY_ID=… ASC_ISSUER_ID=… \
  mobile/scripts/build-ios.sh
```

The `.ipa` is in `mobile/build/ios/export`; upload it with Xcode's Transporter app. `build-ios.sh --unsigned` stops after an unsigned archive and needs no account.

**Before each upload.** When a dependency changed, write the licence list again and commit it (`mobile/scripts/licences.js` says how); CI fails while it is out of date. The app sets `ITSAppUsesNonExemptEncryption` to false, because it uses only the system's TLS and hashing. Check that this is still true when a native dependency is added.
