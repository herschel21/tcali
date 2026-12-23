#!/bin/sh
# Redraw TCALI's screenshots from the real UI with demo data (no network,
# no account): the user guide's screens (docs/manual/screens/*.tex) and the
# README's pictures (docs/screenshots/*.png).
#
# Needs Google Chrome or Chromium, and Python 3 with Pillow. Rebuild the
# guide afterwards to see the new screens in the PDF.
set -eu
cd "$(dirname "$0")/.."

cargo test --quiet --test app screens::make_screenshots -- --ignored

chrome=""
for c in google-chrome google-chrome-stable chromium chromium-browser; do
    if command -v "$c" >/dev/null 2>&1; then chrome=$c; break; fi
done
[ -n "$chrome" ] || { echo "Chrome or Chromium is needed for the PNGs." >&2; exit 1; }

out=target/screens
profile=$(mktemp -d)
trap 'rm -rf "$profile"' EXIT
for page in "$out"/*.html; do
    name=$(basename "$page" .html)
    "$chrome" --headless=new --disable-gpu --hide-scrollbars --no-first-run \
        --disable-extensions --disable-sync --disable-background-networking \
        --no-default-browser-check --user-data-dir="$profile" \
        --force-device-scale-factor=2 --default-background-color=00000000 \
        --window-size=1100,800 --screenshot="$out/$name.raw.png" \
        "file://$PWD/$page" >/dev/null 2>&1
    # Trim the empty page around the window (its shadow kept).
    python3 - "$out/$name.raw.png" "docs/screenshots/$name.png" <<'PY'
import sys
from PIL import Image
img = Image.open(sys.argv[1]).convert("RGBA")
box = img.getchannel("A").point(lambda a: 255 if a > 8 else 0).getbbox()
img.crop(box).save(sys.argv[2], optimize=True)
PY
    echo "docs/screenshots/$name.png"
done
