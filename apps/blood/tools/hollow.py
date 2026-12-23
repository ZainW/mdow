#!/usr/bin/env python3
"""Lists tests that can pass without checking anything, to be read by a person:

    python3 -I tools/hollow.py [FILE …]

- no `assert`, no `?` and no call to a helper whose body asserts
- a `return` before the first assertion, or every assertion inside an `if`, a `for` or a `match` arm
"""
from pathlib import Path
import re
import sys

HERE = Path(__file__).resolve().parents[1]
SKIP = {"pkg", ".blood", "bin"}


def skip(text, i):
    """Past the string that opens at `i`, `${…}` and the strings in it included."""
    raw = text[i - 1] == "#" if i else False
    j = i + 1
    while j < len(text):
        c = text[j]
        if c == "\\":
            j += 2
        elif c == '"' and (not raw or text[j + 1:j + 2] == "#"):
            return j + 1
        elif c == "$" and text[j + 1:j + 2] == "$":
            j += 2
        elif c == "$" and text[j + 1:j + 2] == "{":
            depth, j = 1, j + 2
            while j < len(text) and depth:
                if text[j] == '"':
                    j = skip(text, j)
                    continue
                depth += {"{": 1, "}": -1}.get(text[j], 0)
                j += 1
        else:
            j += 1
    return j


def body(text, at):
    """From the `{` at or after `at` to its match, strings, characters and comments left out of the count."""
    i = text.find("{", at)
    if i < 0:
        return ""
    depth, j = 0, i
    while j < len(text):
        c = text[j]
        if c == '"':
            j = skip(text, j)
            continue
        if c == "'" and (m := re.match(r"'(\\.[^']*|[^'\\])'", text[j:j + 14])):
            j += m.end()
            continue
        if text.startswith("//", j):
            j = text.find("\n", j)
            if j < 0:
                break
        elif c == "{":
            depth += 1
        elif c == "}":
            depth -= 1
            if depth == 0:
                return text[i + 1:j]
        j += 1
    return text[i + 1:]


def sure(block, helpers):
    """Whether an assertion in `block` always runs."""
    depth, guards = 0, []
    for line in block.splitlines():
        s = line.strip()
        if s.startswith("//"):
            continue
        closes = len(s) - len(s.lstrip("}"))
        for _ in range(closes):
            depth -= 1
            while guards and guards[-1] >= depth:
                guards.pop()
        if not guards:
            if re.match(r"(let .* = )?assert\b", s) or re.search(r"else \{ (fail|panic|unreachable|assert)", s):
                return True
            if any(re.search(rf"\b{re.escape(h)}\(", s) for h in helpers):
                return True
        if not guards and re.match(r"(if .*)?\breturn\b", s):
            return False
        rest = s[closes:]
        plain = re.sub(r'"(\\.|[^"\\])*"', "", rest)
        if re.match(r"(\} )?(else )?(if|for|while|match)\b", rest) and plain.count("{") > plain.count("}"):
            guards.append(depth)
        depth += plain.count("{") - plain.count("}")
    return False


files = [Path(a) for a in sys.argv[1:]] or [p for p in HERE.rglob("*.blood") if p.relative_to(HERE).parts[0] not in SKIP]
helpers = set()
for p in files:
    text = p.read_text()
    for m in re.finditer(r"^\s*(?:pub |priv )?fn ([\w.]+)", text, re.M):
        try:
            if re.search(r"\bassert\b", body(text, m.end())):
                helpers.add(m.group(1).split(".")[-1])
        except ValueError:
            pass
found = total = 0
for p in files:
    text = p.read_text()
    for m in re.finditer(r'^test "([^"]+)"', text, re.M):
        total += 1
        if not sure(body(text, m.end()), helpers):
            found += 1
            print(f"{p.relative_to(HERE)}:{text.count(chr(10), 0, m.start()) + 1}: {m.group(1)}")
print(f"{found} of {total} to read")
