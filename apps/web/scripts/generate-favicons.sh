#!/usr/bin/env bash
# Draws favicon.ico from favicon.svg, and apple-touch-icon.png from the m in mdow-logo.svg.
# Needs rsvg-convert and ImageMagick.
set -euo pipefail
cd "$(dirname "$0")/../public"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

for size in 16 32 48; do
  rsvg-convert -w $size -h $size favicon.svg -o "$work/$size.png"
done
magick "$work"/{16,32,48}.png favicon.ico

# iOS rounds the corners itself, and turns transparent ones black.
m=$(tr '\n' ' ' < mdow-logo.svg | grep -oE ' d="M[^"]+"')
cat > "$work/touch.svg" <<SVG
<svg xmlns="http://www.w3.org/2000/svg" viewBox="172 160 680 680">
  <rect x="172" y="160" width="680" height="680" fill="#ffcf24"/>
  <path fill="#161410"$m/>
</svg>
SVG
rsvg-convert -w 180 -h 180 "$work/touch.svg" -o "$work/touch.png"
magick "$work/touch.png" -alpha off -strip apple-touch-icon.png
