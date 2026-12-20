#!/usr/bin/env bash
# Download a static aria2c for a release target into dist/<target>/.
# Usage: scripts/fetch-aria2.sh <rust-target-triple> <out-dir>
set -euo pipefail
TARGET="${1:?target triple}"
OUT="${2:?output dir}"
ARIA2_VER="${ARIA2_VER:-1.37.0}"
STATIC_VER="${ARIA2_STATIC_VER:-1.37.0}"   # https://github.com/abcfy2/aria2-static-build
mkdir -p "$OUT"
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT

case "$TARGET" in
  x86_64-unknown-linux-musl)      asset="aria2-x86_64-linux-musl_static.zip" ;;
  aarch64-unknown-linux-musl)     asset="aria2-aarch64-linux-musl_static.zip" ;;
  armv7-unknown-linux-musleabihf) asset="aria2-armv7-linux-musleabihf_static.zip" ;;
  x86_64-pc-windows-msvc)         asset="aria2-x86_64-w64-mingw32_static.zip" ;;
  aarch64-pc-windows-msvc)        asset="aria2-x86_64-w64-mingw32_static.zip" ;; # runs under emulation
  *-apple-darwin)
    echo "macOS: aria2 is not bundled; install with 'brew install aria2' (ResHub finds it on PATH)" > "$OUT/ARIA2-README.txt"
    exit 0 ;;
  *) echo "no aria2 build for $TARGET" >&2; exit 1 ;;
esac
url="https://github.com/abcfy2/aria2-static-build/releases/download/${STATIC_VER}/${asset}"
echo "fetching $url"
curl -fsSL --retry 5 --retry-delay 3 --retry-all-errors "$url" -o "$tmp/a.zip"
mkdir -p "$tmp/x"
if command -v unzip >/dev/null; then unzip -q "$tmp/a.zip" -d "$tmp/x"
else (cd "$tmp/x" && 7z x -y -bso0 ../a.zip); fi   # Windows runners ship 7z but not unzip
find "$tmp/x" -type f \( -name aria2c -o -name aria2c.exe \) -exec cp {} "$OUT/" \;
chmod +x "$OUT"/aria2c* 2>/dev/null || true
ls -la "$OUT"
