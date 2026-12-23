#!/usr/bin/env python3
"""Finds tests that check nothing: makes every assertion fail, in a copy of the last commit, and lists
the tests that pass all the same.

    python3 -I tools/spoil.py [PACKAGE …]        all of them by default

Some may: a property or a model says what it found by what it returns, and a `let … else` can be the
check. Read the others.
"""
from pathlib import Path
import re
import subprocess
import sys

HERE = Path(__file__).resolve().parents[1]
COPY = Path.home() / ".cache/mdow-blood-parity/scratch/spoil"
PACKAGES = sys.argv[1:] or ["doc", "data", "look", "companion", "notion", "media", "kit", "reader", "mdow"]


def git(*args):
    subprocess.run(["git", "-C", HERE, *args], check=True, stdout=subprocess.DEVNULL)


git("worktree", "add", "--force", "--detach", str(COPY), "HEAD")
try:
    app = COPY / HERE.relative_to(subprocess.run(["git", "-C", HERE, "rev-parse", "--show-toplevel"], capture_output=True, text=True, check=True).stdout.strip())
    subprocess.run([app / "tools/setup.sh"], check=True, stdout=subprocess.DEVNULL)
    for p in app.rglob("*_tests.blood"):
        if p.relative_to(app).parts[0] not in ("pkg", ".blood", "bin"):
            # Not `assert false`: the compiler knows nothing follows that.
            p.write_text(re.sub(r'(^\s*|\{(?: mut \w+| \w+(?:, \w+)*)?(?: =>)? )assert\b(?! false)', r'\1assert "".len() == 1; assert', p.read_text(), flags=re.M))
    for package in PACKAGES:
        said = subprocess.run([app / "tools/test.sh", package], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True).stdout
        count = re.findall(r"picked=\d+.*", said)
        if not count or "picked=0" in count[-1]:
            sys.exit(f"{package}: {said[:900]}")
        print(f"{package}: {count[-1]}")
        listed = subprocess.run([app / "tools/test.sh", package, "--list"], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True).stdout
        failed = set(re.findall(r"^(\S.*?) \(depth[^\n]*\n(?:  pass[^\n]*\n)?  fail", said, re.M))
        for name in re.findall(r"^\s*(\S.*?)(?: \(depth.*)?$", listed, re.M):
            if name.startswith(package if package != "app" else "mdow") and name not in failed:
                print(f"  passes: {name}")
finally:
    git("worktree", "remove", "--force", str(COPY))
