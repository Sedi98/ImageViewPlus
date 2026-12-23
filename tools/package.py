"""Builds the packages of this system and processor into dist/.

    python tools/package.py [format ...]

No format named means every format of the system:
Windows: setup (needs makensis on PATH or in MAKENSIS), portable
macOS:   zip, dmg, pkg (need rsvg-convert)
Linux:   tar, deb (dpkg-dev), rpm (rpm), appimage (appimagetool on PATH or in APPIMAGETOOL;
         GITHUB_REPOSITORY adds the update information), flatpak (flatpak-builder and the
         flathub remote), snap (snapcraft, builds on Ubuntu 22.04 only, asks for sudo)
"""
import datetime
import functools
import gzip
import os
import pathlib
import platform
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import zipfile

from notices import notices

ROOT = pathlib.Path(__file__).resolve().parent.parent
DIST = ROOT / "dist"
ASSETS = ROOT / "crates/iv-app/assets"
PACKAGING = ROOT / "tools/packaging"
WINDOWS = sys.platform == "win32"
MACOS = sys.platform == "darwin"
ARM = platform.machine().lower() in ("arm64", "aarch64")
ARCH = "arm64" if ARM else "x64"
CPU = "aarch64" if ARM else "x86_64"
TARGET = f"{CPU}-pc-windows-msvc" if WINDOWS else f"{CPU}-apple-darwin" if MACOS else f"{CPU}-unknown-linux-gnu"
SYSTEM = "windows" if WINDOWS else "macos" if MACOS else "linux"
# release files carry no version in their names, so "latest" links and AppImage updates keep working
NAME = f"ImageViewPlus-{SYSTEM}-{ARCH}"
APP_ID = "io.github.sedi98.ImageViewPlus"
MACOS_MINIMUM = "11.0"
VERSION = re.search(r'\[workspace\.package\][^\[]*?\nversion = "([^"]+)"', (ROOT / "Cargo.toml").read_text(), re.S)[1]
DEB_ARCH = "arm64" if platform.machine().lower() in ("arm64", "aarch64") else "amd64"
PUBLISHER = re.search(r"Copyright \(c\) \d+ (.+)", (ROOT / "LICENSE").read_text())[1].strip()


def cargo():
    return shutil.which("cargo") or str(pathlib.Path.home() / ".cargo/bin/cargo")


def build():
    """The release program, with no folder of the builder's machine written into it."""
    home = pathlib.Path(os.environ.get("CARGO_HOME") or pathlib.Path.home() / ".cargo")
    rustup = pathlib.Path(os.environ.get("RUSTUP_HOME") or pathlib.Path.home() / ".rustup")
    # apart from the everyday build; under WSL also off the Windows drive
    out = pathlib.Path.home() / "iv-target/package" if ROOT.as_posix().startswith("/mnt/") else ROOT / "target/package"
    # the later of two that fit wins: the build folder lies inside the checkout on Windows
    flags = [f"--remap-path-prefix={folder}={name}" for folder, name in
             [(ROOT, "imageviewplus"), (home, "cargo"), (rustup, "rustup"), (out, "build")]]
    if WINDOWS:
        # no Visual C++ runtime to install first
        flags.append("-Ctarget-feature=+crt-static")
    env = dict(os.environ, CARGO_TARGET_DIR=str(out), CARGO_ENCODED_RUSTFLAGS="\x1f".join(flags))
    if MACOS:
        env["MACOSX_DEPLOYMENT_TARGET"] = MACOS_MINIMUM
    subprocess.run([cargo(), "build", "--release", "--locked", "-p", "iv-app", "--target", TARGET], cwd=ROOT, env=env, check=True)
    return out / TARGET / "release" / ("imageviewplus.exe" if WINDOWS else "imageviewplus")


def run(*command, **options):
    subprocess.run([str(part) for part in command], check=True, **options)


@functools.cache
def third_party():
    return notices(cargo(), ROOT, TARGET)


def tool(name, variable=None):
    found = (variable and os.environ.get(variable)) or shutil.which(name)
    if not found:
        raise SystemExit(f"{name} is not on PATH" + (f"; set {variable} to it" if variable else ""))
    return found


