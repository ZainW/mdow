# media

Pictures and formulas for the reader, made off the main thread, and a document as an HTML page.
The port of `apps/rune/src/media.rs` and `export.rs`; `media.tex` is latex-rust 3.0.3 in Blood
(`tex/NOTICE.md`, `PATCHES.md`).

## Public API

`media.Media` is one window's pictures (`media.Media {}` or `Media.new()`):

| | |
| --- | --- |
| `request_image(src)`, `request_math(tex, palette, size)`, `request_inline_math(tex, palette, size)` | ask for one; a job is added to `jobs` the first time |
| `jobs: Vec<Job>` | what no worker has taken yet (`.File`, `.Remote`, `.Math`) |
| `media.run(move job, mut out: Vec<Landed>) needs { media.Works }` | does one job, on any thread |
| `land(move landed)` | takes in what a worker made |
| `upload(mut window, now) -> bool needs { ui.WindowHost }` | gives the window the pictures that landed, frees forgotten ones, shows the frame of each moving picture due at `now` |
| `due(now) -> Option<u64>` | when the next frame of a moving picture is due, to wake at |
| `get(key) -> Option<view Asset>` | `Pending`, `Ready(ui.ImageId, [w, h] in points)` or `Failed(why)` |
| `depth(key) -> f32` | how far an inline formula reaches below the baseline, in points |
| `loading() -> bool` | something asked for is still on its way |
| `retain(keys)`, `retry { path => bool }`, `recolored(before)`, `before`, `formula(now, before)` | Rust's cache rules: the 600-entry limit, files that arrive later, and the last palette's formulas standing in |
| `image_key(src)`, `math_key(tex, palette, size)`, `inline_math_key(…)` | the keys, the same strings as Rust's |
| `math_svg(font, tex, color, size, display) -> Result<(svg, depth), str>`, `math_font()` | a formula as SVG, as the export uses it |
| `draw(svg: [u8]) -> Result<(w, h, rgba, [w, h] in points), str>` | an SVG's pixels at 2× |
| `Motion`, `Motion.due(t)` | a moving picture's later frames and their timing |

`media.export.html(doc, title, body_family, style, measure, lines) -> str` is the page, and
`write_temp(…)` saves it under the temporary folder. `style` is the reader's
`diagram.style(p, 16.0, 680.0)`; `measure` and `lines` measure a diagram's words, which needs a
window (`export.Line` is one line of a label).

## How the app drives it

Each turn: `request_*` what open documents show, then `retain` their keys; hand
`std.mem.take(mut media.jobs)` to the workers, which call `media.run`; `land` what comes back;
call `upload` with the window and wake again at `due`. A capture runs the jobs at once on its own
thread and loops until `!loading()`. `Works` is files, environment and `Web` (`Net`, `Clock`, `Poll`,
`Random`, `TlsRoots`, `Dns`), which the root that provides the app's workers must hold.

## Where it differs from the Rust file

- `Media` owns no threads and no channel: Rust's `setup`, `poll` and its worker pool are the
  app's `Work` service. `poll`'s two halves are `land` and `upload`.
- Workers decode: a picture lands as pixels (`Landed.Raster`), where Rust hands Rune the bytes.
  So `Ready` always has its size, and `decoding` is the pictures waiting for a window; in Rust it's
  those waiting for Rune to say their size.
- An inline formula's depth lands apart (`Landed.Depth`, read with `depth(key)`), not inside
  `Asset`.
- `math_svg` and `export.html` take what Rust reaches for globally: the math font, the diagram
  style and the text measurer.
- The test-only `missed` list is gone.
- Decoder refusals are worded here, not by Rune (they are never shown).

## Comparing with Rust

`media.sheet.main` writes what this package makes; `tools/ref` is a Rust crate that writes the
same from latex-rust 3.0.3 and resvg 0.50 (`media-ref formulas CORPUS OUT SIZE`), and
`tools/compare.py RUST_DIR BLOOD_DIR [SHEETS]` sets the two side by side and draws sheets of them.

    sheet formulas ASSETS CORPUS OUT SIZE [COLOR]   parse, layout, SVG and PNG of each formula
    sheet gold CORPUS OUT.tsv [FLAGS]               each formula's tree, or the parser's refusal
    sheet glyphs|chars ASSETS OUT.txt               the font as the reader here sees it
    sheet draw OUT IN.svg…                          SVGs as pictures
    sheet page IN.md PATH TITLE OUT.html [drawn]    a document as the export's page

Corpora: `tools/formulas.txt` (289 formulas) and `tools/formulas_parser.txt` (1,190, one for
every branch of the parser). `tools/export_page.md` is the export's fixture.

Known differences from the Rust app:

- Formula pixels: sizes, depths and SVG bytes are the same; the rasteriser's edges are not
  resvg's (no pixel further than 69/255 on the corpus, by eye the same).
- An SVG with neither a size nor a `viewBox` is 100×100 here; resvg sizes it to its content.
- SVG text uses the bundled fonts, system fonts by file name, and personal fonts from
  `$XDG_DATA_HOME/fonts`, `~/.local/share/fonts` and `~/.fonts` by file or family name.
  It lacks kerning and independent `<tspan>` placement.
- A diagram in the exported page is measured by Blood's text, so its numbers differ from Rust's;
  the rest of the page is the same bytes.
