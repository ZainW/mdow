#!/usr/bin/env python3
"""Runs the Rust and the Blood Mdow through the same steps and writes what each took.

    python3 -I tools/measure.py run    startup, memory, idle and scrolling, in a private headless sway
    python3 -I tools/measure.py build  clean and incremental builds, checks and tests (slow)
    python3 -I tools/measure.py size   binaries, what they load, dependencies and lines of code

Each adds to ~/.cache/mdow-blood-parity/measure.json. The machine should be quiet: the load is
written beside every number.
"""

import fcntl
import json
import os
from pathlib import Path
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time

HERE = Path(__file__).resolve().parents[1]
RUST = HERE.parent / "rune"
CACHE = Path.home() / ".cache/mdow-blood-parity"
DOCS = HERE / "parity/docs"
OUT = CACHE / "measure.json"
TARGET = CACHE / "rust-target"
ROUNDS = 20
APPS = {"rust": TARGET / "release/mdow", "blood": HERE / "bin/mdow-release"}


def note(section, values):
    kept = json.loads(OUT.read_text()) if OUT.exists() else {}
    kept[section] = values | {"load": round(os.getloadavg()[0], 1)}
    OUT.write_text(json.dumps(kept, indent=1))
    print(json.dumps({section: kept[section]}, indent=1))


def middle(values):
    values = sorted(values)
    return {"median": round(statistics.median(values), 2), "least": round(values[0], 2), "most": round(values[-1], 2), "runs": len(values)}


# Running


