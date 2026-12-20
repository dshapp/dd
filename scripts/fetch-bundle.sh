#!/usr/bin/env bash
# Prepare helper binaries for a single-file build (`cargo build --features bundled`).
# Downloads static aria2c / ffmpeg / ffprobe for a Rust target and stores them zstd-compressed
# in bundle/<target>/<name>.zst, where build.rs picks them up.
#
# Usage: scripts/fetch-bundle.sh <rust-target-triple> [out-dir]
# Overrides (e.g. a self-built, trimmed ffmpeg):
#   ARIA2_BIN=/path/aria2c  FFMPEG_BIN=/path/ffmpeg  FFPROBE_BIN=/path/ffprobe
#   FFMPEG_URL=<archive url containing ffmpeg + ffprobe>   NO_FFMPEG=1
set -euo pipefail
TARGET="${1:?target triple}"
OUT="${2:-bundle/$TARGET}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
LEVEL="${ZSTD_LEVEL:-19}"   # level 19 => 8 MiB window: small, bounded decoder memory on ARM boards
mkdir -p "$OUT"
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
exe=""; [[ "$TARGET" == *windows* ]] && exe=".exe"

pack() { # <src> <name>
  zstd -q -f -"$LEVEL" "$1" -o "$OUT/$2$exe.zst"
  printf '  %-12s %6s MiB -> %6s MiB\n' "$2" "$(( $(wc -c <"$1") / 1048576 ))" "$(( $(wc -c <"$OUT/$2$exe.zst") / 1048576 ))"
}

# ---- aria2c (required) ----
if [ -n "${ARIA2_BIN:-}" ]; then
  cp "$ARIA2_BIN" "$tmp/aria2c$exe"
else
  bash "$ROOT/scripts/fetch-aria2.sh" "$TARGET" "$tmp/aria2" >/dev/null
  [ -f "$tmp/aria2/aria2c$exe" ] || { echo "no static aria2c for $TARGET; set ARIA2_BIN" >&2; exit 1; }
  cp "$tmp/aria2/aria2c$exe" "$tmp/aria2c$exe"
fi
pack "$tmp/aria2c$exe" aria2c

# ---- ffmpeg / ffprobe (optional) ----
if [ -n "${NO_FFMPEG:-}" ]; then
  rm -f "$OUT/ffmpeg$exe.zst" "$OUT/ffprobe$exe.zst"; exit 0
fi
if [ -n "${FFMPEG_BIN:-}" ]; then
  cp "$FFMPEG_BIN" "$tmp/ffmpeg$exe"; cp "${FFPROBE_BIN:?FFPROBE_BIN required with FFMPEG_BIN}" "$tmp/ffprobe$exe"
else
  url="${FFMPEG_URL:-}"
  if [ -z "$url" ]; then
    case "$TARGET" in
      x86_64-unknown-linux-*)         url="https://johnvansickle.com/ffmpeg/releases/ffmpeg-release-amd64-static.tar.xz" ;;
      aarch64-unknown-linux-*)        url="https://johnvansickle.com/ffmpeg/releases/ffmpeg-release-arm64-static.tar.xz" ;;
      armv7-unknown-linux-*)          url="https://johnvansickle.com/ffmpeg/releases/ffmpeg-release-armhf-static.tar.xz" ;;
      *-pc-windows-*)                 url="https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip" ;;
      *) echo "  ffmpeg: no static build known for $TARGET (set FFMPEG_BIN/FFMPEG_URL); skipped"; exit 0 ;;
    esac
  fi
  echo "fetching $url"
  mkdir "$tmp/ff"
  # mirrors occasionally return truncated files / error pages: verify and re-download
  ok=""
  for attempt in 1 2 3 4 5; do
    rm -rf "$tmp/ff.archive" "$tmp/ff"/*
    curl -fsSL --retry 5 --retry-delay 3 --retry-all-errors "$url" -o "$tmp/ff.archive" || true
    echo "  attempt $attempt: $(wc -c <"$tmp/ff.archive" 2>/dev/null || echo 0) bytes"
    case "$url" in
      *.zip)    if command -v unzip >/dev/null; then unzip -q "$tmp/ff.archive" -d "$tmp/ff" && ok=1
                else (cd "$tmp/ff" && 7z x -y -bso0 ../ff.archive) && ok=1; fi ;;
      *.tar.xz) xz -t "$tmp/ff.archive" && tar xJf "$tmp/ff.archive" -C "$tmp/ff" && ok=1 ;;
      *)        tar xf "$tmp/ff.archive" -C "$tmp/ff" && ok=1 ;;
    esac
    [ -n "$ok" ] && break
    sleep $((attempt * 10))
  done
  [ -n "$ok" ] || { echo "failed to download a valid archive from $url" >&2; exit 1; }
  for n in ffmpeg ffprobe; do
    f=$(find "$tmp/ff" -type f -name "$n$exe" | head -1)
    [ -n "$f" ] || { echo "$n$exe not found in archive" >&2; exit 1; }
    cp "$f" "$tmp/$n$exe"
  done
  # license texts travel with the release (GPL: binaries are redistributed unmodified)
  find "$tmp/ff" -maxdepth 3 -type f \( -iname 'GPL*' -o -iname 'LICENSE*' -o -iname 'COPYING*' \) -exec cp {} "$OUT/" \; 2>/dev/null || true
fi
pack "$tmp/ffmpeg$exe" ffmpeg
pack "$tmp/ffprobe$exe" ffprobe
