#!/bin/sh
# Lists the packages that have tests, one a line, as `blood test` takes them.
set -eu
cd "$(dirname "$0")/.."
# A test belongs to the nearest package over it.
git ls-files '*.blood' | xargs grep -l '^test "' | while read -r file; do
  dir=${file%/*}
  while [ ! -f "$dir/package.blood" ]; do
    case $dir in */*) dir=${dir%/*} ;; *) echo "$file is in no package" >&2; exit 1 ;; esac
  done
  echo "$dir"
done | sort -u | while read -r dir; do
  sed -n 's/^.*name: *"\([^"]*\)".*$/\1/p' "$dir/package.blood" | head -1
done
