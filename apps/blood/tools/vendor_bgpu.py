#!/usr/bin/env python3
"""Copies bgpu's packages into vendor/bgpu, without what Mdow has no use for.

    python3 -I tools/vendor_bgpu.py CHECKOUT

Left out:

- Tests.
- Every function that reads the environment. Those are for bgpu's own examples, and the toolkit, which has no right
  to the environment, couldn't depend on the package with them in it.
- Every back end but Vulkan. bgpu picks one while it runs, so a program has them all, and with them the writers of
  HLSL and GLSL, though Mdow only ever asks for Vulkan here.
- The shader compiler, from the program though not from here: Mdow's shaders are SPIR-V by the time it's built (see
  pkg/shaders). bgpu's own, which check indirect calls and convert timestamps, are of no use to it.

Mended: each frame left a little memory behind, 8 kB a second with a moving picture. And what Blood 0.0.21 changed
(`Mutex.with` can fail, a `Box`'s slot is its own), as bgpu's 53aa098 has it.
"""
from pathlib import Path
import re
import shutil
import subprocess
import sys

PACKAGES = ["bgpu", "bgpu-core", "bgpu-hal", "bgpu-types", "bgpu-vk", "bnaga"]


def without_env(text):
    lines, out, i = text.split("\n"), [], 0
    while i < len(lines):
        if re.match(r"(pub |priv )?fn ", lines[i]) and "std.sys.Env" in lines[i]:
            while out and out[-1].startswith("///"):
                out.pop()
            if not lines[i].rstrip().endswith("}"):
                while lines[i] != "}":
                    i += 1
        else:
            out.append(lines[i])
        i += 1
    return re.sub(r"\n{3,}", "\n\n", "\n".join(out))


OTHERS = "Noop|Dx12|Gles"


def only_vulkan(text):
    """What's left of a file of `bgpu-hal` that hands each call to the back end that's there."""
    lines, out, i = text.split("\n"), [], 0
    while i < len(lines):
        line = lines[i]
        arm = re.match(rf"( +)\.({OTHERS})(\(\w+\))? => ", line)
        if arm and line.endswith("{"):
            while not re.match(arm[1] + "}", lines[i]):
                i += 1
        elif re.match(r"fn \w+\.from_(noop|dx12|gles)\(", line):
            while lines[i] != "}":
                i += 1
        elif not arm and not re.match(r"    priv (noop|dx12|gles): |    (bgpu_hal\.|\w+\.drain_with\(.*bgpu_hal\.)(noop|dx12|gles)\.", line):
            out.append(line)
        i += 1
    text = "\n".join(out)
    text = re.sub(r"(noop|dx12|gles): (Vec\.new_linear\(\)|bgpu_hal\.\w+\.CommandEncoder\.empty\(\)|[a-z]\b)(, )?", "", text)
    text = text.replace("{ Noop, Vulkan, Dx12, Gles }", "{ Vulkan }").replace("[Backend; 4] { [.Noop, .Vulkan, .Dx12, .Gles] }", "[Backend; 1] { [.Vulkan] }")
    text = re.sub(rf"    (Noop|Dx12|Gles)\(bgpu_hal.*\n", "", text)
    text = re.sub(r"bgpu_d3d12\.Driver, bgpu_hal\.dx12\.System, bgpu_gl\.Driver, bgpu_hal\.gles\.System", "", text).replace("bgpu_hal.dxgi.Com,  }", "bgpu_hal.dxgi.Com }")
    text = text.replace("{ d.backend is .Gles && d.gles[0].start_capture() }", "{ false }").replace("{ if d.backend is .Gles { d.gles[0].stop_capture() } }", "{}")
    return re.sub(r", +}", " }", text)


def vulkan_or_not(text):
    """The same for the files that ask an instance or an adapter if it's Vulkan's: there's no "or else" left."""
    return re.sub(r"(?m)^        _ => .*\n", "", text)


