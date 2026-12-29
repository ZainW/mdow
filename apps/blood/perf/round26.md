# Mdow in Blood: the 0.0.26 round

The worktree is `blood/0.0.26` under
`/home/zain/.local/share/opencode/worktree/ab4393/mdow-blood-26`, starting from `blood/0.0.25` at
`b7e1ad3b`. The vendored copies are from Blood v0.0.26
(`5e39bf1df33b6f948a10ad29dc8060682bf0233d`); `rust` is the Rune app at
`~/.cache/mdow-blood-parity/rust-target/release/mdow`, `r25` the round-25 release at
`~/.local/share/opencode/worktree/ab4393/mdow-blood-25/apps/blood/bin/mdow-release`, and `now`
this tree's `bin/mdow-release` (13,071,016 bytes; r25 13,083,672; Rust 71,954,096).

## What changed

Commits on this branch (the round-26 pin and merges first, then the performance follow-up):

- `5a7ffea0` pin Blood 0.0.26 in `workspace.blood`, `package.lock`, README and PORTING
- `90d99454` adapt `data/watch` to the checked-in inotify batch API
- `c55de664` update vendored `md` to 0.0.26 (three-way merge; ANSI renderer dropped upstream, our
  `math_dollars` / `Inline.Math` / reader rules / footnotes / alerts / casefold kept)
- `da10ed6c` keep decoded email entities plain in `md` reader mode
- `fc2ba095` update vendored `svg` to 0.0.26 (three-way merge; our CSS/paint/limits patches kept)
- `c0f26657` query texture extents for render targets in `bgpu-native`
- `67c0c0b9` update vendored `ui` to 0.0.26 (three-way merge with our Linux/Wayland, bidi, fonts,
  renderer and performance patches kept; obsolete patches dropped; `resolved/ui` reproduces the
  merged tree with `REBUILD=1 merge.sh ui`, apart from five empty removed directories)
- `87b1b3d7` adapt dependents (`app/run.blood`, package dependencies, `notion/markdown.blood`,
  `reader/gallery.blood`)
- performance follow-up: `567fb7aa` `perf(blood/ui): trim per-frame routing and canvas work`
  + the following docs commit `docs(blood): record the 0.0.26 round`

Upstream v0.0.26's InputMask and secondary-click routing, shaper line-height/untrimmed clipping,
`target_px` projection, Wayland clipboard/keymap/IME fixes, `bgpu-native`/host plumbing,
`in_clip` non-finite stroke culling and new tests are taken. Two upstream motion/hover policies are
deliberately not taken because Rune parity and round-25 speed take precedence:

- **Compose-aligned settle thresholds.** `ui/slab/motion.blood` keeps r25's `eps_of` (0.001 for
  fractions, 0.01 for lengths) and `Sprung.from` instead of upstream's `sprung_for_prop`; motion
  timings and the pixel/motion parity remain at the 0.0.25 baseline.
- **Fast hover for state opacity.** The round-25 fast hover path (`sync_hover_effects` +
  `sync_scene_hover_sidecars` + `project`) is restored when `has_state_opacity` is true; layout-changing
  hover still records its query dependency and takes the `.Rebuild` path.

The performance follow-up removes the per-frame overhead that 0.0.26 added on the long-document
scroll path while preserving the new semantics:

- `routing/authority.blood`, `authority/contract.blood`, `routing/routes.blood`,
  `routing/ephemera.blood`, `step.blood`: `mark_paths` already records draggable, input-handler,
  field and right-click bits, so `role_tag_flags` uses those flags instead of searching
  `Decl.marks` for every node; `Owner.same` inlines the two-word owner comparison in hot authority,
  routing and input checks; `members_fingerprint` folds `input_mask` into the existing hash word.
- `routing/projection.blood`: `commit` leaves `shown.exit_transition` sparse until a fade needs it
  (`Shown.exit_transition_at` treats missing rows as `.Inherit`, and `slab/motion.blood` pads the
  vector before ghost writes), and `project_frame` reads each node's sorted mark group once per
  frame rather than binary-searching marks per node and per hit.
