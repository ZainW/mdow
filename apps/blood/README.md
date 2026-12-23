# Mdow, in Blood

Mdow (`apps/rune`, written in Rust on Rune) written again in [Blood](https://github.com/anomalyco/blood).
It has the same screens, words, keys, settings and files. It runs on Linux under Wayland, beside the Rust
one: its settings are in `~/.config/mdow-blood`, its command is `mdow-blood`.

## Install

You need Blood 0.0.19, a C compiler, `pkg-config`, and the development files of Wayland, xkbcommon,
xcb (with xcb-randr), FreeType, HarfBuzz, FriBidi and Fontconfig. It draws with Vulkan.

```sh
tools/install.sh    # builds the release and installs it for you; --uninstall takes it away
```

## Work on it

| Command | Does |
| --- | --- |
| `blood check` | checks every package. The first run takes a minute or so, the next ones a moment. `blood check mdow` starts from nothing every time, so it only pays on a machine that checks once |
| `tools/build.sh --dev -o bin/mdow` | builds it with lld when available; run it with `bin/mdow FILE` |
| `tools/test.sh PACKAGE` | runs a package's tests (`mdow`, `reader`, `companion`, …); takes `blood test`'s flags |
| `bin/mdow --snap out.png --scene NAME FILE` | draws a scene with no window; `--list-scenes` and `--help` list the rest |
| `tools/refs.sh`, then `python3 -I tools/parity.py --all` | compares every scene with Rust's, in pixels and in what a screen reader is told |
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

- Windows.
- On a Mac it builds (`blood build mdow.main --release -o bin/mdow-release`), opens and reads documents, drawing with
  Metal. It has no app bundle, no menu bar of its own, no dialogs for opening a file or a folder, and doesn't notice a file
  that changed or the system going dark while it runs. Paragraphs in Arabic and Hebrew start at the left.

**Different**

- When a link or a folder can't be opened, it says so. Rust says nothing.
- Text can sit up to half a point from where Rust has it.
- A screen reader is told more in places: which buttons open a menu and whether it's open, where a link
  inside a document goes, a table's columns from each of its cells, formulas as they're shown. When a
  menu opens it hears the menu, and an item once the arrows are on one; Rust says the first item at once.
- With Notion's `ntn`, an answer larger than Mdow takes is an error. Rust cuts it short.

**Right here, and wrong in the Rust app when this was written**

- Settings survive the power going while they're saved: they're written beside the old ones, then
  swapped in.
- What an agent still says after you press Stop, or start a new chat, is left out of the next one.
- Stop works on Codex and OpenCode at any moment.
- The companion reaches OpenCode when `OPENCODE_PASSWORD` is already set where Mdow was started.
- Headings called "a", "a" and "a-1" each have a link of their own.

The last group was found by the checks in `*_model*.blood`, which try every order in which things can
happen, and by random tests. Rust's side was read, not run.
