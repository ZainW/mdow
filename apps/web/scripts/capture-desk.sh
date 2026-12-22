#!/usr/bin/env bash
# Draws the home page's documents with the real app: content/desk/*.md to src/assets/landing.
# Needs a built app (`cargo build` in apps/rune) and ImageMagick. If memo.md changes, the pen
# marks in src/components/landing/memo.tsx have to move with it.
set -euo pipefail
web=$(cd "$(dirname "$0")/.." && pwd)
root=$(cd "$web/../.." && pwd)
mdow=${MDOW_BIN:-$root/apps/rune/target/debug/mdow}
out=${1:-$web/src/assets/landing}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cp "$web"/content/desk/*.md "$root/README.md" "$work"

snap() { "$mdow" --snap "$@" --settle --realtime --at 1 2>/dev/null; }

# The page alone, without the window around it.
for doc in plan postmortem lasagne rfc-0042 todo; do
  snap "$work/s.png" --scene no-sidebar --theme light --size 760x1500 "$work/$doc.md"
  magick "$work/s.png" -crop 1470x2010+25+86 +repage -resize 1000x -quality 84 "$out/sheet-$doc.webp"
done
snap "$work/s.png" --scene no-sidebar --theme light --size 860x1400 "$work/memo.md"
magick "$work/s.png" -crop 1670x2050+25+86 +repage -resize 1500x -quality 86 "$out/memo.webp"

snap "$work/s.png" --scene no-sidebar --theme light --size 1100x760 "$work/plan.md"
magick "$work/s.png" -resize 1650x -quality 86 "$out/window-plan.webp"

for theme in light dark; do
  MDOW_COMPANION_AGENT=claude snap "$work/s.png" --scene companion-demo --theme $theme --size 1100x860 "$work/README.md"
  magick "$work/s.png" -crop 745x736+1447+970 +repage -quality 90 "$out/companion-$theme.webp"
done
