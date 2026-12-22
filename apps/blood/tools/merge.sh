#!/bin/sh
# Merges a branch into this one only if the whole workspace still holds afterwards:
#   tools/merge.sh blood/lists "Merge the queue and review lists into the Blood port"
# A package still being written can be named in UNFINISHED ("kit"): its lint is counted
# instead of stopping the merge. Its tests still have to pass, once it has any.
# Two branches that are each clean can break each other (a new dependent changes what a package's
# tests may provide), so nothing is committed until check, lint, tests and hygiene pass together.
set -eu
here=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
cd "$here"
branch=$1 message=$2
# Run again with the same arguments once conflicts are settled: an open merge is picked up as it is.
if git rev-parse -q --verify MERGE_HEAD >/dev/null; then
  [ "$(git rev-parse MERGE_HEAD)" = "$(git rev-parse "$branch")" ] || { echo "another merge is open"; exit 1; }
  if git grep -nE '^(<{7}|>{7}) ' -- .; then echo "conflicts are left"; exit 1; fi
else
  [ -z "$(git status --porcelain)" ] || { echo "commit or stash first"; exit 1; }
  git merge --no-ff --no-commit "$branch" || {
    # New packages are added at the same place in the workspace's list, which git can't settle.
    [ "$(git diff --name-only --diff-filter=U --relative)" = workspace.blood ] || exit 1
    python3 -I tools/union.py workspace.blood && git add workspace.blood
  }
fi
stop() { echo "NOT MERGED: $1 (the merge is left open; git merge --abort takes it back)"; exit 1; }
tools/setup.sh >/dev/null
blood pkg lock >/dev/null || stop "lock"
blood check || stop "check"
for dir in data ask kit app pkg/grammars pkg/svg pkg/diagrams pkg/spell pkg/dbus; do
  [ -f "$dir/package.blood" ] || continue
  lint=$(blood lint "$dir" 2>&1) || true
  case " ${UNFINISHED:-} " in
    *" $dir "*) echo "$dir: UNFINISHED, $(echo "$lint" | rg -c 'lint\[') lint notes let through" ;;
    *) case $dir in pkg/*) ;; *) [ "$(echo "$lint" | tail -1)" = "ok: 0 lint findings" ] || stop "lint $dir" ;; esac ;;
  esac
  out=$(tools/test.sh "$dir" 2>&1 | tail -1) || true; echo "$dir: $out"
  case $out in ok\ * | *picked=0*) ;; *) stop "tests in $dir" ;; esac
done
git add -A .
(cd ../.. && bash .github/scripts/hygiene.sh "$(git merge-base HEAD main)") || stop "hygiene"
git commit -qm "$message"
git log --oneline -1
