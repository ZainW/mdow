#!/usr/bin/env python3
"""Compares builds of Mdow on speed, for climbing: Rust's, the one to beat, and any others.

    python3 -I tools/bench.py launch [--cold]    from starting the program to its window on the screen
    python3 -I tools/bench.py act                 zoom, the sidebar, a theme, a search, a long document, a glide
    python3 -I tools/bench.py snap                a page drawn with no window
    python3 -I tools/bench.py build               clean, unchanged and one-line builds and checks of this folder

    --apps rust base=/path/to/mdow new=bin/mdow-release   builds to compare; `rust` and `blood` have paths of their own
    --rounds 15

The builds take turns, so whatever else the machine does falls on all of them. Milliseconds are the
median and the least of the rounds; `Minstr` is millions of instructions the program itself ran, all
threads, which the load hardly moves: trust it over a few milliseconds.
"""

import argparse
import ctypes
import json
import os
from pathlib import Path
import re
import shutil
import statistics
import struct
import subprocess
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
import measure

libc = ctypes.CDLL(None, use_errno=True)


def counter(pid):
    """Counts the instructions `pid` and all it starts run outside the kernel, from its exec on."""
    disabled, inherit, exclude_kernel, exclude_hv, enable_on_exec = 1, 1 << 1, 1 << 5, 1 << 6, 1 << 12
    attr = struct.pack("<IIQQQQQ", 0, 128, 1, 0, 0, 0, disabled | inherit | exclude_kernel | exclude_hv | enable_on_exec).ljust(128, b"\0")
    fd = libc.syscall(298, attr, pid, -1, -1, 8)
    return None if fd < 0 else fd


class Run:
    """A program started with a counter on it. Its errors go to a file, so it never waits for a reader."""

    def __init__(self, command, env, cwd, said):
        self.said = said
        r, w = os.pipe()
        self.pid = os.fork()
        if self.pid == 0:
            os.close(w)
            os.read(r, 1)
            os.chdir(cwd)
            out = os.open(said, os.O_WRONLY | os.O_CREAT | os.O_TRUNC)
            os.dup2(out, 1)
            os.dup2(out, 2)
            try:
                os.execve(command[0], [str(c) for c in command], {k: str(v) for k, v in env.items()})
            finally:
                os._exit(127)
        os.close(r)
        self.count = counter(self.pid)
        self.began = time.perf_counter()
        os.write(w, b"x")
        os.close(w)

    def minstr(self):
        return struct.unpack("<Q", os.read(self.count, 8))[0] / 1e6 if self.count is not None else float("nan")

    def wait(self):
        _, status, used = os.wait4(self.pid, 0)
        self.took = (time.perf_counter() - self.began) * 1000
        self.cpu = (used.ru_utime + used.ru_stime) * 1000
        self.ran = self.minstr()
        if self.count is not None:
            os.close(self.count)
        return os.waitstatus_to_exitcode(status)

    def stop(self):
        try:
            os.kill(self.pid, 15)
        except ProcessLookupError:
            pass
        self.wait()
        return Path(self.said).read_text(errors="replace")


class Windows:
    """When windows come on the screen, as the compositor says."""

    def __init__(self, sway):
        self.p = subprocess.Popen(["swaymsg", "-m", "-r", "-t", "subscribe", '["window"]'], env=sway.env, stdout=subprocess.PIPE, text=True)
        time.sleep(0.3)

    def new(self):
        while True:
            line = self.p.stdout.readline()
            if not line:
                raise SystemExit("sway ended")
            if json.loads(line).get("change") == "new":
                return time.perf_counter()


def table(rows, apps, first):
    """`rows`: name -> app -> numbers. The last columns are each build against the first."""
    width = max(len(n) for n in rows) + 2
    print(f"\n{first:<{width}}" + "".join(f"{a:>22}" for a in apps) + "".join(f"{a + '/' + apps[0]:>14}" for a in apps[1:]))
    for name, by in rows.items():
        cells, mids = "", {}
        for a in apps:
            v = [x for x in by.get(a, []) if x == x]
            if v:
                mids[a] = statistics.median(v)
                cells += f"{mids[a]:>12.1f} ({min(v):>7.1f})"
            else:
                cells += f"{'-':>22}"
        against = "".join(f"{mids[a] / mids[apps[0]]:>14.2f}" if a in mids and mids.get(apps[0]) else f"{'-':>14}" for a in apps[1:])
        print(f"{name:<{width}}{cells}{against}")
    print(f"median (least); load {os.getloadavg()[0]:.0f}")


def add(rows, name, app, value):
    rows.setdefault(name, {}).setdefault(app, []).append(value)


def launch(apps, rounds, cold):
    rows = {}
    with measure.Sway() as sway:
        windows, said = Windows(sway), sway.home / "said"
        cache = Path(sway.env["XDG_CACHE_HOME"])
        for i in range(-1, rounds):
            for app, path in apps.items():
                if cold:
                    shutil.rmtree(cache, ignore_errors=True)
                    cache.mkdir()
                run = Run([path, "README.md"], sway.env | {"MDOW_PERF": "1"}, measure.DOCS, said)
                shown = (windows.new() - run.began) * 1000
                time.sleep(0.7)
                ran, spent = run.minstr(), measure.cpu(run.pid)
                held = measure.memory(run.pid)
                text = run.stop()
                if i < 0:
                    continue  # Fills the disk's and the driver's caches.
                add(rows, "window on screen ms", app, shown)
                if m := re.search(r"MDOWDRAW ([\d.]+)", text):
                    add(rows, "first draw ms (its own clock)", app, float(m.group(1)))
                add(rows, "cpu ms", app, spent)
                add(rows, "Minstr", app, ran)
                add(rows, "memory MB (pss)", app, held["pss_mb"])
        windows.p.terminate()
    table(rows, list(apps), "cold launch" if cold else "launch")


