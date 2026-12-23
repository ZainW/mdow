# kit

The parts of Rune and rune-kit that Mdow uses, drawn on Blood's `ui`. Port a screen by
reading its Rust, finding each call in the tables below, and writing what the right column says.
What has no answer yet is under [Gaps](#gaps): don't work around those quietly, say so.

`kit.gallery.main` draws the controls headlessly. The `window` and `floats` pages show both
themes side by side; `sheet`, `quick-open`, and `image-zoom` take a theme argument.

```sh
cd apps/blood
mkdir -p /tmp/opencode/mdow-controls
BLOOD_CC="$PWD/tools/cc" MDOW_RPATH="$PWD/pkg/ui/linux/third_party/wgpu/lib" \
  blood build kit.gallery.main -o /tmp/opencode/mdow-controls/gallery
/tmp/opencode/mdow-controls/gallery /tmp/opencode/mdow-controls/window.png \
  kit/assets/fonts kit/assets/mdow-icons.ttf window
magick parity/docs/pictures/dusk.png -depth 8 rgba:/tmp/opencode/mdow-controls/dusk.rgba
/tmp/opencode/mdow-controls/gallery /tmp/opencode/mdow-controls/image-dark.png \
  kit/assets/fonts kit/assets/mdow-icons.ttf image-zoom /tmp/opencode/mdow-controls/dusk.rgba dark
```

For a dark settings or Quick Open sample, pass `sheet "" dark` or `quick-open "" dark`
after the icon font. Run `tools/test.sh kit pkg/desktop pkg/ui --all-reaching` from `apps/blood`.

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
| Mdow `Palette::get(dark)`, `p.kit()` | `look.Palette.get(dark).kit()` in the app; `kit.Pal.new(dark)` is the kit fallback |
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
| `.italic()` | `.slanted()` |
| `.features("'tnum' 1")` | `.tabular()` (Inter only; Geist Mono's figures are tabular already) |
| `.weight(w)`, `.size(s)` | `.weighted(w)`, `.sized(s)` |
| `MEDIUM`, `SEMIBOLD`, `BOLD` | `kit.MEDIUM`, `kit.SEMIBOLD`, `kit.BOLD` (and `kit.REGULAR`) |
| `TextStyle::line_height()` | `ty.line_height()` (1.25 times the size unless set) |
| `FONTS`, `FAMILIES`, `AppSpec.fonts` | `kit.register_fonts(mut sh, fonts_dir, icons_ttf)` once a window |
| `.tracking(pt)` | none: see Gaps |

A `kit.Type` is a value like `TextStyle`; `ty.font()` is the `ui.Font` for a raw `ui.Style`.
Weights fall to the nearest of 400, 500, 600, 700. The face slots are 16 to 44
(`kit.FACE_SANS`, `FACE_MONO`, `FACE_SERIF`, `FACE_ICONS`); your own fonts start at `kit.FACE_FREE`.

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
| `.pill(range, PillStyle)`, markdown's inline code | `kit.Span { bg: fill, pad: 3.0, .. }` |
| `.strike(range)` | `kit.Span { strike: true, .. }` |
| a link in a paragraph | `kit.Span { link: n, underline: true, .. }` and `kit.link_at(spans, laid, x, y)` in the group's `on_input` |
| `rune::text::measure(s, style)` | `kit.width_of(mut v, s, ty)` |
| `.help_when_truncated(s)` | compare `kit.width_of` with the room you gave, then add the tip |
| `.selectable()`, `.selection_group()` | `kit.Doc`: see "Selectable text" |
| `.text_highlights(..)` (find) | `kit.paint_laid`'s `sel` range and colour, one call a highlight |

`kit.para` and friends return the height they took, so a column of them can be laid out by hand.
The lower layer is `kit.lay(mut v, text, spans, ty, wrap) -> kit.Laid` (lines and runs) and
`kit.paint_laid(...)` (draws a `Laid` on the open group); `kit.index_at` and `kit.word_at` turn a
point into a byte and a byte into a word.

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
| `.border_sides([t, r, b, l], c)` | a `v.paint_rect` strip on that edge (or `kit.rule` / `kit.vrule`) |
| `.shadow(y, blur, c)` | `ui.Style { shadow_dy: y, shadow_blur: blur, shadow_alpha: c.a }` (black only, one shadow) |
| `.opacity(o)` | `ui.Style { opacity: o }` |
| `.hover(c)`, `.press(c)` | `ui.Style { hover_bg: .Some(kit.over(c, fill)), pressed_bg: .. }`: Blood replaces the fill, Rune laid `c` over it |
| `.group_color(c)`, `.hover_group()` | `ui.Style { hover_color: .Some(c), inherit_hover: true }` on the child |
| `.clip_rounded()`, `.clip_y()` | `ui.Style { clip_children: true }` |
| `.absolute(x, y)`, `.pin(..)` | a `v.stack`, with the pinned child in a `Fill` box padded to its place; or `v.paint_rect` / `v.paint_text` for marks |
| `.scroll(ScrollSpec)` | `v.scroll(key, ui.Box {..}) { .. }`; for long lists use `ui.VList` / `v.list`, or reader `kit.rows` for document rows |
| `.hidden()` | don't declare it |
| `.on_press(f)` | `v.on_click(msg)` after the node, or a kit control with a `msg` |
| `.on_secondary_press`, `.on_middle_press`, `.on_double_press` | `v.on_input(\|e\| match e.kind { .Down { button: .Right, clicks } => .Send(msg), _ => .Pass })` |
| `.on_drag(f)` | `v.on_drag(\|d\| ..)` |
| `.on_key(f)` | `v.on_key(key, mods, msg)` on a node, `v.key(key, mods, msg)` for the window |
| `.label(s)`, `.role(r)`, `.a11y_hidden()` | `v.describe(flags, s)` after the node, `v.decorative()`; roles are in "Accessibility" |
| `.cursor(Cursor::Pointer)` | none in `draw`: `Window.set_cursor` from the loop (see Gaps) |
| `tx.instant()` | the default: nothing animates unless a `Style.transition` says so |
| `tx.focus(key, ring)` | `cmds.focus(id)` in `on` |
| `tx.clock()`, `tx.wake_at(t)` | `cmds.after(duration, msg)` |
| `tx.copy(text)` | `tx.copy_text(text)` in Mdow; `Window.clipboard_write` in the toolkit loop |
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
| `scroll_tab_into_view` | `drag.reveal(index, kit.tab_layout(width, count, trailing, drag.width_lock))` when the app opens or selects a tab |
| `SplitPane::horizontal` | `kit.split_pane(mut v, p, key, ratio, kit.split_limits(width, min_first, min_second), wrap, first, second)` |
| `SplitDragState`, `PanelEdge` | `kit.SplitDrag.new()`, `kit.panel_edge(mut v, p, key, value, kit.EdgeLook { label, handle, … }, wrap)`; `drag.apply(act, value, limits)` returns `EdgeWidth` (`Restore` includes the press value) |
| `ImageZoom`, `Preview` | `kit.ImageZoom.new()`, `.reset()`, `.view()`, `.gliding()`, `.poll(now_ns)`; `kit.image_preview(mut v, p, photo_key, label, image_id, natural_size, zoom, reduced_motion, wrap)`; `zoom.apply(act)` gives `ZoomDone` for close/previous/next |
| `PopupMenu`, `PopupItem` | `kit.PopupMenu.at(x, y)` or `.under(rect)`; `menu.push(kit.PopupItem.new(id, title))`; `kit.popup_menu(mut v, p, key, label, menu, minimum_width, wrap)`; `menu.apply(act)` returns `PopupDone.Picked(id)` or `.Closed` |
| `.popup_menu_under`, pointer menu | `kit.opens` or `kit.opens_at_pointer` sends the actual control/point rect; store a `PopupMenu.under(rect)` in the app in response |
| `FindBar` | `kit.find_bar(mut v, p, key, query, kit.FindLook { width, current, count, … }, wrap)` sends `FindAct.Edit`, `.Step`, `.Close`. Pass `.status: .Some(text)` to override the count |
| Settings dropdown and `.picker` | `kit.dropdown` / `kit.select` with `kit.Dropdown { name, shown, … }` sends the button's anchor. Populate a `kit.PopupMenu.under(anchor)` using `.push(item)` |
| `Dialog`, `Popover`, `.content_key`, `.layer_box` | `kit.dialog` / `kit.sheet` / `kit.panel`; declare last and name the content and its focus targets by their stable keys. Quick Open is `DialogLook { width: 600, top: .Some(72), .. }` |
| Settings stepper | `kit.stepper` with `StepperLook`; store `kit.Stepper.new()`, step through `.apply(act)` or `.poll(now_ns, less_enabled, more_enabled)`, and schedule `.due()` for repeats |
| `Switch`, `Checkbox`, `SegmentedControl`, `Keybind` | `kit.switch` (or `kit.switch_with` for custom theme knob and track), `kit.checkbox`, `kit.segmented`, `kit.keycaps` |
| `Tree`, `TreeItem`, `TreeModel`, `TreeSelectCause` | Store and flatten the app's own tree, then `kit.tree_row` over the visible `kit.TreeItem`s in a `v.scroll`. `RowAct.Select { pointer, index }` distinguishes which kind of selection moved; the app handles expand/open/menu |
| `RadioGroup`, `Disclosure`, custom pickers and result rows | `kit.segmented` for fitted radio strips, `kit.disclosure` or `kit.list_row` for custom themes and rows. `kit.list_position` and `kit.tree_key` give keyboard navigation from the current row |
| `score_combobox_match` | `kit.score_combobox_match(lowercase_query, option_text)` |
| `ToastStack` | `kit.Toasts.new()`; `.show(text, seconds, now_ns)` replaces the current text, `.apply(.Page { visible, now })` pauses/resumes, `.due()` is an absolute deadline, `.poll(now_ns)` expires the text, `kit.toasts(mut v, p, toasts)` draws it |
| `.help`, `.shortcut` | `kit.tip(mut v, tips, text, keys, wrap)` on the control, `tips.apply(move act)` in the handler, `kit.tips(mut v, p, tips)` last in the root stack. Schedule a redraw at `tips.due(now_ns)` for the 500 ms delay; neighbouring visible tips have a 300 ms skip window |
| `.on_key` on the window | `v.on_window_key { e => .Some(Msg.Key(e)) }` at the root. `ui.KeyPress` carries `key`, `mods`, and `repeat`; focused and scoped bindings run first |

`kit.Field` is shared with the older `text_input` convenience function. `text_input` lets Blood
own the selection; Mdow's searches and token field use the app-owned state above.

### Which calls each screen uses

The layout and text tables above apply to the `El` builders in all of these files. For focus
and scroll effects use the corresponding `mdow.Tx` methods; keep model changes in the screen
handler and wrap a typed action in the screen's message.

| Rune file | Control and effect calls |
|---|---|
| `ui.rs` | `TabStrip`, item/trailing action and `tab_into_view` → `tab_strip`, `TabItem`, `TabDone.New` and `TabDrag.reveal`. `SplitPane`, `PanelEdge`, range steps and cancellation → `split_pane`, `panel_edge`, `SplitDrag.apply`. `FindBar` and match status → `find_bar`, `FindLook` and `FindAct`. `IconButton` → `chrome_button`. `PopupMenu`/`Menu::from_popup_menu`, help/shortcuts and toast → `popup_menu`, `tip`, `Toasts`. Window keys → `on_window_key`; `.live_region` → `Window.a11y_announce`. `on_drop_files` is below. The app owns native window chrome, window focus and drag requests. |
| `sidebar.rs` | File/outline `Tree`, `TreeItem`, `TreeStyle` and selection causes → `TreeItem`, `tree_row`, `tree_key` and `RowAct`; caller flattens/expands the tree. `virtual_rows`/`scroll_to_row` → `ui.VList` and scroll effects. Filter/clear → `text_edit` and `Field.clear`; `Button` and tablist chrome → `chrome_button` and scoped bindings. File menus → `opens_at_pointer` and `popup_menu`. |
| `quick_open.rs` | Plain `TextInput`/leading icon/type → `text_edit_with` and `Field`; Up/Down/Return → focused keys, `list_position` and scroll-to-item. `Dialog`/scrim/layer → `dialog`; rows and pointer selection → `list_row`, `on_input` and a selected index. `score_combobox_match` → the kit function of that name; app owns filename ranking, Notion and command results. |
| `folder_search.rs` | Filter/clear → `text_edit` and `Field.clear`; spinner → `spinner`; result/section action → `list_row` or `tree_row`, rich spans for matched text, `list_position` and `ui.VList` for stable selection/scroll. Starting/stopping the search and taking the result to a document are app work. |
| `sheets.rs` | `Dialog`/scrim/background press/on-close → `dialog` (560 pt, radius 14, 48 pt caller-drawn header). `Switch`/custom track → `switch`/`switch_with`, `SegmentedControl` → `segmented`, dropdown `PopupMenu::picker` → `dropdown` and `PopupMenu.picker`, `drag_repeat_after` → `stepper` and `Stepper.due/poll`, `Keybind` → `keycaps`. Copy and announcements go to the window loop. |
| `themes.rs` | `TextInput`, `RadioGroup`, `Disclosure`, `Button` → `text_edit_with`, `list_row` or fitted `segmented`, `disclosure` and `action_button`. Hover/press temporary preview → `on_input` and selection in the app; `wake_at` → `Tx.wake_at`. Draw swatches with `v.rect` and method-supplied colors. |
| `welcome.rs` | Skinned `Button` with custom leading/trailing slots → styled `v.row` with `kit.press` and `kit.icon`, or `action_button`/`chrome_button` for standard slots. `scroll`, wrapping recent actions and truncated paths → `v.scroll`, separate rows and `line_middle`. Open commands stay in the app. |
| `zoom.rs` | `Preview`, `ImageZoom`, `.pixels` and `.matched` → `image_preview`, `ImageZoom.apply/poll`, `Window.upload_image` and `View.shared`. Escape/fit, previous/next and focus restoration belong to the zoom action handler. |
| `notion/settings.rs` | Secure `TextInput`/`SecretInput` → `secret_input`, `SecretInput`, the exact field key and `EditAct.Focus`. Use a focused/global Return binding for submit, `action_button` for connect/disconnect, and desktop URL opening for Get a Token. Token storage and validation are app effects. |
| `companion/view.rs` | Auto-grow `rune::text_input` → `editor`, `editor_height`, `TextEdit` and `EditAct`. Context tags/copy/icon/stop actions → `v.row`, `press`, `icon` or `chrome_button`; `Callout`, `Disclosure`, `Spinner` → styled column, `disclosure`, `spinner`. Link/diff/Markdown rows use reader blocks and `kit.rows`; `scroll_wide`, `scroll_xy`, and anchored scroll use the reader's scroll handling. Help, submenu and copied notice use `tip`, `menu` and `toasts`. Key repeat uses host repeat bits or the app's timer. |
| `companion/picker.rs` | `Popover`/`anchor_key` → `panel` from `opens`' anchor; `TextInput` → `text_edit_with`; checked rows/scroll and active item → `list_row`, `list_position`, focus keys and caller scroll-to-item; ranking → `score_combobox_match`. |
| `companion/settings.rs` | Agent/provider `PopupItem`/`PopupMenu`/`menu_label` → `PopupItem`, `PopupMenu`, `dropdown` and app-owned ID/label mapping. Status and wrapping copy are kit text. |

### Linux services

| Rune operation | Blood call |
|---|---|
| Open File, Open Folder, Save File | Worker calls `desktop.open_file`, `.open_folder`, `.save_file` with `desktop.FileDialogOptions { title, directory, file_name, parent, filters }`. The portal returns `Some(path)` or `None` for cancel; errors are separate. `options.filter(name, extensions)` adds a named group. |
| Launch handover | `desktop.single_instance(app, args, cwd)` returns a first-instance `Station` or `None` after forwarding. `Station.serve` on a worker delivers `desktop.Event.OpenArgs(Launch { args, cwd, token })` through `Desk.events()`. Resolve relative paths against `cwd`. This D-Bus service is available independently of Mdow's app-owned socket. |
| Dark mode and reduced motion | `desktop.appearance()` for a snapshot, or `Event.Dark` / `Event.Reduced` on the desktop line. Apply the theme with `Window.set_theme` and motion with `Scene.prefer`. |
| URL, document path, reveal | `desktop.open_url`, `desktop.open_path`, `desktop.reveal_path` from a worker. OpenURI uses the portal; local documents use `xdg-open`; directories and executable files go through FileManager1 reveal. |
| Clipboard and drop | `Window.clipboard_read`/`clipboard_write`; `Shell.on_drop(msg)` then `Window.take_drop()` or `ui.take_drop_at(Runner.window_handle(id))`. The raw event is `EV_FILE_DROP`. The Wayland host reads the data pipe without waiting for completion. |
| Raise and opening a link with a token | Call `Window.raise(forwarded_token)` on the target window, or `Window.raise("")` for an in-app press. For a link, call `Window.activation_token()` on the initiating window. If `true`, handle `Shell.on_activation_token(msg)` and drain `Window.take_activation_token()`. When present, set `XDG_ACTIVATION_TOKEN` in the `xdg-open` **child** environment. If `false` or the result is `None`, launch without a token. See [`pkg/ui/PATCHES.md`](../pkg/ui/PATCHES.md) for handle variants. |

## Gaps

Each of these is something a person would notice.

- **A paragraph needs its width.** Rune wrapped text at whatever width layout gave it. Here the
  caller passes points. Get it wrong and text wraps short of its card or runs under its edge.
- **Letter spacing.** `TextStyle.tracking` has no equivalent. Mrow sets −0.2 on the 5 and 8 point
  initials in the smallest avatars; they draw a fifth of a point looser.
- **About a thousand different words a window.** The toolkit's measure cache holds 1,024 strings;
  a wrapped paragraph measures each word once. A window showing more than that many distinct
  words at once (a very tall window of dense prose) wraps the overflow by estimated widths, so
  some lines break a word early or late until it scrolls.
- **Layout.** Arbitrary flex growth ratios, margins and wrapping rows need widths or row breaks
  computed by the caller. A node has one black shadow. Tooltips are inserted on the deadline
  with no Rune-style entrance animation.
- **The pointer's shape.** No `Style.cursor`: the I-beam over text and the resize arrows over a
  divider have to be set from the loop with `Window.set_cursor`.
- **Baselines.** `label`, `line`, `line_aligned` and `face` move their box by up to half a point so
  that the words' baseline falls where Rune puts it; a node's own rect moves with it.
- **Scroll bars.** `View.scroll` supplies scrolling but there is no Rune-style draggable,
  auto-hiding scrollbar yet. A caller can inspect the current offset via `Scene.scroll_of`.
- **Keyboard and screen readers.** Programmatic field focus uses `Cmds.focus`; changing
  `focused` alone does not request host focus. Custom text fields publish their label/value,
  but not an editable accessibility text range. The toolkit's roles cover basic controls;
  tab, tree row, separator, combobox and radio roles are approximations, the focused field has
  no active-descendant reference to the selected option, and AT-SPI is disabled in the vendored
  Linux build. Native IME candidate placement and composition still need a live input-method check.
- **Secrets.** No clipboard, history or accessibility value is exposed. Blood's owned `str`
  is not zeroized when freed, so this is not the same memory contract as Rune's `SecretInput`.
- **Tabs and zoom.** The strip supports local reorder and wheel scrolling; it does not spring
  neighbouring tabs or auto-scroll during a drag. Dragging out of the strip does not tear tabs
  into windows. Zoom supports wheel, Ctrl+wheel, drag and double-click; Wayland pinch gestures
  are not exposed. Eased zoom is a 300 ms interpolation rather than Rune's spring; the shared
  image's return transition has not been proven in a complete reader scene.
- **Combobox Unicode.** Blood's lowercase mapping lacks context-sensitive final sigma.
- **Linux services.** The file dialogs accept one selection. The caller may supply an existing
  exported parent identifier; the toolkit does not export one. `pkg/dbus` cannot pass FDs,
  so opening a local path cannot use portal OpenFile. Local file drops are Wayland only and
  accept UTF-8 local `file:` URIs. Without a D-Bus session, the station lock prevents a second
  instance but cannot relay its arguments; Mdow's app-owned socket has its own contract.

### Reference captures

Compare the `window` page to Rune's `files`, `search`, `split`, `themes`, `notion-connect`,
and `companion-demo`. The reference trees have 28 pt tabs, a 7 pt split handle, 8/10 pt
sidebar/companion handles, 26 pt file rows, 24 pt search hits, and a 224 × 28 pt file filter.
The gallery illustrates the controls independently of their screen-owned layouts.

The `sheet` samples compare the Settings header, 560 pt surface, segmented control, stepper,
dropdown, and 36 × 16 pt switch in both themes. The `quick-open` samples use the reference's
600 pt width, 72 pt top inset, 30.75 pt field, and 36 pt rows. Their shorter list is fixture
content. `image-zoom` uses the Rune fixture image at 640 × 360 pt, centered at 100%, with the
169 × 32 pt toolbar inset 12 pt from the bottom. The gallery has no underlying document to
show through the scrim. Dark overlays and selection washes render somewhat brighter in Blood.

## Traps

- Plain `blood test` may refuse to link (`TLS definition ... mismatches non-TLS reference`) or
  fail to find `libwgpu_native.so`. `tools/test.sh` sets the linker and rpath for native tests.
- `str` never copies, so a struct with a `str` field can't derive `Copy`: keep numbers in `Copy`
  structs (`kit.Icon` holds a code point) and make the text when you need it.
- `block_expand` and `view_escapes` reject some combinations of nested control blocks and
  captures. Forward a layout callback as its own trailing block (`{ mut v => body(mut v) }`);
  register the find bar's shortcuts in its scoped row rather than capturing them again in
  a nested key callback.
- `call_aliases` rejects borrowing `item.id` into a row while its body captures `item`.
  Clone the key into a local first. `TextEdit { … }` is private outside its defining file;
  start with `TextEdit.new` and apply changes through its methods.
- A suffix of a borrowed `str` in `desktop.portal_request` could not be sent through `.replace`
  (`view_escapes`); the unique-name component is assembled from validated ASCII bytes.
  A `try` over multiple error tags needs an explicit `Option<T>` to discard them, as in the
  fixture's readiness polling.
- `text[a..b]` traps if `a` or `b` falls inside a letter. Step with `kit.next_boundary` and
  `kit.prev_boundary`, or `text.floor_char_boundary(i)`.
- `v.paint_rect` and `v.paint_text` must come before the first child of the group they paint on,
  and text always paints over rects in the same group, whatever order you call them in.
- A text box narrower than its words by more than a point is cut with "…" by the host. Leave a
  couple of points of slack around a run you measured in pieces.
- `git checkout <file>` in a worktree with uncommitted patches loses them. Commit early.
