#!/usr/bin/env python3
"""Compare Blood captures to Rune. Run with python3 -I tools/parity.py reader."""

import argparse
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor
import json
from math import ceil, dist
import os
from pathlib import Path
import re
import shutil
from statistics import median
import subprocess
import sys
import tempfile


CACHE = Path.home() / ".cache/mdow-blood-parity"
HERE = Path(__file__).resolve().parents[1]
BINARY = HERE / "bin/mdow"
DOCS = HERE / "parity/docs"
MAGICK = shutil.which("magick") or shutil.which("convert")


def scenes():
    """parity/scenes.txt: each name's document, environment and flags."""
    out = {}
    for line in (HERE / "parity/scenes.txt").read_text().splitlines():
        if line and not line.startswith("#"):
            name, doc, flags = line.split("|")
            flags = flags.split()
            env = dict(f.split("=", 1) for f in flags if re.match("[A-Z_]+=", f))
            out[name] = doc, env, [f for f in flags if not re.match("[A-Z_]+=|only=", f)]
    return out


def shows(name, theme):
    """Whether a scene is worth drawing in light or in dark: `only=dark` in its flags says it isn't in both."""
    line = next(l for l in (HERE / "parity/scenes.txt").read_text().splitlines() if l.startswith(name + "|"))
    only = re.search(r"\bonly=(\w+)", line)
    return not only or only[1] == theme


def script(name, folder):
    """A script's path, and when what it does is over."""
    if by := re.fullmatch(r"scroll-(\d+)", name):
        # In steps, as a hand would: one jump stops at the height the list has guessed so far.
        steps = ceil(int(by[1]) / 300)
        events = [dict(t=round(0.2 + i * 0.1, 2), type="wheel", x=700, y=500, dx=0, dy=-300) for i in range(steps)]
        path = folder / f"{name}.json"
        path.write_text(json.dumps(events))
        return path, 2 + int(by[1]) / 3000
    if by := re.fullmatch(r"theme-(.+)", name):
        # Rune starts from its defaults with no window, so a theme is picked as a person would pick it.
        words = by[1].replace("-", " ")
        path = folder / f"{name}.json"
        path.write_text(json.dumps([dict(t=0.3, type="type", text=words, every=0.02), dict(t=1.5, type="key", name="Enter")]))
        return path, 4
    path = HERE / f"parity/scripts/{name}.json"
    events = json.loads(path.read_text())
    # A bar scroll is captured while its 750 ms hold still holds it at full opacity.
    return path, max(e.get("t", 0) for e in events) + (0.35 if name.startswith("bar-") else 2)


def draw(binary, scene, theme, scale, png, tree, size=None, more=()):
    """Draws a scene with either app, from settings nobody has used before."""
    doc, env, flags = scenes()[scene]
    with tempfile.TemporaryDirectory(prefix="mdow-parity-") as home:
        home = Path(home)
        if "--script" in flags:
            i = flags.index("--script") + 1
            flags[i], at = script(flags[i], home)
            flags += ["--at", f"{at:g}"]
        if size and "--size" not in flags:
            flags += ["--size", size]
        env = dict(os.environ, **env)
        for kind in ("config", "data", "cache"):
            (home / kind).mkdir()
            env[f"XDG_{kind.upper()}_HOME"] = str(home / kind)
        return subprocess.run([binary, "--snap", png, "--tree", tree, "--theme", theme, "--scale", f"{scale:g}",
                               "--settle", *more, *flags, *([doc] if doc else [])],
                              capture_output=True, timeout=120, cwd=DOCS, env=env)


