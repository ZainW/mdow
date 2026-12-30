#!/usr/bin/env bash
# Lists the packages that have tests, one a line, as `blood test` takes them.
set -euo pipefail
cd "$(dirname "$0")/.."
# A test belongs to the nearest package over it.
git grep -l '^test "' -- '*.blood' | while read -r file; do
  dir=${file%/*}
  while [ ! -f "$dir/package.blood" ]; do
    case $dir in */*) dir=${dir%/*} ;; *) echo "$file is in no package" >&2; exit 1 ;; esac
  done
  echo "$dir"
done | sort -u | while read -r dir; do
  name=$(sed -n 's/^.*name: *"\([^"]*\)".*$/\1/p' "$dir/package.blood")
  [ -n "$name" ] || { echo "$dir/package.blood has no name" >&2; exit 1; }
  echo "${name%%$'\n'*}"
done
