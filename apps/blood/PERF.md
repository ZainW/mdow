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

### Building on Arch Linux (Blood 0.0.19)

[Build and install measurements](perf/build.md) and [each change tried](perf/build.tsv).

`blood --self-profile build mdow.main --release` with an empty store and object cache at
`9677885` spent 520.5 of 604.8 seconds in Clang, compiling 278 objects. This was during heavy
contention. The other stages included 2.0 s importing 645 files, 32.0 s checking and specialising
the reachable code, 8.1 s writing receipts, 2.3 s closing the graph, 27.2 s emitting 16,402 units
(9.3 s generating LLVM IR), and 8.8 s linking, including the five Linux C files. With
`BLOOD_QUERY_PROFILE=1` the query wave reported 17,069 checks and 17,767 instance passes.
The per-worker times overlap. Parsing is included in import.

`blood --self-profile check mdow` with a fresh store after `22503f2` read 916 files.
Of 18.0 s, 11.1 went to the query wave (17,406 checks, 6,454 retries), 4.7 to opening the
store and 1.5 to import. These are individual profiles, not estimates of how long a build
usually takes.

On that tree, `blood check mdow` repeated all 17,406 checks for each invocation: clean,
unchanged and after a one-line edit. `BLOOD_QUERY_PROFILE=1` showed `path=overlay edits=44351`
each time and the store stayed below 1 MB. `blood check` without a selector wrote a 290 MB
store and then checked zero and one definitions respectively. It cost 607 billion instructions
up front (34,715 checks) against 186 billion scoped, then 0.137 and 2.407 billion against
184 and 185 billion. For repeated checks use the workspace command. A reusable cache for a
package selection would avoid the extra cold work without claiming the whole workspace passed.

The 152-test run (`tools/test.sh mdow`, in-process LLVM) compiled 166 objects. The unchanged
run recompiled none but still took 182 billion instructions. Editing the sidebar changed
one check and compiled one object, with 814 pages and 56,712 blobs read and 329 billion
instructions in total. `BLOOD_QUERY_PROFILE=1 BLOOD_TEST_PROFILE=1` shows both counts.

With `BLOOD_QUERY_PROFILE=1 BLOOD_TEST_PROFILE=1`, an unchanged release reported
`artifact miss=none`, then `hits=278 misses=0 compiled=0` and `native_stage jobs=0`.
It still spent 0.54 s closing the graph, 0.92 s in emit and 1.12 s linking (2.97 s total).
Changing `see its outline` to `see its headings` in `app/sidebar.blood` checked one definition
and compiled one object. It read 810 pages and 2,875 blobs, retried 187 queries and produced
a 7,783,750-byte link plan. Of 17.07 s, 4.20 went to checks, 7.71 to emit (2.88 publishing),
1.14 to Clang and 2.28 to linking. Reporting why `prove_native_inputs` declines a receipt
would help distinguish a change in native inputs from a toolchain it can't track.

With all 278 objects cached, letting Blood find Rustup's `ld.lld` reduced the median from
19.585 to 18.449 billion instructions over five alternating builds. It also dropped 668,663
bytes of unreferenced names in `.blood_blame`. Decoding the offsets in `.rodata` as in
`compiler/llvm/runtime/trap_sites.blood` gave the same 13,975 owner/location pairs and
45 owner/expression pairs with both linkers. The overall executable shrank by 830,504 bytes.

`compiler/emit/libllvm/locate.blood` checks Debian's multiarch and versioned LLVM directories.
Arch puts the library in `/usr/lib/libLLVM.so.23.1`, also named `/usr/lib/libLLVM.so`. Check
those paths too, keeping the version and symbol checks when loading it. `BLOOD_TEST_CC=libllvm`
alone still falls back to Clang when Blood can't find the library.

The GNU release already used packed relative relocations, section garbage collection and symbol
stripping. It kept 972,713 bytes of `.blood_blame` for diagnostics. `nm -S --size-sort` on
the first release's object files showed 1,157,294 bytes of lexer code and 2,602,316 bytes of
`std` code before linking. Three large instances stand out: `ui.app.close_live_slot` (50 KB),
`Vec.swap_remove` (49 KB) and `Vec.swap` (48 KB). Check the cost of emitting moves for large
window slots. These are object sizes, so some of the code may be discarded at link time.

