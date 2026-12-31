# Local SVG changes

A copy of `pkg/svg` from Blood v0.0.28 (`c3b7430d145ebedb7248e0b92a86780d14c8c211`), changed to draw
what the Rust app's Rune draws.

- `package.blood`: `color`, `image` and `xml` come from the toolchain; `verify` is a test dependency
  for the random tests.
- `css.blood`, `props.blood`: `<style>` stylesheets, with the selectors and the limits Rune has. An
  element's properties are resolved to one value each before any is applied, where Blood's applied
  each as it was read. Inline declarations use upstream's comment, quoting and `!important` parser;
  attributes are decoded (`&quot;`) before they're read, and lengths take `em`, `rem` and `ex`
  (`parse.blood` `parse_length_em`). Explicit `inherit`/`initial`, `currentColor` in colours, and
  `stop-color`/`stop-opacity` inheritance over the gradient ancestor chain follow the CSS/SVG rules.
- `color.blood`: `hsl()`, `hsla()`, `color(srgb …)` and `color(display-p3 …)`, plus paint fallbacks.
- `gradient.blood`, `raster.blood`: two lint findings of `v0.0.19` fixed. `gradient.blood` caches a
  baked LUT (`bake_for`) for the renderer; `raster.blood` measures each fill's cost (`cost`/`room`)
  so the work budget bounds it.
- `raster.blood`: shapes are filled by tiny-skia's rules, which the Rust app draws pictures and diagrams with. A pixel is
  looked at along four lines, their ends on quarters of a pixel. Curves are cut where they turn between up and down, then
  into as many equal steps as they stray from their chord for (`cubic_edges`, `quad_edges`). A curve too far away for its
  whole numbers, or past upstream's limits on steps and edges, goes upstream's way. `shape-rendering: crispEdges` fills
  whole pixels by their middles (`RasterScratch.whole`), where upstream's coverage was cut at a half.
- `svg.blood`, `props.blood`: `<switch>` draws one child, and an element that isn't known draws
  nothing. A paint may say what to fall back to. `paint-order`, `shape-rendering` and
  `vector-effect: non-scaling-stroke`. `<image>` reads `href` as well as `xlink:href` by SVG 2
  precedence.
- `dash.blood`: `stroke-dasharray` and `stroke-dashoffset`.
- `layer.blood`: what a layer does when it closes, and the work a drawing may spend (`MAX_WORK`),
  counted a pixel or path command at a time.
- `clip.blood`, `mask.blood`: `clip-path` and `mask`, of each other too.
- `shade.blood`, `gradient.blood`: `<radialGradient>`, with a focus and its radius.
- `marker.blood`: `marker-start`, `-mid`, `-end` and `marker`.
- `picture.blood`: `<image>` from a `data:` URL alone (PNG, JPEG, GIF, WebP or an SVG). Nothing is ever
  fetched or read from a file. `package.blood` takes `image` for it.
- `pattern.blood`: `<pattern>`, as a tile drawn once.
- `filter.blood`: `feGaussianBlur`, `feDropShadow`, `feOffset`, `feFlood`, `feColorMatrix`, `feBlend`,
  `feComposite`, `feMerge`, `feImage` (from a `data:` URL or an element of the drawing), and the functions `blur()`, `drop-shadow()`, `opacity()`, `grayscale()`.
  Other primitives are passed over, as in Rune.
- `svg.blood`: `probe_svg_sized` gives the viewport of a drawing at a scale of its own size, for a
  caller that sizes drawings its own way (`media` sizes them as resvg does, in fractions of a pixel).
- `blend.blood`: `mix-blend-mode`, without the four that work on hue and lightness, as in Rune.
- `parse.blood`, `path.blood`, `svg.blood`: a few helpers are marked `@inline(never)`.

## Limits

A picture may come from a stranger's comment, so all of it has an end, and what's been drawn when
one is reached stays. Upstream counts element visits, path-command units and derived segments; the
local additions add:

- Work: about two seconds of a desktop's time (`MAX_WORK`), counted a pixel or a path command at a
  time. `spend` before anything whose cost a file can choose.
- Depth: 16 references inside each other, 24 drawings, 16 layers. A reference to something being
  drawn draws nothing. The deepest takes under 200 KB of stack.
- Memory: 512 MiB of layers, tiles, masks and filter planes, 16 million pixels a picture and in all.
- 256 steps to a filter, 512 pixels to a blur's box, 65,536 dashes to a stroke, 32 SVGs in an SVG two
  deep, 256 KiB each.
- Stylesheets: 64 KiB, 1,024 rules, 2,048 declarations.

`any_tests.blood` draws random documents and sees that all of it is given back; a new kind of
reference or layer belongs in its lists. `draw_tests.blood` checks each element, property and limit
by its pixels.

## 0.0.28 merge

Upstream 0.0.28's `span_hash` (fnv1a), `clear_span_indexes` and `decode_event_attrs`/probe root
changes are taken; the local patches above are kept. Refused or kept local:

- **Paint fallback refactor.** Upstream's `PaintFallback`/`parse_paint_with_fallback` change in
  `color.blood` was refused: our span-based fallback (`fill_alt`/`stroke_alt`) is equivalent and
  already supports fallback, so `color.blood` stays local.
- **`style_parse_tests.blood`.** Upstream deleted it; kept and adapted.
- **Hidden-element budgets.** `render_subtree` now charges unknown/hidden elements' attribute
  counts and bytes like `apply_element`, matching upstream's `limits_tests`.
- **Upstream 0.0.28 tests adapted to fork behaviour** (all still assert the same limits and
  invariants): tiny-skia four-line coverage alphas in `raster_tests` (triangle 159, wide diagonal
  4x191/8x128/4x64, truncated cubic 191), stylesheet and `hsl()` support in `parse_tests`,
  dash support in `stroke_tests`, empty-gradient fallback in `gradient_tests`, layer pooling and
  curve edge count in `limits_tests`.
- `fork_test_helpers.blood` holds shared pixel/render helpers for the fork tests.
