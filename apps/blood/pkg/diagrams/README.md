# Static Mermaid diagrams

`diagrams.parse(source)` returns a reusable `Diagram`. Pass it to
`diagrams.layout(parsed, style, measure)` for each destination. `supported`
only parses: a dense graph can still fail to route. Keep the original fence
for that fallback. The API needs no services, renderer or FFI.
`diagrams.diagram(source, style, measure)` and `supported_with(source, style)`
use `style.max_items` when parsing. A reused `Diagram` keeps its original
parse budget.

The measurer takes a `Run` and returns its width and height in points. It gets
the font, UTF-8 byte ranges for code and an optional wrapping width. The test
measurer `fixed` advances six points per Unicode scalar at 13 pt, scales that
advance with the font and uses the specified line height or 1.4 times the size.

`Scene.paths` contains full-size polygons and strokes in paint order, including
individual dashes and arrowheads. `Part.first` and `count` index those paths.
Label positions are the top left of their measured boxes. Highlight paths
and hit rectangles use the same coordinates. Scale the drawing, its stroke
widths and its labels together by `Scene.scale`. Centre the title above it at
its own size with a 12-point gap. `Scene.size()` includes the title.
Colours are resolved from the supplied palette and source styles in linear
sRGB. Lay out again to change the theme.

## Reference

The handwritten Blood source follows Rune's native `rune-mermaid` at
`ebedb253f7053833a1dc6d0c00513977654bf944` (MIT). `palette.blood` holds
the neutral light and dark colour values sampled from that revision.
Rune limits items to 400 by default (caller range 1–1,500), nesting to 8,
dummy vertices to 3,000 and edge minimum length to 8.

## Reproduce the comparisons

Run from `apps/blood` with the pinned Rune checkout and Rust 1.99.1 installed:

```sh
tools=pkg/diagrams/tools
python "$tools/build_oracle.py" ~/.cargo/git/checkouts/rune-*/ebedb25
python "$tools/fixtures.py"
tools/test.sh pkg/diagrams
tools/test.sh pkg/diagrams --seeds 0:300
python "$tools/timing.py"
```

The offline Rust oracle calls native `try_scene` with the same test measurer
and sampled paths. JSON rows pair a source with its expected scene or error.
Even rows use the light palette and odd rows use dark, starting at zero.
The first eight store zlib-compressed, base64-encoded records. The ninth
stores the SHA-256 of the large record. Both sides round numeric fields
to hundredths before comparison. `fixtures.py` checks the saved expectations
and leaves readable records in `~/.cache/mrow-blood-parity/scratch/diagrams/`.

## Release comparison

All 153 records matched: 136 scenes and 17 parse errors, in 208,090 bytes
of unchanged JSON. Each row below covers nine records. `timing.py` also
compares each release scene with the oracle before timing it.

Times are **Blood / Rust in microseconds**. Layout reuses the parse. Total
starts with the source in memory. Both stop when the scene is ready to
paint. The small inputs are the first fixture of each kind, except for
the one-edge flowchart, one-message sequence and two-slice pie in
`timing.py`. The large inputs are the ninth fixtures.

