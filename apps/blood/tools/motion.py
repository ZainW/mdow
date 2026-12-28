#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy", "pillow"]
# ///
"""Play an interaction in the Rust app and the Blood app, and compare them frame by frame.

  uv run tools/motion.py --list
  uv run tools/motion.py sidebar-close menu-open --out ~/.cache/mdow-blood-parity/scratch/motion
  uv run tools/motion.py --all --jobs 4

Both draw with no screen on a clock of 60 frames a second. A frame shows what was done since the one
before it, with the first step of whatever that started: that's Rune's rule, in a window as here, and
app/snap.blood follows it. (Blood's window shows such a motion one frame later: parity/MOTION.md.)

For each interaction, in points and fractions, from the trigger on:
  rest     when the last pixel changes, in ms after the trigger (Rust / Blood)
  moved    the largest difference in an element's place or size at the same frame, less what differs at rest
  faded    the largest difference in an element's opacity
  pixels   the worst frame's mean difference over the part that changes (0..255, averaged over 4 pt), less that before or after, whichever is less
  resting  that difference at the end: letters and icons drawn otherwise, or a wrong end
  alone    frames in which one app shows an element that the other doesn't
A contact sheet per interaction has Rust above, Blood below, and their difference.
"""

import argparse
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys

import numpy as np
from PIL import Image, ImageDraw

sys.path.insert(0, str(Path(__file__).resolve().parent))
from motion_agent import REPLY  # noqa: E402
from motion_plays import PLAYS  # noqa: E402

CACHE = Path.home() / ".cache/mdow-blood-parity"
HERE = Path(__file__).resolve().parents[1]
DOCS = HERE / "parity/docs"
FPS = 60
BOX = 4


def environment(home):
    """Folders of each run's own, never the user's: one that saves its settings can't change the next."""
    shutil.rmtree(home, ignore_errors=True)
    home.mkdir(parents=True)
    return dict(os.environ, XDG_CONFIG_HOME=str(home / "config"), XDG_DATA_HOME=str(home / "data"),
                XDG_CACHE_HOME=str(home / "cache"), XDG_STATE_HOME=str(home / "state"))


def sandboxed(cmd, home):
    """The Rust app with no network, no real agent in reach, and motion_agent.py where it looks for Cursor's."""
    agent = home / ".local/bin/agent"
    agent.parent.mkdir(parents=True)
    shutil.copy(HERE / "tools/motion_agent.py", agent)
    box = ["bwrap", "--dev-bind", "/", "/", "--unshare-net", "--die-with-parent", "--setenv", "SHELL", "/bin/sh", "--setenv", "HOME", str(home)]
    for name in ("opencode", "claude", "codex", "cursor-agent", "agent"):
        for folder in ("/usr/bin", "/usr/local/bin", Path.home() / ".local/bin", Path.home() / ".opencode/bin"):
            real = Path(folder, name).resolve()
            if real.is_file():
                box += ["--ro-bind", "/dev/null", str(real)]
    return box + cmd


def first_said(trees, text):
    """The frame that first shows `text`: an agent answers by the real clock, so on another one each time."""
    for k, t in enumerate(trees):
        if any(text in (e.get("text") or e.get("label") or "") for e in t["elements"]):
            return k
    raise RuntimeError(f"“{text}” never showed")


