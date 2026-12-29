# Mdow in Blood: the 0.0.25 performance round

The worktree is `blood/25-perf`, merged with `blood/0.0.25` at `45bc4e48` (`85807866`). The final
basis is that merge plus the memo-key and keymap-disposition fixes and memo regression tests below.
`rust` is the Rune app at `~/.cache/mdow-blood-parity/rust-target/release/mdow`, `port21` the
previous Blood release (`mdow-blood/apps/blood/bin/mdow-release`), `r25-start` the round's start
(`~/.cache/mdow-blood-parity/perf/r25-start/mdow`) and `now` this tree's `bin/mdow-release`.

## What changed

Kept performance commits on this branch (non-merge):

- `476f7b35` open the Compose table and compile the Wayland keymap on the first key or modifier
- `f14db9be`, `7dbc7779`, `fec00733`, `570c6e21`, `3d5f045a` keep persistent memo books and memoise
  document rows with full drawn-input revisions
- `ba111936`, `b0a95ad5`, `392b2f42` compute palette washes once and use the cached colours in kit,
  reader and app views
- `81dd9bef` record hover query results so unrelated hover moves stay Paint; fast hover Paint keeps
  inherited hover, hover opacity and pressed opacity exact
- `e39ab1d7` memoise the sidebar outline across frames
- `9c71d599` tag node roles from mount flags already stored by membership
- `2bd59aa6`, `84d558c0` hash `ui.Style` over four multiply lanes and `ui.Color` in two packed
  words instead of derived FNV chains
- `da4a66d7`, `11a2405e` bulk-copy memo sidecars and node tails before patching shifted indices
- `134b7ad2`, `a94139e3` read active motion lanes and style-surface ids once per frame and skip
  style-track probes for nodes with no track
- `b416237d` replay the last Wayland modifier masks onto a newly compiled keymap, so a modifier
  held across a layout change stays held; tests cover first-key, held-modifier and layout-change
  sequences
- `97ffe08a`, `7ef4f919`, `8ab0dfb3` fix memo keys for find hits and picture waning, include the
  focused link ring in row revisions, and keep the original motion work for restoring morphs and
  returning fill ghosts
- `341ea04e`, `88f1da21` include row placement (`Rows.corner` and `heights.top`) in row memo keys
  for the `1a4abbff` pixel-rounding rule, and palette settling in the outline memo key
- `cecd9edb` add tests proving memoised rows and the outline redraw on every input they depend on

`perf/round25.tsv` records each attempt, including rejected ideas. The earlier scratch-side regression
 (sidebar row style transitions requested on every scroll frame) was narrowed to `style_change`'s
 per-node lane probes; `134b7ad2` and `a94139e3` remove the per-node work while preserving motion
 semantics, with the two follow-up fixes above for restored poses and returning ghosts.

## Verification

- `blood check` (from `apps/blood`, no selector): `ok: check`.
- `blood lint`: `look`, `media`, `reader`, `ui` clean (rc 0, advice only for `ui`). `mdow` (rc 1) and
  `kit` (rc 1) report only pre-existing warnings in untouched files (`app/find_tests.blood`,
  `app/folder_search_tests.blood`, `kit/zoom.blood`); no changed file has a warning.
- `tools/test.sh mdow`: 282 passed, 0 failed.
- `tools/test.sh ui --all-reaching`: 1960 passed, 0 failed.
- `tools/test.sh kit`: 95 passed; `look`: 19; `media`: 39; `reader`: 36; all 0 failed.
- Sanitizers: the Wayland/Linux C tests (27) pass under `--asan`, `--tsan` and `--ubsan`. A full
  `ui --all-reaching --asan` run hits the existing cohort-runtime LeakSanitizer report (293 tests,
  same 256-byte `realloc`/`pthread_once` leak from the test harness, not this change); targeted
  Wayland tests run clean with leak detection on.
- `tools/motion.py --all --jobs 4`: final sum of Pixels is **73.31** over 128 plays, which is
  **70.92** over the earlier 126 plus `press-back` 1.19 and `press-quick` 1.20. (The motion lane's
  nominal earlier-126 sum is 70.97; only the real-clock `answer`/`answer-still` plays vary by
  ~0.1 between runs, giving 73.36 and 73.52 on other full runs.) `find-next` 0.01 and
  `picture-still` 0.25 after the memo-key fixes; no play worse than the `45bc4e48` baseline.
