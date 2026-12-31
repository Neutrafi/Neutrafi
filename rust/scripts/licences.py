#!/usr/bin/env python3
"""Write the licence texts of everything a release holds into one text file.

For the app: the crates of the desktop program for one target (normal
dependencies only), the production packages of rust/ui/package-lock.json and
the Rust standard library. With `--plugin`: the crates of the plug-in, its
fonts and the SDKs that the VST3 and AU wrappers are built from. With
`--server`, for the Docker image of the sync server: its crates, the bundled
SQLite and the Rust standard library.

A package without a licence text fails the run: add its upstream licence file
to scripts/licence-texts and name it in TEXTS below.

    python3 -I rust/scripts/licences.py --target x86_64-unknown-linux-gnu --out licences.txt
    python3 -I rust/scripts/licences.py --plugin --target aarch64-apple-darwin \\
        --sdks rust/target/plugin-wrapper --out licences.txt
    python3 -I rust/scripts/licences.py --server --target x86_64-unknown-linux-gnu --out licences.txt

Needs `cargo install cargo-about --version 0.9.3 --locked --features cli`, and
for the app an `npm ci` in rust/ui.
"""

import argparse
import json
import re
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path

RUST = Path(__file__).resolve().parent.parent
TEXTS_DIR = Path(__file__).resolve().parent / "licence-texts"

# Upstream licence files for packages that publish none, keyed by a part of the
# repository address or by the package name.
TEXTS = {
    "madsmtm/objc2": "objc2.txt",
    "emilk/egui": "egui.txt",
    "AccessKit/accesskit": "accesskit.txt",
    "RustAudio/nice-plug": "nice-plug.txt",
    "dropbox/rust-alloc-no-stdlib": "alloc-stdlib.txt",
    "rust-bakery/cookie-factory": "cookie-factory.txt",
    "OpenByteDev/dlopen2": "dlopen2.txt",
    "wravery/webview2-rs": "webview2-rs.txt",
    "DoumanAsh/clipboard-win": "clipboard-win.txt",
    "aclysma/profiling": "profiling.txt",
    "servo/stylo": "MPL-2.0.txt",
    "libappindicator-sys": "libappindicator.txt",
    "react-remove-scroll-bar": "react-remove-scroll-bar.txt",
}

LICENCE_FILE = re.compile(r"^(licen[cs]e|copying|copyright|notice|unlicense|ofl|ufl)", re.IGNORECASE)
# These name holders or add to a licence, but are not the licence by themselves.
NOTICE_FILE = re.compile(r"^(copyright|notice)", re.IGNORECASE)

# The C++ sources that CMake fetches for the VST3 and AU wrappers, below the
# CMake build folder: name, and the files that hold its licence.
SDKS = {
    "clap-wrapper": ["_deps/clap_wrapper-src/LICENSE*"],
    "CLAP": ["_deps/clap_wrapper-build/cpm/clap/LICENSE"],
    "VST3 SDK": ["cpm/vst3sdk/LICENSE.txt", "cpm/vst3sdk/[bp]*/LICENSE.txt"],
    "AudioUnitSDK": ["cpm/AudioUnitSDK/LICENSE.txt"],
}


def licence_files(folder):
    """The licence files a package ships, `fonts/` included for bundled fonts."""
    found = []
    for sub in (folder, folder / "fonts"):
        if sub.is_dir():
            found += sorted(
                f for f in sub.iterdir()
                if f.is_file() and LICENCE_FILE.match(f.name) and f.suffix not in {".rs", ".js", ".ts"}
            )
    if folder.joinpath("fonts").is_dir():
        found += sorted(f for f in folder.glob("fonts/*.txt") if f not in found)
    return found