def replaced(text, old, new):
    assert text.count(old) == 1, old
    return text.replace(old, new)


def mended(name, text):
    text = re.sub(r"\bwith_try\b", "with", text).replace(".slot[0]", "[0]")
    if name == "bgpu-core/device/state.blood":
        text = replaced(text, "state: Box<State> }", "state: Vec<State> }")
    if name == "bgpu-core/device/device.blood":
        text = replaced(text, "state: Box.new(move state) })", "state: [move state] })")
    if name == "bgpu-core/queue/pending.blood":
        # What the queue's own writes held was put with the spare ones each time, and never taken from them.
        lists = ("buffers", "textures", "blases", "ray_pipelines")
        text = replaced(text, "    let held = Held { buffers: move buffers, textures: move textures, blases: std.mem.take(mut s.pending.blases), ray_pipelines: std.mem.take(mut s.pending.ray_pipelines) }\n",
            "    s.pending.buffers = move buffers\n    s.pending.textures = move textures\n    let held = s.spare_helds.try_pop() ?? Held {}\n"
            + "".join(f"    std.mem.swap(mut held.{x}, mut s.pending.{x})\n" for x in lists))
    return text


def without(text, start, end, instead=""):
    """`text` without what's between `start` and `end`, which goes too. Both have to be there, once."""
    assert text.count(start) == 1, start
    head, rest = text.split(start)
    assert end in rest, end
    return head + instead + rest.split(end, 1)[1]


def without_compiler(name, text):
    if name == "bgpu-core/device/internals.blood":
        text = without(text, "    if s.checks_indirect_calls() {", "\n")
        text = without(text, "    let period = g.queue.get_timestamp_period()\n", "\n    }\n\n")
    if name == "bgpu-core/resource/stage.blood":
        text = without(text, "        .Naga { shader, checks } => {\n", "\n        }\n",
            '        .Naga { .. } => fail CreatePipelineError.Internal { stage: bit, message: "This bgpu only takes SPIR-V" },\n')
    if name == "bgpu-hal/vulkan/shader.blood":
        text = without(text, "        .Naga(s) => {\n", "\n        }\n")
        text = without(text, "    if stage.module.entry != 0 {\n", "\n    }\n")
    return text


if __name__ == "__main__":
    source, to = Path(sys.argv[1]), Path(__file__).resolve().parents[1] / "vendor/bgpu"
    shutil.rmtree(to, ignore_errors=True)
    for p in PACKAGES:
        shutil.copytree(source / "pkg" / p, to / p, ignore=shutil.ignore_patterns("*_tests.blood", "tests"))
    for d in ("noop", "dx12", "gles"):
        shutil.rmtree(to / "bgpu-hal" / d)
    for name in ("LICENSE", "THIRD-PARTY-NOTICES.md"):
        shutil.copy(source / name, to / name)
    (to / "COMMIT").write_text(subprocess.run(["git", "-C", source, "rev-parse", "HEAD"], capture_output=True, text=True, check=True).stdout)
    for f in to.rglob("*.blood"):
        text = f.read_text()
        cut = without_env(text)
        if f.name == "package.blood":
            cut = re.sub(r", caps: \[\.Env\]|caps: \[\.Env\], ", "", cut)
            cut = re.sub(r"(\n    //[^\n]*)*\n    caps: \[\.Env\]", "\n    caps: []", cut)
        if f.parent == to / "bgpu-hal/vulkan" and f.name in ("interop.blood", "private_text.blood"):
            cut = vulkan_or_not(cut)
        if f.parent == to / "bgpu-hal":
            cut = only_vulkan(cut)
            cut = re.sub(r"        Dep { name: \"bgpu_(d3d12|gl)\".*\n", "", cut)
        cut = mended(str(f.relative_to(to)), without_compiler(str(f.relative_to(to)), cut))
        if cut != text:
            f.write_text(cut)
