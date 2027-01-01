#!/usr/bin/env bash
# Read the three archives without installing files on the build host.
set -euo pipefail
binary=${HUB_LINUX_BINARY:-}
if (( $# )); then
    if [[ $# != 2 || $1 != --binary || -z ${2:-} ]]; then
        echo "Usage: $0 [--binary PATH] (or set HUB_LINUX_BINARY)" >&2
        exit 2
    fi
    binary=$2
fi
if [[ -n $binary && $binary != /* ]]; then
    binary="$PWD/$binary"
fi
cd "$(dirname "$0")/../../.."
target=$(cargo metadata --locked --no-deps --format-version 1 |
    python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')
base="$target/packages"
tmp=$(mktemp -d "$target/package-check.XXXXXXXX")
trap 'rm -rf -- "$tmp"' EXIT
binary=${binary:-"$target/release/l4d2-server-hub"}
test -s "$binary" || { echo "Missing reference binary: $binary" >&2; exit 1; }
version=$(cargo metadata --locked --no-deps --format-version 1 |
    python3 -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="desktop"))')
candidate="$base/L4D2-Server-Hub-v$version-Linux-x64"
(cd "$base" && sha256sum --check --strict SHA256SUMS-Linux-x64.txt)
test "$(dpkg-deb --field "$candidate.deb" Architecture)" = amd64
test "$(rpm -qp --queryformat '%{ARCH}' "$candidate.rpm")" = x86_64
requires=$(rpm -qp --requires "$candidate.rpm")
if grep -Eq '^wayland-libs([[:space:](]|$)' <<<"$requires"; then
    echo 'RPM depends on the obsolete wayland-libs package' >&2
    exit 1
fi
for dependency in libwayland-client libglvnd-egl libwayland-egl; do
    grep -Fxq "$dependency" <<<"$requires" || { echo "Missing RPM dependency: $dependency" >&2; exit 1; }
done
dpkg-deb --extract "$candidate.deb" "$tmp/deb"
mkdir "$tmp/rpm"
# nFPM may store absolute /usr paths. Extract them under the temporary root.
(cd "$tmp/rpm" && rpm2cpio "$candidate.rpm" | cpio -idm --no-absolute-filenames --quiet)
(cd "$tmp" && "$candidate.AppImage" --appimage-extract >/dev/null)
test -x "$tmp/squashfs-root/AppRun"
test -s "$tmp/squashfs-root/.DirIcon"
desktop=com.l4d2serverhub.desktop.desktop
portable="$tmp/squashfs-root/$desktop"
desktop-file-validate "$portable"
cmp "$portable" "$tmp/squashfs-root/usr/share/applications/$desktop"
if grep -q '^TryExec=' "$portable"; then
    echo 'AppImage launcher must work without a system installation' >&2
    exit 1
fi
for root in "$tmp/deb" "$tmp/rpm"; do
    grep -Fxq 'TryExec=l4d2-server-hub' "$root/usr/share/applications/$desktop"
done
for root in "$tmp/deb" "$tmp/rpm" "$tmp/squashfs-root"; do
    test -x "$root/usr/bin/l4d2-server-hub"
    cmp "$binary" "$root/usr/bin/l4d2-server-hub"
    cmp LICENSE "$root/usr/share/doc/l4d2-server-hub/LICENSE"
    test -s "$root/usr/share/doc/l4d2-server-hub/THIRD-PARTY-NOTICES.txt"
    desktop-file-validate "$root/usr/share/applications/$desktop"
    for size in 32 128 256 512; do
        test -s "$root/usr/share/icons/hicolor/${size}x${size}/apps/com.l4d2serverhub.desktop.png"
    done
done
libraries=$(ldd "$binary")
printf '%s\n' "$libraries"
if grep -Eiq 'not found|webkit|webview|libnode' <<<"$libraries"; then
    echo "Missing system library or unexpected web runtime" >&2
    exit 1
fi
