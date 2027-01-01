"""Rebuild the Windows workspace in a fresh directory with an empty Cargo target."""
import argparse
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--offline", action="store_true", help="Use the local Cargo cache only")
    args = parser.parse_args()
    if os.name != "nt":
        raise SystemExit("Use a Windows x64 MSVC host for this check")
    root = Path(__file__).resolve().parents[2]
    files = subprocess.check_output([
        "git", "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--",
        "Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "LICENSE", "crates", "assets/icons",
    ], cwd=root).decode("utf-8").strip("\0").split("\0")
    with tempfile.TemporaryDirectory(prefix="hub-clean-") as directory:
        source = Path(directory)
        if source.is_relative_to(root):
            raise SystemExit("Use a temporary directory outside the checkout")
        for name in files:
            dest = source / name
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(root / name, dest)
        env = os.environ.copy()
        env["CARGO_TARGET_DIR"] = str(source / "target")
        if args.offline:
            env["CARGO_NET_OFFLINE"] = "true"
        # Check that a developer's local Node installation cannot mask a build dependency.
        env["PATH"] = os.pathsep.join(
            path for path in env["PATH"].split(os.pathsep)
            if not (Path(path) / "node.exe").is_file()
        )
        if shutil.which("node.exe", path=env["PATH"]):
            raise SystemExit("Node is still available")
        print(f"Rebuilding {len(files)} workspace files in a clean directory.")
        for package in ("desktop", "hub-core"):
            tree = subprocess.check_output(
                ["cargo", "tree", "--locked", "-p", package, "--prefix", "none", "-e", "normal,build"],
                cwd=source, env=env, encoding="utf-8",
            )
            names = {line.split()[0] for line in tree.splitlines() if line.strip()}
            if package == "desktop" and not {"gpui-kit", "hub-core"} <= names:
                raise SystemExit("Missing GPUI Kit or hub-core in desktop build")
            blocked = r"(?:wry|webview2|webkit2gtk|nodejs)\b"
            if package == "hub-core":
                blocked += r"|gpui(?:\b|_)"
            unexpected = sorted(name for name in names if re.match(blocked, name, re.I))
            if unexpected:
                raise SystemExit(f"Unexpected dependencies in {package}: {unexpected}")
            print(f"{package} dependency check passed")
        subprocess.run(["cargo", "build", "--release", "--locked", "-p", "desktop"],
                       check=True, cwd=source, env=env)
        binary = source / "target/release/l4d2-server-hub.exe"
        print(f"Clean Release: {binary.stat().st_size} bytes, SHA256 {hashlib.sha256(binary.read_bytes()).hexdigest()}")


if __name__ == "__main__":
    main()