def act(apps, rounds):
    long = measure.big()
    steps = f"wait;zoom=in;zoom=out;sidebar;sidebar;appearance=dark;appearance=light;open={long};zoom=in;zoom=out;find=gauge;wait;glide=12000,3;wait;wait;wait;wait"
    count = len(steps.split(";"))
    rows = {}
    with measure.Sway() as sway:
        said = sway.home / "said"
        for _ in range(rounds):
            for app, path in apps.items():
                run = Run([path, "README.md"], sway.env | {"MDOW_PERF": "1", "MDOW_ACTIONS": steps}, measure.DOCS, said)
                time.sleep(count - 4.5)
                a, b = run.minstr(), measure.cpu(run.pid)
                time.sleep(2)
                a, b = run.minstr() - a, measure.cpu(run.pid) - b
                time.sleep(2.5)
                held = measure.memory(run.pid)
                text = run.stop()
                seen = {}
                for m in re.finditer(r"MDOWPERF (.+?) on screen ([\d.]+)ms", text):
                    seen[m.group(1)] = seen.get(m.group(1), 0) + 1
                    n = seen[m.group(1)]
                    add(rows, f"{m.group(1)}{'' if n == 1 else f' #{n}'} ms", app, float(m.group(2)))
                add(rows, "glide cpu ms/s", app, b / 2)
                add(rows, "glide Minstr/s", app, a / 2)
                if m := re.search(r"MDOWBENCH .*p50=([\d.]+) p95=([\d.]+) p99=([\d.]+) max=([\d.]+)", text):
                    for k, v in zip(("p50", "p95", "p99", "max"), m.groups()):
                        add(rows, f"glide frame {k} ms", app, float(v))
                add(rows, "memory MB, long document", app, held["pss_mb"])
    table(rows, list(apps), "actions")


def snap(apps, rounds):
    rows = {}
    with measure.Sway() as sway:
        for name, args in (("README", ["README.md"]), ("settings", ["--scene", "settings", "README.md"]), ("companion", ["--scene", "companion-demo", "README.md"]), ("long", [measure.big()])):
            for i in range(-1, rounds):
                for app, path in apps.items():
                    run = Run([path, "--snap", sway.home / "x.png", "--settle", *args], sway.env, measure.DOCS, sway.home / "said")
                    if run.wait() != 0:
                        raise SystemExit(f"{app} {name}: {(sway.home / 'said').read_text()[-400:]}")
                    if i >= 0:
                        add(rows, f"{name} ms", app, run.took)
                        add(rows, f"{name} Minstr", app, run.ran)
    table(rows, list(apps), "capture")


def build(rounds):
    store = measure.CACHE / f"scratch/bench-store-{os.getpid()}"
    edit = measure.Edited(measure.HERE / "app/sidebar.blood", "see its outline", "see its headings")
    rows, blood = {}, shutil.which("blood")
    try:
        for name, verb in (("check", ["check", "mdow"]), ("dev", ["build", "mdow.main", "--dev", "-o", "bin/measure"]), ("release", ["build", "mdow.main", "--release", "-o", "bin/measure"])):
            command = [blood, "--db", store, *verb]
            for _ in range(rounds):
                shutil.rmtree(store, ignore_errors=True)
                for kind in ("clean", "unchanged", "one line"):
                    def go():
                        run = Run(command, os.environ, measure.HERE, measure.CACHE / "scratch/bench-said")
                        if run.wait() != 0:
                            raise SystemExit(Path(run.said).read_text()[-800:])
                        add(rows, f"{name}, {kind} s", "blood", run.took / 1000)
                        add(rows, f"{name}, {kind} cpu s", "blood", run.cpu / 1000)
                        add(rows, f"{name}, {kind} Ginstr", "blood", run.ran / 1000)
                    if kind == "one line":
                        with edit:
                            go()
                    else:
                        go()
    finally:
        shutil.rmtree(store, ignore_errors=True)
    table(rows, ["blood"], "build")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("what", choices=["launch", "act", "snap", "build"])
    p.add_argument("--apps", nargs="+", default=["rust", "blood"])
    p.add_argument("--rounds", type=int)
    p.add_argument("--cold", action="store_true")
    o = p.parse_args()
    apps = {}
    for a in o.apps:
        name, _, path = a.partition("=")
        apps[name] = Path(path).resolve() if path else measure.APPS[name]
        if not apps[name].exists():
            sys.exit(f"{apps[name]} isn't built")
    if o.what == "launch":
        launch(apps, o.rounds or 15, o.cold)
    elif o.what == "act":
        act(apps, o.rounds or 3)
    elif o.what == "snap":
        snap(apps, o.rounds or 5)
    else:
        build(o.rounds or 1)
