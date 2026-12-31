#!/usr/bin/env python3
"""The steps of a release that are the same on every system.

    release.py check [vX.Y.Z]   versions agree, and a tag has its CHANGELOG.md heading
    release.py collect --os linux|macos|windows --out DIR
                                copy the bundles of a build to DIR under their release names
    release.py plugins --os linux|windows --out DIR
                                pack the CLAP, the VST3 and their licences into one archive
                                (after `NF_LICENCES=1 build-plugin.sh`; macOS: macos-release.sh)
    release.py finalize DIR     add latest.json, SHA256SUMS, the release text and the PKGBUILD

`collect --unsigned` leaves a marker, and the release text then says on top
which system's files are not signed. `finalize` reads every file in DIR, so it
can run again after a file was replaced by hand. Run with `python3 -I`.
"""

import argparse
import datetime
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
DOWNLOADS = "https://github.com/Neutrafi/Neutrafi/releases/download"
ARCH = {"linux": "x86_64", "macos": "aarch64", "windows": "x86_64"}
PLUGIN = "Neutrafi Monitor Correction"
# Archive type, and the VST3 binary inside its bundle.
PLUGIN_ARCHIVES = {
    "linux": ("gztar", f"Contents/x86_64-linux/{PLUGIN}.so"),
    "windows": ("zip", f"Contents/x86_64-win/{PLUGIN}.vst3"),
}
# What each system releases: end of the bundler's file name, end of the release
# name, whether a build has to make it.
BUNDLES = {
    "linux": [
        ("deb/*.deb", ".deb", True),
        ("rpm/*.rpm", ".rpm", True),
        ("appimage/*.AppImage", ".AppImage", True),
    ],
    "macos": [("dmg/*.dmg", ".dmg", True), ("macos/*.app.tar.gz", ".app.tar.gz", False)],
    "windows": [("nsis/*.exe", ".exe", True)],
}
# The updater's platform keys, and the release file each one installs.
PLATFORMS = {
    "linux-x86_64": "linux_x86_64.AppImage",
    "linux-x86_64-appimage": "linux_x86_64.AppImage",
    "linux-x86_64-deb": "linux_x86_64.deb",
    "linux-x86_64-rpm": "linux_x86_64.rpm",
    "darwin-aarch64": "macos_aarch64.app.tar.gz",
    "darwin-aarch64-app": "macos_aarch64.app.tar.gz",
    "windows-x86_64": "windows_x86_64.exe",
    "windows-x86_64-nsis": "windows_x86_64.exe",
}


def product_version():
    manifest = tomllib.loads((ROOT / "rust/Cargo.toml").read_text(encoding="utf-8"))
    return manifest["workspace"]["package"]["version"]


def changelog_section(text, version):
    """The notes under `## [version]`, or None without that heading."""
    found = re.search(rf"^## \[{re.escape(version)}\][^\n]*\n(.*?)(?=^## |^\[[^\]]+\]: |\Z)", text, re.M | re.S)
    return found and found.group(1).strip()


def check(tag):
    command = [sys.executable, "-I", str(ROOT / "rust/scripts/check-version.py")]
    if subprocess.run(command + ([tag] if tag else [])).returncode:
        return 1
    version = product_version()
    if tag and not changelog_section((ROOT / "CHANGELOG.md").read_text(encoding="utf-8"), version):
        print(f"CHANGELOG.md has no notes under a '## [{version}]' heading")
        return 1
    return 0


