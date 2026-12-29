#!/bin/sh
# Draws every scene in parity/scenes.txt with the Rust app, light and dark, as a PNG and an element
# tree: what the port is compared with. A scene is drawn until two draws are the same, and said to be
# unstable if none are.
#   tools/refs.sh                            every scene, into ~/.cache/mdow-blood-parity/ref
#   tools/refs.sh files                      the scenes named
#   tools/refs.sh --ref FOLDER --scale 1.5   somewhere else, at another scale
set -eu
here=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
named=--all skip=
for a in "$@"; do
  if [ "$skip" ]; then skip=; continue; fi
  case "$a" in --*) skip=1 ;; *) named= ;; esac
done
# shellcheck disable=SC2086
exec python3 -I "$here/tools/parity.py" --draw-refs --jobs 4 $named "$@"