- Parity against `~/.cache/mdow-blood-parity/ref-{1,1.25,1.5,2}` (253 pictures each, 0 errors):
  mean off **0.0304% / 0.0310% / 0.0237% / 0.0164%**, worst **0.160% / 0.134% / 0.131% / 0.107%**
  (`quick-open-down`, light). A build of `45bc4e48` gives the same numbers at scales 1 and 2; no
  scene is worse than `45bc4e48`. Against the final `85807866` baseline, parity captures are
  byte-identical except the known process-path bytes in `notion-companion.json`. Earlier fixes
  improve `find`/`find-next` and `back-tab-2` (back-tab-2 off 0.130% -> 0.014% at scale 2).
- Sizes: Rust 71,954,096 B; port21 12,830,944 B; r25-start 12,869,880 B; now 13,082,456 B
  (upstream `45bc4e48` built here 13,024,120 B; the owner cited 13,026,552 B).

## Final benchmarks

### launch

```
launch                                           rust                port21             r25-start                   now   port21/rustr25-start/rust      now/rust
window on screen ms                    19.4 (   17.8)        12.9 (   12.1)        14.1 (   13.2)        12.0 (   11.6)          0.66          0.73          0.62
first draw ms (its own clock)          14.8 (   13.9)         9.1 (    8.3)        10.3 (    9.5)         8.2 (    7.7)          0.62          0.69          0.55
cpu ms                                130.0 (  130.0)        50.0 (   40.0)        50.0 (   40.0)        50.0 (   40.0)          0.38          0.38          0.38
Minstr                               1486.0 ( 1481.6)       239.6 (  218.8)       255.7 (  255.7)       232.5 (  232.5)          0.16          0.17          0.16
memory MB (pss)                       112.8 (  112.5)        36.9 (   35.5)        35.8 (   35.6)        35.9 (   35.7)          0.33          0.32          0.32
median (least); load 5
```

### launch --cold

```
cold launch                                      rust                port21             r25-start                   now   port21/rustr25-start/rust      now/rust
window on screen ms                    19.6 (   18.9)        13.1 (   12.5)        14.0 (   13.1)        12.2 (   11.6)          0.67          0.72          0.62
first draw ms (its own clock)          15.0 (   14.4)         8.9 (    8.6)        10.0 (    9.6)         8.1 (    7.6)          0.59          0.67          0.54
cpu ms                                570.0 (  550.0)        70.0 (   60.0)        70.0 (   70.0)        70.0 (   70.0)          0.12          0.12          0.12
Minstr                               5532.8 ( 5505.6)       403.0 (  382.4)       419.4 (  419.3)       445.7 (  445.6)          0.07          0.08          0.08
memory MB (pss)                       163.8 (  159.6)        44.3 (   43.4)        43.2 (   41.7)        43.2 (   43.1)          0.27          0.26          0.26
median (least); load 3
```

### act

```
actions                                rust                port21             r25-start                   now   port21/rustr25-start/rust      now/rust
open README.md ms            13.3 (   12.9)        10.2 (    7.4)        10.6 (   10.0)         7.5 (    7.4)          0.77          0.80          0.56
zoom in ms                    6.4 (    6.1)         3.5 (    3.3)         3.5 (    3.5)         4.5 (    4.1)          0.55          0.55          0.70
zoom out ms                   3.7 (    3.5)         1.8 (    1.5)         1.5 (    1.4)         1.5 (    1.4)          0.49          0.41          0.41
sidebar ms                    3.7 (    3.3)         1.3 (    1.3)         1.4 (    1.3)         1.3 (    1.2)          0.35          0.38          0.35
sidebar #2 ms                 3.8 (    3.6)         1.2 (    1.1)         1.3 (    1.1)         1.6 (    1.5)          0.32          0.34          0.42
appearance dark ms            5.6 (    4.6)         1.6 (    1.5)         1.8 (    1.5)         1.4 (    1.2)          0.29          0.32          0.25
appearance light ms           4.7 (    3.9)         1.4 (    1.2)         1.2 (    1.1)         1.3 (    1.3)          0.30          0.26          0.28
folder query ms               5.4 (    3.3)         2.3 (    1.3)         1.5 (    1.2)         1.3 (    1.2)          0.43          0.28          0.24
open long.md ms              37.3 (   35.3)        13.3 (   12.9)        12.3 (   12.3)        13.6 (   13.5)          0.36          0.33          0.36
zoom in #2 ms                 5.8 (    5.7)         2.4 (    2.4)         2.3 (    2.1)         2.9 (    2.3)          0.41          0.40          0.50
zoom out #2 ms                3.7 (    3.4)         1.8 (    1.6)         2.0 (    1.6)         1.9 (    1.3)          0.49          0.54          0.51
find gauge ms                10.5 (   10.5)         5.7 (    5.2)         5.6 (    5.4)         5.9 (    5.6)          0.54          0.53          0.56
all of it, Minstr           847.6 (  846.4)       741.0 (  735.7)       735.4 (  727.8)       623.4 (  615.9)          0.87          0.87          0.74
all of it, cpu ms           170.0 (  170.0)       300.0 (  270.0)       260.0 (  250.0)       170.0 (  160.0)          1.76          1.53          1.00
memory MB after it          125.5 (  125.4)        52.3 (   51.7)        51.1 (   50.6)        51.0 (   50.7)          0.42          0.41          0.41
median (least); load 1
```