def reference(args, scene, theme):
    """Draws a scene with the Rust app until two pictures and their trees are the same."""
    out = args.ref / theme
    out.mkdir(parents=True, exist_ok=True)
    png, tree = out / f"{scene}.png", out / f"{scene}.json"
    # On a virtual clock a script outruns the pictures it scrolls to: with their turn to arrive missed,
    # they're absent from about half of the draws, so two could agree on it.
    paced = ["--realtime"] if {"--script", "--at"} & set(scenes()[scene][2]) else []
    seen = {}
    try:
        for attempt in range(1, args.tries + 1):
            result = draw(args.rust, scene, theme, args.scale, png, tree, more=paced)
            result.check_returncode()
            drawn = json.loads(tree.read_bytes())
            # How long the app waited is in the tree, and never the same twice.
            settled = drawn.pop("settle", {}).get("ready", True)
            # A Notion page's copy is in a folder named after the process.
            got = png.read_bytes(), re.sub(r"mdow-notion-\d+", "mdow-notion", json.dumps(drawn))
            if settled and got in seen:
                return f"{theme:5} {scene:32} the same in draws {seen[got]} and {attempt}", True
            seen[got] = attempt
    except (OSError, subprocess.SubprocessError) as exc:
        said = (getattr(exc, "stderr", None) or b"").decode(errors="replace").strip()
        png.unlink(missing_ok=True)
        tree.unlink(missing_ok=True)
        return f"{theme:5} {scene:32} failed: {exc} {said[-500:]}", False
    # A reference that never settles would be scored as if it had.
    png.unlink(missing_ok=True)
    tree.unlink(missing_ok=True)
    return f"{theme:5} {scene:32} no two of {args.tries} draws are the same", False


def counts(ref, got):
    a, b = Counter(ref), Counter(got)
    total = a.total() + b.total()
    return dict(missing=sorted((a - b).elements()), extra=sorted((b - a).elements()),
                similarity=2 * (a & b).total() / total if total else 1)


def in_view(nodes, viewport):
    """The nodes with any of themselves in the window: the apps keep different numbers of rows ready beyond it."""
    w, h = viewport
    return [n for n in nodes if n["rect"][0] < w and n["rect"][1] < h
            and n["rect"][0] + n["rect"][2] > 0 and n["rect"][1] + n["rect"][3] > 0]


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
        result = draw(args.binary, args.draw_as or scene, theme, ref["scale"], png, tree, f"{w:g}x{h:g}")
        if result.returncode == 3:
            return dict(row, status="unported", score=0)
        result.check_returncode()
        a, b = ref["elements"], json.loads(tree.read_bytes())["elements"]
        row["words"] = counts(words(a), words(b))
        row["roles"] = counts(roles(a), roles(b))
        row["seen"] = counts(words(in_view(a, (w, h))), words(in_view(b, (w, h))))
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
    print(f"{prefix} {delta('words'):>11} {delta('seen'):>8} {delta('roles'):>11} "
          f"{r['matched']:6} {number(r['median']):>7} {number(r['p95']):>7} {image} {row['score']:6.2f}", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__, epilog=(
        "Score (0–100) is the lowest of word and role/label multiset F1, "
        "100 minus p95 rect distance in points, pixel agreement, and normalized RGB similarity. "
        "Without ImageMagick only trees are scored. Unported scenes score 0."))
    parser.add_argument("scenes", nargs="*")
    parser.add_argument("--all", action="store_true", help="every scene in parity/scenes.txt")
    parser.add_argument("--binary", type=Path, default=BINARY)
    parser.add_argument("--ref", type=Path, default=CACHE / "ref")
    parser.add_argument("--out", type=Path, default=CACHE / "out")
    parser.add_argument("--theme", choices=["light", "dark"])
    parser.add_argument("--jobs", type=int, default=1)
    parser.add_argument("--threshold", type=int, default=8)
    parser.add_argument("--fail-under", type=float, default=0, help="require this score for every capture")
    parser.add_argument("--draw-as", help="negative control: render another scene against the named reference")
    parser.add_argument("--draw-refs", action="store_true", help="draw the references with the Rust app into --ref (tools/refs.sh)")
    parser.add_argument("--rust", type=Path, default=Path(os.environ.get("MDOW_RUST", CACHE / "rust-target/release/mdow")))
    parser.add_argument("--scale", type=float, default=2, help="pixels per point of the references drawn")
    parser.add_argument("--tries", type=int, default=6, help="draws of a reference before it's called unstable")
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
    args.ref, args.out = args.ref.resolve(), args.out.resolve()
    if args.draw_refs:
        with ThreadPoolExecutor(args.jobs) as pool:
            drawn = list(pool.map(lambda c: reference(args, *c), [(s, t) for s in names for t in themes if shows(s, t)]))
        print("\n".join(said for said, _ in drawn))
        return int(not all(ok for _, ok in drawn))
    if not MAGICK:
        print("ImageMagick unavailable; skipping pixel scores and triptychs", file=sys.stderr)
    print(f"{'theme scene':38}       words  in view       roles  pairs  median     p95    mean      off  score")
    with ThreadPoolExecutor(args.jobs) as pool:
        work = [pool.submit(compare, args, s, t) for s in names for t in themes if shows(s, t)]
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
