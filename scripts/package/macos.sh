#!/usr/bin/env bash
# Universal, ad-hoc signed candidates. No signing identities or upload credentials.
set -Eeuo pipefail
trap 'echo "macOS packaging failed at line $LINENO (status $?)" >&2' ERR
cd "$(dirname "$0")/../.."
[[ "$(uname -s)" == Darwin ]] || { echo 'Requires macOS and Xcode' >&2; exit 1; }
export MACOSX_DEPLOYMENT_TARGET=12.0
targets=(x86_64-apple-darwin aarch64-apple-darwin)
for target in "${targets[@]}"; do
    cargo build --locked --release -p desktop --target "$target"
done
meta=$(cargo metadata --format-version 1 --no-deps --locked)
build=$(python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])' <<<"$meta")
version=$(python3 -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="desktop"))' <<<"$meta")
name='L4D2 Server Hub'
bin=l4d2-server-hub
output="$build/packages"
tmp=$(mktemp -d "$build/macos.XXXXXXXX")
mount="$tmp/volume"
attached=0
create_image() {
    # Disk images can be temporarily busy on hosted macOS runners. Overwrite
    # only the unfinished image inside this build's private staging directory.
    local delay
    for delay in 0 2 4 8 16; do
        if (( delay )); then
            echo "Retrying DMG creation in $delay seconds" >&2
            sleep "$delay"
        fi
        if hdiutil create -ov -fs HFS+ -volname "$name" -srcfolder "$tmp/image" \
            -format UDZO "$tmp/candidate.dmg"; then
            return 0
        fi
    done
    echo 'DMG creation failed after five attempts' >&2
    return 1
}

detach_image() {
    local delay
    for delay in 0 1 2 4; do
        sleep "$delay"
        if hdiutil detach "$mount"; then
            attached=0
            return 0
        fi
    done
    echo 'Read-only image still busy after four attempts. Forcing detach.' >&2
    hdiutil detach -force "$mount" || return 1
    attached=0
}
cleanup() {
    if (( attached )); then
        detach_image || return 1
    fi
    # Never recurse into a volume if attaching or detaching only partly succeeded.
    if [[ -d "$mount" ]]; then rmdir "$mount" || return 1; fi
    rm -rf -- "$tmp"
}
trap cleanup EXIT
app="$tmp/image/$name.app"
resources="$app/Contents/Resources"
base="$output/L4D2-Server-Hub-v$version-macOS-universal"
mkdir -p "$resources" "$app/Contents/MacOS" "$output" "$mount"
lipo -create "$build/${targets[0]}/release/$bin" "$build/${targets[1]}/release/$bin" \
    -output "$app/Contents/MacOS/$bin"
cp assets/icons/icon.icns LICENSE "$resources/"
python3 scripts/package/notices.py "$resources/THIRD-PARTY-NOTICES.txt" "${targets[@]}"
python3 - "$app/Contents/Info.plist" "$name" "$bin" "$version" <<'PY'
from datetime import datetime, timezone
import os, plistlib, re, sys
file, name, exe, version = sys.argv[1:]
numeric = re.split(r"[-+]", version, maxsplit=1)[0]
if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", numeric):
    raise SystemExit("Expected a three-part numeric release version")
# Re-running a workflow increments the attempt. Local builds use UTC to the second.
run = os.environ.get("GITHUB_RUN_NUMBER")
build = (f"{run}.{os.environ.get('GITHUB_RUN_ATTEMPT', '1')}" if run
         else datetime.now(timezone.utc).strftime("%Y%m%d.%H%M%S"))
if not re.fullmatch(r"[0-9]+\.[0-9]+", build):
    raise SystemExit("Expected a numeric build number and attempt")
with open(file, "wb") as dest:
    plistlib.dump({
        "CFBundleIdentifier": "com.l4d2serverhub.desktop",
        "CFBundleExecutable": exe,
        "CFBundleDisplayName": name,
        "CFBundleName": name,
        "CFBundlePackageType": "APPL",
        "CFBundleVersion": build,
        "CFBundleShortVersionString": numeric,
        "CFBundleInfoDictionaryVersion": "6.0",
        "CFBundleIconFile": "icon.icns",
        "CFBundleDevelopmentRegion": "en",
        "CFBundleLocalizations": ["en", "zh_CN"],
        "LSMinimumSystemVersion": os.environ["MACOSX_DEPLOYMENT_TARGET"],
        "NSHighResolutionCapable": True,
        "NSSupportsAutomaticGraphicsSwitching": True,
        "NSPrincipalClass": "NSApplication",
    }, dest)
PY
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - --timestamp=none "$app"
verify_app() {
    local app_path="$1" exe="$1/Contents/MacOS/$bin" arch
    codesign --verify --deep --strict --verbose=2 "$app_path"
    test -s "$app_path/Contents/Resources/icon.icns"
    test -s "$app_path/Contents/Resources/LICENSE"
    cmp LICENSE "$app_path/Contents/Resources/LICENSE"
    test -s "$app_path/Contents/Resources/THIRD-PARTY-NOTICES.txt"
    cmp "$app/Contents/MacOS/$bin" "$exe"
    for arch in x86_64 arm64; do
        lipo "$exe" -verify_arch "$arch"
        otool -L -arch "$arch" "$exe" | awk '
            NR == 1 { next }
            $1 !~ /^\/(System\/Library|usr\/lib)\// || tolower($0) ~ /webkit|homebrew/ {
                print "Unexpected dynamic library: " $0 > "/dev/stderr"
                exit 1
            }
            END { if (NR < 2) exit 1 }'
    done
    echo "Verified signature, resources, architectures and libraries in $app_path"
}
verify_app "$app"
ditto -c -k --sequesterRsrc --keepParent "$app" "$tmp/candidate.zip"
ditto -x -k "$tmp/candidate.zip" "$tmp/extracted"
verify_app "$tmp/extracted/$name.app"
ln -s /Applications "$tmp/image/Applications"
create_image
hdiutil verify "$tmp/candidate.dmg"
hdiutil attach -nobrowse -readonly -mountpoint "$mount" "$tmp/candidate.dmg"
attached=1
verify_app "$mount/$name.app"
test "$(readlink "$mount/Applications")" = /Applications
detach_image
mv "$tmp/candidate.dmg" "$base.dmg"
mv "$tmp/candidate.zip" "$base.zip"
(
    cd "$output"
    shasum -a 256 "${base##*/}.dmg" "${base##*/}.zip" > SHA256SUMS-macOS-universal.txt
    shasum -a 256 -c SHA256SUMS-macOS-universal.txt
)