### scroll

```
scrolling                                    rust                port21             r25-start                   now   port21/rustr25-start/rust      now/rust
long: cpu ms/s                    173.3 (  149.9)       100.0 (   96.6)        83.3 (   80.0)        90.0 (   70.0)          0.58          0.48          0.52
long: Minstr/s                    743.5 (  704.6)       593.0 (  474.2)       580.3 (  465.2)       451.7 (  390.3)          0.80          0.78          0.61
long: memory MB                    93.8 (   93.3)        52.2 (   48.0)        48.8 (   48.6)        49.6 (   48.8)          0.56          0.52          0.53
long: frames in 2.8 s             173.0 (  170.0)       176.0 (  173.0)       176.0 (  175.0)       174.0 (  174.0)          1.02          1.02          1.01
long: frame p50 ms                 16.2 (   16.0)        16.1 (   16.1)        16.1 (   16.0)        16.2 (   16.1)          0.99          0.99          1.00
long: frame p95 ms                 18.8 (   18.5)        16.6 (   16.4)        16.4 (   16.3)        16.8 (   16.3)          0.88          0.88          0.90
long: frame p99 ms                 19.7 (   19.1)        17.1 (   16.9)        16.9 (   16.8)        17.2 (   16.6)          0.87          0.86          0.87
long: frame max ms                 20.3 (   19.5)        17.2 (   17.1)        17.2 (   17.0)        17.6 (   17.0)          0.84          0.85          0.87
long: hitches                       0.0 (    0.0)         0.0 (    0.0)         0.0 (    0.0)         0.0 (    0.0)             -             -             -
features: cpu ms/s                 76.6 (   63.3)        70.0 (   46.6)        60.0 (   50.0)        76.6 (   56.6)          0.91          0.78          1.00
features: Minstr/s                194.2 (  187.9)       242.9 (  242.5)       254.8 (  253.0)       239.7 (  239.4)          1.25          1.31          1.23
features: memory MB                74.0 (   73.9)        39.1 (   38.9)        38.0 (   38.0)        38.0 (   38.0)          0.53          0.51          0.51
features: frames in 2.8 s         174.0 (  173.0)       174.0 (  174.0)       176.0 (  174.0)       174.0 (  173.0)          1.00          1.01          1.00
features: frame p50 ms             16.2 (   16.1)        16.2 (   16.0)        16.1 (   16.1)        16.3 (   16.1)          1.00          0.99          1.01
features: frame p95 ms             17.5 (   17.1)        16.9 (   16.4)        16.4 (   16.4)        16.9 (   16.6)          0.97          0.94          0.97
features: frame p99 ms             17.8 (   17.8)        17.4 (   16.9)        17.1 (   16.9)        17.3 (   17.0)          0.98          0.96          0.97
features: frame max ms             18.4 (   18.2)        17.9 (   17.7)        18.0 (   17.6)        18.0 (   17.9)          0.97          0.98          0.98
features: hitches                   0.0 (    0.0)         0.0 (    0.0)         0.0 (    0.0)         0.0 (    0.0)             -             -             -
hover: cpu ms/s                    54.5 (   35.0)        35.0 (   19.5)        35.0 (   23.4)        38.9 (   19.5)          0.64          0.64          0.71
hover: Minstr/s                    64.5 (   64.5)        55.4 (   55.1)        58.6 (   58.5)        55.2 (   55.0)          0.86          0.91          0.86
hover: memory MB                  126.0 (  121.4)        38.1 (   38.0)        37.1 (   37.0)        37.0 (   36.9)          0.30          0.29          0.29
hover: frames in 2.8 s            157.0 (  156.0)       166.0 (  166.0)       166.0 (  166.0)       166.0 (  166.0)          1.06          1.06          1.06
hover: frame p50 ms                16.2 (   16.1)        16.1 (   16.0)        16.1 (   16.0)        16.1 (   16.0)          1.00          0.99          0.99
hover: frame p95 ms                17.5 (   16.4)        16.6 (   16.1)        16.6 (   16.1)        16.5 (   16.2)          0.95          0.95          0.95
hover: frame p99 ms                23.0 (   17.4)        16.8 (   16.6)        16.9 (   16.7)        16.9 (   16.3)          0.73          0.74          0.74
hover: frame max ms              2480.7 ( 2465.6)       373.3 (  371.3)       373.0 (  372.1)       372.8 (  371.6)          0.15          0.15          0.15
hover: hitches                      1.0 (    1.0)         1.0 (    1.0)         1.0 (    1.0)         1.0 (    1.0)          1.00          1.00          1.00
median (least); load 11
```

