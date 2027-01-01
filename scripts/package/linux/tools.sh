#!/usr/bin/env bash
# Fetch the two pinned build inputs into the Cargo output directory.
set -euo pipefail
cd "$(dirname "$0")/../../.."
RUNTIME_SHA256=$(python3 -B -c 'from scripts.package.linux import RUNTIME_SHA256; print(RUNTIME_SHA256)')
mkdir -p target/tools
cd target/tools
curl --fail --silent --show-error --location --retry 3 \
    https://github.com/goreleaser/nfpm/releases/download/v2.43.4/nfpm_2.43.4_Linux_x86_64.tar.gz \
    -o nfpm.tar.gz
echo 'cafb544650cb0305d1b164fc0ab261eb77a81af324e18011282d326b326d20fb  nfpm.tar.gz' | sha256sum -c -
tar -xzf nfpm.tar.gz nfpm

# The continuous tag can move. Never accept a new runtime without reviewing its pin.
runtime=$(mktemp runtime-x86_64.XXXXXXXX)
trap 'rm -f -- "$runtime"' EXIT
fetch_runtime() {
    curl --fail --silent --show-error --location --retry 3 --retry-all-errors \
        --connect-timeout 15 --max-time 120 -o "$runtime" "$@" &&
        echo "$RUNTIME_SHA256  $runtime" | sha256sum -c -
}
if ! fetch_runtime https://github.com/AppImage/type2-runtime/releases/download/continuous/runtime-x86_64; then
    echo 'Direct download failed or changed. Retrying the pinned GitHub asset.' >&2
    if ! fetch_runtime -H 'Accept: application/octet-stream' \
        https://api.github.com/repos/AppImage/type2-runtime/releases/assets/657374641; then
        echo 'Pinned type2-runtime unavailable or checksum mismatch. For HTTP 403/429 retry after the GitHub rate limit resets.' >&2
        exit 1
    fi
fi
mv -f -- "$runtime" runtime-x86_64