- `canvas.blood`: `in_clip` checks both `f32x4` lanes (`ctrl`, `end_w`) against the finite range in
  one SIMD compare and skips the bounds walk for finite, non-overflowing unclipped strokes;
  `Pt.new`, `Pt.mid` and `Pt.dist` are inline again so tiny geometry helpers fold into callers.
- `PATCHES.md` records these fork changes alongside the earlier 0.0.26 notes.

## Why the two new upstream UI tests are adapted

- **"Tracks settle layout, radius, and alpha at Compose-aligned thresholds while keeping tight
  lanes"** asserts upstream v0.0.26's Compose-aligned settle thresholds. Those thresholds are
  intentionally reverted to the 0.0.25 fractions/lengths for Rune-compatible motion. The test was
  adapted as `slab_motion_tests`, **"Tracks settle fraction and length lanes at the tight
  thresholds"**: it pins layout/length lanes at 0.01 and fraction lanes at 0.001, covers Y/Alpha/
  Radius/Scale/Shared/Red/FillAlpha/Rotation/Border/Scroll, and restores the feel-test tolerance of
  0.002.
- **"inherit_hover falls back for state opacity and layout-changing hover"** asserted that state
  opacity (`hover_opacity`/`pressed_opacity`) leaves the fast hover path. We restored the round-25
  fast path for state opacity, so the test was adapted as `step_tests`, **"inherit_hover keeps fast
  hover for state opacity and falls back for layout-changing hover"**. It expects one fast hover
  hit for `.UnusedOpacity`, `.RowContainer`, `.HoverOpacity` and `.PressedOpacity`, with exact
  FakeShell/GPU parity, and zero fast hits plus a `.Rebuild` (row height 40 ↔ 48) for `.LayoutHover`.
  Our fast path therefore does **not** handle layout-changing hover: the hover-query recorder
  raises `scene_hover_rebuilds` and that test is the proof it falls back to Rebuild.

## Verification

- `blood check` (from `apps/blood`, no selector): `ok: check`.
- `blood lint ui` and `blood lint ui.authority`: rc 0, advice only (no changed-file warnings after
  the lazy-vector `reserve` fixes).
- UI suite (`tools/test.sh ui --all-reaching`): **1,918 picked, 1,918 executed, 1,918 passed,
  0 failed, 1 skipped** (the Windows-only D3D12 test).
- Nested packages not picked by `ui` under 0.0.26 (see below), run directly:
  `ui.tokens` 72 passed, `ui.doc` 31, `ui.authority` 27, `ui.handoff` 18, `ui.render_plan` 20.
- All other suites: `md` 123, `doc` 38, `svg` 126, `data` 65, `kit` 95, `look` 19, `reader` 36,
  `media` 39, `companion` 136, `notion` 58, `mdow` 283, `highlights` 4, `dbus` 49, `secrets` 25,
  `atspi` 27, `desktop` 26, `diagrams --all-reaching` 541 (all 0 failed).
- Sanitizers on the Wayland tests (`tools/test.sh ui --asan|--tsan|--ubsan -k Wayland`): 31/31
  picked and passed in each mode.
- Parity (`python3 -I tools/parity.py --all --jobs 4 --binary $PWD/bin/mdow --ref
  ~/.cache/mdow-blood-parity/ref-<scale> --out ~/.cache/mdow-blood-parity/scratch/up26/parity-final-<scale>`,
  253 rows each, 0 errors):

  | scale | mean off% | worst off% | worst scene | r25 mean / worst |
  |---|---|---|---|---|
  | 1 | 0.0305 | 0.1734 | light quick-open | 0.0306 / 0.1713 |
  | 1.25 | 0.0311 | 0.1476 | light quick-open-down | 0.0312 / 0.1476 |
  | 1.5 | 0.0239 | 0.1416 | light quick-open-down | 0.0238 / 0.1398 |
  | 2 | 0.0163 | 0.1180 | light quick-open-down | 0.0165 / 0.1178 |

- Motion (`uv run tools/motion.py --all --jobs 4 --out .../motion-final2`): all 128 plays ran; Moved
  sum 191.71 (identical to baseline), Faded 4.587 (4.588), Pixels 73.45 vs baseline 73.32. The
  difference is only the real-clock agent plays (`answer`, `answer-still`, `ask`); all deterministic
  plays match the round-25 log exactly.