def scrub_pdb(data, home):
    """The PDB `data` with the account name in the folder `home` overwritten.

    The linker writes the paths of its object files into the PDB, and no
    compiler flag changes them. A path can cross two blocks, so each stream is
    put together before it is searched. Unused blocks keep old data, so the
    whole file is searched after that."""
    def numbers(raw):
        return [int.from_bytes(raw[i : i + 4], "little") for i in range(0, len(raw), 4)]

    if not data.startswith(b"Microsoft C/C++ MSF 7.00"):
        raise SystemExit("the symbol file is not a PDB")
    block, _, _, size, _, map_block = numbers(data[32:56])

    def blocks_for(length):
        return -(-length // block)

    def joined(indexes):
        return b"".join(data[i * block : (i + 1) * block] for i in indexes)

    table = numbers(data[map_block * block :][: 4 * blocks_for(size)])
    directory = numbers(joined(table)[:size])
    count = directory[0]
    rest = iter(directory[1 + count :])
    parts = re.split(r"[\\/]+", home)
    name = len(parts[-1].encode())
    # A path as written, and as MSVC mangles it into the name of a string,
    # where `?3` is a colon and `?2` a backslash.
    pattern = re.compile(
        rb"(?:[\\/]+|\?[12])".join(re.escape(part.encode()).replace(b":", rb"(?::|\?3)") for part in parts), re.I
    )

    def hidden(raw):
        return pattern.sub(lambda found: found[0][:-name] + b"_" * name, raw)

    out = bytearray(data)
    for length in directory[1 : 1 + count]:
        if length == 0xFFFFFFFF:  # A stream that does not exist.
            continue
        indexes = [next(rest) for _ in range(blocks_for(length))]
        clean = hidden(joined(indexes))
        for at, index in enumerate(indexes):
            out[index * block : (index + 1) * block] = clean[at * block : (at + 1) * block]
    return hidden(bytes(out))


def symbols(out, stem, release_dir, home):
    """The program and its PDB, which name the offsets in its crash reports."""
    program, pdb = release_dir / "neutrafi.exe", release_dir / "neutrafi.pdb"
    for needed in (program, pdb):
        if not needed.is_file():
            raise SystemExit(f"missing {needed}: build with rust/scripts/build-windows-installer.ps1")
    data = pdb.read_bytes()
    with zipfile.ZipFile(out / f"{stem}_symbols.zip", "w", zipfile.ZIP_DEFLATED) as archive:
        archive.write(program, program.name)
        archive.writestr(pdb.name, scrub_pdb(data, home) if home else data)


def collect(system, out, unsigned, version, bundle_dir):
    out.mkdir(parents=True, exist_ok=True)
    stem = f"Neutrafi_{version}_{system}_{ARCH[system]}"
    for pattern, ending, required in BUNDLES[system]:
        found = sorted(bundle_dir.glob(pattern))
        if len(found) != 1:
            if not found and not required:
                continue
            raise SystemExit(f"expected one {pattern} in {bundle_dir}, found {[f.name for f in found]}")
        shutil.copy2(found[0], out / (stem + ending))
        signature = found[0].with_name(found[0].name + ".sig")
        if signature.is_file():
            shutil.copy2(signature, out / (stem + ending + ".sig"))
        print(f"{found[0].name} -> {stem + ending}")
    if system == "windows":
        symbols(out, stem, bundle_dir.parent, os.environ.get("USERPROFILE"))
    if unsigned:
        (out / f"{system}.unsigned").write_text("", encoding="utf-8")


def plugins(system, out, unsigned, version, target_dir):
    """The plug-in archive of Linux or Windows, from the build in `target_dir`."""
    kind, binary = PLUGIN_ARCHIVES[system]
    clap = target_dir / "bundled" / f"{PLUGIN}.clap"
    vst3 = target_dir / "plugin-wrapper/bundled" / f"{PLUGIN}.vst3"
    licences = target_dir / "plugin-wrapper/licences.txt"
    for needed in (clap, vst3 / binary, licences):
        if not needed.is_file():
            raise SystemExit(f"missing {needed}: run `NF_LICENCES=1 rust/scripts/build-plugin.sh`")
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as temporary:
        stage = Path(temporary)
        shutil.copy2(clap, stage / clap.name)
        shutil.copytree(vst3, stage / vst3.name)
        shutil.copy2(licences, stage / licences.name)
        name = f"Neutrafi_{version}_{system}_{ARCH[system]}_plugins"
        print(Path(shutil.make_archive(str(out.resolve() / name), kind, stage)).name)
    if unsigned:
        (out / f"{system}.unsigned").write_text("", encoding="utf-8")


def latest_json(directory, version, notes, now):
    """The updater's file, or None when no file has a signature."""
    platforms = {}
    for platform, ending in PLATFORMS.items():
        name = f"Neutrafi_{version}_{ending}"
        signature = directory / (name + ".sig")
        if signature.is_file() and (directory / name).is_file():
            platforms[platform] = {
                "signature": signature.read_text(encoding="utf-8").strip(),
                "url": f"{DOWNLOADS}/v{version}/{name}",
            }
    return platforms and {"version": version, "notes": notes, "pub_date": now, "platforms": platforms}


def release_text(notes, unsigned, updates):
    warnings = []
    if unsigned:
        names = {"macos": "macOS", "windows": "Windows"}
        systems = " and ".join(names[s] for s in unsigned)
        warnings.append(f"**Not ready to publish: the {systems} files are not signed.** See RELEASING.md.")
    if not updates:
        warnings.append("**No update files:** this release has no `latest.json`, so no app will offer it.")
    return "".join(f"> {w}\n>\n" for w in warnings) + ("\n" if warnings else "") + notes + "\n"


def finalize(directory, version, changelog, extra, now):
    notes = changelog_section(changelog, version) or "No changelog entry yet."
    for stale in ("latest.json", "SHA256SUMS"):
        (directory / stale).unlink(missing_ok=True)
    manifest = latest_json(directory, version, notes, now)
    if manifest:
        (directory / "latest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    unsigned = sorted(marker.stem for marker in directory.glob("*.unsigned"))
    sums = {
        f.name: hashlib.sha256(f.read_bytes()).hexdigest()
        for f in sorted(directory.iterdir())
        if f.is_file() and f.suffix != ".unsigned"
    }
    (directory / "SHA256SUMS").write_text("".join(f"{h}  {n}\n" for n, h in sums.items()), encoding="utf-8")
    extra.mkdir(parents=True, exist_ok=True)
    (extra / "notes.md").write_text(release_text(notes, unsigned, bool(manifest)), encoding="utf-8")
    deb = f"Neutrafi_{version}_linux_x86_64.deb"
    if deb in sums:
        pkgbuild = (ROOT / "packaging/aur/neutrafi-bin/PKGBUILD").read_text(encoding="utf-8")
        pkgbuild = re.sub(r"(?m)^pkgver=.*$", f"pkgver={version}", pkgbuild).replace("@SHA256@", sums[deb])
        (extra / "PKGBUILD").write_text(pkgbuild, encoding="utf-8")


def self_test():
    log = "## [Unreleased]\n\n## [0.2.0] - 2027-01-01\n\n- two\n\n## [0.1.0]\n- one\n\n[0.1.0]: https://x\n"
    assert changelog_section(log, "0.2.0") == "- two"
    assert changelog_section(log, "0.1.0") == "- one"
    assert changelog_section(log, "9.9.9") is None
    with tempfile.TemporaryDirectory() as temporary:
        root = Path(temporary)
        bundle, out, extra = root / "bundle", root / "out", root / "extra"
        for name in ("deb/a.deb", "deb/a.deb.sig", "rpm/a.rpm", "appimage/a.AppImage"):
            (bundle / name).parent.mkdir(parents=True, exist_ok=True)
            (bundle / name).write_text("sig\n" if name.endswith(".sig") else "x", encoding="utf-8")
        collect("linux", out, False, "0.2.0", bundle)
        (out / "windows.unsigned").write_text("", encoding="utf-8")
        finalize(out, "0.2.0", log, extra, "2027-01-01T00:00:00Z")
        manifest = json.loads((out / "latest.json").read_text(encoding="utf-8"))
        assert list(manifest["platforms"]) == ["linux-x86_64-deb"]
        assert manifest["platforms"]["linux-x86_64-deb"]["url"].endswith("/v0.2.0/Neutrafi_0.2.0_linux_x86_64.deb")
        sums = (out / "SHA256SUMS").read_text(encoding="utf-8")
        assert "latest.json" in sums and "unsigned" not in sums
        assert (extra / "notes.md").read_text(encoding="utf-8").startswith("> **Not ready to publish: the Windows")
        assert "@SHA256@" not in (extra / "PKGBUILD").read_text(encoding="utf-8")
        assert release_text("n", [], True) == "n\n"
        # A PDB of 64-byte blocks whose one stream has a path across blocks 3 and 5.
        path = rb"C:\Users\Jo\x.obj and c:/users/jo/y.rlib".ljust(70, b"\0")
        stream = [bytes(40) + path[:24], path[24:].ljust(64, b"\0")]
        ints = lambda *values: b"".join(v.to_bytes(4, "little") for v in values)
        head = b"Microsoft C/C++ MSF 7.00\r\n\x1aDS".ljust(32, b"\0") + ints(64, 1, 6, 16, 0, 1)
        unused = rb"??_C@C?3?2Users?2Jo?2x C:\Users\Jo\z"
        blocks = [head, ints(2), ints(1, 110, 3, 5), stream[0], b"other", stream[1], unused]
        pdb = b"".join(part.ljust(64, b"\0") for part in blocks)
        clean = scrub_pdb(pdb, r"C:\Users\Jo")
        read = clean[3 * 64 : 4 * 64] + clean[5 * 64 :]
        assert len(clean) == len(pdb) and rb"C:\Users\__\x.obj and c:/users/__/y.rlib" in read
        assert rb"??_C@C?3?2Users?2__?2x C:\Users\__\z" in clean
        release = root / "windows-release"
        (release / "bundle/nsis").mkdir(parents=True)
        (release / "bundle/nsis/a.exe").write_text("x", encoding="utf-8")
        (release / "neutrafi.exe").write_text("x", encoding="utf-8")
        try:
            collect("windows", root / "unpacked", False, "0.2.0", release / "bundle")
            raise AssertionError("a release without symbols was collected")
        except SystemExit:
            pass
        (release / "neutrafi.pdb").write_bytes(pdb)
        collect("windows", root / "packed", False, "0.2.0", release / "bundle")
        with zipfile.ZipFile(root / "packed/Neutrafi_0.2.0_windows_x86_64_symbols.zip") as archive:
            assert sorted(archive.namelist()) == ["neutrafi.exe", "neutrafi.pdb"]
        for system, (_, binary) in PLUGIN_ARCHIVES.items():
            target = root / system
            wanted = [f"{PLUGIN}.clap", f"{PLUGIN}.vst3/{binary}", "licences.txt"]
            for name, folder in zip(wanted, ("bundled", "plugin-wrapper/bundled", "plugin-wrapper")):
                (target / folder / name).parent.mkdir(parents=True, exist_ok=True)
                (target / folder / name).write_text("x", encoding="utf-8")
            packed = root / f"{system}-out"
            plugins(system, packed, system == "windows", "0.2.0", target)
            (archive,) = [f for f in packed.iterdir() if f.suffix != ".unsigned"]
            ending = "zip" if system == "windows" else "tar.gz"
            assert archive.name == f"Neutrafi_0.2.0_{system}_x86_64_plugins.{ending}", archive.name
            assert (packed / "windows.unsigned").is_file() == (system == "windows")
            shutil.unpack_archive(archive, root / f"{system}-unpacked")
            assert all((root / f"{system}-unpacked" / name).is_file() for name in wanted)
            # A build that stopped early leaves an empty bundle folder.
            (target / "plugin-wrapper/bundled" / f"{PLUGIN}.vst3" / binary).unlink()
            try:
                plugins(system, packed, False, "0.2.0", target)
                raise AssertionError("packed a VST3 without its binary")
            except SystemExit:
                pass
    print("release self-test passed")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("command", choices=["check", "collect", "plugins", "finalize", "self-test"])
    parser.add_argument("value", nargs="?", help="tag for check, folder for finalize")
    parser.add_argument("--os", choices=sorted(BUNDLES))
    parser.add_argument("--out", type=Path)
    parser.add_argument("--unsigned", action="store_true")
    parser.add_argument("--bundles", type=Path, default=ROOT / "rust/target/release/bundle")
    parser.add_argument("--extra", type=Path, help="folder for the release text and the PKGBUILD")
    args = parser.parse_args()
    if args.command == "self-test":
        self_test()
    elif args.command == "check":
        return check(args.value)
    elif args.command == "plugins":
        if args.os not in PLUGIN_ARCHIVES or not args.out:
            parser.error("plugins needs --os linux|windows and --out")
        plugins(args.os, args.out, args.unsigned, product_version(), ROOT / "rust/target")
    elif args.command == "collect":
        if not args.os or not args.out:
            parser.error("collect needs --os and --out")
        collect(args.os, args.out, args.unsigned, product_version(), args.bundles)
    else:
        if not args.value or not args.extra:
            parser.error("finalize needs a folder and --extra")
        changelog = (ROOT / "CHANGELOG.md").read_text(encoding="utf-8")
        now = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
        finalize(Path(args.value), product_version(), changelog, args.extra, now)
    return 0


if __name__ == "__main__":
    sys.exit(main())
