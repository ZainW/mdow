# Making Mdow in Blood fast

The goal: on every number below, Blood takes at least 20% less than Rust's Mdow. Where it already
does, at least 20% less than `base`, the build the climb started from (kept in
`~/.cache/mdow-blood-parity/perf/base`). Everything it draws and does stays as it is.

## The numbers

| Command | What it tells |
| --- | --- |
| `tools/bench.py launch` | from starting the program to its window on the screen, processor time, instructions, memory |
| `tools/bench.py launch --cold` | the same with the program's and the driver's caches empty |
| `tools/bench.py act` | zoom, the sidebar, themes, searching a folder, opening a long document, find |
| `tools/bench.py scroll` | frames, processor time and memory while two fingers scroll, and while the pointer crosses the sidebar |
| `tools/bench.py snap` | a page drawn with no window: how much work a scene is |
| `tools/bench.py build` | checks and builds from nothing, with nothing changed, and with one line changed |
| `tools/measure.py size` | the program, what it loads, what's installed |

Run them with `python3 -I`. `tools/keep.sh NAME` keeps a release build to compare with, and
`--apps rust base NAME` compares three.

## How to climb

1. Find out where the time goes before you change anything. Say what you expect a change to save.
2. One change at a time. Compare with the build before it. `Minstr` hardly moves with the load, so it
   settles small differences in work; for waiting, compare the least of 15 rounds or more. Under 2%
   is noise unless it's instructions.
3. Keep it when a number falls by more than the noise and none rises by more. Otherwise take it back.
4. Write it down either way in `perf/<lane>.tsv`: change, why, number, before, after, kept.
5. Commit each kept change by itself, with its numbers in the message.
6. Stop when three ideas in a row, each from a fresh measurement, bring less than 2%.

## What doesn't count

- Saying a frame is drawn, or showing a window, before the real page is in it. No splash, no empty
  window, no page without its text, pictures it would have had, or its theme.
- Anything that looks different: `tools/parity.py --all` in both themes scores no lower and has no
  more pixels off than before, for any scene. The hand-over from one renderer to the other shows no
  change at all.
- Moving work to where the bench doesn't look, or treating the bench's documents or `MDOW_PERF`
  differently.
- Leaving out a feature, a test, a check or an error the reader would have seen.
- Changing Blood itself or `wgpu-native`. What's slow there goes under "For Blood" below.

Before a lane is merged: `blood check` with nothing after it, `tools/test.sh` for every package it
touched, `mdow` and `pkg/ui` always, and `--asan`, `--tsan` and `--ubsan` for new C or threads.
Changes to the toolkit are written in `pkg/ui/PATCHES.md`.

## What's known at the start

Launch, warm, on a very busy computer: Rust's window is up 21 ms after it's started at best, Blood's
after 59. Blood runs a third of Rust's instructions, so it waits rather than works. In one launch
(milliseconds since the start, `wgpu_linux.c`): the renderer is asked for at 10 to 20, the instance is
there 16 to 28 later, the adapter 8, the device 9 to 19, text 10 to 27, pipelines 10 to 17, targets 4,
and the first frame is done 10 to 25 after that. All of it one after the other, on one thread.

Rust doesn't wait for the graphics card: Rune paints the first frames on the processor into shared
memory while the renderer starts on another thread, then hands over with the same pixels. See
`rune-host/src/render/cpu_boot.rs` and `rune-cpu-boot/src/` in
`~/.cargo/git/checkouts/rune-c9b805e9ed8a3730/ad90f01/crates/`.

Everything the toolkit draws goes through one call, `ui_gpu_render_scene` (triangles, rectangles, text
runs, strokes, pictures and clips), which is where such a painter would stand.

## For Blood

What we found slow or missing in the compiler, the standard library and the toolkit, for its authors.

### Frames

[Results for all three builds](perf/frames.md) and [each change tried](perf/frames.tsv).

- In `App.sync_notion` and `mdow.pages.drawn`, `for p in s.tab().panes` retained a whole
  `Vec<Pane>` to read a path or an id. Its elements own documents and rows. Both calls to
  `retain_t_Vec_Pane` disappeared with `.view_of()`. On the same sources, replaying 40 wheel
  events on `long.md` fell from 11,591 to 2,175 million instructions. A lint for an implicit
  copy when a loop could borrow would have caught both.
- A `View.on_input` probe asks for one handler by id, but the draw callback can rebuild every
  visible row to find it. The list's own handler can use the last frame's geometry. Building
  just that handler saved 139 million instructions in the same replay. A way to skip subtrees
  outside the requested path would also help the outline, where probing just one heading saved 42.
- A single non-ASCII character in a run can make search decompose every letter in it.
  `data.fold` now checks the grapheme boundary first and folds one-byte graphemes directly
  outside Turkic locales. Typing `gauge` took 1,053 million instructions, down from 1,201.
  A standard case-folding iterator that gives the original byte ranges would let a search
  keep those boundaries through accents and expansions.
- A clock held still for a capture can leave a spring or track busy forever. `--settle` drew
  the long document 64 times at the same timestamp. `Scene.wants_frame_at_same_time` lets the
  caller drain invalidations, scroll changes and deferred pointer leave separately. One more
  draw lets the scrollbar use the heights measured on the previous pass. This saved 431 million
  instructions per long capture.
- The same Wayland finger gesture covers different distances. `ptr_axis` in `pkg/ui/linux/wayland_linux.c`
  takes one point per axis unit. Rune `ad90f01` takes 12 in `rune-window/src/unix/wayland/seat/axis.rs`.
  In a trace of the long scroll, Blood reached row 50 and Rust reached row 535. Compare the two
  builds of Blood for work on the same pages. Keep the pointer connected between gestures:
  a new pointer can deliver axis events without a motion event at the intended location.