class Sway:
    """A compositor of its own, which nothing on the desktop shows."""

    def __enter__(self):
        self.home = Path(tempfile.mkdtemp(prefix="mdow-measure."))
        env = {k: v for k, v in os.environ.items() if k not in ("WAYLAND_DISPLAY", "DISPLAY", "SWAYSOCK", "HYPRLAND_INSTANCE_SIGNATURE", "DBUS_SESSION_BUS_ADDRESS")}
        for name in ("RUNTIME_DIR", "CONFIG_HOME", "DATA_HOME", "CACHE_HOME", "STATE_HOME"):
            folder = self.home / name.lower()
            folder.mkdir(mode=0o700)
            env[f"XDG_{name}"] = str(folder)
        (self.home / "cfg").write_text("output HEADLESS-1 resolution 2360x1600 scale 2\ndefault_border none\n")
        self.env = env
        self.sway = subprocess.Popen(["sway", "-c", self.home / "cfg"], env=env | {"WLR_BACKENDS": "headless", "WLR_LIBINPUT_NO_DEVICES": "1"}, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        run = self.home / "runtime_dir"
        for _ in range(100):
            if (run / "wayland-1").exists() and list(run.glob("sway-ipc.*")):
                break
            time.sleep(0.05)
        env["WAYLAND_DISPLAY"] = "wayland-1"
        env["SWAYSOCK"] = str(next(run.glob("sway-ipc.*")))
        env["LD_LIBRARY_PATH"] = str(HERE / "bin/lib")
        return self

    def __exit__(self, *_):
        self.sway.terminate()
        self.sway.wait()
        shutil.rmtree(self.home, ignore_errors=True)

    def start(self, app, *args, **env):
        """The process, and the milliseconds from starting it to its window being on the screen."""
        said = subprocess.Popen(["swaymsg", "-m", "-r", "-t", "subscribe", '["window"]'], env=self.env, stdout=subprocess.PIPE, text=True)
        time.sleep(0.15)
        began = time.perf_counter()
        p = subprocess.Popen([APPS[app], *args], env=self.env | env, cwd=DOCS, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
        while True:
            line = said.stdout.readline()
            if json.loads(line).get("change") == "new":
                break
        took = (time.perf_counter() - began) * 1000
        said.terminate()
        said.wait()
        return p, took


def cpu(pid):
    """Processor time so far, in milliseconds."""
    fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    return (int(fields[11]) + int(fields[12])) * 1000 / os.sysconf("SC_CLK_TCK")


def memory(pid):
    text = Path(f"/proc/{pid}/smaps_rollup").read_text()
    at = lambda k: round(int(re.search(rf"^{k}:\s+(\d+)", text, re.M).group(1)) / 1024, 1)
    return {"pss_mb": at("Pss"), "private_mb": round(at("Private_Dirty") + at("Private_Clean"), 1), "anonymous_mb": at("Anonymous")}


def stop(p):
    p.terminate()
    try:
        return p.communicate(timeout=5)[1]
    except subprocess.TimeoutExpired:
        p.kill()
        return p.communicate()[1]


def big():
    """A long document: the fixture's text many times over."""
    path = CACHE / "scratch/long.md"
    if not path.exists():
        path.parent.mkdir(parents=True, exist_ok=True)
        text = (DOCS / "README.md").read_text()
        path.write_text("\n\n".join(text.replace("Harbour", f"Harbour {i}") for i in range(400)))
    return path


def run():
    for app in APPS:
        got = {}
        with Sway() as sway:
            sway.start(app, "README.md")[0].kill()  # Fills the disk cache and the shader cache.
            time.sleep(1)
            starts = []
            for _ in range(ROUNDS):
                p, took = sway.start(app, "README.md")
                starts.append(took)
                stop(p)
                time.sleep(0.2)
            got["window_ms"] = middle(starts)

            p, _ = sway.start(app, "README.md")
            time.sleep(4)
            got["memory"] = memory(p.pid)
            got["threads"] = len(os.listdir(f"/proc/{p.pid}/task"))
            before = cpu(p.pid)
            time.sleep(10)
            got["idle_cpu_ms_per_s"] = round((cpu(p.pid) - before) / 10, 2)
            stop(p)

            p, took = sway.start(app, big())
            time.sleep(4)
            got["long_document"] = {"bytes": big().stat().st_size, "window_ms": round(took, 1), **memory(p.pid)}
            stop(p)

            # A glide down the page: both apps time their own frames, and the processor is read here.
            p, _ = sway.start(app, big(), MDOW_ACTIONS="wait;wait;glide=60000,6;wait;wait;wait;wait;wait;wait;wait", MDOW_PERF="1")
            time.sleep(2.7)
            before = cpu(p.pid)
            time.sleep(6)
            spent = cpu(p.pid) - before
            time.sleep(1.5)
            said = stop(p)
            bench = re.search(r"MDOWBENCH (.*)", said or "")
            got["glide"] = {"cpu_ms_per_s": round(spent / 6, 1), "frames": bench.group(1) if bench else None}

            shots = []
            for _ in range(10):
                began = time.perf_counter()
                subprocess.run([APPS[app], "--snap", sway.home / "x.png", "--settle", "README.md"], env=sway.env, cwd=DOCS, check=True, capture_output=True)
                shots.append((time.perf_counter() - began) * 1000)
            got["capture_ms"] = middle(shots)
        note(f"run.{app}", got)


# Building


def timed(command, cwd, env=None):
    began = time.perf_counter()
    with tempfile.TemporaryFile("w+") as said:
        p = subprocess.Popen([str(c) for c in command], cwd=cwd, env=os.environ | (env or {}), stdout=said, stderr=said)
        _, status, used = os.wait4(p.pid, 0)
        p.returncode = os.waitstatus_to_exitcode(status)
        took = time.perf_counter() - began
        said.seek(0)
        text = said.read()
    return {
        "seconds": round(took, 2),
        "cpu_seconds": round(used.ru_utime + used.ru_stime, 1),
        "largest_process_mb": round(used.ru_maxrss / 1024),
        "ok": p.returncode == 0,
    } | ({} if p.returncode == 0 else {"said": text[-600:]})


def folder_mb(path):
    return round(sum(f.stat().st_blocks * 512 for f in Path(path).rglob("*") if f.is_file() and not f.is_symlink()) / 1e6)


class Edited:
    """A one-line change that means something, to a file a day's work would touch, undone afterwards."""

    def __init__(self, path, old, new):
        self.path, self.old, self.new = path, old, new

    def __enter__(self):
        self.before = self.path.read_text()
        assert self.old in self.before, self.path
        self.path.write_text(self.before.replace(self.old, self.new, 1))

    def __exit__(self, *_):
        self.path.write_text(self.before)


def test_home(folder):
    return {f"XDG_{name}": str(folder / name.lower()) for name in ("CONFIG_HOME", "DATA_HOME", "CACHE_HOME", "STATE_HOME")}


def build_env(folder):
    # The host object cache is shared between stores unless explicitly redirected.
    cache = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache")
    return test_home(folder) | {
        "BLOOD_DB": str(folder / "store"),
        "BLOOD_OBJ_CACHE": str(folder / "objects"),
        "BLOOD_PKG_CACHE": os.environ.get("BLOOD_PKG_CACHE") or str(cache / "blood/pkgs"),
    }


def blood_steps():
    blood = shutil.which("blood")
    return {
        "check": [blood, "check", "mdow"],
        "dev": [blood, "build", "mdow.main", "--dev", "-o", "bin/measure"],
        "release": [blood, "build", "mdow.main", "--release", "-o", "bin/measure"],
        "test": [HERE / "tools/test.sh", "mdow"],
    }


def build():
    got = {"rust": {}, "blood": {}}
    target = CACHE / "scratch/measure-target"
    env = test_home(target) | {"CARGO_TARGET_DIR": str(target)}
    store = CACHE / "scratch/measure-store"
    leaf = Edited(RUST / "src/sidebar.rs", "see its outline", "see its headings")
    leaf_blood = Edited(HERE / "app/sidebar.blood", "see its outline", "see its headings")

    steps = {
        "rust": [
            ("check", ["cargo", "check"], RUST, env),
            ("dev", ["cargo", "build"], RUST, env),
            ("release", ["cargo", "build", "--release"], RUST, env),
            ("test", ["cargo", "test"], RUST, env),
        ],
        "blood": [(name, command, HERE, build_env(store)) for name, command in blood_steps().items()],
    }
    for app, edit in (("rust", leaf), ("blood", leaf_blood)):
        for name, command, cwd, extra in steps[app]:
            shutil.rmtree(target if app == "rust" else store, ignore_errors=True)
            got[app][f"{name}.clean"] = timed(command, cwd, extra)
            got[app][f"{name}.again"] = timed(command, cwd, extra)
            with edit:
                got[app][f"{name}.one_line"] = timed(command, cwd, extra)
            got[app][f"{name}.disk_mb"] = folder_mb(target if app == "rust" else store)
            note(f"build.{app}", got[app])


# Size


def lines(folder, ending, skip=()):
    total = {"files": 0, "lines": 0, "code": 0, "test": 0}
    for f in Path(folder).rglob(f"*{ending}"):
        if any(s in f.parts for s in skip) or ".blood" in f.parts:
            continue
        text = f.read_text(errors="replace")
        total["files"] += 1
        rows = [r.strip() for r in text.splitlines()]
        total["lines"] += len(rows)
        code = sum(1 for r in rows if r and not r.startswith("//"))
        cut = text.find("#[cfg(test)]\nmod tests {")
        if f.stem == "tests" or f.stem.endswith("_tests"):
            total["test"] += code
        elif cut >= 0:
            tests = sum(1 for r in map(str.strip, text[cut:].splitlines()) if r and not r.startswith("//"))
            total["test"] += tests
            total["code"] += code - tests
        else:
            total["code"] += code
    return total


def stripped_bytes(path, *flags):
    with tempfile.TemporaryDirectory() as temp:
        plain = Path(temp) / path.name
        subprocess.run(["strip", *flags, "-o", plain, path], check=True)
        return plain.stat().st_size


def size():
    got = {}
    for app, path in APPS.items():
        needs = subprocess.run(["ldd", path], capture_output=True, text=True, env=os.environ | {"LD_LIBRARY_PATH": str(HERE / "bin/lib")}).stdout
        got[app] = {"bytes": path.stat().st_size, "stripped_bytes": stripped_bytes(path), "libraries": len(needs.splitlines())}
    libwgpu = HERE / "bin/lib/libwgpu_native.so"
    blood = got["blood"]
    blood["libwgpu_native_bytes"] = libwgpu.stat().st_size
    # tools/install.sh strips the GPU library and adds the math font and its licence.
    blood["installed_libwgpu_bytes"] = stripped_bytes(libwgpu, "--strip-unneeded")
    assets = [f for f in (HERE / "kit/assets").rglob("*") if f.is_file()]
    assets.extend(HERE / "media/assets" / name for name in ("STIXTwoMath-Regular.otf", "STIXTwoMath-OFL.txt"))
    blood["assets_bytes"] = sum(f.stat().st_size for f in assets)
    blood["payload_bytes"] = blood["bytes"] + blood["installed_libwgpu_bytes"] + blood["assets_bytes"]
    got["rust"]["payload_bytes"] = got["rust"]["bytes"]
    got["rust"]["crates"] = (RUST / "Cargo.lock").read_text().count("[[package]]")
    own = ["app", "companion", "data", "doc", "kit", "look", "media", "notion", "reader"]
    got["rust"]["source"] = lines(RUST / "src", ".rs")
    got["blood"]["source"] = {p: lines(HERE / p, ".blood") for p in own}
    got["blood"]["own_packages"] = {p.name: lines(p, ".blood", skip=("ui",)) for p in sorted((HERE / "pkg").iterdir()) if p.name != "ui"}
    got["blood"]["toolkit"] = lines(HERE / "pkg/ui", ".blood")
    note("size", got)


if __name__ == "__main__":
    CACHE.mkdir(parents=True, exist_ok=True)
    with (CACHE / "bench.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        for step in sys.argv[1:] or ["run"]:
            {"run": run, "build": build, "size": size}[step]()
