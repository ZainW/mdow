#!/usr/bin/env python3
"""Compare the reader's gallery with Rust's pictures of the same documents.

    python3 -I reader/tools/parity.py GALLERY [SCENE ...]

from apps/blood, after tools/refs.sh. Each document pane in a reference is drawn again at its size
with its top row where Rust has it, and scored: how far each text stands from Rust's, and how many
pixels differ. Leaves each pair and its difference in ~/.cache/mdow-blood-parity/reader/."""

import json
from pathlib import Path
import re
import shutil
from statistics import median
import subprocess
import sys

CACHE = Path.home() / ".cache/mdow-blood-parity"
OUT = CACHE / "reader"
HERE = Path(__file__).resolve().parents[2]
MAGICK = shutil.which("magick")
SCENES = ["reader", "reader-narrow", "dark-memo", "split", "no-sidebar", "page-1", "page-2", "page-3", "page-4", "page-5"]
# The scripts that scroll leave the pointer here, in the window.
POINTER = (700, 500)
# Not the document's: the card's rounded corners and edge, and the scroll bar's strip.
EDGE = 14


def scenes():
    lines = (HERE / "parity/scenes.txt").read_text().splitlines()
    return {n: (d, f) for n, d, f in (l.split("|") for l in lines if l and l[0] != "#")}


def clean(text):
    return re.sub(r"\s+", " ", text).strip()


def texts(elements, rects):
    out = []
    for e in elements:
        words = clean(e.get("text") or "")
        # Rust lists a paragraph's links again as parts of it, and labels that aren't showing.
        if words and e["role"] not in ("link", "button") and words not in ("Copy", "Copied", *"•◦▪"):
            out.append((words, rects(e)))
    return out


def run(gallery, name, theme):
    doc, flags = scenes()[name]
    ref = json.loads((CACHE / f"ref/{theme}/{name}.json").read_text())["elements"]
    panes = [e for e in ref if re.fullmatch(r"scroll-\d+", e.get("key") or "")]
    for pane in panes:
        px, py, w, h = pane["rect"]
        number = pane["key"][7:]
        rows = [(int(m[1]), e["rect"]) for e in ref if (m := re.fullmatch(rf"p{number}r(\d+)", e.get("key") or ""))]
        # The row at the top of the pane: Rust also builds rows above it.
        first, at = [r for r in rows if r[1][1] <= py][-1]
        stem = OUT / f"{theme}-{name}{'-' + number if len(panes) > 1 else ''}"
        cmd = [gallery, HERE / "parity/docs" / doc, f"{stem}.png", f"{stem}.json", f"{w:g}", f"{h:g}", theme, str(first), f"{at[1] - py:g}"]
        if "--script" in flags:
            cmd += [f"{POINTER[0] - px:g}", f"{POINTER[1] - py:g}"]
        subprocess.run(cmd, check=True, cwd=HERE, timeout=120)
        tree = json.loads(Path(f"{stem}.json").read_text())
        got = tree["elements"]
        # A guess a little short of a row's height is fine: Rust's own test allows this much.
        guesses = [f"{g - h:.0f} of {h:.0f}" for h, g in tree["rows"] if not -0.2 * h - 4 < g - h < 4]
        inside = [e for e in ref if f"rows-{number}/" in e["path"]]
        a = texts(inside, lambda e: (e["rect"][0] - px, e["rect"][1] - py, e["rect"][3]))
        b = texts(got, lambda e: (e["rect"][0], e["rect"][1], e["rect"][3]))
        off, lost = [], []
        spare = list(b)
        for words, (x, y, tall) in a:
            if y > h or y + tall < 0:
                continue
            near = [t for t in spare if t[0] == words]
            if not near:
                lost.append(words[:40])
                continue
            best = min(near, key=lambda t: abs(t[1][1] - y) + abs(t[1][0] - x))
            spare.remove(best)
            off.append((abs(best[1][1] - y), words[:40]))
        crop = f"{round(2 * (w - 2 * EDGE))}x{round(2 * (h - 2 * EDGE))}"
        mine = f"{stem}.png[{crop}+{2 * EDGE}+{2 * EDGE}]"
        theirs = f"{CACHE}/ref/{theme}/{name}.png[{crop}+{round(2 * (px + EDGE))}+{round(2 * (py + EDGE))}]"
        stats = subprocess.check_output(
            [MAGICK, theirs, mine, "-alpha", "off", "-compose", "difference", "-composite", "-write", "mpr:d",
             "-format", "%[fx:mean*255] ", "-write", "info:", "-separate", "-evaluate-sequence", "max", "-threshold", "10%",
             "-format", "%[fx:mean*100]", "-write", "info:", "+delete", theirs, mine, "mpr:d", "+append", "-resize", "50%",
             f"{stem}.both.png"]).decode().split()
        worst = max(off, default=(0, ""))
        ys = [o[0] for o in off]
        print(f"{stem.name:22} texts {len(off):3} matched {len(lost):2} missing   down: median {median(ys) if ys else 0:.2f} worst {worst[0]:.2f}"
              f"   pixels off {float(stats[1]):.2f}%   mean {float(stats[0]):.2f}   {lost[:4] if lost else ''}{'   guessed badly: ' + ', '.join(guesses) if guesses else ''}")


OUT.mkdir(parents=True, exist_ok=True)
for scene in sys.argv[2:] or SCENES:
    for theme in ("light", "dark"):
        run(sys.argv[1], scene, theme)
