# look

Mdow's colours, type and syntax colouring: `theme.rs`, `highlight.rs` and the palette half of `omarchy.rs`.

- `look.current(prefs, system_dark, omarchy)` is the palette the settings pick; `look.worn` is the one an appearance would.
  `look.omarchy(theme)` makes the Omarchy one from `data.omarchy.Theme`.
- `p.kit()` gives `kit.Pal`, and `p.controls()` the colours of the controls that Rust sets through Rune Kit.
- `look.Themes.new()` makes every palette once; `named` on it is for a view that shows them all.
- `look.highlight(lang, code)` returns spans in bytes. `highlight_with` reuses a `highlights.Lexer`.

## Names that differ from Rust

| Rust | Here |
|---|---|
| `Palette::syntax(tok)` | `Palette.token(tok)`; `syntax` is the field |
| `theme::ui(size, weight)` | `kit.sans(size, weight)` |
| `options` and `picked`, of tuples | `ThemeOption { id, name }` |
| `omarchy::current()` | the `omarchy` argument |
| `named`'s cache | `look.Themes` |

## What differs

- **Washes.** Rune blends in sRGB, as Blood's toolkit does here on Linux and a Mac but not on Windows. There the palettes given out have their translucent colours
  solved so that a wash over its usual surface comes to what Rune shows. The colours as Rust has them are `written`,
  `build` and `build_omarchy`, private to this package. Over some other surface a wash can be slightly off: use
  `p.wash(c, a)` for one on paper.
- **Highlighting** isn't cached. A view keeps what it got.
- `lexers.blood` maps the lexers' tokens to `Syntax` as Rune Kit does, and `highlight.blood` maps those to `Tok`; the lexers are in `pkg/highlights`.
