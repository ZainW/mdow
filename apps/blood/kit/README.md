# kit

The parts of Rune and rune-kit that Mdow uses, drawn on Blood's `ui`. Port a screen by
reading its Rust, finding each call in the tables below, and writing what the right column says.
What has no answer yet is under [Gaps](#gaps): don't work around those quietly, say so.

`kit.gallery.main` draws every piece, light beside dark, to a PNG:

```sh
cd apps/blood && . /tmp/opencode/env.sh
blood build kit.gallery.main -o /tmp/kit-gallery
/tmp/kit-gallery out.png ../rune/assets/fonts kit/assets/mdow-icons.ttf
```

The same program draws a page of a document, and times a long one:

```sh
/tmp/kit-gallery --reading out.png light    # or dark
/tmp/kit-gallery --time 20000               # rows
```

Tests: `tools/test.sh kit`, from `apps/blood`.

## How a view is put together

Rune builds a tree of `El`s and returns it; Blood declares nodes on a `ui.View<Msg>` in order,
and a handler is a `Msg` value, not a closure. Three differences decide most of a port:

1. **A style goes in, not after.** `row().fill(c).radius(8)` becomes
   `let st = v.style(ui.Style { bg: .Some(c), radius: 8.0 })` and then
   `v.row("key", ui.Box { style: st }) { mut v => ... }`. A `ui.StyleId` lasts one frame: make it
   in `draw`, never keep it.
2. **Every `El` was flex with `shrink: 0`; a Blood box is `w: .Fill, h: .Hug` by default.** Say
   `.Hug` or `.Fixed(pt)` where Rune's element took its content's size.
3. **Nothing in `draw` knows how wide its container came out.** Text that wraps, a head-cut
   path, a popover: each needs its width in points, worked out from the layout's own numbers
   (the sidebar's width, the card's padding) the way `detail::card_width` already does in Rust.

A whole app in the kit's terms:

```blood
fn draw(s: State, mut v: ui.View<Msg>) {
    let p = kit.pal_for(s.dark, s.theme)
    let page = v.style(ui.Style { bg: .Some(p.chrome) })
    v.col("root", ui.Box { h: .Fill, style: page, pad: ui.Insets.all(kit.GUTTER) }) { mut v =>
        kit.label(mut v, "title", "To review", kit.sans(13.0, kit.SEMIBOLD), p.text)
        let _ = kit.para(mut v, "body", s.words, kit.sans(14.0, kit.REGULAR).lines(1.5), p.text, 420.0)
        kit.icon(mut v, "mark", kit.icons.SEARCH, 14.0, p.secondary)
    }
}
```

and before the first frame of each window, `kit.register_fonts(mut sh, fonts_dir, icons_ttf)`.

## Theme (`theme.blood`, `rex_themes.blood`)

| Rust | Blood |
|---|---|
| `Pal::new(dark)` | `kit.Pal.new(dark)` |
| `theme::pal_for(dark, id)` | `kit.pal_for(dark, id)` |
| `Pal::from_rex(t)`, `rex_themes::THEMES` | `kit.Pal.from_rex(t)`, `kit.rex.THEMES` (41, with `kit.rex.id(i)`, `kit.rex.name(i)`) |
| `theme_options(dark)` | `kit.theme_options(dark)` → `Vec<kit.ThemeOption>` |
| `p.paper`, `p.text`, `p.line`, … (every field) | the same names on `kit.Pal` |
| `p.scrim()`, `p.merged_line()` | `p.scrim()`, `p.merged_line()` |
| `p.label_colors("#hex")` | `kit.parse_hex(s)` then `p.label_colors(color)` → `(fill, ink)` |
| `k.c.border_focus` | `p.focus()` (accent at 55%) |
| `k.c.success.bg` / `.border` (and warning, danger, info) | `p.state_bg(p.green)`, `p.state_border(p.green)` |
| `hex("#A64B26")`, `c.alpha(a)`, `a.mix(b, t)`, `c.luminance()` | `kit.hex(0xA64B26)`, `kit.alpha(c, a)`, `kit.mix(a, b, t)`, `kit.luminance(c)` |
| `shade(a)`, `glow(a)` | `kit.shade(a)`, `kit.glow(a)` |
| `rune::color::over(top, bottom)` | `kit.over(top, bottom)` |
| `HEADER_HEIGHT`, `GUTTER`, `CARD_RADIUS`, `SHEET_RADIUS`, `READING_WIDTH`, `ACTION_HEIGHT`, `CHROME_HEIGHT`, `BAR_HEIGHT`, `TRAFFIC_LIGHTS_WIDTH` | `kit.HEADER_HEIGHT` and so on, the same numbers (`TRAFFIC_LIGHTS_WIDTH` is 8: this build is Linux's) |
| `k.radius.xs/sm/md/lg/xl` | `kit.RADIUS_XS` 4, `_SM` 6, `_MD` 8, `_LG` 10, `_XL` 12 |

Colours are `ui.Color`, linear like Rune's, so `mix` and `over` give Rune's numbers.

## Type (`type.blood`)

| Rust | Blood |
|---|---|
| `ui(13.0, 400.0)`, `mono(12.0, MEDIUM)`, `serif(16.0, SEMIBOLD)` | `kit.sans(13.0, kit.REGULAR)`, `kit.mono(12.0, kit.MEDIUM)`, `kit.serif(16.0, kit.SEMIBOLD)` |
| `.lines(1.5)` | `.lines(1.5)` (rounds to half points, as Rust's does) |
| `.lh(pt)` | `.lh_pt(pt)` |
| `.italic()` | `.slanted()` (all three families have italics of their own; a machine's font without one leans 12 degrees, as in Rune) |
| `.features("'tnum' 1")` | `.tabular()` (Inter only; Geist Mono's figures are tabular already) |
| `.weight(w)`, `.size(s)` | `.weighted(w)`, `.sized(s)` |
| `MEDIUM`, `SEMIBOLD`, `BOLD` | `kit.MEDIUM`, `kit.SEMIBOLD`, `kit.BOLD` (and `kit.REGULAR`) |
| `TextStyle::line_height()` | `ty.line_height()` (1.25 times the size unless set) |
| the document's font and its code font | `kit.reading(16.0, 400.0)`, `kit.code(14.0)` |
| `FONTS`, `FAMILIES`, `AppSpec.fonts` | `kit.register_fonts(mut sh, fonts_dir, icons_ttf)` once a window; `fonts_dir` is `kit/assets/fonts` |
| `BodyFont::family()`, `CodeFont::family()` | `kit.set_reading_fonts(mut sh, fonts_dir, "Georgia, Charter", "SystemMono")`: the first family of each list that Mdow carries or the machine has. False when a list had none, and then it is Charter or Geist Mono |
| `.tracking(pt)` | `.tracked(pt)`, in anything `kit.lay` sets; not in `kit.label` and `kit.line` |

A `kit.Type` is a value like `TextStyle`; `ty.font()` is the `ui.Font` for a raw `ui.Style`.
Weights fall to the nearest of 400, 500, 600, 700. The face slots start at 16 (`kit.FACE_SANS`,
`FACE_MONO`, `FACE_SERIF`, `FACE_READING`, `FACE_CODE`, `FACE_ICONS`); your own fonts start at
`kit.FACE_FREE`. Call `set_reading_fonts` when the person picks a font and for each window opened;
then raise `RowsLook.sizing`, since every height changes.

A character a font lacks comes from Inter, then from DejaVu Sans, Noto Sans, Noto's two symbol
fonts and whatever Fontconfig finds; emoji are drawn in colour and mathematical letters in Noto
Sans Math. In code each takes whole cells. Nothing has to be asked for.

## Text (`text.blood`)

| Rust | Blood |
|---|---|
| `text(s).font(f).color(c)` | `kit.label(mut v, key, s, ty, c)`: hugs, one line, the type's line height tall |
| `.single_line().truncate()` | `kit.line(mut v, key, s, ty, c, w)` with `w` a `ui.Sizing`: "…" at the end when it's too long |
| `.align(Align::Center)` | `kit.line_aligned(mut v, key, s, ty, c, w, .Center)` |
| `.truncate_head()` | `kit.line_head(mut v, key, s, ty, c, width_pt)` |
| `.truncate_middle()` | `kit.line_middle(mut v, key, s, ty, c, width_pt)` |
| `.wrap()` | `kit.para(mut v, key, s, ty, c, width_pt)` → its height |
| `.wrap().max_lines(n)` | `kit.para_clamped(mut v, key, s, ty, c, width_pt, n)` |
| `.wrap_anywhere()`, `.hanging_indent(pt)` | `kit.para_with(..., kit.Wrap { width, anywhere: true, hang: pt })` |
| `rich(s, spans)`, `Span::new(range).color(c).font(f)` | `kit.rich(mut v, key, s, spans, ty, c, width_pt)` with `kit.Span { from, to, ty, color }` |
| `.pill(range, PillStyle)` | `kit.Span { bg: fill, pad: 3.0, .. }`: the chip takes that room either side |
| `Span::bg(c, pad)`, markdown's inline code and marks | `kit.Span { bg: fill, halo: 3.0, .. }`: the chip reaches that far and takes none |
| `.baseline_offset(pt)` (small raised or lowered text) | `kit.Span { raise: pt, .. }`, below zero to lower it |
| `InlineBox`, an inline formula or picture | `kit.Span { object: .Some(kit.Object { w, up, down, image }), .. }` over the words it is read and copied as; `up` and `down` are from the baseline |
| `.align(..)` of a paragraph | `kit.Wrap { align: .Center, .. }` |
| `.strike(range)` | `kit.Span { strike: true, .. }` |
| a link in a paragraph | `kit.Span { link: n, underline: true, under: line_color, .. }`; in a list `pen.text` follows it, elsewhere `kit.link_at(spans, laid, x, y)` in the group's `on_input` |
| `rune::text::measure(s, style)` | `kit.width_of(mut v, s, ty)`; `kit.content_widths(mut v, s, spans, ty)` for a table's column (its widest word, its whole width) |
| `.help_when_truncated(s)` | compare `kit.width_of` with the room you gave, then add the tip |
| `.selectable()`, `.selection_group()` | `pen.text` in a `kit.rows`: see "A long page" |
| `.text_highlights(..)` (find) | the `hits` of `pen.text`; outside a list, of `kit.paint_over` |

`kit.para` and friends return the height they took, so a column of them can be laid out by hand.
The lower layer is `kit.lay(mut v, text, spans, ty, wrap) -> kit.Laid` (lines and runs) and
`kit.paint_laid(...)` (draws a `Laid` on the open group); `kit.index_at` and `kit.word_at` turn a
point into a byte and a byte into a word.

Paragraphs wrap as Rune's do, without a last line of one short word (its "pretty" wrap); code and
`single` text don't. `Laid.width` is the widest line; `Laid.right` is how far right the words reach.

## A long page (`rows.blood`, `page.blood`, `pen.blood`, `selection.blood`)

Rune's `virtual_rows` in a scroll view, with its texts selectable. The app keeps a `kit.Rows` for
each page and one `kit.Selection` for each window; `kit.rows` draws the rows near the view, takes
every press, drag, wheel and key, and says what happened as a `kit.PageAct`.

```blood
fn page(s: State, mut v: ui.View<Msg>) {
    kit.rows(mut v, "rows", s.list, s.sel, s.names, kit.RowsLook { pane: 1, version: s.version, sizing: s.zoom_steps, label: "notes.md", ink: s.ink },
        { i => guess(s, i) }, { i => pieces(s, i) }, { move act => Msg.Page(move act) }, { mut v, mut pen, l, i => row(s, mut v, mut pen, l, i) })
}

fn row(s: State, mut v: ui.View<Msg>, mut pen: kit.Pen, l: kit.Rows, i: u64) {
    let b: view Block = s.blocks[i]
    let _ = pen.text(mut v, l, "t", b.text, b.spans, b.links, kit.reading(16.0, 400.0).lh_pt(25.0), s.color, kit.Wrap { width: 720.0 }, b.hits)
}

fn pieces(s: State, i: u64) -> Vec<kit.Piece> { [kit.Piece { text: s.blocks[i].text.clone() }] }

// in `on`:
.Page(act) => match move act {
    .Rows(a) => s.list.apply(move a)
    .Selection(a) => s.sel.apply(1, move a)
    .Link(target) => open(mut s, target)
    .Menu { row, text, at } => s.menu = .Some(kit.PopupMenu.under(at))
}

// in the run loop, after each step:
if s.list.after_draw(mut scene) { scene.invalidate() }   // and draw again
```

The rules:

- **Names.** `names[i]` is row `i`'s own number and stays with the block when others come and go;
  the place read, heights and the selection follow it. Raise `version` when names or contents
  change, `sizing` when a zoom, a font or the column's width does.
- **The pen numbers a row's texts** in the order they are drawn, from 0. `pieces(i)` gives the
  same texts in the same order for copying, drawn or not. A text that isn't drawn (a closed
  part, a formula shown as a picture) is `pen.skip(1)` and `kit.Piece { hidden: true, .. }`.
- **`pen.text` needs `l`**, the list `row` was handed, and returns the text's height. A span's
  `link` is one more than the target's place in `links`.
- **Closures are calls.** Blood refuses a block inside a closure it keeps ("unsupported
  closure"), so write each as a call of a function of yours.
- **`after_draw` is part of a frame.** It reads heights, lands asks and moves eases. A loop also
  has to look at `scene.next_deadline_ns()`: what a draw tells the list is due at once by it.
- **The app does the rest:** writes `Selection.text()` to the clipboard, sets the window's cursor
  from `Rows.cursor()`, and shows `Rows.link_under()` as the tip.

| Rust | Blood |
|---|---|
| `virtual_rows(n, estimate, row)` in `.scroll(..)` | `kit.rows(..)` |
| `RowAnchor`, `anchors(n)` | `kit.Anchor { name, offset }`, `list.anchors(n)`: the rows at the top of the view, to keep a place across a reload |
| `scroll_to_anchor`, `scroll_to(row, y)` | `list.scroll_to_anchor(a)`, `list.scroll_to(name, offset)` |
| `scroll_center`, `scroll_center_highlight` | `list.scroll_center(name)`, `list.scroll_center_highlight(name)` (find's `current` hit in that row) |
| `scroll_into_view`, to the top, to the end | `list.scroll_into_view(name)`, `list.scroll_top()`, `list.scroll_end()` |
| `scroll_by(pt)`, a glide | `list.scroll_by(points, now) -> bool` (false at an edge), `list.glide(distance, seconds, now)`; `now` is the scene's clock in seconds; `list.moving()` |
| `visible_range`, offset, content height | `list.visible() -> (first, last)`, `list.top_row()`, `list.offset()`, `list.total()`, `list.height(row)`, `list.view_height()` |
| a page for another document | `list.reset()` |
| `SelectionState`, `selected_text()` | `sel.text()`, `sel.start()` (the pane and the row's name), `sel.is_empty()`, `sel.dragging()` |
| `select_all`, `clear` | `sel.select_all(pane)`, `sel.clear()` |
| `.not_copied(range)`, cells of a table's row | `kit.Piece { uncopied: [range], .. }`, `kit.Piece { beside: true, .. }` (a tab before it) |
| `.scroll_x()` on wide code or a table | `let part = pen.part(v, l, key, width, inner)`, then `part.show(mut v) { mut v => .. }` with `pen.text` inside |

A wheel, Page Up and Down, Space, the arrows, Home and End, the scroll bar, double, triple and
shift clicks, dragging past an edge and links are all the list's; the app gets no word of them but
the acts above. `kit.PageInk` holds the colours of what it draws over the texts. Blood blends in
linear light and Rune in sRGB: take translucent colours from `look.Palette`, which allows for it.

## Pictures (`pictures.blood`)

| Rust | Blood |
|---|---|
| `Image::from_rgba(..)` kept by the app | `pictures.put(key, move rgba, w, h) -> bool` on a `kit.Pictures`: straight-alpha RGBA, false when it's the wrong length. The same key again takes the new one's place |
| dropping the `Image` | `pictures.drop(key)`, `pictures.keep({ key => still_wanted(key) })`, `pictures.close(mut sh)` with the window |
| the upload | `pictures.sync(mut sh)` in the loop before each frame. Each picture goes up once |
| `image(&img).radius(r).border(1.0, c)` | `kit.picture(mut v, key, pictures.id(name), ui.Size { w, h }, r, c)` |
| a picture on a line of text | `pictures.id(name)` as a `kit.Object`'s `image` |

Images belong to a window: keep a `kit.Pictures` for each. `id` is `ui.ImageId.none()` until the
picture has been through `sync`, and drawing that draws nothing.

## Icons (`icon.blood`, `icons.blood`)

| Rust | Blood |
|---|---|
| `icon(&icons::SEARCH, 14.0).color(c)` | `kit.icon(mut v, key, kit.icons.SEARCH, 14.0, c)` |
| `.color(rest).group_color(lit)` | `kit.icon_lit(mut v, key, icon, size, rest, lit)`: lit while the control around it is hovered |
| `icons::NAME`, `companion::icons::NAME` | `kit.icons.NAME`, `kit.companion.icons.NAME`; `kit.icons.ALL` and `kit.icons.name(i)` cover both sets |

The icons are glyphs of `kit/assets/mdow-icons.ttf`, generated from both Rust icon files by
`kit/tools/icon_font.py`. After changing a Rust icon, run the command in the script header and
commit the font and `icons.blood`.

## Layout and paint: `El` to `ui.Box` and `ui.Style`

| Rune | Blood |
|---|---|
| `row()`, `col()`, `el()` | `v.row(key, ui.Box {..}) { mut v => .. }`, `v.col(..)`, `v.stack(..)` (children overlap) |
| `.child(x)`, `.children(iter)` | declare them inside the body, in order; in a loop use `v.row_ix(i, ..)` / `v.col_ix(i, ..)` |
| `.key("k")` | the first argument of every node; siblings need different keys |
| `.w(pt)`, `.h(pt)`, `.size(w, h)` | `ui.Box { w: .Fixed(pt), h: .Fixed(pt) }` |
| `.w_full()`, `.h_full()`, `.grow(1.0)` | `w: .Fill`, `h: .Fill` (fills share what's left equally: there is no grow factor) |
| no size (content) | `w: .Hug`, `h: .Hug` |
| `.min_w()`, `.max_w()`, `.min_h()`, `.max_h()` | `ui.Box { min_w, max_w, min_h, max_h }` |
| `.gap(g)` | `ui.Box { gap: g }` |
| `.padding(p)`, `.px()`, `.py()`, `.pt()`, … | `ui.Box { pad: ui.Insets { left, top, right, bottom } }`, `ui.Insets.all(p)`, `ui.Insets.xy(x, y)` |
| `.mt()`, `.ml()`, margins | a `v.spacer(key, w, h)` or padding on the parent: there are no margins |
| `.center_y()`, `.items_center()` | `ui.Box { align: .Center }` (cross axis) |
| `.center()` | `align: .Center, justify: .Center` |
| `.justify_end()`, `.justify_between()` | `justify: .End`; for between, a `v.spacer(key, .Fill, .Fixed(1.0))` in the middle |
| `spacer()` | `v.spacer(key, .Fill, .Fixed(1.0))` in a row |
| `.fill(c)` | `ui.Style { bg: .Some(c) }` |
| `.radius(r)`, `.corners([..])` | `ui.Style { radius: r }`, `ui.Style { radii: .Some(ui.CornerRadii {..}) }` |
| `.border(1.0, c)` | `ui.Style { border_w: 1.0, border: .Some(c) }` |
| `.border_sides([t, r, b, l], c)` | a `v.paint_rect` strip on that edge (or `kit.hairline`) |
| `.shadow(y, blur, c)` | `ui.Style { shadow_dy: y, shadow_blur: blur, shadow_alpha: c.a }` (black only, one shadow) |
| `.opacity(o)` | `ui.Style { opacity: o }` |
| `.hover(c)`, `.press(c)` | `ui.Style { hover_bg: .Some(kit.over(c, fill)), pressed_bg: .. }`: Blood replaces the fill, Rune laid `c` over it |
| `.group_color(c)`, `.hover_group()` | `ui.Style { hover_color: .Some(c), inherit_hover: true }` on the child |
| `.clip_rounded()`, `.clip_y()` | `ui.Style { clip_children: true }` |
| `.absolute(x, y)`, `.pin(..)` | a `v.stack`, with the pinned child in a `Fill` box padded to its place; or `v.paint_rect` / `v.paint_text` for marks |
| `.scroll(ScrollSpec)` | `v.scroll(key, ui.Box {..}) { .. }`; long lists use `kit.rows` |
| `.hidden()` | don't declare it |
| `.on_press(f)` | `v.on_click(msg)` after the node, or a kit control with a `msg` |
| `.on_secondary_press`, `.on_middle_press`, `.on_double_press` | `v.on_input(\|e\| match e.kind { .Down { button: .Right, clicks } => .Send(msg), _ => .Pass })` |
| `.on_drag(f)` | `v.on_drag(\|d\| ..)` |
| `.on_key(f)` | `v.on_key(key, mods, msg)` on a node, `v.key(key, mods, msg)` for the window |
| `.label(s)`, `.role(r)`, `.a11y_hidden()` | `v.describe(flags, s)` after the node, `v.name(s)`, `v.decorative()` |
| `.cursor(Cursor::Pointer)` | none in `draw`: `Window.set_cursor` from the loop (see Gaps) |
| `tx.instant()` | the default: nothing animates unless a `Style.transition` says so |
| `tx.focus(key, ring)` | `cmds.focus(id)` in `on` |
| `tx.clock()`, `tx.wake_at(t)` | `cmds.after(duration, msg)` |
| `tx.copy(text)` | `sh.clipboard_write(text)` from the loop: see Gaps |
| `cx.window_size()` | `v.width()`, `v.height()` |
| `memo::layout(key)`, `cx.layout_with` | `scene.rect_of(id)` outside `draw` (in `on`, or after a step), one frame late |

## Window controls

Where Rune asks for a state lens and callbacks, keep the state on `mdow.App` and wrap the
control's action in `mdow.Msg`. Give the action back to the state in the handler:

| Rune | Blood |
|---|---|
| `TextEdit::new(text)`, `.text`, `.focused` | `kit.TextEdit.new(text)`, `.text`, `.focused`; also `.replace_text(text)`, `.replace_text_recorded(text)`, `.set_selection(from, to)` and `.selection()` (directional byte offsets in the setters) |
| `TextInput::new(edit)` | `kit.text_edit(mut v, p, key, kit.Field { label, placeholder, width, … }, edit, wrap)`. Specify width in points for the caret to stay visible. `kit.text_edit_with` takes a last callback for focused `v.on_key` bindings |
| `.on_edit`, `.on_change`, `tx.focus(field, …)` | In the handler `edit.apply(move act)` returns `kit.Edited { changed, copy }`. Queue the clipboard write if `copy` is nonempty. Focus the target with `cmds.focus(kit.text_edit_id(parent_id, key))`; the field sends `EditKind.Focus` for both focus and blur |
| `SecretInput::empty`, `.as_secure_edit()` | `kit.SecretInput.empty()`, `kit.secret_input(…, secret, wrap)`, `secret.apply(move act)`. Use `secret.with_text` only when the handler needs the token; the display, accessibility value and clipboard never contain it |
| `rune::text_input`, `auto_grow` | `kit.editor(…, edit: kit.TextEdit, kit.EditorLook { width, min_rows, max_rows, … }, wrap)`; `kit.editor_height` gives the clamped height |
| `TabStrip`, `TabDragState` | `kit.tab_strip(mut v, p, key, items, active_id, drag, width, trailing, wrap)`, `kit.TabDrag.new()`, `drag.apply(act)`; handle `TabDone.Select/Close/Reorder` (indices) and `TabDone.New` |
| `SplitPane::horizontal` | `kit.split_pane(mut v, p, key, ratio, kit.split_limits(width, min_first, min_second), wrap, first, second)` |
| `SplitDragState`, `PanelEdge` | `kit.SplitDrag.new()`, `kit.panel_edge(mut v, p, key, value, kit.EdgeLook { label, handle, … }, wrap)`; `drag.apply(act, value, limits)` returns `EdgeWidth` (`Restore` includes the press value) |
| `ImageZoom`, `Preview` | `kit.ImageZoom.new()`, `.reset()`, `.view()`, `.gliding()`, `.poll(now_ns)`; `kit.image_preview(mut v, p, photo_key, label, image_id, natural_size, zoom, reduced_motion, wrap)`; `zoom.apply(act)` gives `ZoomDone` for close/previous/next |
| `PopupMenu`, `PopupItem` | `kit.PopupMenu.at(x, y)` or `.under(rect)`; `menu.push(kit.PopupItem.new(id, title))`; `kit.popup_menu(mut v, p, key, label, menu, minimum_width, wrap)`; `menu.apply(act)` returns `PopupDone.Picked(id)` or `.Closed` |
| `.popup_menu_under`, pointer menu | `kit.opens` or `kit.opens_at_pointer` sends the actual control/point rect; store a `PopupMenu.under(rect)` in the app in response |
| `ToastStack` | `kit.Toasts.new()`; `.show(text, seconds, now_ns)` replaces the current text, `.apply(.Page { visible, now })` pauses/resumes, `.due()` is an absolute deadline, `.poll(now_ns)` expires the text, `kit.toasts(mut v, p, toasts)` draws it |
| `.help`, `.shortcut` | `kit.tip(mut v, tips, text, keys, wrap)` on the control, `tips.apply(move act)` in the handler, `kit.tips(mut v, p, tips)` last in the root stack |

`kit.Field` is shared with the older `text_input` convenience function. `text_input` lets Blood
own the selection; Mdow's searches and token field use the app-owned state above.

## Gaps

Each of these is something a person would notice.

- **A paragraph needs its width.** Rune wrapped text at whatever width layout gave it. Here the
  caller passes points. Get it wrong and text wraps short of its card or runs under its edge.
- **Letter spacing in a one-line label.** `Type.tracked` works in paragraphs, not in `kit.label`.
- **Text that runs both ways.** A paragraph written from the right aligns right and its words read
  properly, but one that mixes the two isn't reordered as a whole: a full stop or a Latin word in
  an Arabic line may stand on the wrong side.
- **A hair of space by symbols.** Rune keeps arrows and signs from another font from touching the
  letter beside them, by up to about 0.4 points. Here they stand as the font says.
- **Fallback fonts and coloured emoji are Linux's.** The Mac and Windows hosts do as they did.
  Colour fonts made of outlines (not pictures) draw nothing in colour.
- **Selecting doesn't scroll sideways** in a wide block, and a wide block shows no bar.
- **Going to a row far off may take a second frame**: its height was a guess until it was drawn.
- **A double click takes a whole run of Chinese or Japanese**, which Rune cuts into words. Prose in
  letters and digits divides as Unicode says.
- **Grow factors and margins.** Blood has `Fill` and `Hug`, no `grow(2.0)` and no margins: two
  fills split evenly. Mrow's `flex_basis` and `w_frac` layouts need the width computed.
- **One black shadow a node.** Rune stacks coloured shadows. Mrow's are single and black, so
  nothing shows today.
- **The pointer's shape.** No `Style.cursor`: the I-beam over text and the resize arrows over a
  divider have to be set from the loop with `Window.set_cursor`.
- **Copying.** There is no clipboard effect for `on`; only the loop, which holds the `ui.Window`,
  can write the clipboard.

## Traps

- Plain `blood test` may refuse to link (`TLS definition ... mismatches non-TLS reference`) or
  fail to find `libwgpu_native.so`. `tools/test.sh` sets the linker and rpath for native tests.
- `str` never copies, so a struct with a `str` field can't derive `Copy`: keep numbers in `Copy`
  structs (`kit.Icon` holds a code point) and make the text when you need it.
- `text[a..b]` traps if `a` or `b` falls inside a letter. Step with `kit.next_boundary` and
  `kit.prev_boundary`, or `text.floor_char_boundary(i)`.
- `v.paint_rect` and `v.paint_text` must come before the first child of the group they paint on,
  and text always paints over rects in the same group, whatever order you call them in.
- A text box narrower than its words by more than a point is cut with "…" by the host. Leave a
  couple of points of slack around a run you measured in pieces.
- `git checkout <file>` in a worktree with uncommitted patches loses them. Commit early.
