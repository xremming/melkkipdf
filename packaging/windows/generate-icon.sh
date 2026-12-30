#!/usr/bin/env bash
# Renders packaging/windows/MelkkiPDF.ico, the icon of the viewer's binary and
# of its installer, from the SVG. Run again and commit what it writes whenever
# the SVG changes. The result is committed because the binary needs it at
# compile time, and what renders it is not at hand on Windows.
#
# Needs rsvg-convert and ImageMagick (brew install librsvg imagemagick).
set -euo pipefail

APP_ID=io.github.xremming.MelkkiPDF

root=$(cd "$(dirname "$0")/../.." && pwd)
cd "$root"

svg=data/icons/hicolor/scalable/apps/$APP_ID.svg
ico=packaging/windows/MelkkiPDF.ico

rendered=$(mktemp -d)
trap 'rm -rf "$rendered"' EXIT

# The sizes Windows asks for at its usual display scales, so it need not
# shrink a larger one into a blur.
images=()
for size in 16 20 24 32 40 48 64 256; do
    rsvg-convert -w "$size" -h "$size" "$svg" -o "$rendered/$size.png"
    images+=("$rendered/$size.png")
done
magick "${images[@]}" "$ico"

echo "Wrote $ico."
