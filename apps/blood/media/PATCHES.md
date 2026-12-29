# What `media` took from elsewhere, and what it changed

## latex-rust 3.0.3 → `media/tex` (MIT OR Apache-2.0, `tex/NOTICE.md`)

Ported file for file from the crate's `src/`: the preprocessor, tokens and parser (`token`,
`preproc`, `lexicon`, `group_rules`, `text`, `parse`, `parse_drive`), the tree (`ast`, `color`,
`symbols`, `style_map`), exact lengths (`dim`), the layout engine (`mathbox`, `style`, `space`,
`metrics`, `numbering`, `engine*`), the SVG renderer (`render`: `render/svg/render.rs` and
`outline.rs`) and errors (`error`). `tables.blood` is generated from the crate's
`data/symbols.tsv`, `data/dvipsnames.tsv` and `src/atoms.rs` by `tools/tex_tables.py`.

Changes:

- Not ported: the `to_latex` printer, the egui and PNG renderers, the SHA-256 of the embedded
  font, `option_ends_early`/`parse_option_body` (unused by the paths the app takes).
- The font layer (`font.blood`, `cff.blood`) is new: an sfnt, `cmap`, `MATH` and CFF reader that
  gives what the crate gets from skrifa 0.39 (advances, bounds, outlines in the same commands and
  order). The font is a file beside the program, not bytes in it, so `MathFont.stix_two_math`
  takes the folder and `math_svg`, `layout` and `render_svg` take the font.
- `Dim` is `rational.Rational` with a not-a-number flag, in place of the crate's own rational.
- The layout engine's explicit work stack is recursion, in the same depth-first order. Its
  methods are free functions (`lay_item`, `lay_box`, `lay_row`, `lay_fraction`, `lay_radical`,
  `lay_scripts`, `lay_operator`, `lay_accent`, `lay_matrix`, …): Blood lets a private struct's
  methods be called only from the file it's declared in.
- The renderer's cache of glyph paths lives for one drawing, not for the process.
- Renamed where two of the crate's private names would meet in one Blood namespace:
  `ParseFrame`, `FrameKind`, `ParseStep`, `PendingFrac`, `MathClose`, `TextCtl`,
  `apply_group_rules`, `push_frame`, `accent_cmd`, `font_cmd`, `phantom_cmd`, `glyph_by_id`.
- `escapes.blood` is generated (`tools/escapes.py` from `tools/escapes.rs`): the characters
  Rust's `{:?}` writes as `\u{…}`, so a missing glyph is named in Rust's words.
- `gold.blood` writes a tree as the crate's `gold` test format does, for `sheet gold`.

## rune-mermaid `canvas/svg.rs` → `media/export_svg.blood` (MIT, `pkg/diagrams/LICENSE`)

The static SVG writer for a laid-out diagram, at Rune `ad90f01`. It writes Blood's
`diagrams.Scene`: paths that already carry Rune's offset, a title that is already a label, and
labels whose font has no family, so every label is set in `look.UI_FAMILY` (as the Rust app's
are). `rune::text::measure_lines` is a function the caller passes (`Line`).

## rune-image `ico.rs`, `bmp.rs` → `media/icon.blood` (MIT)

The choice of an icon's entry, its mask and its refusals are Rune's. Bitmaps are read here only
in the form icons use: Windows' header, at 1, 4, 8, 24 or 32 bits, uncompressed or (at 4 and 8) run-length coded.

## Mrow `data/images_motion.blood` → `media/motion.blood`

The walk over animated GIF, WebP and PNG files, from Mrow's Blood port of the same Rune decoder.
Times are whole nanoseconds here, and it hands back `media.Motion`.

## `pkg/svg`

One addition, listed in `pkg/svg/PATCHES.md`: `probe_svg_sized`.
