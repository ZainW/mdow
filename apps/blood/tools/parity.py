#!/usr/bin/env python3
"""Compare Blood captures to Rune. Run with python3 -I tools/parity.py reader."""

import argparse
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor
import json
from math import ceil, dist
import os
from pathlib import Path
import shutil
from statistics import median
import subprocess
import sys


CACHE = Path.home() / ".cache/mdow-blood-parity"
HERE = Path(__file__).resolve().parents[1]
BINARY = HERE / "bin/mdow"
DOCS = HERE / "parity/docs"
MAGICK = shutil.which("magick") or shutil.which("convert")


def scenes():
    """parity/scenes.txt: each name's document and flags, as tools/refs.sh reads them."""
    out = {}
    for line in (HERE / "parity/scenes.txt").read_text().splitlines():
        if line and not line.startswith("#"):
            name, doc, flags = line.split("|")
            out[name] = doc, flags.split()
    return out


def command(scene):
    doc, flags = scenes()[scene]
    if "--script" in flags:
        i = flags.index("--script") + 1
        by = flags[i].removeprefix("scroll-")
        flags[i] = CACHE / f"scroll-{by}.json"
        flags += ["--at", f"{2 + int(by) / 3000:g}"]
    return [*flags, "--settle", *([doc] if doc else [])]


def environment():
    """The app's own folders, never the user's."""
    home = CACHE / "home"
    return dict(os.environ, XDG_CONFIG_HOME=str(home / "config"), XDG_DATA_HOME=str(home / "data"),
                XDG_CACHE_HOME=str(home / "cache"), LD_LIBRARY_PATH=str(HERE / "bin/lib"))


def counts(ref, got):
    a, b = Counter(ref), Counter(got)
    total = a.total() + b.total()
    return dict(missing=sorted((a - b).elements()), extra=sorted((b - a).elements()),
                similarity=2 * (a & b).total() / total if total else 1)


def words(nodes):
    return (word for n in nodes for word in (n.get("text") or "").split())


def roles(nodes):
    return ((n["role"], n.get("label") or "") for n in nodes)


def pieces(nodes):
    by_key = defaultdict(list)
    for n in nodes:
        role, label, text = n["role"], n.get("label") or "", n.get("text") or ""
        if text or label or n.get("focusable") or role in {"button", "checkbox", "switch", "textbox", "tab", "radio", "link"}:
            by_key[role, label, text].append(n)
    return by_key


def geometry(ref, got):
    a, b = pieces(ref), pieces(got)
    matches = []
    for key in a.keys() & b.keys():
        # Repeated strings (e.g. line numbers) pair in visual reading order.
        def order(n):
            x, y, w, h = n["rect"]
            return y, x, w, h, n["path"]
        for left, right in zip(sorted(a[key], key=order), sorted(b[key], key=order)):
            matches.append(dict(key=key, ref=left["path"], got=right["path"],
                                rect=left["rect"], actual=right["rect"],
                                distance=dist(left["rect"], right["rect"])))
    matches.sort(key=lambda m: (-m["distance"], m["ref"], m["got"]))
    ds = [m["distance"] for m in reversed(matches)]
    return dict(matched=len(ds), median=median(ds) if ds else None,
                p95=ds[ceil(.95 * len(ds)) - 1] if ds else None, worst=matches[:10])


def pixels(ref, got, path, threshold):
    """Mean absolute channel difference (0..255); fraction with any RGB channel > threshold."""
    if not MAGICK:
        return None
    def convert(*args):
        return subprocess.check_output([MAGICK, *args], stderr=subprocess.PIPE,
                                       env=dict(os.environ, MAGICK_THREAD_LIMIT="1"))
    dims = convert(ref, got, "-format", "%wx%h\n", "info:").splitlines()
    if len(dims) != 2 or dims[0] != dims[1]:
        raise ValueError(f"image dimensions differ: {dims}")
    # Work on the same unamplified difference for both the statistics and the triptych.
    stats = convert(ref, got, "-alpha", "off", "-compose", "difference", "-composite",
                    "-write", "mpr:diff", "-precision", "16", "-format", "%[fx:mean*255]\n",
                    "-write", "info:", "-channel", "RGB", "-separate", "+channel",
                    "-evaluate-sequence", "max", "-threshold", f"{threshold * 100 / 255}%",
                    "-format", "%[fx:mean]\n", "-write", "info:", "+delete",
                    ref, got, "mpr:diff", "+append", path)
    mean, share = map(float, stats.split())
    return dict(mean=mean, off=share, threshold=threshold)


