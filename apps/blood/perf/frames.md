# Frames results

## Second round

`fr13` to `fr31` in [frames.tsv](frames.tsv). `start` is the release at `d7b7983`. `end` is the merge
`4c2ff88`, before the screen reader work and the caret (`fr31`). The numbers are medians of three
rounds with other builds running (load averages 27 to 33), so times are rough and instructions, memory
and frames are better guides. Rust's own instructions moved by 10% between runs. For opening the
README, start and end come from another run, of 16 rounds, with the final build.

| Measure | Rust | base | start | end | Goal | Met |
|---|---|---|---|---|---|---|
| Hover, Minstr/s | 66.1 | 114.9 | 144.9 | 57.3 | 50 | no |
| Features scroll, Minstr/s | 196.4 | 312.8 | 397.6 | 289.9 | 157 | no |
| Long scroll, Minstr/s | 717.7 | 3921.0 | 811.7 | 476.2 | 574 | in this run |
| Long scroll, memory MB | 92.9 | 74.0 | 66.9 | 56.7 | 54 | no |
| Open README, ms | 34.2 | 12.7 | 9.6 | 8.1 | 7.5 | no |
| Zoom in, ms | 8.9 | 7.4 | 8.5 | 7.7 | 4.5 | no |
| Dark, ms | 4.8 | 1.7 | 1.8 | 1.7 | 1.4 | no |
| Folder query, ms | 4.6 | 1.3 | 1.8 | 1.3 | 1.0 | no |
| Find, ms | 19.6 | 23.7 | 15.0 | 6.3 | 12.5 | yes |
| Memory after the actions, MB | 122.6 | 93.6 | 85.6 | 56.1 | 72 | yes |
| README capture, Minstr | 1757.1 | 645.8 | 538.5 | 326.5 | 516 | yes |
| Settings capture, Minstr | 1831.4 | 722.4 | 623.5 | 365.1 | 578 | yes |
| Companion capture, Minstr | 1969.2 | 776.1 | 680.7 | 403.0 | 621 | yes |

Ten seconds with the find bar open cost 199.0 Minstr on `blood/port` at `878c58e`, 40.5 now and about
10 in Rust. With a screen reader on, 214.9 and 45.1. Before `fr31` this branch took 121.8: 32 of the 81 saved were the page built for the palette,
and 49 the page built for the timer's message. What's left encodes the whole window for each paint.

What stands in the way of the rest:

- Scrolling `features.md` declares, lays out and encodes every visible row on every frame. No single
  part is large. Less work needs rows that move without being declared again.
- A hover still declares the window to find out that it's the same.
- Opening is 38% Markdown parsing, and zooming in makes every glyph at a new size.
- Switching to dark and the folder query are level with `base`, at under 2 ms, where waiting
  for a frame probably decides more than our work.
- Memory after the long scroll read up to 11 MB apart for one build on different days, so 2.7 MB over
  the goal is within what the machine does by itself. It isn't shown to be met.

The first round follows.

# First round

The long scroll drew 173 frames in 2.8 seconds, up from 91.5 in `base`. CPU time fell 84.8%.
Five measures reached the [20% goal](../PERF.md): long scroll CPU time, both long zooms,
and the time and instructions to capture the long document. Hover ran 22.5% more instructions
per second than `base`. No memory measure reached its goal.

## Builds and method

`base` is the shared release labeled `659bb6c`. `frEnd` is the measured release, `ff8931f`,
including `blood/port` through `856689d`. The later merge of `0b89cc5` produced `330c249`.
The checks below cover that correction. All three timed comparisons stayed on `ff8931f`.

Each command ran once. The three releases took turns under the same headless Sway compositor
at 2360 × 1600, scale 2. The final load averages were 93, 73 and 72 on 32 logical CPUs.

```sh
python3 -I tools/bench.py scroll --apps rust base frEnd --rounds 16
python3 -I tools/bench.py act --apps rust base frEnd --rounds 16
python3 -I tools/bench.py snap --apps rust base frEnd --rounds 15
```