def capture(binary, play, out, args, says=None):
    shutil.rmtree(out, ignore_errors=True)
    (out / "f").mkdir(parents=True)
    script = out / "script.json"
    # The Rust app hears from an agent in a capture too. Blood starts none there: its script has the words,
    # for the frame the Rust app showed them in.
    asks = play.get("agent") and says is None
    said = [dict(t=says - 0.5 / FPS, type="agent-says", text=REPLY)] if says is not None else []
    script.write_text(json.dumps(play["script"] + said))
    first = round(play["at"] * FPS) - 1
    n = round(play["for"] * FPS) + 2
    times = [(first + k) / FPS for k in range(n)]
    cmd = [binary, "--theme", play.get("theme", "light"), "--size", play.get("size", "1180x800"), "--scale", str(args.scale),
           "--script", script, "--out", out / "f", "--start", f"{times[0]:.6f}", "--frames", str(n),
           "--tree", out / "tree.json", "--tree-at", ",".join(f"{t:.6f}" for t in times), "--at", f"{times[-1]:.6f}"]
    if play.get("scene"):
        cmd += ["--scene", play["scene"]]
    if play.get("still"):
        cmd += ["--prefer", "reduce-motion"]
    cmd += play.get("docs", ["README.md"])
    env = environment(out / "home") | play.get("env", {})
    if asks:
        cmd = sandboxed(cmd, out / "home")
    got = subprocess.run([str(c) for c in cmd], capture_output=True, text=True, timeout=300, cwd=DOCS, env=env)
    if got.returncode:
        raise RuntimeError(f"{Path(binary).name}: {(got.stderr or got.stdout).strip()[-400:]}")
    shutil.rmtree(out / "home", ignore_errors=True)
    trees = [json.loads((out / f"tree.{k}.json").read_text()) for k in range(n)]
    frames = [out / "f" / f"frame_{k:04d}.png" for k in range(n)]
    if play.get("since"):
        text, secs = play["since"]
        k = max(first_said(trees, text) - 1, 0)
        n = round(secs * FPS) + 2
        if k + n > len(trees):
            raise RuntimeError(f"“{text}” came too late, at frame {k + 1}")
        return trees[k:k + n], frames[k:k + n], times[k + 1]
    return trees, frames, None


