#!/usr/bin/env bash
# Package a release build into dist/.
# Usage: scripts/package.sh <target> <version> [full]
#   plain: reshub + static aria2c sidecar (Linux/Windows)
#   full : single-file reshub with aria2c/ffmpeg/ffprobe embedded (+ licenses/)
set -euo pipefail
TARGET="${1:?target}"; VERSION="${2:?version}"; KIND="${3:-}"
name="reshub-$VERSION-$TARGET${KIND:+-$KIND}"
out="dist/$name"
rm -rf "$out"; mkdir -p "$out"
exe=""; [[ "$TARGET" == *windows* ]] && exe=".exe"
cp "target/$TARGET/release/reshub$exe" "$out/"
cp README.md config/reshub.example.toml "$out/"
[ -f LICENSE ] && cp LICENSE "$out/"
if [ "$KIND" = full ]; then
  mkdir -p "$out/licenses"
  find "bundle/$TARGET" -type f ! -name '*.zst' -exec cp {} "$out/licenses/" \;
  cat > "$out/licenses/THIRD-PARTY.txt" <<'EOF'
This build embeds unmodified third-party programs, extracted to <data_dir>/bin on first run:
  aria2   (GPL-2.0-or-later)  https://github.com/aria2/aria2          static build: https://github.com/abcfy2/aria2-static-build
  FFmpeg  (GPL-3.0-or-later)  https://ffmpeg.org/download.html       static builds: https://johnvansickle.com/ffmpeg/ (Linux), https://www.gyan.dev/ffmpeg/builds/ (Windows)
Source code for these programs is available from the links above.
EOF
else
  case "$TARGET" in
    *linux*|*windows*) bash scripts/fetch-aria2.sh "$TARGET" "$out" >/dev/null ;;
    *apple*) echo "macOS: install aria2 (and optionally ffmpeg) with: brew install aria2 ffmpeg" > "$out/DEPENDENCIES.txt" ;;
  esac
fi
cd dist
if [[ "$TARGET" == *windows* ]]; then 7z a -bso0 "$name.zip" "$name"; else tar czf "$name.tar.gz" "$name"; fi
rm -rf "$name"
ls -la "$name".*