def texts_of(name, repository, folder, declared=None, stored=None):
    """The licence texts of one package, or None when there are none."""
    files = licence_files(folder)
    if declared and (folder / declared).is_file() and folder / declared not in files:
        files.append(folder / declared)
    if all(NOTICE_FILE.match(f.name) for f in files):
        stored = TEXTS if stored is None else stored
        key = next((k for k in stored if k == name or k in (repository or "")), None)
        if not key:
            return None
        files.append(TEXTS_DIR / stored[key])
    texts = [f.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n").strip() for f in files]
    return [t for t in texts if t] or None


def collect(packages, sections, missing):
    """Add `(name, version, repository, folder, declared)` to `sections`, one entry per text."""
    for name, version, repository, folder, declared in packages:
        texts = texts_of(name, repository, folder, declared)
        if texts is None:
            missing.append(f"{name} {version} ({repository or folder})")
            continue
        for text in texts:
            sections.setdefault(text, []).append(f"{name} {version}")


def crates(manifest, target):
    """The third-party crates that are built into `manifest`'s program for `target`."""
    with tempfile.TemporaryDirectory() as temporary:
        out = Path(temporary) / "about.json"
        subprocess.run(
            ["cargo", "about", "generate", "--format", "json", "--locked", "--fail",
             "--manifest-path", str(RUST / manifest), "--config", str(RUST / "about.toml"),
             "--target", target, "--output-file", str(out)],
            check=True,
        )
        listed = json.loads(out.read_text(encoding="utf-8"))["crates"]
    for package in (entry["package"] for entry in listed):
        # Crates of this repository have no source; its own licence covers them.
        if package.get("source"):
            folder = Path(package["manifest_path"]).parent
            yield package["name"], package["version"], package.get("repository"), folder, package.get("license_file")


def npm_packages(ui):
    """The packages of `ui` that are part of the built interface."""
    lock = json.loads((ui / "package-lock.json").read_text(encoding="utf-8"))
    for path, package in lock["packages"].items():
        if not path or package.get("dev") or package.get("devOptional"):
            continue
        folder = ui / path
        name = path.rsplit("node_modules/", 1)[-1]
        if not folder.is_dir():
            if package.get("optional"):
                continue
            raise SystemExit(f"{folder} is missing: run `npm ci` in {ui}")
        yield name, package["version"], None, folder, None


def block(title, text):
    rule = "=" * 72
    return f"{rule}\n{title}\n{rule}\n\n{text.strip()}\n\n"


def render(title, own, sections):
    out = [f"{title}\n\n", block("Neutrafi", own)]
    for text, names in sorted(sections.items(), key=lambda item: sorted(item[1])):
        out.append(block("\n".join(sorted(set(names))), text))
    return "".join(out)


def self_test():
    with tempfile.TemporaryDirectory() as temporary:
        root = Path(temporary)
        (root / "with").mkdir()
        (root / "with" / "LICENSE-MIT").write_text("text a\r\n", encoding="utf-8")
        (root / "without").mkdir()
        (root / "without" / "license.rs").write_text("not a licence", encoding="utf-8")
        (root / "notice").mkdir()
        (root / "notice" / "NOTICE").write_text("holders only", encoding="utf-8")
        assert texts_of("d", None, root / "notice") is None
        sections, missing = {}, []
        collect([("a", "1", None, root / "with", None), ("b", "2", None, root / "with", None),
                 ("c", "3", "https://example.invalid/c", root / "without", None)], sections, missing)
        assert sections == {"text a": ["a 1", "b 2"]}, sections
        assert missing == ["c 3 (https://example.invalid/c)"], missing
    for name in [*TEXTS.values(), "rust.txt", "fmt.txt", "oscmix.txt", "sqlite.txt"]:
        assert (TEXTS_DIR / name).is_file(), name
    print("licences self-test passed")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--target", help="target triple of the build")
    parser.add_argument("--out", type=Path, help="file to write")
    kind = parser.add_mutually_exclusive_group()
    kind.add_argument("--plugin", action="store_true", help="for the plug-in bundles, not the app")
    kind.add_argument("--server", action="store_true", help="for the image of the sync server, not the app")
    parser.add_argument("--sdks", type=Path, help="CMake build folder of the wrappers (with --plugin)")
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        self_test()
        return 0
    if not args.target or not args.out or (args.plugin and not args.sdks):
        parser.error("--target and --out are required, and --plugin needs --sdks")

    version = tomllib.loads((RUST / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["version"]
    sections, missing = {}, []
    package = "crates/nf-plugin" if args.plugin else "apps/sync-server" if args.server else "apps/desktop"
    manifest = f"{package}/Cargo.toml"
    collect(crates(manifest, args.target), sections, missing)
    sections.setdefault((TEXTS_DIR / "rust.txt").read_text(encoding="utf-8").strip(), []).append(
        "Rust standard library"
    )
    if args.plugin:
        fonts = RUST / "crates/nf-plugin/assets/fonts"
        for font, licence in (("Inter", "Inter-OFL.txt"), ("JetBrains Mono", "JetBrainsMono-OFL.txt")):
            sections.setdefault((fonts / licence).read_text(encoding="utf-8").strip(), []).append(font)
        # Its sources in clap-wrapper name their licence only in the headers.
        sections.setdefault((TEXTS_DIR / "fmt.txt").read_text(encoding="utf-8").strip(), []).append("{fmt}")
        for sdk, patterns in SDKS.items():
            # Only the AUv2 wrapper is built from it.
            if sdk == "AudioUnitSDK" and "apple" not in args.target:
                continue
            files = sorted({f for pattern in patterns for f in args.sdks.glob(pattern) if f.is_file()})
            if not files:
                missing.append(f"{sdk} (no {patterns} below {args.sdks})")
            for f in files:
                sections.setdefault(f.read_text(encoding="utf-8", errors="replace").strip(), []).append(sdk)
        title = f"Licences of Neutrafi Monitor Correction {version}"
    elif args.server:
        # libsqlite3-sys compiles its copy of SQLite into the program; the crate's licence is not SQLite's.
        sections.setdefault((TEXTS_DIR / "sqlite.txt").read_text(encoding="utf-8").strip(), []).append("SQLite")
        title = f"Licences of Neutrafi Sync {version}"
    else:
        collect(npm_packages(RUST / "ui"), sections, missing)
        # The UCX II's registers are taken from it: nf-devices, mixer/ucx2.rs.
        sections.setdefault((TEXTS_DIR / "oscmix.txt").read_text(encoding="utf-8").strip(), []).append("oscmix")
        title = f"Licences of Neutrafi {version}"

    if missing:
        print("no licence text for:\n  " + "\n  ".join(missing), file=sys.stderr)
        return 1
    own = (RUST.parent / "LICENSE").read_text(encoding="utf-8")
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(render(title, own, sections), encoding="utf-8", newline="\n")
    print(f"{args.out}: {len(sections)} licence texts, {args.out.stat().st_size // 1024} KiB")
    return 0


if __name__ == "__main__":
    sys.exit(main())