## Why the UI run picks 1,918 tests where 0.0.25 picked 1,961

Blood 0.0.26 changed workspace-member selection in commit `fe15348a4` ("select workspace members by
`Package.name` in check and test"): `blood test ui` now resolves member `ui` by `Package.name`
instead of matching every file under the path `pkg/ui`. The nested workspace packages
`ui.tokens`, `ui.doc`, `ui.authority`, `ui.handoff` and `ui.render_plan` are therefore no longer
part of `ui`'s picked tests: 166 names (70 + 31 + 27 + 18 + 20) fell out. Separately, upstream
0.0.26 renamed/removed/reworked 17 old root names (Histo/Metrics/Odometer removal, renamed canvas,
GPU ABI, ground-gradient and phase0 tests, and `FontSet` no longer reaching `ui`) while adding 140
new names. Source test declarations under `pkg/ui` rose from 1,602 to 1,724 (+122), but the picked
set went 1,961 -> (1,961 - 166 - 17 + 140) = 1,918 (-43). The five nested packages' tests still
exist and pass when run by package name (72 + 31 + 27 + 18 + 20 = 168; `ui.tokens` gained two
upstream tests). The complete list of 183 old picked names absent from the new picked list is in
`perf/round26-not-running-tests.txt` (166 nested-package names plus the 17 root names).

## Final benchmarks

15 rounds each (`python3 -I tools/bench.py <what> --rounds 15 --apps rust r25=<r25 release>
now=$PWD/bin/mdow-release`), median (least); `load` is the bench-reported machine load.

### launch

```
launch                                           rust                   r25                   now      r25/rust      now/rust
window on screen ms                    26.5 (   22.6)        16.0 (   12.7)        14.4 (   12.6)          0.60          0.54
first draw ms (its own clock)          21.3 (   18.0)        10.6 (    8.5)         9.8 (    8.5)          0.50          0.46
cpu ms                                170.0 (  150.0)        90.0 (   50.0)        70.0 (   50.0)          0.53          0.41
Minstr                               1488.3 ( 1481.6)       232.7 (  211.9)       232.0 (  211.4)          0.16          0.16
memory MB (pss)                       111.5 (   95.8)        35.0 (   33.6)        34.9 (   34.0)          0.31          0.31
median (least); load 14
```

### act

```
actions                                rust                   r25                   now      r25/rust      now/rust
open README.md ms            13.7 (   11.9)         8.0 (    6.2)         7.8 (    7.4)          0.58          0.57
zoom in ms                    6.1 (    5.9)         5.3 (    3.9)         4.2 (    3.8)          0.87          0.69
zoom out ms                   3.6 (    3.1)         1.4 (    1.1)         1.6 (    1.1)          0.39          0.44
sidebar ms                    3.4 (    3.2)         1.2 (    1.0)         1.2 (    1.0)          0.35          0.35
sidebar #2 ms                 3.5 (    3.1)         1.2 (    1.0)         1.2 (    1.0)          0.34          0.34
appearance dark ms            3.8 (    3.5)         1.4 (    1.1)         1.3 (    1.1)          0.37          0.34
appearance light ms           3.7 (    3.2)         1.2 (    1.1)         1.2 (    1.0)          0.32          0.32
folder query ms               3.2 (    3.0)         1.2 (    0.9)         1.2 (    1.0)          0.37          0.37
open long.md ms              42.9 (   36.0)        13.5 (   12.5)        13.5 (   12.0)          0.31          0.31
zoom in #2 ms                 6.2 (    5.8)         2.2 (    2.1)         2.2 (    2.0)          0.35          0.35
zoom out #2 ms                3.6 (    3.2)         1.5 (    1.4)         1.5 (    1.3)          0.42          0.42
find gauge ms                11.2 (   10.3)         5.3 (    4.8)         5.0 (    4.8)          0.47          0.45
all of it, Minstr           843.5 (  841.9)       639.0 (  635.1)       634.2 (  626.2)          0.76          0.75
all of it, cpu ms           160.0 (  130.0)       130.0 (   90.0)       120.0 (   90.0)          0.81          0.75
memory MB after it          120.7 (  119.1)        47.1 (   45.6)        47.2 (   46.8)          0.39          0.39
median (least); load 5
```

### scroll

```
scrolling                                    rust                   r25                   now      r25/rust      now/rust
long: cpu ms/s                    156.6 (  113.3)       100.0 (   60.0)       103.3 (   76.6)          0.64          0.66
long: Minstr/s                    427.3 (  405.6)       389.8 (  386.0)       387.0 (  384.7)          0.91          0.91
long: memory MB                   105.6 (   89.9)        46.0 (   44.1)        45.8 (   43.0)          0.44          0.43
long: frames in 2.8 s             175.0 (  172.0)       175.0 (  173.0)       174.0 (  172.0)          1.00          0.99
long: frame p50 ms                 16.1 (   15.9)        16.2 (   16.0)        16.2 (   16.1)          1.00          1.00
long: frame p95 ms                 18.3 (   17.8)        17.1 (   16.1)        17.0 (   16.4)          0.93          0.93
long: frame p99 ms                 18.9 (   18.1)        17.6 (   16.6)        18.0 (   16.8)          0.93          0.95
long: frame max ms                 19.5 (   18.3)        18.2 (   17.2)        18.6 (   16.9)          0.93          0.95
long: hitches                       0.0 (    0.0)         0.0 (    0.0)         0.0 (    0.0)             -             -
features: cpu ms/s                 90.0 (   56.7)        70.0 (   43.3)        70.0 (   43.3)          0.78          0.78
features: Minstr/s                222.9 (  219.9)       241.0 (  238.7)       240.8 (  237.8)          1.08          1.08
features: memory MB                68.4 (   66.1)        34.1 (   32.9)        34.3 (   32.9)          0.50          0.50
features: frames in 2.8 s         174.0 (  169.0)       175.0 (  171.0)       175.0 (  171.0)          1.01          1.01
features: frame p50 ms             16.2 (   16.1)        16.2 (   16.0)        16.1 (   16.0)          1.00          1.00
features: frame p95 ms             17.7 (   17.1)        17.0 (   16.3)        16.8 (   16.3)          0.96          0.95
features: frame p99 ms             18.5 (   17.6)        17.5 (   16.4)        17.3 (   16.4)          0.95          0.94
features: frame max ms             18.9 (   17.9)        17.8 (   17.2)        17.8 (   17.3)          0.94          0.94
features: hitches                   0.0 (    0.0)         0.0 (    0.0)         0.0 (    0.0)             -             -
hover: cpu ms/s                    31.1 (   23.3)        23.4 (   11.7)        23.4 (   11.7)          0.75          0.75
hover: Minstr/s                    64.0 (   62.9)        55.6 (   55.1)        55.7 (   55.0)          0.87          0.87
hover: memory MB                  121.7 (  120.0)        33.5 (   32.1)        33.5 (   32.1)          0.28          0.28
hover: frames in 2.8 s            159.0 (  155.0)       167.0 (  165.0)       167.0 (  166.0)          1.05          1.05
hover: frame p50 ms                16.1 (   16.1)        16.0 (   16.0)        16.0 (   16.0)          1.00          1.00
hover: frame p95 ms                16.7 (   16.3)        16.4 (   16.1)        16.4 (   16.1)          0.99          0.99
hover: frame p99 ms                17.7 (   17.2)        16.7 (   16.3)        16.7 (   16.3)          0.94          0.94
hover: frame max ms              2479.6 ( 2462.3)       376.0 (  359.7)       376.6 (  357.0)          0.15          0.15
hover: hitches                      1.0 (    1.0)         1.0 (    1.0)         1.0 (    1.0)          1.00          1.00
median (least); load 4
```

### snap

```
capture                             rust                   r25                   now      r25/rust      now/rust
README ms                103.8 (   92.6)        62.7 (   59.4)        62.8 (   61.3)          0.60          0.61
README Minstr           1754.1 ( 1751.8)       284.6 (  284.5)       284.1 (  284.1)          0.16          0.16
settings ms              108.4 (  101.3)        65.9 (   63.9)        68.3 (   62.5)          0.61          0.63
settings Minstr         1826.4 ( 1826.1)       316.7 (  316.7)       316.8 (  316.8)          0.17          0.17
companion ms             116.9 (  111.6)        71.5 (   69.4)        72.7 (   68.1)          0.61          0.62
companion Minstr        1966.9 ( 1964.5)       354.8 (  354.8)       354.2 (  354.2)          0.18          0.18
long ms                  110.1 (  107.4)        75.7 (   71.6)        75.3 (   69.2)          0.69          0.68
long Minstr             1397.7 ( 1397.1)       420.6 (  420.6)       420.0 (  420.0)          0.30          0.30
median (least); load 1
```

## Upstream package offers (not switched)

Blood 0.0.26's toolchain ships many new official packages beside the updated `md`/`svg`/`ui`. We
use the ones that already fit (`html`, `xml`, `image`, `color`, `rational`, `http`, `motion`, `gpu`,
`verify`); offers that overlap Mdow's own packages were considered and left alone this round:
`mermaid` (flowchart parser + Sugiyama layout + SVG/text, no `ui` adapter yet) overlaps our
`pkg/diagrams`; `graph` could back future diagram layout but does not replace the parser/UI;
`syntax` (13 languages) does not replace `pkg/highlights`' 190 @pierre/highlights lexers needed for
Rust output; `schedule`/`time`/`ratelimit`/`timeline` do not replace the app's Rune-compatible
timers; `pdf`/`bitmap`/`sketch`/`toml`/`yaml`/`csv`/`zip` have no current Mdow feature needing them;
upstream has no equivalent for `secrets`, `atspi` or `desktop`. `ui.desktop` and the new
`ui.android`/`ui.terminal`/`ui.web` subpackages are not part of Mdow's vendored UI surface.

## Files outside the primary packages

All changes are under `apps/blood`. Changes outside `pkg/ui`, `pkg/md` and `pkg/svg`:
`pkg/bgpu-native/{native.blood,native.c}`, `data/watch.blood`, `app/run.blood`,
`companion/package.blood`, `data/package.blood`, `kit/package.blood`, `media/package.blood`,
`notion/markdown.blood`, `reader/gallery.blood`, `reader/package.blood`, plus `workspace.blood`,
`package.lock`, `README.md`, `PORTING.md` and `perf/`.

## Left over

- `pkg/ui/mac/shaders.metallib` is still the library built from 0.0.25's shaders, and only a Mac can rebuild it. Its
  recorded source hash says so: the app compiles the new shaders at start instead of loading it, and
  `tools/package-mac.sh` stops until `pkg/ui/mac/build-metallib.sh` has run.
- Full `ui --all-reaching --asan` still hits the pre-existing cohort-runtime LeakSanitizer report;
  targeted Wayland sanitizer runs are clean.
- Pre-existing lint warnings remain in untouched `app/find_tests.blood`,
  `app/folder_search_tests.blood`, `companion/service_tests.blood`, `data/platform_tests.blood`,
  `kit/zoom.blood`.
- Quick-open/quick-open-down remain the largest residual parity scenes; they predate this round.
- The nested UI package tests are green when run directly but need separate `tools/test.sh
  ui.tokens|ui.doc|ui.authority|ui.handoff|ui.render_plan` invocations until a single target covers
  them under Blood 0.0.26.

## Merge follow-up after `d4bfa223` (`9f866590`, `474cd7cd`)

The `md` reader email pass is now matched to comrak 1.3.0's literal-span rules instead of
scanning `.TextSrc` tokens only. Upstream 0.0.26 moved email detection after inline parsing, over
decoded text, while still requiring the whole candidate to be literal source bytes. The port now
keeps per-byte origin in the paragraph pool (`0` source, `1` entity, `2` escape), splits reader
text runs at escapes, rejects candidates moved onto entities, applies comrak's unmatched `[`
depth, and matches its local-part/`mailto:`/`xmpp:` and final-alphabetic domain rules. Non-reader
`to_html`/`github` email matching is unchanged.

`doc/parity/compare.py` on the fresh 0.0.25 build and the fixed 0.0.26 build:

| group | 0.0.25 | 0.0.26 before | 0.0.26 after |
| --- | ---: | ---: | ---: |
| generated | 0 | 127 | 0 |
| addresses | 48 | 66 | 29 |
| md-examples | 8 | 10 | 8 |
| commonmark-spec | 1 | 1 | 1 |
| gfm-spec | 1 | 3 | 1 |
| **failures** | **58** | **207** | **39** |

All 39 remaining failures were already failing on 0.0.25 (0 new mismatches against that pass mark);
19 pre-existing address mismatches also went away. The 8 md-example failures are the same
pre-existing cases on 0.0.25 and 0.0.26: `-\n  \n  \n  foo`, reference definitions followed by
`---` (paragraph/rule/setext cases in `reference_tests`), the definition before a table, and
`<a href="/bar\/)">` in `commonmark-spec`/`gfm-spec`. The 29 remaining address failures are the same
pre-existing bare `www.`/scheme autolink and emphasis cases as 0.0.25.

Other comparators against the same 0.0.25 build:

- **media**: `media/tools/compare.py` on both corpora is byte-identical for 0.0.25 and 0.0.26:
  289/289 formulas parse, 458/458 boxes, 452 SVG/PNG drawings equal in SVG and sizes (61 raster
  differences, max 57/255); 1190/1190 parse, 1928/1928 boxes, 1794 drawings equal in SVG and sizes
  (172 raster differences, max 56/255). Those are the unchanged resvg-vs-Blood edge differences.
- **reader gallery**: `reader/tools/parity.py` for all 10 scenes × light/dark prints identical rows
  for 0.0.25 and 0.0.26 (residual page-3 missing labels, page-4 dark pixels, page-5 `↩` unchanged).
- **diagrams**: the README workflow passes `fixtures.py` (153 records, 208,090 bytes) and
  `tools/test.sh diagrams --all-reaching` passes on both (546 on 0.0.26, 541 on 0.0.25; the extra
  five are newly reachable tests on this branch, `pkg/diagrams` source unchanged). `timing.py` ran
  with both toolchain 0.0.25 and 0.0.26; no fixture/scene differences.
- **parser timing**: paired alternating 16-round `compare.py` bench on 1 MB / 5 MB `features.md`
  (identical outputs, 7003/35022 rows): 0.0.25 3.75 ms (3.35–4.54) / 19.80 ms (18.63–20.64), 0.0.26
  3.91 ms (3.46–4.57) / 20.49 ms (19.05–21.03), 1.041× / 1.035×. `compare.py --bench-only` against
  Rust `ref-doc`: 1 MB 4.29 ms vs 7.38 ms; 5 MB 21.00 ms vs 54.95 ms.

Final checks after the fix: `blood check` ok; `blood lint` on the four touched Blood files rc 0
(advice-only existing `opts` names in `stream.blood`); suites `md` 123 (122 executed + 1 cached),
`doc` 41, `reader` 40, `notion` 59, `mdow` 284, `svg` 126, `diagrams --all-reaching` 546, `media`
39, all 0 failed. `resolved/md` was resynced and `REBUILD=1 merge.sh md` reproduces the worktree
(including `PATCHES.md`); `REBUILD=1 merge.sh ui` still cleanly reproduces `resolved/ui`.

## Final benchmarks

`main` is 0.0.25 with the scrolling and review fixes, medians on a shared machine (load 8 to 11):

| | Rust | main | 0.0.26 |
| --- | ---: | ---: | ---: |
| window on screen, ms | 22.0 | 12.6 | 12.2 |
| launch, Minstr | 1485.9 | 229.6 | 229.0 |
| memory after launch, MB | 112.0 | 35.2 | 35.1 |
| scrolling `long.md`, Minstr/s | 745.6 | 504.8 | 457.5 |
| scrolling `features.md`, Minstr/s | 193.1 | 158.4 | 158.0 |

Three rounds of `act` had 0.0.26 opening `long.md` in 17.8 ms against 13.9. It was noise: 15 rounds of two copies of each
had 14.5 and 14.9 ms against `main`'s 15.1 and 14.4, and 613.6 and 612.1 Minstr for the whole script against 616.7 and 617.5.
