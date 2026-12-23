#!/usr/bin/env python3
"""Lists Mdow's Rust tests that have no Blood test of the same name, by the words in it.

    python3 -I tools/tests_ported.py          what's missing, less what tools/tests_left_out.txt explains
    python3 -I tools/tests_ported.py --all    every pair too
"""
from pathlib import Path
import re
import sys

HERE = Path(__file__).resolve().parents[1]
RUST = HERE.parent / "rune/src"
OUT = HERE / "tools/tests_left_out.txt"


def words(name):
    name = name.lower().replace("’", "").replace("'", "").replace("‘", "")
    return tuple(w for w in re.split(r"[^a-z0-9]+", name) if w)


rust = []
for f in sorted(RUST.rglob("*.rs")):
    for m in re.finditer(r"#\[test\]\s*(?:#\[[^\]]*\]\s*)*(?:pub )?fn (\w+)", f.read_text()):
        rust.append((str(f.relative_to(RUST)), m.group(1)))

blood = {}
skip = {"ui", "bin", ".blood", "tools"}
for f in sorted(HERE.rglob("*.blood")):
    if skip & set(f.relative_to(HERE).parts):
        continue
    for m in re.finditer(r'^test "((?:[^"\\]|\\.)*)"', f.read_text(), re.M):
        blood.setdefault(words(m.group(1)), []).append(str(f.relative_to(HERE)))

reasons = {}
if OUT.exists():
    for line in OUT.read_text().splitlines():
        if line.strip() and not line.startswith("#"):
            name, _, why = line.partition(" ")
            reasons[name] = why.strip()

missing = [(f, n) for f, n in rust if words(n) not in blood and n not in reasons]
if "--all" in sys.argv:
    for f, n in rust:
        print(f"{f}: {n} -> {', '.join(blood.get(words(n), [reasons.get(n, 'MISSING')]))}")
for f, n in missing:
    print(f"missing {f}: {n}")
stale = [n for n in reasons if n not in {n for _, n in rust}]
for n in stale:
    print(f"no such Rust test: {n}")
print(f"{len(rust)} Rust tests: {len(rust) - len(missing) - len(reasons)} by the same name, {len(reasons)} left out with a reason, {len(missing)} missing; {sum(map(len, blood.values()))} Blood tests outside the toolkit")
sys.exit(1 if missing or stale else 0)