Each cell gives the median and the range of all samples. The benchmark printed the median and
minimum. A temporary hook saved the samples after each round, outside the measured interval.
The goal uses the **minimum** for elapsed time and frame gaps, and the **median** for work,
memory and counts. Each goal is 20% below Rust, or 20% below `base` where `base` already
beat Rust by 20%. For frame counts, higher is better. Bold goals were met. A zero median
hitch count leaves no room for a reduction.

`Minstr` counts millions of userspace instructions across threads. CPU time includes kernel
time. Memory is proportional set size from `/proc`, in MiB. Differences under 2% count as
noise except for instructions. The sample ranges show how much wait times varied under load.

## Scrolling and hover

The pointer stayed connected between commands and moved onto the page before each gesture.
Without this, Sway could deliver axis events while Blood stayed on the first rows. `features.md`
is the second document. The earlier `reader.md` run opened a missing file and is excluded.

| Long document | Rust | base | frEnd | Goal |
| --- | ---: | ---: | ---: | ---: |
| CPU ms/s | 256.42 (173.22–353.10) | 989.31 (892.80–999.24) | 149.91 (139.95–203.21) | **Rust 205.13** |
| Minstr/s | 421.07 (400.92–798.98) | 2977.09 (2840.67–5271.90) | 490.74 (488.48–798.23) | Rust 336.85 |
| Memory | 105.80 (81.80–143.30) | 67.05 (65.10–74.30) | 59.25 (57.10–64.50) | base 53.64 |
| Frames in 2.8 s | 172 (170–174) | 91.5 (84–156) | 173 (172–173) | Rust 206.4 |
| Gap p50 ms | 16.51 (16.14–16.64) | 30.81 (16.40–33.77) | 16.41 (16.30–16.44) | Rust 12.91 |
| Gap p95 ms | 19.99 (18.31–20.77) | 33.40 (29.40–38.01) | 18.31 (17.55–18.82) | Rust 14.65 |
| Gap p99 ms | 21.52 (19.38–22.52) | 34.22 (31.55–39.56) | 18.62 (18.45–19.69) | Rust 15.50 |
| Largest gap ms | 22.82 (20.54–53.55) | 37.83 (33.07–48.09) | 19.26 (18.57–33.94) | Rust 16.43 |
| Hitches | 0 (0–1) | 0 (0–48) | 0 (0–1) | 0 |

| Features | Rust | base | frEnd | Goal |
| --- | ---: | ---: | ---: | ---: |
| CPU ms/s | 163.19 (129.95–169.91) | 118.23 (56.65–123.25) | 113.21 (66.64–116.62) | base 94.58 |
| Minstr/s | 221.98 (220.95–240.56) | 329.11 (161.87–330.73) | 284.53 (282.83–288.24) | Rust 177.58 |
| Memory | 64.30 (44.20–66.80) | 37.50 (36.00–38.70) | 37.85 (36.50–40.40) | base 30.00 |
| Frames in 2.8 s | 172 (170–173) | 172.5 (165–173) | 173 (171–174) | Rust 206.4 |
| Gap p50 ms | 16.42 (16.31–16.47) | 16.41 (16.27–16.46) | 16.41 (16.24–16.44) | Rust 13.05 |
| Gap p95 ms | 18.92 (17.82–20.82) | 18.05 (16.51–18.46) | 18.04 (17.33–18.47) | Rust 14.26 |
| Gap p99 ms | 19.95 (18.24–23.45) | 18.76 (16.66–20.48) | 18.66 (18.31–20.37) | Rust 14.59 |
| Largest gap ms | 21.69 (20.09–65.35) | 22.73 (18.72–384.28) | 19.20 (18.61–35.07) | Rust 16.07 |
| Hitches | 0 (0–2) | 0 (0–2) | 0 (0–1) | 0 |