def template(name, **values):
    text = (PACKAGING / name).read_text(encoding="utf-8")
    for key, value in values.items():
        text = text.replace(f"@{key}@", str(value))
    return text


def windows(program, formats):
    made = []
    with tempfile.TemporaryDirectory() as temp:
        stage = pathlib.Path(temp)
        shutil.copy(program, stage / "imageviewplus.exe")
        (stage / "LICENSE.txt").write_text((ROOT / "LICENSE").read_text(), newline="\r\n")
        (stage / "THIRD-PARTY-NOTICES.txt").write_text(third_party(), encoding="utf-8-sig", newline="\r\n")
        if "setup" in formats:
            setup = DIST / f"{NAME}-setup.exe"
            defines = {"VERSION": VERSION, "PUBLISHER": PUBLISHER, "STAGE": stage, "OUTFILE": setup, "ICON": ASSETS / "icon.ico"}
            run(tool("makensis", "MAKENSIS"), "/V2", "/WX", *(f"/D{k}={v}" for k, v in defines.items()), PACKAGING / "installer.nsi")
            made.append(setup)
        if "portable" in formats:
            portable = DIST / f"{NAME}-portable.zip"
            with zipfile.ZipFile(portable, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as out:
                for file in sorted(stage.iterdir()):
                    out.write(file, f"ImageViewPlus/{file.name}")
                # its presence keeps the settings beside the program
                out.writestr("ImageViewPlus/.ivportable", "")
            made.append(portable)
    return made


def app_bundle(program, work):
    """ImageViewPlus.app, signed ad hoc (Apple silicon runs nothing unsigned)."""
    app = work / "ImageViewPlus.app"
    contents = app / "Contents"
    (contents / "MacOS").mkdir(parents=True)
    (contents / "Resources").mkdir()
    shutil.copy(program, contents / "MacOS/imageviewplus")
    (contents / "MacOS/imageviewplus").chmod(0o755)
    (contents / "Info.plist").write_text(template("Info.plist", VERSION=VERSION, MINIMUM=MACOS_MINIMUM), encoding="utf-8")
    shutil.copy(ROOT / "LICENSE", contents / "Resources/LICENSE.txt")
    (contents / "Resources/THIRD-PARTY-NOTICES.txt").write_text(third_party(), encoding="utf-8")
    icons = work / "icon.iconset"
    icons.mkdir()
    for size in [16, 32, 128, 256, 512]:
        for scale, suffix in [(1, ""), (2, "@2x")]:
            run(tool("rsvg-convert"), "-w", size * scale, "-h", size * scale,
                "-o", icons / f"icon_{size}x{size}{suffix}.png", ASSETS / "icon.svg")
    run("iconutil", "-c", "icns", "-o", contents / "Resources/ImageViewPlus.icns", icons)
    run("codesign", "--force", "--deep", "--sign", "-", app)
    return app


def macos(program, formats):
    made = []
    with tempfile.TemporaryDirectory() as temp:
        work = pathlib.Path(temp)
        app = app_bundle(program, work)
        if "zip" in formats:
            made.append(DIST / f"{NAME}.zip")
            run("ditto", "-c", "-k", "--keepParent", app, made[-1])
        if "dmg" in formats:
            image = work / "image"
            shutil.copytree(app, image / app.name, symlinks=True)
            (image / "Applications").symlink_to("/Applications")
            made.append(DIST / f"{NAME}.dmg")
            run("hdiutil", "create", "-volname", "ImageViewPlus", "-srcfolder", image, "-ov", "-format", "UDZO", made[-1])
        if "pkg" in formats:
            made.append(DIST / f"{NAME}.pkg")
            run("pkgbuild", "--component", app, "--install-location", "/Applications",
                "--identifier", APP_ID, "--version", VERSION, made[-1])
    return made


def metainfo(desktop):
    return template("metainfo.xml", ID=APP_ID, DESKTOP=desktop, VERSION=VERSION, DATE=datetime.date.today())


def install_tree(program, root):
    """The files as they lie under /usr."""
    def put(source, at, mode=0o644):
        target = root / at
        target.parent.mkdir(parents=True, exist_ok=True)
        if isinstance(source, bytes):
            target.write_bytes(source)
        else:
            shutil.copyfile(source, target)
        target.chmod(mode)

    put(program, "bin/imageviewplus", 0o755)
    put(PACKAGING / "imageviewplus.desktop", "share/applications/imageviewplus.desktop")
    put(ASSETS / "icon.svg", "share/icons/hicolor/scalable/apps/imageviewplus.svg")
    for size in [48, 128, 256]:
        put(ASSETS / f"icon-{size}.png", f"share/icons/hicolor/{size}x{size}/apps/imageviewplus.png")
    put(metainfo("imageviewplus.desktop").encode(), f"share/metainfo/{APP_ID}.metainfo.xml")
    put((ROOT / "LICENSE").read_bytes().replace(b"\r\n", b"\n"), "share/doc/imageviewplus/copyright")
    put(gzip.compress(third_party().encode(), 9, mtime=0), "share/doc/imageviewplus/THIRD-PARTY-NOTICES.txt.gz")
    for folder in [root, *root.rglob("*")]:
        if folder.is_dir():
            folder.chmod(0o755)


def linked_packages(work, program):
    """What the program is linked against, as package names."""
    (work / "debian").mkdir()
    (work / "debian/control").write_text(f"Source: imageviewplus\n\nPackage: imageviewplus\nArchitecture: {DEB_ARCH}\n")
    out = subprocess.check_output(["dpkg-shlibdeps", "-O", str(program)], cwd=work, text=True)
    return out.strip().removeprefix("shlibs:Depends=")


def tar(tree, work):
    archive = DIST / f"{NAME}.tar.gz"

    def as_root(member):
        member.uid = member.gid = 0
        member.uname = member.gname = "root"
        return member

    with tarfile.open(archive, "w:gz") as out:
        out.add(tree / "usr", "ImageViewPlus", filter=as_root)
    return archive


def deb(tree, work):
    package = work / "deb"
    shutil.copytree(tree, package)
    # loaded while running, so no tool finds them
    loaded = "libwayland-client0, libwayland-egl1, libegl1, libvulkan1"
    size = sum(f.stat().st_size for f in package.rglob("*") if f.is_file()) // 1024
    (package / "DEBIAN").mkdir()
    (package / "DEBIAN").chmod(0o755)
    (package / "DEBIAN/control").write_text(f"""Package: imageviewplus
Version: {VERSION}
Architecture: {DEB_ARCH}
Maintainer: {PUBLISHER}
Installed-Size: {size}
Depends: {linked_packages(work, package / "usr/bin/imageviewplus")}, {loaded}
Recommends: mesa-vulkan-drivers, xdg-utils, xdg-desktop-portal, xdg-desktop-portal-gtk | xdg-desktop-portal-backend
Suggests: cups-client
Section: graphics
Priority: optional
Description: image viewer and editor
 Views BMP, GIF, JPEG, PNG and APNG, WebP, JPEG XL, SVG, Radiance HDR and OpenEXR pictures,
 edits them and prints them.
""")
    made = DIST / f"{NAME}.deb"
    run("dpkg-deb", "--root-owner-group", "--build", package, made)
    return made


def rpm(tree, work):
    top = work / "rpm"
    top.mkdir()
    spec = top / "imageviewplus.spec"
    spec.write_text(template("imageviewplus.spec", VERSION=VERSION, ID=APP_ID))
    run(tool("rpmbuild"), "-bb", "--target", CPU, "--define", f"_topdir {top}", "--define", f"tree {tree}", spec)
    made = DIST / f"{NAME}.rpm"
    [built] = top.glob("RPMS/*/*.rpm")
    shutil.copyfile(built, made)
    return made


def appimage(tree, work):
    app = work / "AppDir"
    shutil.copytree(tree, app)
    shutil.copy(PACKAGING / "imageviewplus.desktop", app)
    for icon in ["imageviewplus.png", ".DirIcon"]:
        shutil.copy(ASSETS / "icon-256.png", app / icon)
    (app / "AppRun").symlink_to("usr/bin/imageviewplus")
    made = DIST / f"{NAME}.AppImage"
    command = [tool("appimagetool", "APPIMAGETOOL"), "--appimage-extract-and-run", "--no-appstream"]
    repository = os.environ.get("GITHUB_REPOSITORY")
    if repository:
        owner, project = repository.split("/")
        command += ["-u", f"gh-releases-zsync|{owner}|{project}|latest|{made.name}.zsync"]
    # the .zsync file is written into the working folder
    run(*command, app, made, cwd=DIST, env=dict(os.environ, ARCH=CPU))
    return [made, DIST / f"{made.name}.zsync"] if repository else made


def flatpak(tree, work):
    source = work / "flatpak"
    shutil.copytree(tree / "usr", source / "usr")
    share = source / "usr/share"
    (share / "applications/imageviewplus.desktop").rename(share / f"applications/{APP_ID}.desktop")
    desktop = share / f"applications/{APP_ID}.desktop"
    desktop.write_text(desktop.read_text().replace("Icon=imageviewplus", f"Icon={APP_ID}"))
    for icon in list(share.glob("icons/hicolor/*/apps/imageviewplus.*")):
        icon.rename(icon.with_name(APP_ID + icon.suffix))
    (share / f"metainfo/{APP_ID}.metainfo.xml").write_text(metainfo(f"{APP_ID}.desktop"))
    shutil.copy(PACKAGING / "flatpak-run.sh", source)
    (source / f"{APP_ID}.yml").write_text(template("flatpak.yml", ID=APP_ID))
    run(tool("flatpak-builder"), "--user", "--force-clean", "--disable-rofiles-fuse", "--install-deps-from=flathub",
        "--repo=repo", "build", f"{APP_ID}.yml", cwd=source)
    made = DIST / f"{NAME}.flatpak"
    run("flatpak", "build-bundle", "--runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo",
        source / "repo", made, APP_ID)
    return made


def snap(tree, work):
    project = work / "snapcraft"
    shutil.copytree(tree, project / "tree")
    desktop = project / "tree/usr/share/applications/imageviewplus.desktop"
    desktop.write_text(desktop.read_text().replace(
        "Icon=imageviewplus", "Icon=${SNAP}/usr/share/icons/hicolor/scalable/apps/imageviewplus.svg"))
    (project / "snap").mkdir()
    (project / "snap/snapcraft.yaml").write_text(template("snapcraft.yaml", VERSION=VERSION))
    made = DIST / f"{NAME}.snap"
    run("sudo", "snapcraft", "pack", "--destructive-mode", "--output", "imageviewplus.snap", cwd=project)
    shutil.copyfile(project / "imageviewplus.snap", made)
    # snapcraft ran as root; let the temporary folder be removed
    run("sudo", "chown", "-R", f"{os.getuid()}:{os.getgid()}", project)
    return made


LINUX = {"tar": tar, "deb": deb, "rpm": rpm, "appimage": appimage, "flatpak": flatpak, "snap": snap}


def linux(program, formats):
    made = []
    with tempfile.TemporaryDirectory() as temp:
        work = pathlib.Path(temp)
        tree = work / "tree"
        install_tree(program, tree / "usr")
        tree.chmod(0o755)
        for name in formats:
            result = LINUX[name](tree, work)
            made += result if isinstance(result, list) else [result]
    return made


def main():
    known = ["setup", "portable"] if WINDOWS else ["zip", "dmg", "pkg"] if MACOS else list(LINUX)
    formats = sys.argv[1:] or known
    if unknown := set(formats) - set(known):
        raise SystemExit(f"unknown format {', '.join(sorted(unknown))}; this system builds {', '.join(known)}")
    DIST.mkdir(exist_ok=True)
    program = build()
    for made in (windows if WINDOWS else macos if MACOS else linux)(program, formats):
        print(f"{made}  {made.stat().st_size / 1e6:.1f} MB")


if __name__ == "__main__":
    main()