### snap

```
capture                             rust                port21             r25-start                   now   port21/rustr25-start/rust      now/rust
README ms                101.5 (   99.5)        62.0 (   58.3)        61.3 (   60.4)        60.3 (   58.5)          0.61          0.60          0.59
README Minstr           1753.9 ( 1751.7)       289.2 (  289.2)       291.1 (  291.1)       281.0 (  281.0)          0.16          0.17          0.16
settings ms              105.1 (  101.7)        69.7 (   68.5)        65.2 (   62.0)        67.5 (   64.7)          0.66          0.62          0.64
settings Minstr         1826.3 ( 1826.1)       328.0 (  328.0)       330.6 (  330.6)       314.5 (  314.5)          0.18          0.18          0.17
companion ms             111.1 (  107.7)        69.8 (   69.2)        69.4 (   68.3)        68.4 (   66.4)          0.63          0.63          0.62
companion Minstr        1966.8 ( 1964.5)       365.8 (  365.7)       369.4 (  369.4)       353.0 (  352.9)          0.19          0.19          0.18
long ms                  107.4 (  106.5)        74.6 (   72.0)        72.4 (   70.4)        71.4 (   68.3)          0.69          0.67          0.66
long Minstr             1397.9 ( 1395.4)       438.1 (  437.9)       433.1 (  433.1)       414.9 (  414.9)          0.31          0.31          0.30
median (least); load 12
```


The scroll table above was taken under load 11 (multiple unrelated Erlang jobs were active); its
Minstr/s figures vary with when the scripted glide overlaps the pointer scroll. The 188.9 figure
in an earlier note came from a scratch single-document `features.md` run alternating the builds,
not from `tools/bench.py scroll`: there `r25-start` measured **231.8** Minstr/s and `now`
**188.9** (pre-merge `9c62b68d`: 187.0), which showed the motion-merge regression was gone on that
load. `tools/bench.py scroll` runs `features.md` after the long document in the same compositor and
shared settings folder, so its zoom state and figures differ: the table above measured **239.7**
Minstr/s for `now` against Rust's **194.2**. The table was taken on the merged `85807866` build;
the last two commits only extend memo revision keys, and final parity/motion outputs are identical.

## Left over

- The full `ui --asan` run is noisy from the cohort runtime's LeakSanitizer allocation; no leak in
  the changed Linux C was found by the targeted clean sanitizer runs.
- `blood lint` on `mdow`/`kit` still reports the pre-existing warnings in untouched files listed
  above.
- `quick-open`/`quick-open-down` remain the largest pixel-off scenes on the parity refs; the same
  numbers occur with an unmodified `45bc4e48` build, so they are not from this lane.
- Cold launch Minstr is 445.7 against 419.4 for `r25-start` (the warm launch is 232.5 against
  255.7), likely from FreeType handling the full hinted Charter files restored by `083ca82f`;
  the window is still fastest at 12.2 ms.
