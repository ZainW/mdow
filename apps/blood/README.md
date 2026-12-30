# Mdow, in Blood

Mdow (`apps/rune`, written in Rust on Rune) written again in [Blood](https://github.com/anomalyco/blood).
It has the same screens, words, keys, settings and files. It runs on Linux under Wayland and on Macs with
Apple silicon, beside the Rust one: its settings are in `~/.config/mdow-blood` or
`~/Library/Application Support/Mdow Blood`, its command is `mdow-blood`, and on a Mac it is "Mdow (Blood)".

## Install

You need Blood 0.0.26, a C compiler, `pkg-config`, and the development files of Wayland, xkbcommon,
xcb (with xcb-randr), FreeType, HarfBuzz, FriBidi and Fontconfig. It draws with Vulkan.

```sh
tools/install.sh    # builds the release and installs it for you; --uninstall takes it away
```

A Mac needs Blood 0.0.26 and Xcode's command line tools, and draws with Metal:

```sh
tools/package-mac.sh --install    # builds "Mdow (Blood).app" into ~/Applications
```

A change to the Mac's shaders needs `sh pkg/ui/mac/build-metallib.sh`, on a Mac, and what it writes committed.

The app is signed for the Mac that built it only. Another Mac refuses to open a copy that was downloaded.

## Work on it

| Command | Does |
| --- | --- |
| `blood check` | checks every package. The first run takes a minute or so, the next ones a moment. `blood check mdow` starts from nothing every time, so it only pays on a machine that checks once |
| `tools/build.sh --dev -o bin/mdow` | builds it with lld when available; run it with `bin/mdow FILE` |
| `tools/test.sh PACKAGE` | runs a package's tests (`mdow`, `reader`, `companion`, …); takes `blood test`'s flags |
| `tools/tested.sh` | lists the packages that have tests, which are the ones GitHub runs |
| `bin/mdow --snap out.png --scene NAME FILE` | draws a scene with no window; `--list-scenes` and `--help` list the rest |
| `tools/refs.sh`, then `python3 -I tools/parity.py --all` | compares every scene with Rust's, in pixels and in what a screen reader is told; `parity/PIXELS.md` has the results |
| `uv run tools/motion.py --all` | plays every interaction in both apps and compares them frame by frame; `parity/MOTION.md` has the results |
| `python3 -I tools/tests_ported.py` | lists Rust's tests with none of the same name here, and why; `--all` shows every pair |
| `python3 -I tools/speak.py --compare` | starts this app and Rust's on an accessibility bus of their own, and compares what a screen reader gets |
| `tools/live.sh SCRIPT` | runs a script against the real app in a compositor of its own, which your desktop doesn't show |
| `tools/live-dark.sh` | the same, for following the desktop's dark mode |
| `python3 -I tools/spoil.py` | finds tests that pass even with their assertions made false |
| `python3 -I tools/bench.py launch` | compares builds on speed; `PERF.md` has the rest |

`PORTING.md` says how the app is put together and how Rust's shapes became Blood's. `pkg/ui` is Blood's
own toolkit with the patches in `pkg/ui/PATCHES.md`.

## Differs from the Rust app

**Missing**

- Windows, and Macs with an Intel processor.
- On a Mac, a signature Apple knows.

**Different**

- On Linux, when what opens a link or a folder starts and then fails, it says so. Rust only says so when nothing starts.
- Text can sit up to half a point from where Rust has it.
- On a Mac, a file dropped on an HTML page opens. Rust does nothing with it.
- On a Mac, a sign the document's font lacks, such as ⇧, comes from the Mac's fonts and keeps its own width in code.
  Rust takes it from Inter and gives it whole cells in code.
- A screen reader is told more in places: which buttons open a menu and whether it's open, where a link
  inside a document goes, a table's columns from each of its cells, formulas as they're shown. When a
  menu opens it hears the menu, and an item once the arrows are on one; Rust says the first item at once.
- With Notion's `ntn`, an answer larger than Mdow takes is an error. Rust cuts it short.

**Right here, and wrong in the Rust app when this was written**

- Settings survive the power going while they're saved: they're flushed to disk before and after
  they're swapped in. Rust writes them beside the old ones and swaps them in without flushing.

The last group was found by the checks in `*_model*.blood`, which try every order in which things can
happen, and by random tests. Rust's side was read, not run.
