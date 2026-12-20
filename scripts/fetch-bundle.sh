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
  # verified download: mirrors/CDNs occasionally return truncated files or HTML error pages
  get() { # <url> <out> <check-cmd...>
    local url="$1" out="$2"; shift 2
    for attempt in 1 2 3 4 5; do
      rm -f "$out"
      curl -fsSL --retry 5 --retry-delay 3 --retry-all-errors "$url" -o "$out" || true
      if [ -s "$out" ] && "$@" "$out" 2>/dev/null; then return 0; fi
      echo "  attempt $attempt failed ($(wc -c <"$out" 2>/dev/null || echo 0) bytes): $url" >&2
      sleep $((attempt * 10))
    done
    echo "failed to download $url" >&2; return 1
  }
  if [ -n "${FFMPEG_URL:-}" ]; then
    # custom archive containing ffmpeg + ffprobe (.zip / .tar.xz / .tar.gz)
    mkdir "$tmp/ff"
    case "$FFMPEG_URL" in
      *.zip)    get "$FFMPEG_URL" "$tmp/ff.archive" true
                if command -v unzip >/dev/null; then unzip -q "$tmp/ff.archive" -d "$tmp/ff"
                else (cd "$tmp/ff" && 7z x -y -bso0 ../ff.archive); fi ;;
      *.tar.xz) get "$FFMPEG_URL" "$tmp/ff.archive" xz -t; tar xJf "$tmp/ff.archive" -C "$tmp/ff" ;;
      *)        get "$FFMPEG_URL" "$tmp/ff.archive" true; tar xf "$tmp/ff.archive" -C "$tmp/ff" ;;
    esac
    for n in ffmpeg ffprobe; do
      f=$(find "$tmp/ff" -type f -name "$n$exe" | head -1)
      [ -n "$f" ] || { echo "$n$exe not found in archive" >&2; exit 1; }
      cp "$f" "$tmp/$n$exe"
    done
    find "$tmp/ff" -maxdepth 3 -type f \( -iname 'GPL*' -o -iname 'LICENSE*' -o -iname 'COPYING*' \) -exec cp {} "$OUT/" \; 2>/dev/null || true
  else
    # default: static builds hosted on GitHub (https://github.com/eugeneware/ffmpeg-static)
    FF_TAG="${FFMPEG_STATIC_TAG:-b6.1.1}"
    case "$TARGET" in
      x86_64-unknown-linux-*)  plat=linux-x64 ;;
      aarch64-unknown-linux-*) plat=linux-arm64 ;;
      armv7-unknown-linux-*)   plat=linux-arm ;;
      x86_64-pc-windows-*)     plat=win32-x64 ;;
      *) echo "  ffmpeg: no static build known for $TARGET (set FFMPEG_BIN/FFMPEG_URL); skipped"; exit 0 ;;
    esac
    base="https://github.com/eugeneware/ffmpeg-static/releases/download/$FF_TAG"
    for n in ffmpeg ffprobe; do
      echo "fetching $base/$n-$plat.gz"
      get "$base/$n-$plat.gz" "$tmp/$n.gz" gzip -t
      gzip -dc "$tmp/$n.gz" > "$tmp/$n$exe"
    done
    get "$base/$plat.LICENSE" "$OUT/FFMPEG-LICENSE.txt" true || true
    get "$base/$plat.README" "$OUT/FFMPEG-README.txt" true || true
  fi
fi
pack "$tmp/ffmpeg$exe" ffmpeg
pack "$tmp/ffprobe$exe" ffprobe