def pixels(paths, width):
    """Each frame averaged over squares of BOX points, where letters' edges no longer count."""
    out = []
    for p in paths:
        im = Image.open(p).convert("RGB")
        k = round(BOX * im.width / width)
        a = np.asarray(im, dtype=np.float32)
        h, w = a.shape[0] // k * k, a.shape[1] // k * k
        out.append(a[:h, :w].reshape(h // k, k, w // k, k, 3).mean(axis=(1, 3)))
    return np.stack(out)


def elements(trees, blood):
    """For each frame, what's drawn: {(role, label, text): [(identity, rect, opacity)]}."""
    known, out = {}, []
    for t in trees:
        frame = defaultdict(list)
        for e in t["elements"]:
            role, label, text = e["role"], e.get("label") or "", e.get("text") or ""
            path = e["path"]
            if blood:
                # One that has left is told only by its id; what it said is in the frames before.
                ident = path.rsplit("/", 1)[-1]
                if e.get("exiting"):
                    role, label, text = known.get(ident, ("", "", ""))
                else:
                    known[ident] = role, label, text
                seen = e["opacity"]
            else:
                seen = e["opacity"] * e.get("layerOpacity", 1)
            if not (label or text) or role == "group" and not label or e["rect"][2] <= 0 or e["rect"][3] <= 0:
                continue
            # A tab fades whole in one, and what's in it does in the other.
            if role == "tab" and blood:
                seen = min([seen] + [x["opacity"] for x in t["elements"] if x["role"] == "text" and x["path"].startswith(path + "/")])
            frame[role, label, text].append((path, e["rect"], seen, e.get("exiting") and role != "text"))
        out.append(frame)
    return out


def pairs(ours, theirs):
    """Matches those that say the same, nearest first: [(identity, Rust's, Blood's)]."""
    left, out = list(theirs), []
    near = sorted((float(np.abs(np.subtract(a[1], b[1])).sum()), i, j) for i, a in enumerate(ours) for j, b in enumerate(theirs))
    used, taken = set(), set()
    for _, i, j in near:
        if i not in used and j not in taken:
            used.add(i)
            taken.add(j)
            out.append((ours[i][0], ours[i], left[j]))
    return out


def inside(rect, size):
    return rect[0] < size[0] and rect[1] < size[1] and rect[0] + rect[2] > 0 and rect[1] + rect[3] > 0


def name_of(key):
    role, label, text = key
    return f"{role} “{(label or text)[:32]}”"


def start_alike(rust, blood, width):
    """Whether the last frame before the trigger is the same picture, but for how letters are drawn."""
    a, b = pixels([rust], width)[0], pixels([blood], width)[0]
    h, w = min(a.shape[0], b.shape[0]), min(a.shape[1], b.shape[1])
    return float((np.abs(a[:h, :w] - b[:h, :w]).max(axis=2) > 40).mean()) < 0.02


def compare(play, name, args):
    out = args.out / name
    size = [float(x) for x in play.get("size", "1180x800").split("x")]
    # Files load by the real clock, not by the frames': on a busy machine a picture can come too late to be clicked.
    for _ in range(4):
        r_trees, r_png, came = capture(args.rust, play, out / "rust", args)
        b_trees, b_png, _ = capture(args.binary, play, out / "blood", args, came)
        if start_alike(r_png[0], b_png[0], size[0]):
            break
    else:
        raise RuntimeError("the two apps don't start alike")
    a, b = elements(r_trees, False), elements(b_trees, True)
    n = len(a)
    ms = [round((k - 1) * 1000 / FPS) for k in range(n)]
    row = dict(name=name)

    def shows(e):
        return e[2] > 0.02 and inside(e[1], size)

    moved, faded, alone = [], [], defaultdict(list)
    for said in {k for f in a + b for k in f}:
        tracks = defaultdict(dict)
        # One that's there at all counts for the other's: a disabled button is fainter in one, and passes .02 later.
        counts = [[sum(e[2] > 0.005 and inside(e[1], size) for e in f.get(said, [])) for f in side] for side in (a, b)]
        # What's leaving can't be pressed any more: all there is to see of it is its words.
        live = [[sum(shows(e) and not e[3] for e in f.get(said, [])) for f in side] for side in (a, b)]
        for i in range(n):
            for who, x, y in pairs(a[i].get(said, []), b[i].get(said, [])):
                tracks[who][i] = x, y
        for track in tracks.values():
            # A document's own width is what the card shows of it in one, and what it's laid out for in the
            # other. The lists of tabs and rows paint nothing of their own.
            part = slice(0, 2 if said[0] in ("document", "tablist", "tree") else 4)
            d = {i: np.subtract(x[1], y[1])[part] for i, (x, y) in track.items()}
            # Of what each comes to: one draws a disabled button faint, and the other in a fainter colour.
            tops = [top if (top := max(e[side][2] for e in track.values())) > 0.05 else 1.0 for side in (0, 1)]
            o = {i: x[2] / tops[0] - y[2] / tops[1] for i, (x, y) in track.items()}
            still = max(track) if max(track) == n - 1 else min(track)
            for i, (x, y) in track.items():
                # What differs before it all begins is no motion.
                if i == 0:
                    continue
                if shows(x) and shows(y):
                    moved.append((float(np.abs(d[i] - d[still]).max()), ms[i], name_of(said)))
                if inside(x[1], size) or inside(y[1], size):
                    faded.append((abs(o[i] - o[still]), ms[i], name_of(said)))
        # Only what comes or goes in the course of it: what the two trees tell differently at rest isn't motion.
        off = counts[0][n - 1] - counts[1][n - 1]
        if not tracks:
            continue
        for i in range(1, n):
            by = max(live[0][i] - counts[1][i], 0) or -max(live[1][i] - counts[0][i], 0)
            if by != off and by:
                alone["Rust" if by > 0 else "Blood"].append((ms[i], name_of(said)))
    row["moved"] = max(moved, default=(0.0, 0, ""))
    row["faded"] = max(faded, default=(0.0, 0, ""))
    row["alone"] = {who: sorted(set(x))[:12] for who, x in alone.items()}
    row["alone_frames"] = len({t for x in alone.values() for t, _ in x})

    pa, pb = pixels(r_png, size[0]), pixels(b_png, size[0])
    h, w = min(pa.shape[1], pb.shape[1]), min(pa.shape[2], pb.shape[2])
    pa, pb = pa[:, :h, :w], pb[:, :h, :w]
    if play.get("crop"):
        x0, y0, x1, y1 = (round(v / BOX) for v in play["crop"])
        pa, pb = pa[:, y0:y1, x0:x1], pb[:, y0:y1, x0:x1]
    # From the frame before the trigger: what stays the same all along doesn't count.
    span = np.maximum(np.ptp(pa, axis=0), np.ptp(pb, axis=0)).max(axis=2)
    active = span > 1.5
    row["area"] = int(active.sum()) * BOX * BOX
    rests = []
    for side in (pa, pb):
        steps = np.abs(np.diff(side, axis=0)).max(axis=(1, 2, 3))
        last = np.nonzero(steps > 0.6)[0]
        rests.append(ms[int(last[-1]) + 1] if len(last) else 0)
    row["rest"] = rests
    if active.any():
        d = np.abs(pa - pb).mean(axis=3)[:, active].mean(axis=1)
        if play.get("without"):
            d[ms.index(play["without"][0])] = 0.0
        # The smaller of the two ends: one that comes to rest somewhere else mustn't hide behind that.
        base = min(float(d[0]), float(d[-1]))
        i = int(d[1:].argmax()) + 1
        row["pixels"] = (max(float(d[i]) - base, 0.0), ms[i])
        row["pixels_all"] = [round(float(x), 2) for x in d]
        row["still"] = round(float(d[-1]), 2)
        ys, xs = np.nonzero(active)
        box = [xs.min() * BOX, ys.min() * BOX, (xs.max() + 1) * BOX, (ys.max() + 1) * BOX]
        if play.get("crop"):
            box = [box[0] + play["crop"][0], box[1] + play["crop"][1], box[2] + play["crop"][0], box[3] + play["crop"][1]]
    else:
        row["pixels"], row["still"], box = (0.0, 0), 0.0, [0, 0, *size]
    sheet(out / "sheet.png", r_png, b_png, ms, [int(v) for v in box], max(max(rests), 50), size, args)
    (out / "row.json").write_text(json.dumps(row, indent=1, default=float))
    if not args.keep:
        for side in ("rust", "blood"):
            shutil.rmtree(out / side / "f")
    return row


def sheet(path, rust, blood, ms, box, rest, size, args):
    """About a dozen moments, closer together at the start where the most happens."""
    last = min(next((i for i, t in enumerate(ms) if t >= rest), len(ms) - 1) + 1, len(ms) - 1)
    count = min(args.columns, last + 1)
    picks = sorted({round((i / max(count - 1, 1)) ** 1.5 * last) for i in range(count)} | set(range(min(4, last + 1))))
    pad = 10
    x0, y0 = max(box[0] - pad, 0), max(box[1] - pad, 0)
    x1, y1 = min(box[2] + pad, size[0]), min(box[3] + pad, size[1])
    scale = min(236 / (x1 - x0), 260 / (y1 - y0), args.scale * 2.0)
    w, h = max(round((x1 - x0) * scale), 1), max(round((y1 - y0) * scale), 1)
    out = Image.new("RGB", (len(picks) * (w + 6) + 6, 3 * (h + 6) + 22), (40, 40, 40))
    draw = ImageDraw.Draw(out)
    for c, i in enumerate(picks):
        x = 6 + c * (w + 6)
        draw.text((x, 5), f"{ms[i]} ms", fill=(255, 255, 255))
        cells = []
        for p in (rust[i], blood[i]):
            im = Image.open(p).convert("RGB")
            k = im.width / size[0]
            cells.append(im.crop((int(x0 * k), int(y0 * k), int(x1 * k), int(y1 * k))).resize((w, h), Image.LANCZOS))
        d = np.abs(np.asarray(cells[0], np.int16) - np.asarray(cells[1], np.int16))
        cells.append(Image.fromarray(np.clip(d * 4, 0, 255).astype(np.uint8)))
        for j, im in enumerate(cells):
            out.paste(im, (x, 20 + j * (h + 6)))
    out.save(path)


def line(r):
    if "error" in r:
        return f"{r['name']:<26} failed: {r['error']}"
    m, f, p = r["moved"], r["faded"], r["pixels"]
    return (f"{r['name']:<26} rest {r['rest'][0]:>4}/{r['rest'][1]:<4} moved {m[0]:6.2f} @{m[1]:<4} faded {f[0]:.3f} @{f[1]:<4} "
            f"pixels {p[0]:5.2f} @{p[1]:<4} resting {r['still']:5.2f} alone {r['alone_frames']}")


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("names", nargs="*")
    p.add_argument("--all", action="store_true")
    p.add_argument("--list", action="store_true")
    p.add_argument("--binary", type=Path, default=HERE / "bin/mdow")
    p.add_argument("--rust", type=Path, default=CACHE / "rust-target/release/mdow")
    p.add_argument("--out", type=Path, default=CACHE / "scratch/motion/plays")
    p.add_argument("--jobs", type=int, default=2)
    p.add_argument("--scale", type=int, default=1)
    p.add_argument("--columns", type=int, default=8)
    p.add_argument("--keep", action="store_true", help="keep every frame")
    p.add_argument("--why", action="store_true", help="name the element behind each number")
    p.add_argument("--markdown", type=Path, help="write the results as a table")
    args = p.parse_args()
    args.out = args.out.expanduser().resolve()
    args.binary, args.rust = args.binary.expanduser().resolve(), args.rust.expanduser().resolve()
    if args.list:
        for name, play in PLAYS.items():
            print(f"{name:<26} {play['what']}")
        return 0
    names = list(PLAYS) if args.all else args.names
    unknown = [n for n in names if n not in PLAYS]
    if unknown or not names:
        p.error(f"unknown: {', '.join(unknown)}" if unknown else "name an interaction, or --all")

    def one(name):
        try:
            row = compare(PLAYS[name], name, args)
        except Exception as e:  # One that can't be drawn doesn't stop the rest.
            row = dict(name=name, error=f"{type(e).__name__}: {e}")
        print(line(row), flush=True)
        if args.why and "error" not in row:
            print(f"    moved: {row['moved'][2]}\n    faded: {row['faded'][2]}\n    pixels at rest {row['still']}, over {row['area']} pt²")
            if PLAYS[name].get("without"):
                print("    pixels not weighed at {} ms: {}".format(*PLAYS[name]["without"]))
            for who, seen in row["alone"].items():
                print(f"    only {who}: " + "; ".join(f"{t} ms {what}" for t, what in seen))
        return row

    with ThreadPoolExecutor(args.jobs) as pool:
        rows = list(pool.map(one, names))
    if args.markdown:
        out = ["| Interaction | Rest, Rust / Blood (ms) | Moved (pt) | Faded | Pixels | Resting | One app only (frames) |", "|---|---|---|---|---|---|---|"]
        for r in rows:
            if "error" in r:
                out.append(f"| `{r['name']}` | {r['error']} | | | | | |")
            else:
                out.append(f"| `{r['name']}` | {r['rest'][0]} / {r['rest'][1]} | {r['moved'][0]:.2f} | {r['faded'][0]:.3f} | {r['pixels'][0]:.2f} | {r['still']:.2f} | {r['alone_frames']} |")
        args.markdown.write_text("\n".join(out) + "\n")
    return 1 if any("error" in r for r in rows) else 0


if __name__ == "__main__":
    sys.exit(main())