| Sidebar hover | Rust | base | frEnd | Goal |
| --- | ---: | ---: | ---: | ---: |
| CPU ms/s | 101.17 (58.38–108.92) | 81.70 (73.95–93.27) | 81.69 (73.90–104.98) | Rust 80.94 |
| Minstr/s | 63.25 (60.83–66.21) | 114.57 (113.32–134.11) | 140.40 (137.88–173.86) | Rust 50.60 |
| Memory | 118.85 (97.60–122.30) | 58.10 (51.30–60.50) | 58.35 (57.20–60.00) | base 46.48 |
| Frames in 2.8 s | 155 (152–156) | 163 (162–166) | 163 (161–164) | Incomplete |
| Gap p50 ms | 16.42 (16.34–16.49) | 16.41 (16.32–16.44) | 16.42 (16.32–16.45) | Incomplete |
| Gap p95 ms | 18.43 (17.71–20.40) | 18.16 (17.36–18.83) | 18.05 (17.67–18.88) | Incomplete |
| Gap p99 ms | 21.25 (18.69–25.63) | 19.40 (18.53–47.95) | 19.07 (18.52–21.80) | Incomplete |
| Largest gap ms | 2481.49 (2479.51–2531.96) | 317.04 (57.67–355.82) | 330.81 (280.90–375.04) | Incomplete |
| Hitches | 1 (1–3) | 1 (1–4) | 1 (1–2) | Incomplete |

Rust emitted 13 of 16 hover pacing summaries. All other rows have the full sample count.
The long scroll used fewer instructions and drew more frames than `base` in all 16 rounds.
Hover used more instructions in all 16. On features, `base` recorded its best p95 and
p99 in a round with only 162 Minstr/s and a 384 ms maximum gap. That round is included.
The median p95 differed by only 0.01 ms between the two Blood releases.

The hover sweep lasts about 2.57 s. The benchmark also requests a 2.6 s glide over zero
points. Blood counts through the first draw after 2.8 s, so the largest gap can include
idle time after the sweep. A hitch exceeds 1.5 times that run's usual gap. A steady
31 ms cadence can yield zero hitches.

