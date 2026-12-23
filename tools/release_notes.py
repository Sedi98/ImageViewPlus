"""The text and the checksums of a GitHub release.

    python tools/release_notes.py --check v1.2.3            the tag fits the version and CHANGELOG.md
    python tools/release_notes.py v1.2.3 dist owner/name    writes notes.md and dist/SHA256SUMS.txt

Fails when the version has no changelog section or a package is missing from the folder.
"""
import hashlib
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent

# row, what follows "ImageViewPlus-<system>-<arch>", system
ROWS = [
    ("Windows installer", "-setup.exe", "windows"),
    ("Windows portable ZIP", "-portable.zip", "windows"),
    ("macOS installer (PKG)", ".pkg", "macos"),
    ("macOS DMG", ".dmg", "macos"),
    ("macOS ZIP", ".zip", "macos"),
    ("Linux AppImage", ".AppImage", "linux"),
    ("Linux AppImage update metadata", ".AppImage.zsync", "linux"),
    ("Linux Debian", ".deb", "linux"),
    ("Linux RPM", ".rpm", "linux"),
    ("Linux Flatpak", ".flatpak", "linux"),
    ("Linux Snap", ".snap", "linux"),
    ("Linux archive", ".tar.gz", "linux"),
]
ARCHES = {"windows": ["x64"], "macos": ["x64", "arm64"], "linux": ["x64", "arm64"]}

FOOTER = """SHA-256 checksums are in `SHA256SUMS.txt`.

- **Windows** builds are unsigned, so SmartScreen may warn.
- **macOS** builds are signed ad hoc, not notarized. After the first blocked launch, allow the app
  under System Settings → Privacy & Security → Open Anyway.
- **macOS**, **Linux ARM64**, **Flatpak** and **Snap** packages have not been tried on real systems.
- **Snap** is not from the Snap Store: `sudo snap install --dangerous ImageViewPlus-linux-x64.snap`."""


def changes(version):
    """The body of the version's section in CHANGELOG.md."""
    text = (ROOT / "CHANGELOG.md").read_text(encoding="utf-8")
    found = re.search(rf"^## \[{re.escape(version)}\][^\n]*\n(.*?)(?=^## \[|^\[[^\]]+\]:|\Z)", text, re.M | re.S)
    if not found or not found[1].strip():
        raise SystemExit(f"CHANGELOG.md has no section '## [{version}]'")
    return found[1].strip()


def checked_version(tag):
    manifest = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    version = re.search(r'\[workspace\.package\][^\[]*?\nversion = "([^"]+)"', manifest, re.S)[1]
    if tag != f"v{version}":
        raise SystemExit(f"the tag {tag} does not match the version {version} of Cargo.toml")
    changes(version)
    return version


def release(tag, folder, repository):
    version = checked_version(tag)
    base = f"https://github.com/{repository}/releases/download/{tag}"
    expected, table = [], ["| Package | x64 | ARM64 |", "| --- | --- | --- |"]
    for label, ending, system in ROWS:
        cells = []
        for arch in ["x64", "arm64"]:
            if arch not in ARCHES[system]:
                cells.append("—")
                continue
            name = f"ImageViewPlus-{system}-{arch}{ending}"
            expected.append(name)
            text = arch.replace("arm64", "ARM64")
            if system == "macos":
                text = "Intel" if arch == "x64" else "Apple silicon"
            cells.append(f"[{text}]({base}/{name})")
        table.append(f"| {label} | {' | '.join(cells)} |")
    if missing := [name for name in expected if not (folder / name).is_file()]:
        raise SystemExit("packages missing from the release:\n  " + "\n  ".join(missing))
    sums = "".join(f"{hashlib.sha256((folder / n).read_bytes()).hexdigest()}  {n}\n" for n in sorted(expected))
    (folder / "SHA256SUMS.txt").write_text(sums, newline="\n")
    notes = "\n\n".join([changes(version), "## Download", "\n".join(table), FOOTER])
    (ROOT / "notes.md").write_text(notes + "\n", encoding="utf-8", newline="\n")


if __name__ == "__main__":
    if sys.argv[1:2] == ["--check"] and len(sys.argv) == 3:
        checked_version(sys.argv[2])
    elif len(sys.argv) == 4:
        release(sys.argv[1], pathlib.Path(sys.argv[2]), sys.argv[3])
    else:
        raise SystemExit(__doc__)
