#!/bin/sh
# Builds this folder's release and keeps it, with what it loads, for tools/bench.py to compare later:
#   tools/keep.sh NAME     then     python3 -I tools/bench.py launch --apps rust base NAME
set -eu
here=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd); cd "$here"
to="$HOME/.cache/mdow-blood-parity/perf/$1"
blood build mdow.main --release -o bin/mdow-release
rm -rf "$to"; mkdir -p "$to"
cp bin/mdow-release "$to/mdow"; cp -r bin/lib "$to/lib"; cp -r kit/assets "$to/assets"
cp media/assets/STIXTwoMath-Regular.otf media/assets/STIXTwoMath-OFL.txt "$to/assets/"
git log --oneline -1 > "$to/from"; echo "kept $to"