def compare(args, scene, theme):
    row = dict(theme=theme, scene=scene)
    root = args.ref / theme
    out = args.out / theme
    out.mkdir(parents=True, exist_ok=True)
    tree, png = out / f"{scene}.json", out / f"{scene}.png"
    triptych = out / f"{scene}.diff.png"
    try:
        for path in (tree, png, triptych):
            path.unlink(missing_ok=True)
        ref = json.loads((root / tree.name).read_bytes())
        w, h = ref["viewport"]
        cmd = [args.binary, *command(args.draw_as or scene), "--theme", theme, "--scale", f"{ref['scale']:g}",
               "--tree", tree, "--snap", png]
        if "--size" not in cmd:
            cmd.extend(["--size", f"{w:g}x{h:g}"])
        result = subprocess.run(cmd, capture_output=True, timeout=120, cwd=DOCS, env=environment())
        if result.returncode == 3:
            return dict(row, status="unported", score=0)
        result.check_returncode()
        a, b = ref["elements"], json.loads(tree.read_bytes())["elements"]
        row["words"] = counts(words(a), words(b))
        row["roles"] = counts(roles(a), roles(b))
        rects = row["rects"] = geometry(a, b)
        rgb = row["pixels"] = pixels(root / png.name, png, triptych, args.threshold)
        scores = [row[k]["similarity"] for k in ("words", "roles")]
        if rects["matched"]:
            scores.append(1 - min(1, rects["p95"] / 100))
        elif pieces(a) or pieces(b):
            scores.append(0)
        if rgb:
            scores.extend([1 - rgb["off"], 1 - rgb["mean"] / 255])
        return dict(row, status="ok", score=100 * min(scores))
    except (OSError, ValueError, KeyError, subprocess.SubprocessError) as exc:
        details = (getattr(exc, "stderr", None) or b"").decode(errors="replace")
        return dict(row, status="error", error=f"{exc} {details[-1000:]}", score=0)


def report(row):
    prefix = f"{row['theme']:5} {row['scene']:32}"
    if row["status"] != "ok":
        print(prefix, row["status"], row.get("error", ""), flush=True)
        return
    def delta(k):
        return f"-{len(row[k]['missing'])}/+{len(row[k]['extra'])}"
    def number(n):
        return f"{n:.2f}" if n is not None else "-"
    r, p = row["rects"], row["pixels"]
    image = f"{p['mean']:7.3f} {p['off']:8.3%}" if p else "      -        -"
    print(f"{prefix} {delta('words'):>11} {delta('roles'):>11} "
          f"{r['matched']:6} {number(r['median']):>7} {number(r['p95']):>7} {image} {row['score']:6.2f}", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__, epilog=(
        "Score (0–100) is the lowest of word and role/label multiset F1, "
        "100 minus p95 rect distance in points, pixel agreement, and normalized RGB similarity. "
        "Without ImageMagick only trees are scored. Unported scenes score 0."))
    parser.add_argument("scenes", nargs="*")
    parser.add_argument("--all", action="store_true", help="all scenes with reference captures")
    parser.add_argument("--binary", type=Path, default=BINARY)
    parser.add_argument("--ref", type=Path, default=CACHE / "ref")
    parser.add_argument("--out", type=Path, default=CACHE / "out")
    parser.add_argument("--theme", choices=["light", "dark"])
    parser.add_argument("--jobs", type=int, default=1)
    parser.add_argument("--threshold", type=int, default=8)
    parser.add_argument("--fail-under", type=float, default=0, help="require this score for every capture")
    parser.add_argument("--draw-as", help="negative control: render another scene against the named reference")
    args = parser.parse_args()
    if args.jobs < 1 or not 0 <= args.threshold <= 255 or not 0 <= args.fail_under <= 100:
        parser.error("expected jobs >= 1, threshold 0..255 and fail-under 0..100")
    if args.ref.resolve() == args.out.resolve():
        parser.error("reference and output directories must differ")
    themes = [args.theme] if args.theme else ["light", "dark"]
    known = scenes()
    names = list(known) if args.all else args.scenes
    if not names or any(n not in known for n in names):
        parser.error("give scene names from parity/scenes.txt, or --all")
    if not MAGICK:
        print("ImageMagick unavailable; skipping pixel scores and triptychs", file=sys.stderr)
    print(f"{'theme scene':38}       words       roles  pairs  median     p95    mean      off  score")
    with ThreadPoolExecutor(args.jobs) as pool:
        work = [pool.submit(compare, args, s, t) for s in names for t in themes]
        rows = []
        for task in work:
            rows.append(task.result())
            report(rows[-1])
    summary = args.out / "summary.json"
    summary.write_text(json.dumps(rows, ensure_ascii=False, indent=2) + "\n")
    print(summary)
    return int(any(r["status"] == "error" or r["score"] < args.fail_under for r in rows))


if __name__ == "__main__":
    sys.exit(main())