| Kind | Matched | Small layout | Large layout | Large layout ratio | Small total | Large total |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Flowchart | 9/9 | 7.61 / 9.47 | 263.06 / 395.96 | 0.66× | 8.45 / 10.12 | 288.87 / 406.31 |
| Sequence | 9/9 | 5.56 / 4.50 | 66.84 / 58.41 | 1.14× | 6.05 / 4.66 | 83.64 / 68.40 |
| State | 9/9 | 7.88 / 9.55 | 462.49 / 523.72 | 0.88× | 8.49 / 10.01 | 479.76 / 545.72 |
| Class | 9/9 | 7.69 / 9.84 | 313.49 / 510.49 | 0.61× | 8.43 / 10.18 | 363.59 / 494.02 |
| ER | 9/9 | 13.46 / 16.11 | 755.14 / 752.90 | 1.00× | 14.23 / 15.49 | 779.84 / 757.19 |
| Gantt | 9/9 | 8.42 / 6.72 | 66.45 / 51.29 | 1.30× | 9.37 / 6.86 | 101.56 / 64.15 |
| Pie | 9/9 | 3.49 / 2.56 | 40.45 / 36.76 | 1.10× | 4.05 / 3.03 | 48.38 / 42.13 |
| Mindmap | 9/9 | 1.36 / 0.86 | 86.37 / 61.90 | 1.40× | 1.66 / 1.08 | 94.47 / 68.45 |
| Timeline | 9/9 | 4.49 / 2.67 | 155.79 / 110.12 | 1.41× | 4.85 / 3.01 | 162.56 / 118.12 |
| Journey | 9/9 | 8.60 / 4.71 | 721.20 / 743.12 | 0.97× | 8.91 / 4.94 | 703.76 / 754.80 |
| Git | 9/9 | 3.19 / 1.95 | 205.30 / 117.96 | 1.74× | 3.47 / 2.15 | 213.96 / 128.19 |
| Quadrant | 9/9 | 1.65 / 1.22 | 72.48 / 40.26 | 1.80× | 2.15 / 1.53 | 85.92 / 48.49 |
| XY chart | 9/9 | 2.58 / 2.41 | 88.15 / 56.69 | 1.55× | 2.89 / 2.71 | 92.30 / 62.23 |
| Sankey | 9/9 | 1.75 / 1.58 | 58.89 / 51.15 | 1.15× | 2.17 / 1.91 | 69.33 / 65.10 |
| Block | 9/9 | 1.43 / 0.91 | 66.69 / 51.85 | 1.29× | 1.88 / 1.25 | 104.90 / 76.01 |
| Requirement | 9/9 | 3.90 / 3.96 | 802.64 / 737.37 | 1.09× | 4.58 / 4.46 | 751.15 / 761.91 |
| C4 | 9/9 | 3.82 / 4.03 | 546.23 / 641.25 | 0.85× | 4.35 / 4.31 | 583.27 / 675.86 |

Linux x86-64, `taskset -c 12`, Blood release and `rustc -O`, light palette,
fixed metrics and edge highlighting. Each time is the median of five batch
medians, 25 calls per batch. The script prints the range too. The 34 layout
ratios ranged from 0.61× to 1.83× (median 1.15×). The slowest relative
case was the small journey: batch medians ranged from 8.50 to 11.44 µs
in Blood and 4.62 to 7.83 µs in Rust. Separate batches can vary enough
for a total to come out below a layout time. These measurements exclude
font shaping, painting, file I/O and scene serialization.

## Upstream test coverage

The Blood tests exercise the parser models, routing, geometry, colour,
measurement and errors directly. The fixtures compare the complete
sampled output, including drawing order, label keys and hover paths.
The following is the inventory of omissions from the pinned Rust tests:

| Rust tests | Reason |
| --- | --- |
| `fence_tests`, `canvas/fences_tests`, `layout/steady_tests` | Holding and updating a drawing while text streams in. |
| `canvas/scenes_tests`, `web_state_tests`, `wire/tests` | Rune caches, browser state and wire encoding. |
| `canvas/curves_tests`, `canvas/svg_tests` | Analytic GPU fills and SVG export. |
| `canvas/scene/edge_tests`, `canvas/scene/edge/turn_tests` | Reprojecting edges during a turn or resize. |
| `canvas/parts_tests` after the two piece-key tests | Mounting, scrolling, zooming and animating Rune elements. |
| `canvas/hover_tests`: `hovering_an_edge_lights_it_instantly_and_leaving_drops_it`, `a_still_pointer_keeps_what_it_hovers_or_lets_go_as_a_streaming_diagram_moves` | Runtime pointer events. Static hit regions and highlight paths are tested. |
| `error_tests`: `all_try_entry_points_match_option_companions_and_cache_errors` | Rune rendering entry points and cache behaviour. |
| `tests`: panic injection in `a_parser_panic_costs_a_diagram_not_the_app` | Rust `catch_unwind`. The malformed class and the next valid parse are tested in Blood. |

For mixed tests, the route crossing checks use open strokes directly.
Flowchart and quadrant tests omit SVG/XML and GPU checks. The chart,
scale and style tests omit wire round trips, style hashes and cache keys.
Code spans retain their byte ranges and monospace size; the scene stores
one pill colour and labels distinguish whole from inline code. Rune's
per-span background and Rust's `Error` trait have no direct equivalent.
The width test checks full-size pieces, scaling and title height without
mounting a Rune card.
