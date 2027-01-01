"""Build the three Linux x64 candidates. Run at the repository root with Python 3.10+."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tempfile

TARGET = "x86_64-unknown-linux-gnu"
NAME = "l4d2-server-hub"
ID = "com.l4d2serverhub.desktop"
FILES = Path(__file__).resolve().parent / "linux"
# github.com/AppImage/type2-runtime, release asset 657374641 (x86_64).
RUNTIME_SHA256 = "617aa77314d57c8b8e4fae9c3f0b35af7b30d5529cb69e98f64f92510ed98a46"
DEPENDENCIES = {
    "deb": ["libc6 (>= 2.35)", "libxcb1", "libxkbcommon0", "libxkbcommon-x11-0",
            "libwayland-client0", "libfontconfig1", "libfreetype6", "libvulkan1",
            "libegl1", "libwayland-egl1",
            "xdg-utils", "default-dbus-session-bus | dbus-user-session"],
    "rpm": ["glibc >= 2.35", "libxcb", "libxkbcommon", "libxkbcommon-x11",
            "libwayland-client", "fontconfig", "freetype", "vulkan-loader",
            "libglvnd-egl", "libwayland-egl", "xdg-utils", "dbus"],
}


def require_elf(path):
    with path.open("rb") as file:
        header = file.read(64)
    if header[:6] != b"\x7fELF\x02\x01" or header[18:20] != b"\x3e\x00":
        raise SystemExit(f"{path} must be a little-endian 64-bit x86 ELF")
    return header


def prepare(app, binary):
    doc = app / "usr/share/doc" / NAME
    doc.mkdir(parents=True)
    app.chmod(0o755)
    shutil.copyfile("LICENSE", doc / "LICENSE")
    subprocess.run([sys.executable, FILES.parent / "notices.py", doc / "THIRD-PARTY-NOTICES.txt",
                    TARGET], check=True)
    bin_dir = app / "usr/bin"
    bin_dir.mkdir()
    shutil.copyfile(binary, bin_dir / NAME)
    (bin_dir / NAME).chmod(0o755)
    applications = app / "usr/share/applications"
    applications.mkdir()
    desktop = f"{ID}.desktop"
    # Normalize checkout line endings even when cross-packaging from Windows.
    (applications / desktop).write_text((FILES / desktop).read_text(encoding="utf-8"),
                                        encoding="utf-8", newline="\n")
    for size, file in [(32, "32x32.png"), (128, "128x128.png"), (256, "128x128@2x.png"),
                       (512, "icon.png")]:
        icons = app / "usr/share/icons/hicolor" / f"{size}x{size}" / "apps"
        icons.mkdir(parents=True)
        shutil.copyfile(Path("assets/icons") / file, icons / f"{ID}.png")


def package(nfpm, kind, version, app, output):
    contents = []
    for path in sorted((app / "usr").rglob("*")):
        if path.is_file():
            dest = "/" + path.relative_to(app).as_posix()
            mode = 0o755 if dest.startswith("/usr/bin/") else 0o644
            contents.append({"src": path.as_posix(), "dst": dest, "file_info": {"mode": mode}})
    # Keep prereleases below the final version in both dpkg and RPM comparisons.
    config = {
        "name": NAME, "arch": "amd64", "platform": "linux", "license": "MIT", "section": "games",
        "version_schema": "none", "version": version.replace("-", "~"), "release": "1",
        "maintainer": "josexy <josexy@users.noreply.github.com>",
        "description": "L4D2 Server Hub desktop server browser",
        "homepage": "https://github.com/josexy/l4d2serverhub",
        "depends": DEPENDENCIES[kind], "contents": contents,
    }
    path = app.parent / f"{kind}.yaml"
    path.write_text(json.dumps(config), encoding="utf-8")
    subprocess.run([nfpm, "package", "--config", path, "--packager", kind, "--target", output],
                   check=True)


def appimage(tool, runtime, app, output):
    header = require_elf(runtime)
    if hashlib.sha256(runtime.read_bytes()).hexdigest() != RUNTIME_SHA256:
        raise SystemExit("Unexpected AppImage runtime checksum")
    offset = struct.unpack_from("<Q", header, 40)[0]
    size, count = struct.unpack_from("<HH", header, 58)
    if header[8:11] != b"AI\x02" or offset + size * count != runtime.stat().st_size:
        raise SystemExit("Not a type 2 runtime or unexpected filesystem offset")
    desktop = f"{ID}.desktop"
    # DEB and RPM have already consumed the PATH-based launcher. AppImage
    # integration can read either copy without the executable on the host PATH.
    entry = app / "usr/share/applications" / desktop
    lines = entry.read_text(encoding="utf-8").splitlines(keepends=True)
    entry.write_text("".join(line for line in lines if not line.startswith("TryExec=")),
                     encoding="utf-8", newline="\n")
    shutil.copyfile(entry, app / desktop)
    shutil.copyfile("assets/icons/128x128@2x.png", app / ".DirIcon")
    shutil.copyfile("assets/icons/icon.png", app / f"{ID}.png")
    run = app / "AppRun"
    run.write_text((FILES / "AppRun").read_text(encoding="utf-8"), encoding="utf-8", newline="\n")
    run.chmod(0o755)
    image = app.parent / "app.sqfs"
    subprocess.run([tool, app, image, "-noappend", "-all-root", "-comp", "gzip", "-no-progress"],
                   check=True)
    with output.open("wb") as result, runtime.open("rb") as base, image.open("rb") as fs:
        if fs.read(4) != b"hsqs":
            raise SystemExit("Invalid SquashFS header")
        fs.seek(0)
        shutil.copyfileobj(base, result)
        shutil.copyfileobj(fs, result)
    output.chmod(0o755)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", type=Path, help="Use an existing x64 Linux release binary")
    parser.add_argument("--runtime", type=Path, required=True)
    parser.add_argument("--nfpm", default="nfpm")
    parser.add_argument("--mksquashfs", default="mksquashfs")
    args = parser.parse_args()
    meta = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--locked", "--no-deps"]))
    version = next(p["version"] for p in meta["packages"] if p["name"] == "desktop")
    target = Path(meta["target_directory"])
    if not args.binary:
        if sys.platform != "linux" or os.uname().machine != "x86_64":
            raise SystemExit("Use an x64 Linux host or specify --binary")
        subprocess.run(["cargo", "build", "--release", "--locked", "-p", "desktop"], check=True)
        args.binary = target / "release" / NAME
    require_elf(args.binary)
    output = target / "packages"
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="linux-", dir=target) as stage:
        root = Path(stage)
        app = root / "AppDir"
        prepare(app, args.binary)
        files = []
        for ext in ["deb", "rpm", "AppImage"]:
            path = root / f"L4D2-Server-Hub-v{version}-Linux-x64.{ext}"
            if ext == "AppImage":
                appimage(args.mksquashfs, args.runtime, app, path)
            else:
                package(args.nfpm, ext, version, app, path)
            files.append(path)
        sums = []
        for path in files:
            sums.append(f"{hashlib.sha256(path.read_bytes()).hexdigest()}  {path.name}\n")
            path.replace(output / path.name)
        manifest = root / "SHA256SUMS-Linux-x64.txt"
        manifest.write_text("".join(sums), encoding="utf-8", newline="\n")
        manifest.replace(output / manifest.name)
        print("".join(sums), end="")


if __name__ == "__main__":
    main()
