#!/bin/sh
# Merges the porting branches named (all of them by default) into this one. They only ever clash in
# the member list and the lock file, which are put right here; anything else stops.
set -eu
cd "$(git rev-parse --show-toplevel)"
[ $# -gt 0 ] || set -- doc data companion agents notion media reader controls document view-shell view-sidebar view-settings view-companion-view
for b in "$@"; do
  n=$(git rev-list --count "HEAD..blood/$b"); [ "$n" -gt 0 ] || continue
  if ! said=$(git merge -q --no-edit "blood/$b" 2>&1); then
    # Not a clash: another worktree had the repository locked.
    if [ ! -f "$(git rev-parse --git-path MERGE_HEAD)" ]; then
      echo "$said"; sleep 1; git merge -q --no-edit "blood/$b"; echo "$b: $n commits"; continue
    fi
    left=$(git diff --name-only --diff-filter=U | grep -v 'workspace.blood$\|package.lock$\|PATCHES.md$' || true)
    if [ -n "$left" ]; then echo "$b: clashes in $left"; exit 1; fi
    python3 - <<'PY'
import re
for p in ['apps/blood/workspace.blood', 'apps/blood/pkg/ui/PATCHES.md']:
  s=open(p).read()
  s=re.sub(r'<<<<<<< [^\n]*\n(.*?)=======\n(.*?)>>>>>>> [^\n]*\n',lambda m:m.group(1)+''.join(l for l in m.group(2).splitlines(True) if l not in m.group(1)),s,flags=re.S)
  open(p,'w').write(s)
PY
    git checkout --theirs apps/blood/package.lock 2>/dev/null || true
    git add -A apps/blood; git commit -q --no-edit
  fi
  echo "$b: $n commits"
done