Blood timestamps completed draws. The host gives no presentation timestamps. The same
finger input also covers different distances: Rune `ad90f01` scales Wayland finger deltas
by 12, Blood by 1. The [trace](../PERF.md#frames) reached rows 535 and 50 respectively.
The Rust comparison measures equal input, with different content passing through the viewport.
In a later trace Rust reached row 601. `base`, unoptimized `856689d` and `frEnd` all reached
row 50 on the long document and row 30 on features.

### Work and waiting

Separate traces of a symbolized `ff8931f` sampled the main thread. In a 3,119 ms long scroll,
Linux recorded 491 ms running and 51 ms runnable while another task ran. Of the remaining time,
the main thread spent most waiting for the Wayland frame callback. `poll` took 2,477 ms inside
`wayland_frame_ready` and 95 ms in the event loop. Those elapsed intervals can overlap
scheduler delays. At the observed 16.4 ms refresh interval, 206 frames would take about 3.4 s.

Under contention the scheduler also caused long gaps. One 43.3 ms gap on `features.md`
included 3.3 ms running and 38.8 ms runnable. During a 364.5 ms hover gap the main thread
ran for 9 ms and spent most of the gap in `poll`. These are individual traces. The tables
use the ordinary releases without a profiler.

`kit.draw_rows` appeared in 37% of sampled instructions on the long page, 32% on features
and 35% on hover. Text shaping accounted for 8%, 20% and 21% respectively. These call stacks
overlap. The cursor check fell to 17 of 17,545 samples on hover. The isolated sidebar sweep
in the [attempt log](frames.tsv) drew about 20 frames without a glide. The live comparison
drew 163, repeatedly drawing the document even when the pointer stayed in the sidebar.
The cause of the full instruction difference against the older `base` remains unproven.

## Actions

| Action | Rust | base | frEnd | Goal |
| --- | ---: | ---: | ---: | ---: |
| Open README ms | 42.70 (31.70–72.20) | 17.00 (9.40–24.80) | 17.80 (15.40–25.80) | base 7.52 |
| Zoom in ms | 11.70 (8.30–25.00) | 9.45 (5.60–12.20) | 10.35 (8.20–14.60) | base 4.48 |
| Zoom out ms | 5.20 (4.60–11.00) | 2.25 (1.70–4.10) | 2.55 (1.90–3.80) | base 1.36 |
| Toggle sidebar ms | 5.15 (4.60–10.40) | 2.10 (1.60–3.70) | 2.30 (1.60–4.10) | base 1.28 |
| Toggle again ms | 5.15 (4.70–7.40) | 2.15 (1.50–3.60) | 2.15 (1.70–4.30) | base 1.20 |
| Dark ms | 6.50 (5.10–18.80) | 2.35 (1.90–24.60) | 2.95 (2.10–4.80) | base 1.52 |
| Light ms | 5.70 (4.70–9.80) | 2.10 (1.10–3.30) | 2.35 (1.20–4.40) | base 0.88 |
| Folder query ms | 5.30 (4.30–9.70) | 2.30 (1.80–5.50) | 2.65 (1.90–4.70) | base 1.44 |
| Open long.md ms | 91.70 (72.60–98.10) | 43.05 (25.60–57.30) | 27.80 (24.70–34.60) | base 20.48 |
| Long zoom in ms | 9.25 (4.70–14.60) | 19.90 (13.60–22.00) | 4.05 (2.90–7.50) | **Rust 3.76** |
| Long zoom out ms | 5.60 (4.30–13.50) | 17.65 (15.50–21.30) | 3.10 (1.90–5.90) | **Rust 3.44** |
| Find `gauge` ms | 21.15 (15.60–26.90) | 36.15 (32.80–43.20) | 16.80 (13.40–30.90) | Rust 12.48 |
| Total Minstr | 840.47 (791.83–1008.04) | 3358.23 (3214.50–4503.97) | 989.10 (988.42–994.94) | Rust 672.37 |
| Total CPU ms | 290 (270–350) | 1155 (1110–1190) | 380 (340–400) | Rust 232 |
| Memory after actions | 118.40 (107.50–162.70) | 90.15 (87.00–98.80) | 82.10 (78.70–88.40) | base 72.12 |

Blood times each request through its next draw. The folder query measures showing `line`
in the search field. The folder search can finish later. The totals start 1.9 seconds
after launch, so they exclude the initial README open. Several short actions took longer
at best than in `base`, particularly opening README and zooming in. The benchmark provides
one instruction count for the whole sequence. It cannot isolate work for those actions.

In a separate main-thread profile, Markdown parsing took 40% of the samples while opening
the long document. On the first Find, `reader.find` took 62% of the samples. Building
the row texts for subsequent queries accounted for 42% of the whole Find sample.

### Memory in use

A separate `/proc` mapping snapshot after the long scroll put anonymous memory at 48.0 MiB
for unoptimized `856689d` and 38.7 MiB for `frEnd`. After the actions those numbers were
68.0 and 60.5 MiB. That is consistent with avoiding temporary copies of the loaded panes.
The snapshot cannot distinguish live objects from memory the allocator kept.

On hover both held 37.3 MiB in anonymous mappings. The executable and graphics libraries
accounted for another 19.8 MiB in `frEnd`. On features the same two groups held 19.1 MiB
and anonymous mappings held 18.2 MiB. The changes did little to these fixed costs.

## Captures

| Capture | Rust | base | frEnd | Goal |
| --- | ---: | ---: | ---: | ---: |
| README ms | 209.09 (183.04–258.57) | 151.07 (143.37–201.56) | 151.87 (140.70–174.02) | base 114.70 |
| README Minstr | 1756.86 (1754.53–1760.95) | 645.38 (645.26–645.66) | 537.65 (537.46–537.78) | base 516.30 |
| Settings ms | 213.48 (179.90–244.57) | 163.53 (151.86–187.10) | 167.79 (146.87–193.07) | Rust 143.92 |
| Settings Minstr | 1832.15 (1826.70–1835.29) | 722.04 (721.90–722.12) | 622.66 (622.52–622.82) | base 577.63 |
| Companion ms | 225.51 (182.09–298.49) | 183.19 (162.92–225.60) | 182.68 (165.75–637.24) | Rust 145.67 |
| Companion Minstr | 1970.08 (1968.95–1974.20) | 775.75 (775.62–776.00) | 679.45 (679.27–679.63) | base 620.60 |
| Long ms | 206.72 (134.79–294.60) | 250.45 (159.71–423.44) | 154.84 (101.24–184.88) | **Rust 107.83** |
| Long Minstr | 1393.39 (1389.10–1393.99) | 1036.95 (1036.61–1037.43) | 696.13 (695.88–696.50) | **base 829.56** |

Each capture includes process startup, graphics setup, settling, drawing and writing the PNG.
The long document used to draw up to 64 times at one timestamp. Smaller scenes saved
12.4% to 16.7% of instructions against `base` but saw little change in elapsed time.
In the long capture profile, 48% of main-thread samples included wgpu-native,
14% included Markdown parsing and 6% included `write_png`. Renderer startup was outside
the scope of this work.

## Isolating the changes on the same sources

These separate offscreen replays compare `856689d` with the optimizations on that revision,
`ff8931f`. Each cell gives median Minstr and the range over five interleaved pairs. All
seven output pairs matched. The first five scripts produced scene trees and the last two
produced PNGs. Counts include the whole process.

| Replay | Unoptimized | Optimized | Saved |
| --- | ---: | ---: | ---: |
| Long, 40 wheel events | 11596.89 (11596.00–11917.82) | 1983.44 (1983.12–1983.67) | 82.90% |
| Features, 40 wheel events | 1369.31 (1369.20–1369.54) | 1276.24 (1276.03–1276.48) | 6.80% |
| README, 64 pointer moves | 784.38 (784.27–784.53) | 768.92 (768.78–769.07) | 1.97% |
| Long, two zoom cycles | 3311.43 (3310.64–3311.86) | 815.96 (815.57–816.72) | 75.36% |
| Long, type `gauge` | 4438.17 (4437.64–4439.54) | 1039.25 (1039.13–1039.71) | 76.58% |
| Long capture | 6317.40 (6315.57–6319.73) | 695.93 (695.82–696.08) | 88.98% |
| README capture | 653.45 (653.26–653.98) | 537.62 (537.42–537.80) | 17.73% |

The pointer replay has no live window or zero-distance glide. Its small saving leaves
the higher live hover cost against `base` unexplained.

## Correctness and stopping point

All 68 PNGs and JSON trees matched byte for byte against each build's unoptimized parent
sources: `ff8931f` against `856689d`, then `330c249` against `0b89cc5`. Twelve additional
scripts matched on both pairs. They cover selection, scrolling, zoom, outline jumps and
return, find, Find Next, sidebar, hover and reload. The first visible equation returned
to y = 80 pt after zooming in and back out, and after reloading. Jumping back restored
the first heading at y = 84 pt.

The shared `base` differs from the pre-climb source build. Its light reader has 240 elements
and includes icon glyphs in the text. The pre-climb build has 316 elements and the corrected
build has 317. All 68 corrected PNGs match the pre-climb build. Against `base`, all 68
scores rose and 66 scenes had fewer pixels off. Before the climb, `page-3` already had
1,826 more pixels off in light and 1,797 more in dark.
The strict pixel check against `base` therefore fails in those two cases.

`blood check` and `blood check pkg/ui/` passed. The eight suites passed 1,820 tests,
including 195 cached results. After the correction, `kit` ran all 67 tests, `reader` all 30
and `mdow` all 172 again. The original whole-document copy assertion is intact. `blood lint`
still exits nonzero. Its 45 warnings and 287 advice messages match `0b89cc5` after allowing
for moved lines.

All 26 Linux shell tests passed normally, with `BLOOD_RT_SCRUB=1`, and with ASan, TSan and
UBSan separately. Direct C runs checked the inbox and 180 Vulkan frames. The standalone
ASan smoke run required keeping the Radeon driver loaded to avoid a 256-byte leak report
at driver unload. All four smoke PNGs matched. The encoder produced byte-identical output
on 61 inputs before and after the change and under each sanitizer. The Linux checks used
vendored wgpu and DejaVu fonts in an isolated mount. No native macOS or Windows runs.

[The attempt log](frames.tsv) lists each isolated comparison. The first settling change moved
the Find Next scrollbar by 0.015 pt. It was rejected. The retained version allows one more draw
for measured heights. The last three ideas saved −0.13%, 0.57% and −0.34% respectively.
Only reusing the outline styles reduced the instruction count. That met the stopping rule.