Mdow asks `wgpu-native` for Vulkan and supplies WGSL. In the unstripped library, the union
of text symbol ranges for GLES, glow, EGL, GLSL input/output and SPIR-V input was 927,091 bytes.
That's a rough estimate for a narrower build. It excludes SPIR-V output, which Vulkan needs.
We haven't changed or rebuilt that library.

### Program size (Blood 0.0.19)

Round two of [the build lane](perf/build.md).

- **Sorting is compiled for each type.** `sort_by` costs about 13 KB for every item type. Sorting a list of
  places instead took 211 KB off the release. `std` could sort places itself and move the items at the end.
- **Moving a large struct.** `Vec.remove`, `swap` and `swap_remove` move a window slot's thousands of
  fields one at a time, 50 KB of code apiece; `push` and `pop` copy it whole. Going by way of those saved 151 KB.
- **Inlining across a package.** Of 732 generated lexer functions, 340 with several callers were copied into them. `@inline(never)`
  took 152 KB off and they ran 2% fewer instructions.
- **Locations of locked packages.** Each carries `.blood/pkgs/` and a 64-digit hash: 145 KB in 1,931
  strings. The package's name would do.
- **A TLS server in a client.** `tls.io`'s `Handshake.close` calls `srv_abort`, which keeps about 156 KB of
  server code in a program that only connects.
- **Same source, other program.** A release built on an earlier store differed by 7 KB from a clean one, and
  the same page took up to 0.6% more or fewer instructions. Two clean builds are identical.
- **`@derive(Eq)` on a recursive tree** cost `blood check media` 86 billion instructions of 183, though
  nothing compared the trees.

### Launch (Blood 0.0.19, glibc 2.44, wgpu-native 29)

[Each change tried](perf/launch.tsv).

- **A release into an empty store doesn't link with GNU ld**: `__blood_heap_deadline` is undefined. It does with
  lld, and with GNU ld once the store has something in it. `tools/build.sh` uses lld when there is one.
- **No thread starts while a library loads.** glibc holds the loader's lock across `dlopen`, and a new thread waits
  for it: 15 to 33 ms beside Mesa's Vulkan driver. Threads a first frame needs are started before the driver loads.
  Blood's allocator asks the loader once whether there are other threads, at the first buffer of 256 KB, and waits
  just as long: `warm_up` in `app/main.blood` has it ask early.
- **The driver looks its symbols up in the whole program.** LLVM, in Mesa's driver, has 20,000 of them. Loading it
  first with `RTLD_DEEPBIND` took 20 of 254 million instructions off a launch.
- **WGSL is read and checked at every launch**, 29 million instructions for all the shaders. The card now gets the
  part a frame draws with. Shaders already compiled when the program is built would cost nothing here.
- **A first frame needn't wait for the card.** A painter on the processor shows the page while the card gets ready
  (`linux/paint_linux.c`): the window came in half the time, and any app on the toolkit could have that.
- **ThreadSanitizer reports `std.sync.Channel` and `std.sys.Waker` being freed.** `shared_dec` and `wake_cell_dec`
  drop their count with `Release` and then have an `Acquire` fence, which is right, but the sanitizer doesn't
  follow fences. An `AcqRel` decrement under `--tsan` would keep the report clean.
- **`--guard` runs out of its own memory** (`arena_out_of_memory`) on a model search of a few hundred thousand states,
  or takes over 25 minutes. `--asan` runs the same ones in seconds.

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
- `ui.app.Runner` draws the window for every message, though it changed nothing, and a timer
  reaches the app only as one. A caret's blink built the page twice. `Runner.pass_on` in our copy goes on
  without a draw. A message kind that asks for none would do the same.
- `View.style`, `font_box` and `to_srgb_u8` did the same work for every text in every frame: a font by
  name, seven times, and three calls to `pow`. Remembering the last answers paid for itself.
- A list grown by `push` starts with room for four. A document has 26,000 lists of one or two, and that
  room was 6 MB.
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
- Builds of Blood before `e4b6985` scroll a twelfth as far under two fingers as Rust and later ones:
  `ptr_axis` in `pkg/ui/linux/wayland_linux.c` took one point per axis unit, Rune takes 12. In a trace
  of the long scroll, Blood reached row 50 and Rust row 535. Compare scrolling only between builds
  on the same side of it. Keep the pointer connected between gestures: a new pointer can deliver
  axis events without a motion event at the intended location.
