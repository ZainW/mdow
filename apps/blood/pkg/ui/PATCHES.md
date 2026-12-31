# Patches to the vendored toolkit

`pkg/ui` is vendored from v0.0.28 (`c3b7430d145ebedb7248e0b92a86780d14c8c211`), plus the
changes below. Each is here because Mdow can't be drawn or run without it. An update of the
vendored copy has to carry these diffs over.

Two sets: the app shell's hooks (window placement, capture, quit), and the kit's (fonts, pointer
details, and Wayland's scale, input method and file drops). Where a patch changes more than the
Linux host (`linux/`), its heading names the files; none changes the ABI structs or the Mac and
Windows hosts, whose new calls answer that they can't. "The tests", at the end, says what the
suite's verdict is.

Upstream v0.0.26's changes since v0.0.25 (InputMask and secondary-click routing, line-height pitch
and untrimmed clipping in the shapers, target_px projection, Wayland clipboard/keymap/IME fixes and
the shared host plumbing) are taken in the vendored copy; the bullets below are the local changes
that remain. Its Compose-aligned settle thresholds are left out: `eps_of` keeps 0.001 for fractions
and 0.01 for lengths so fades and slides still end when Rune's do (the motion plays match the 0.0.25
results).

Upstream v0.0.28's changes since v0.0.26 are merged in as well: the field/field-stop work
(`slab/field.blood`, `slab/field_stops.blood`, single-line field centring/caret/selection and
punctuation word boundaries), Scroll/List `border_w` inset, the alert API (`UI_EV_ALERT = 21`),
Mac alert/headless/policy changes, Windows renderer updates, and the new engine wheel notch/page
easing (`Input.Wheel.notch`/`page`, `motion.WheelDeltaKind`, `ScrollAt.wheel`). The local
decisions that remain in 0.0.28:

- **Wheel notch stays off in Mdow's hosts.** `Input.Wheel` and the engine's notched-wheel ease are
  present (and upstream's synthetic `wheel_ease_tests` pass), but `linux/wayland_linux.c` and
  `linux/x11_linux.c` keep the fork's gains and 24 pt/notch distances without `UI_WHEEL_NOTCH`, and
  `mac/shell_mac.m`'s `pack_wheel_mods` never sets `UI_WHEEL_NOTCH` (only `UI_WHEEL_PRECISE`
  for precise deltas). Mdow's app paths therefore get `notch == false` and keep 0.0.26's exact
  wheel distance and `kit/rows` glide, with no second easing. `linux_shell_tests` pins the host
  mods/distances (and that Wayland `axis_discrete` is ignored while finger/continuous sets
  `UI_WHEEL_PRECISE` with the 12x touchpad gain); `mac/smoke_mac.m`'s phase test pins the Mac
  packing. The Windows host keeps upstream's notch bit because Mdow doesn't build or run there.
- **Linux `text_linux.c` stays the fork's.** Its font fitting, RTL shaping, vclip logic and
  `emit_wrapped` are kept whole; upstream's extraction into `ui_clips.h` helpers and its wrapped
  line `text_align`/RTL leading-space trimming are refused (Mdow's wrapped lines stay at the box
  leading edge, as in 0.0.26/Rune). `linux_shell_tests` slices the fork's `norm_line_metrics` into
  its `emit_wrapped` probe and pins that behaviour.
- **Linux/Wayland/X11 host stays the fork's.** The fork's wheel gains/deltas, horizontal wheel,
  IME, file-drop, activation-token, `MAX_IMAGE_DIM` and shell patches remain; upstream's
  `blood_ui_show_alert` stubs are taken. `ui_host_abi.h` keeps upstream `UI_EV_ALERT = 21` and
  renumbers the fork events to `UI_EV_FILE_DROP = 24`, `UI_EV_ACTIVATION_TOKEN = 25`,
  `UI_EV_PINCH = 26` (matching `window/drop.blood`, `window/activation.blood`, `window/core.blood`
  and the embedded define in `linux_shell_tests`). `step.blood` takes upstream's
  `next_wheel_probe` routing and extends it to `Input.Pinch` (probe role `.Wheel { x, y, idx,
  owner }`).
- **Scroll/List `border_w` inset, single-line field centring and punctuation word boundaries** are
  taken as upstream code/tests; they don't change Mdow's screens: no `v.scroll`/`v.list` in
  `app`/`kit`/`reader`/`companion` sets `border_w` (all are 0), and Mdow draws/edits with its own
  `kit/fields.blood` editor and `kit/text.blood` word logic rather than `ui.TextField`/`View.field`
  / `ui.edit_step`/`ui.edit_run`.
- **Mac renderer files.** `mac/metal_mac.m` stays the fork's renderer with `MAX_IMAGES` set to
  `UI_MAX_IMAGES` and ABI stubs `ui_metal_atlas_overflows`/`ui_metal_dropped_glyphs` returning 0;
  it also takes upstream's explicit CoreText kerning switch for `-kern` and `kern=0`.
  `mac/shaders_metallib.inc` and `mac/shaders.metal.inc` are the fork's (upstream changed only the
  generator comment and no shader source, so the fork's metallib with hash `e9b6ed...` was kept and
  not rebuilt). Upstream removed `build-shaders.sh` and `mac/build-metallib.sh` (moved into
  `blood-dev`); both scripts are kept here because the README and tests use them.
  `mac/shell_mac.m` merges upstream alert/headless/policy changes
  with the fork's desk/web/drop/tip/own-menus/`pass_keyboard_on` patches. `mac/smoke_mac.m`
  takes upstream's checks (adapted to the fork's no-notch wheel packing); `mac_smoke_tests.blood`
  stays at our 0.0.26 version (upstream's renderer-internal subpixel/kern tests are left out);
  `mac_alert_tests.blood` is kept (asserts `UI_EV_ALERT == 21`); `mac_shell_tests.blood` takes
  upstream's new app-menu/close-key tests and helper updates. These Mac files were not compiled on
  this Linux machine.
- **Deleted vendor dirs/files stay deleted**: `android/`, `web/`, `terminal/`, `examples/`,
  `desktop/`, `android_vk_tests.blood`, `linux/a11y_linux.c`, `linux/shaders_wgsl.h` (and the
  test lines about files that aren't vendored, including the Android block in
  `field/offsets_tests.blood`).

Dropped in the v0.0.25 update because upstream v0.0.25 provided them: right and middle buttons, pointer
and wheel modifiers, `wp_cursor_shape_v1`/X11 cursor shapes, and the `smoke_linux.c` PNG pixel-free
order.

## The app shell

- `linux/shell_linux.c`: `blood_ui_interface_setting` reads the two GNOME theme
  keys and the boolean `overlay-scrolling` through optional libgio, checking the schema before
  opening settings.
- `linux/shell_linux.c`, `shell_linux.h`, `wayland_linux.c`, `x11_linux.c`: the Compose
  table is opened and a Wayland keymap is compiled on the first key or modifier, not before
  the first frame; an early key compiles both before it is read, and a modifier held across a
  keymap change is replayed onto the new keymap's state. Launch 255.6 to 241.7 Minstr.

- `linux/wayland_linux.c`: the pointer's place is told as it enters, so a window that opens under a
  resting pointer scrolls and lights without a motion first; and a touchpad's deltas get the gain of
  12 that Chromium and Rune give them on Wayland.
- `view.blood`, `step.blood`, `slab/memo.blood`: hover queries record their result so a hover change
  rebuilds only when `hovered`, `is_hovered` or `hover_within` would answer differently. Fast
  hover-only Paint also handles `inherit_hover`, `hover_opacity` and `pressed_opacity` through
  `sync_hover_effects` and `project`, keeping the cheap `sync_hover_state` path when no state opacity
  is present. Tests cover unrelated hover moves staying Paint and inherited hover styles.
- `view.blood`, `slab/memo.blood`, `scope_tests.blood`: `View.scope_memo` keeps a child `MemoBook` in a
  `std.hot` box across frames (`scope_memo_new`/`advance`/`drop`, `MemoBook.new`), so `View.begin_memo`
  and memoised rows replay inside app scopes; `View.scope` still marks child memos uncached. A test covers
  a replay and a rebuild when the stamp changes. Row memoisation took scroll Minstr/s from 709 to 566
  (long), 234 to 216 (features) and 58 to 48 (hover) against r25-start.
- `slab/memo.blood`: memo capture and replay copy node column tails and sidecar records in bulk before
  patching indices in the placed slice, instead of pushing each item individually; declarations and
  sidecars are unchanged. Tests cover replay and sidecar placement through `ui` memo tests.
- `slab/slab.blood`, `gpu/abi.blood`: `ui.Style` and `ui.Color` hash through fixed-lane mixes over exact
  canonical float bits (four multiply lanes for `Style`, two packed words for `Color`) instead of derived
  serial FNV chains. Equality stays exact; the intern tables hold the same values.
- `routing/authority.blood`, `authority/contract.blood`, `routing/routes.blood`, `routing/ephemera.blood`,
  `step.blood`: membership tagging takes node roles (draggable, input-handler, field, right-click) from the
  flags already stored in `mark_paths` rather than binary-searching `Decl.marks` for every node; `Owner.same`
  inlines the two-word identity comparison through hot routing and input paths, and `members_fingerprint`
  folds `input_mask` into the existing hash word instead of adding a mix per member.
- `routing/projection.blood`: `commit` keeps `shown.exit_transition` sparse until a fade needs it (the
  iterator and `Shown.exit_transition_at` treat missing entries as `.Inherit`, and `slab/motion.blood`
  pads before writing ghost entries); `project_frame` reads each node's sorted mark group once per frame
  instead of binary-searching marks per node and per hit.
- `canvas.blood`: `in_clip` checks all eight float lanes with one SIMD range compare and skips the bounds
  walk for finite, non-overflowing unclipped strokes; `Pt.new`, `Pt.mid` and `Pt.dist` are marked inline
  so tiny geometry helpers stay folded into canvas callers.
- `routing/projection.blood`, `slab/motion.blood`, `motion/style.blood`: projection reads each active
  motion property and style-surface id once per frame instead of probing every node for every lane, and
  `Tracks.style_change` skips lane probes for nodes with no track (`Tracks.has_any`). Restoring morphs
  and active style tracks, including returning fill ghosts, keep the original work; `ui` motion tests cover
  both.
- `step.blood`: `Scene.preference` reads what `Scene.prefer` set, so a list that eases by itself can stop.
- `pump.blood`: let Mdow's offscreen window route secondary clicks through the same input driver as the host.
- `step.blood`: apply a focus request between frames, after the target has been drawn and the input pump has finished.
- `step.blood`: `Scene.wants_frame_at_same_time` tells a capture with a frozen clock about
  pending work, scroll changes and deferred pointer leave. `wants_frame_now` still includes motion.
- `app/runner.blood`: `Runner.next` lends the draw callback mutable state so Mdow can
  swap a review window’s selection and panels into the shared app around a read-only draw.
  `app/runner_tests.blood` uses that signature for its named callback.
- `app/package.blood`: allow the runner tests to provide the existing `ui.WindowHost`
  service when `ui.app` is a workspace dependency. No additional foreign symbols.
- `app/guide_tests.blood`: the example entry is no longer a root when imported;
  take `ui.WindowHost` from the caller so `blood lint app` can check the dependency.
- `linux/shell_linux.c`, `shell_linux.h`, `wayland_linux.c` and `x11_linux.c`:
  optional hooks for fractional capture scale, setting the app ID before mapping,
  routing Ctrl+Q to the app (the host turns it into a window close), tracking
  position-only X11 moves and WM state, and a scoped native window borrow for
  activation and X11 placement. Implementations live in `app/linux/`.
- `linux_shell_tests.blood`: the two tests that compile `key_down_sym_repeat` on its own declare
  the optional quit hook above.
- `linux/wgpu_linux.c`: after PNG's Sub filter, flat areas often fill a whole 258-byte
  deflate match. Check that length with `memcmp` before extending shorter matches byte by byte.
  Adler-32 uses 32-byte weighted sums so the compiler can vectorize the loop.
  Each PNG chunk uses a local lookup table to update CRC-32 one byte at a time.
- Tests of files that aren't vendored are gone: `android_vk_tests.blood`, and the lines about
  `examples/smoke.blood` and `tools/ui-preview/build.sh` in the Windows, macOS and rounded clip tests.

## Fonts

### Bidirectional text (`linux/text_linux.c`, `shell_linux.c`, `text/measure_cache.blood`, `view.blood`, `gpu/paint_text.blood`)

Linux links FriBidi. `View.bidi_levels` queues a paragraph alongside the width requests.
The unused face `UINT64_MAX` of `field_offsets` returns its embedding levels with the
paragraph direction in bit 7. `kit` reorders the lines once wrapped. `PaintText.rtl`
(alignment code 3) asks HarfBuzz to shape an already resolved odd run, even if it
contains only brackets. The host also resolves and truncates single-line labels.

### A variable font's weight (`linux/face_style_linux.h`, `text_linux.c`, `wgpu_linux.c`, `shell_linux.c`)

`Window.font(slot, path, weight)` took `weight` only to choose among a family's files through
fontconfig. For a font *file* it was dropped, and a variable font drew at its default weight:
Inter and Geist Mono are one file each, so Mdow's 400, 500, 600 and 700 all drew as 400.

Now a slot registered from a file remembers its weight and sets the file's `wght` axis:

| `weight` | `wght` |
|---|---|
| 0, 1, 2, 3 | 400, 500, 600, 700 |
| 10 to 99 | ten times it (45 is 450) |
| anything else | the file's default |

A static file ignores it. A family name (no `/` in the spec) goes through fontconfig as before.
`blood_linux_font` used to clamp `weight` to 3; it now passes up to 255 through.

### Optical size

A registered file with an `opsz` axis has it set to the point size it is drawn at, as CSS's
`font-optical-sizing: auto` and Rune's `OpticalSize::Auto` do. Inter's letters at 12 pt and at
27 pt are different drawings; without this every size used the 14 pt one.

### A slant for fonts with no italic (`#oblique`)

A spec ending in `#oblique` (`".../InterVariable.ttf#oblique"`) draws the file leaned 12 degrees,
FreeType's own synthetic oblique and the angle Rune uses. Advances don't change. A slanted run's
clip is widened by 0.22 of its size so the last letter's lean isn't cut. Real italics
are their own files in their own slots and need none of this.

`#italic` after an installed family's name (`"Georgia#italic"`) asks Fontconfig for its italic, and
leans the upright when it has none. The file the shaper takes for a slot is the one the measurer
opens: it used to ask Fontconfig by itself, and could be given another.

### A line isn't cut at its own top and bottom (`linux/text_linux.c`)

A run was clipped to its rect, so a label whose line is about as tall as its letters lost the ends of
its "g" and the ring of its "Å": 13 points of text in 13 points of line, as in a segmented control. The
clip of one line now reaches half the text's size further up and down. What holds the line still cuts it.

### OpenType features (`Window.font_features` on Linux)

`blood_ui_font_features` was a stub that returned 0 on Linux. It now takes HarfBuzz's feature
syntax, comma separated (`"tnum"`, `"-liga"`, `"ss01=1"`), up to 8 features and 95 bytes a slot,
and both the shaper and the measurer shape with them. Mdow uses `tnum` for every number that
changes in place. Setting features forgets the measured widths of that window's text.

### A font's own box (`view.blood`, `wgpu_linux.c`)

`View.font_box(font)` answers a face's ascent, descent, cap height, the place and thickness of its
strike, and the window's scale. A line of a paragraph is placed by them, and rules under words
land on whole pixels.

### What a font lacks (`text_linux.c`, `wgpu_linux.c`, `face_style_linux.h`)

A character missing from a face drew as an empty box, or in whatever single font was found first,
and was measured in another. `ui_text_stretch` now cuts a run wherever the face has to change, for
the shaper and the measurer alike: the face registered with `#fallback` after its path, then DejaVu
Sans, Noto Sans, Noto Sans Symbols 2 and Symbols, DejaVu Sans Mono, then Fontconfig's own answer.
That is Rune's order, so advances match it. Emoji, mathematical letters and the Mac's key signs go
to the fonts Rune picks for them, bold and leaned text takes bold and leaned stand-ins, and a run in
a monospaced face keeps to its cells: two for an ideograph or an emoji, one for anything else.
`View.font_routes` and `route_box` tell a paragraph which such faces a text needs, since emoji and
maths make a line taller.

### Emoji in colour (`shaders.wgsl.inc`, `wgpu_linux.c`, `text_linux.c`)

Colour glyphs drew as nothing. Bitmap colour fonts (Noto Color Emoji) now go to an atlas of their
own, 1,024 texels square (binding 9; a glyph instance of polarity 3 samples it). Binding 10 is the
active target's pixel size (`target_px`), shared by the vertex and fragment stages (the Mac's
`proj_px`/`target_px` at vertex/fragment buffer 4). The colour atlas is emptied and filled again
when full. Fonts whose colour is in outlines (COLR) still draw their plain outline.

### A letter's place inside an Arabic word (`field/offsets.blood`)

A prefix cut between two joined letters was measured with its last letter in its wide final form,
so stops inside a word ran past the next. It is measured with a joiner (U+200D) after it.

### One style for the shaper and the measurer

The Linux host opens each font twice: `text_linux.c` rasterises, `wgpu_linux.c` measures. Both now
read a slot's style (`UiFaceStyle`: weight, slant, features) through `ui_text_face_style` and set
the face with the one helper in `face_style_linux.h`, and the measurer's sized-font cache is keyed
by the style as well as the file, since one variable file is now several faces. System faces
(slots 0 to 15) have no style and measure and draw exactly as before.

### A clickable box can show the ring (`routing/projection.blood`)

Tab reaches any node with `on_click`, but `is_focusable_node` knew only `button`s and nodes with
`on_input`, so a `row` or `stack` that is a control had the keyboard and drew no ring. It counts a
node with a message too.

### 4,096 wrapped lines

`MAX_LINES` in `text_linux.c` was 64: a wrapped run stopped drawing after its 64th line. A long
comment, a job's log or a file in Ask is more. It is 4,096 now.

## Pointer

### The horizontal wheel

Wayland's horizontal axis and X11's buttons 6 and 7 were ignored. They now arrive as the wheel's
`dx` (`HostEvent.a`), and a touchpad's deltas are marked `WHEEL_PRECISE`. The engine's own scroll
containers still scroll only vertically: `kit` moves the tab strip and wide code with `dx` itself.

## Wayland

Wayland is the one Linux target. The X11 backend still compiles and keeps the pointer patch above;
nothing below was added to it.

The protocols here are `wayland-scanner` 1.26 output in `linux/third_party/`, and the code of all but
`xdg-shell` and `xdg-decoration` is compiled into `wayland_linux.c`, their one user, not `protocols_linux.c`: the vendored tests
link the shell with a fixed list of files, so a protocol that needed its own would break them.
Each is used only when its headers are there and the compositor offers it.

### Fractional scale (`wayland_linux.c`, `shell_linux.c`, `shell_linux.h`, `ui_linux.h`)

The host knew only `wl_output`'s whole-number scale, so on a screen set to 1.25 or 1.5 it drew at
2x and the compositor scaled the picture down: soft text, and four pixels drawn for every 1.5
shown. With `wp_fractional_scale_v1` and `wp_viewporter` the window now draws a buffer of exactly
round(points x scale) pixels at buffer scale 1 and a viewport says how large it is. A change of
scale (the window moved to another screen, the setting changed) resizes the buffer and sends the
app a resize, so text is drawn again at the new scale. Without both globals the old whole-number
path runs.

### Typing through an input method (`wayland_linux.c`, `shell_linux.c`, `third_party/`)

The text-input-v3 code was there and compiled out, because its generated header wasn't vendored.
It is now, and three faults in it are fixed:

- `enable` went out with every move of the caret. That request forgets everything the input method
  knows, so a half-typed word would be dropped at each keystroke. It goes once when a field takes
  the keys; after that only the caret's rectangle is sent.
- A field focused before the input method had turned to the window (always so at launch) was never
  enabled, since `enable` only counts after `enter`. The caret the app last asked for is kept and
  sent on `enter`, and again when the window gets the keyboard back.
- `blood_ui_set_ime_cursor` returned 0 for a headless window, so the engine offered the caret
  again every frame and never settled. It takes it, as `set_cursor` does. This is what failed
  "Round 21: end-to-end View.field IME".

Checked under a private headless sway with a fake input method (`kit/tools/wayland`): the composing
text shows underlined in the field and the committed word lands in it.

### File drops (`wayland_linux.c`, `shell_linux.c`, `window/drop.blood`)

The Wayland data device accepts `text/uri-list` with the copy action. Its receive pipe joins
the display poll with bounded, nonblocking reads; the offer is finished on EOF and released on
cancellation, failure, timeout or close. `EV_FILE_DROP` wakes the loop. `Window.take_drop()` (or
`ui.take_drop_at(handle)`) drains decoded local paths in order and ignores comments, remote URIs
and malformed entries. The text clipboard still uses its own selection and MIME negotiation.
`ui.app.Shell.on_drop(msg)` routes the notification to the app's handler.

## The focus ring's look (`slab/slab.blood`, `gpu/encode.blood`, `step.blood`)

The engine draws the keyboard's focus ring itself: the theme's text at 0.8, 1.5 points wide,
standing 2 points off the control. Mdow's is 2 points of its accent, 2 points off, and nothing in a
`Style` could say so. `Scene.set_focus_ring(color, width, outset)` sets the ring for a scene
(`kit.focus_ring` calls it); a scene that never calls it draws the ring it always did. The ring
reaches at most the 4 points every focused quad reserves (it was 3.5).
A scene with its own ring draws it round every focused control that has a press or a `View.name`
(a field shows its caret instead), without the control's style naming itself in `focus_for`, and no longer fills the control as if it were pressed.
`Style.ring_at` is one control's own distance: 4 points out, or within it. The look is kept when the two
poses swap (`Shown.keep_ring`): it was set on one of them, so every other frame drew the engine's own.
A row or column with a press, which Tab reached, was not a control the ring or a focus request would
have (`is_focusable_node`).

## A name and a place for a screen reader (`view.blood`, `a11y.blood`)

A node's accessible name was its own text and nothing else, so a control drawn from several
nodes (an icon, a label, a count) had none, and only a list's rows knew their place in a set.

- `View.name(text)` names the node declared last, in place of its text. The name of a field set
  this way wins over the label it shows as its placeholder.
- `View.position(pos, of)` says where the node stands in its set: a tab, a menu item, a tree row.
- `View.describe_switch` takes a control made by `on_click` as well as a `button_box`.
- A row, column or stack that has a name and is itself `DISABLED` is read as a button. It has no
  press message, which is what made it one, so it was read as a group.

All of them are marks like `describe`'s; the node record handed to the host is unchanged (the name
goes where the label went, the place where a list row's went). Roles are still the engine's twelve.

## Paste for a node that takes its own input (`view.blood`, `step.blood`, `slab/field.blood`)

The toolkit reads the clipboard only for its own single-line field, and its multi-line editor is
drawn but not typed into by a live window (nothing outside the tests calls `edit_document`). The
kit's editor is therefore a node with `on_input`, which had no way to the clipboard. On the paste
chord (Cmd+V; Ctrl+V on Linux) the focused `on_input` node is now handed `InputKind.Paste { text }`
in place of the chord's `Key`. The host is asked for the clipboard at the same point it is for a
field; with no host (a headless scene) the text is the scene's own `clipboard`, as it is for a
field. All of it is on the Blood side.

## What layout made of a node, back in `draw` (`view.blood`, `step.blood`)

A draw could not learn where layout put anything, so nothing drawn could be sized or placed by
another node, and a virtual list could not correct an estimated row height (`VList.measured`
wants the scene's own tables, which only the loop that owns the scene has). Four calls, all in
Blood:

- `View.rect_of(id)` answers with the rect the last layout gave node `id`, if the draw before
  asked too. The first ask answers `.None`; the scene then draws once more, and again whenever an
  answer turns out wrong, four times in a row at most.
- `View.size_of(id)` is the same for the size alone: the node moving asks for no further draw.
  A list's rows are asked this way, so scrolling costs one draw.
- `Feel` (`slab/feel.blood`; `Scene.feel`, `WindowSpec.feel`): how a window answers, off by default and all on
  in Mdow, so it moves as Rune's does. What a message starts leaves from the last frame shown; what leaves inside
  something that leaves goes with it; a fade with `MotionPref.Reduced` is eased over .18 s; a hover goes over .1 s
  and a press comes and goes on springs of its own, .1 s and .25 s; and what's held looks pressed only under the
  pointer. It's called from `slab/motion.blood`, `routing/projection.blood`, `routing/ephemera.blood` and
  `step.blood`. `feel_tests.blood` has its tests, and upstream's motion tests pass as they are.
- `View.last_rect(id)` answers like `rect_of` and never asks for a draw: `kit.rows` notes with it
  where each row's texts stand, for finding the letter under the pointer.
- `View.tell(msg)` sends `msg` to `on` once the frame is laid out, by the queue `Cmds.after` uses
  with no delay. A draw run to look something up (an input probe) tells nothing. What is told inside
  a `View.scope` goes through its `wrap` like the scope's other messages.
- `View.input_pointer_only` (`view.blood`, `routing/routes.blood`): a node with an `on_input` that the pointer
  alone uses, left out of the Tab order. A tip on plain words made them a stop.
- `View.input_keeps_focus` (`view.blood`, `accept_input_down` in `step.blood`): a press the node takes leaves the
  keyboard where it was, for a scroll bar beside a search field.
- `Drift.Breathe.behind_ns` and `Drift.Radar` (`canvas.blood`): strokes that breathe one after another,
  and the dots of rune-kit's spinner. Both step 30 times a second, and a window in which nothing else moves
  is painted only as they step (`Decl.drifted` in `slab/slab.blood`, `moving` in `step.blood`).
- `View.still` (`view.blood`): whether the window was asked for less motion. `Scene.prefer` (`step.blood`) has a
  window that asked drawn again when the answer changes.
- `View.spring_from(name, from, …)` (`view.blood`, `motion/book.blood`): a number for something that comes into an
  open window, which starts at `from`. A tab grows with it.

`View.scope` hands all four to its body's view and back, wrapping what the body tells.

`kit.rows` uses the last three: it asks each built row's size, and tells its `Rows` when one differs
from the index.

## A wheel passed on reaches the node under it (`step.blood`)

The wheel was offered to the topmost `on_input` node under the pointer and, when that node
answered `.Pass`, went straight to the toolkit's own scrolling. A node that only watches the
pointer (a button with a tip, a tab) therefore swallowed the wheel for anything it stood in: a
list `kit.rows` scrolls from an `on_input` of its own, and would not scroll with the pointer on
such a button. A passed wheel is now offered to the next `on_input` node under the pointer, and
so on down, before the toolkit scrolls. In Blood.

## A list's view and group heads (`slab/fenwick.blood`)

`VList.set_view(view, over)` changes the viewport's height without rebuilding the index (the
fields are the package's own), and `VList.head_of(row)` is the group header a row stands under,
which scrolling a row into view under a pinned header needs.

## Enough widths for a page of prose (`text/measure_cache.blood`)

The measure cache held 1,024 strings a window and took 256 new ones a draw. A document measures
prose word by word, and a page of it with the rows built beyond each edge is more than that, so
lines broke at guessed widths. It holds 16,384 strings (1 MB) and takes 4,096 a draw now; its
storage still grows only as it is used. Two tests that spelled out the old numbers spell out these.

## Signed layout offsets (`slab/slab.blood`, `slab/layout.blood`)

`Style.offset_x` and `offset_y` move a box and its descendants without moving its siblings.
Mdow uses them to scroll and reorder tabs in a clipped strip, and to pan a zoomed picture
past the top or leading edge. Layout, pointer hit testing and accessibility all see the shift.
The four tests that pin the size of `Style` say 480 bytes: upstream v0.0.25's 456, the two signed
offsets, `border_exact` and `shadow_tint`.

## Unhandled window keys (`view.blood`, `slab/slab.blood`, `step.blood`)

`View.on_window_key` is a single fallback for unhandled presses after focused inputs, scoped
bindings and toolkit navigation. `KeyPress` carries the key, modifiers and the host repeat bit.
Tab reaches it when Control, Command or Option is held; plain Tab only ever moves the focus.
`Scene.begin_routing` takes `repeat`, so a test can hold a key.
A window without a single `on_input` node takes a shorter way through `begin_input_with_meta`; that
way passed the fallback by, so the Keyboard Shortcuts window heard no keys.

## Pressed, but no Tab stop (`view.blood`, `routing/routes.blood`, `a11y.blood`)

Every node with a press was a Tab stop. `View.pointer_only()` leaves the node declared last out of
the Tab order: a row that passes its press on to the switch in it, the options of a list whose field
keeps the keyboard, the swatches the arrows walk. One without a name isn't a button to a screen
reader either.

## Tab into what is scrolled away (`step.blood`, `routing/projection.blood`)

The Tab order held only what was in sight, so nothing below the fold of a scroll view could be
reached from the keyboard. Tab now stops at such a control too, and scrolls its view to show it
first. A view behind a modal's backdrop is still left alone. Coming into a view from outside, Tab
starts at the first stop that isn't above what shows of it (Shift+Tab: the last not below), as Rune's
does. A `View.list` scrolls itself, so its owner asks `Scene.tabbed_into` after each frame where the
stop Tab went to stands, and scrolls to it. A link in a text (`View.keys_only`) counts as the text,
as in Rune: Tab passes it by, and has it shown, when that is so of the whole text, and going on to
another link of the same text scrolls nothing. When the row that had the keyboard is scrolled so far that
it's no longer built, the next Tab goes on from the end of the list that row was past.

## Pixels as Rune draws them (Linux)

Mdow's screens are compared with the Rust app's pixel by pixel (`parity/PIXELS.md`). These rules make them agree.

- **Colours are mixed as the bytes on the screen are** (`shaders.wgsl.inc`, `wgpu_linux.c`, `paint_linux.c`), as Rune,
  Skia and browsers mix them, and not in linear light: the target is a plain 8-bit one and `shown` encodes each
  colour. A letter's coverage gets Rune's own correction. Metal does the same (`blend_srgb`). HLSL still mixes linear light, and
  `build-shaders.sh --check` knows the difference.
- **Boxes meet the pixels** (`routing/grid.blood`, `slab/slab.blood`, `gpu/`). Layout stays fractional. What a row
  paints goes to the nearest whole pixels, one centred in a box that paints keeps equal gaps, and one that moves
  comes to the grid over its last pixel. `Shown.at` is where a row is drawn, `Shown.grid` the pixels to a point.
- `ui.PaintRect.edges` says how a mark meets them: `.Foot` lies over its row's last pixels, `.Around` stands outside
  its rect. `ui.PaintText.on_pixel` puts a line's baseline on a whole pixel.
- **A border is whole pixels thick**, at least one, and lies over the fill. `Style.border_exact` keeps `border_w`.
- **A shadow** is Rune's: exact across and four samples down, in the colour `Style.shadow_tint` (the Mac ignores it).
  It falls only around its box, so a card that fades doesn't show it through itself.
- **Text sizes are held in 64ths of a pixel**, not quarters (`px_q6`), so 13 points at 1.25 is 16.25 pixels.
- **A letter's coverage is its exact area** (`Ink` in `text_linux.c`), where FreeType cuts curves into so few lines that
  a pixel is up to a twelfth out. A pen goes to the nearest quarter of a pixel, and to whole ones for large Han and kana.
- **A font that has its own programs runs them** (`runs_programs`, `fit_small`), below 21 pixels with the heights of
  FreeType's version 35 and the widths of its 40, as Rune's do. Others are drawn as designed.
- **A font of private characters alone is one of icons**: above 18 pixels its lines end on quarters of a row, as Skia's
  do. Rune draws thinner strokes by yet another rule, which isn't followed.
- **Signs keep clear of their neighbours** (`ui_face_apart`): 0.08 em between an arrow or a keycap and what it touches.
- **A box round a text is a whole number of 64ths of a pixel wide** (`UI_MEASURE_BOX`): layout asks for that width, and
  `View.measure_text` for the text's own.

Tests of the shaders' and the host's source say what is there now (`frame_buffers_phase1_tests`,
`linux_shell_tests`, `window_host_tests`), and `host_text_tests` asks the host for the width layout asks for.

## A window before its graphics card (`linux/paint_linux.c`, `wgpu_linux.c`, `wayland_linux.c`, `shell_linux.c`)

Getting a Vulkan card ready takes 40 to 100 ms, and all of it came before the first frame.

- `blood_ui_warm_up`, which an app calls as soon as it knows it will open a window, starts a thread
  that makes the instance, then waits for the window and makes the rest. `ui_gpu_create` takes that
  thread over; an app that never calls it gets its card the old way, before the window's first frame.
- Until the card is ready, frames are painted on the processor into `wl_shm` pages by
  `paint_linux.c`: the shaders' own arithmetic, blended as the card blends into a plain 8-bit target.
  `ui_gpu_render_scene` is in two halves for it, so both follow one list of draws.
- `paint_can` says which frames it paints: plain rectangles with their corners, borders and shadows,
  and letters, those on the move and those of their own colours too. Strokes, pictures, triangles,
  scales under 1 and very large shadows make a frame wait for the card, as every frame did.
- glibc starts no thread while another loads a library, so whoever starts one while the drivers load
  waits for all of them. The painter's helpers (`PaintCrew`) are there before, and end at the
  hand-over. An app that needs a thread for its first frame starts it before `blood_ui_warm_up`.
- The hand-over is in the window's poll (`settle_gpu`): the card draws the frame that's on the screen
  again, and no page is attached after that.
- With no card for the window it closes, and `blood_ui_cardless` tells why. A painted page isn't
  shown until it's known that there is a card (`sure_driver`, `card_found`).
  Without any Vulkan driver `wgpuInstanceCreateSurface` ends the program, so that's looked at first.
- `blood_ui_paint_apart` is for tests: how far the painter is from the card in a headless window's last
  frame. Mdow's `app/painter_tests.blood` asks it of every scene.
- `shaders.wgsl.inc`: a pixel's point comes from its own position, not from a varying, and through
  the active target's pixel size when that differs from `viewport_pt * scale` (`frag_pt`): each card
  rounds both its own way, and a pixel on an edge would be in on one and out on another. The
  processor maps pixels the same way (`paint_frag_axis`) and `plain_quad` scales its box by the
  target's pixels per point, so both agree at fractional scales. A letter's full coverage is exactly
  full.
- X11 windows wait for the card as before.
- The glyph atlas is neither emptied nor uploaded before it holds a glyph: `ui_text_create` and the
  first `ui_text_set_scale` each wrote 4 MB of zeros.
- A page asks for large memory pages (`MADV_HUGEPAGE`), which most systems allow for shared memory.
- `load_driver`: the card's thread loads Mesa's driver itself, with `RTLD_DEEPBIND`, so that LLVM's
  symbols aren't first looked up in every library of the app. Not under a sanitizer or `LD_PRELOAD`,
  either of which may have swapped `malloc`.

## A frame just like the last one (`linux/wgpu_linux.c`, `wayland_linux.c`)

An app draws whenever something may have changed, and often nothing on the screen has. The host keeps
a copy of the last frame's instances (`Kept`) and doesn't draw one that equals them. On Wayland it
commits only the request for the next refresh, so an animating app stays in step. X11 windows and
headless ones draw every frame, as before. It still asks the card what it has finished, which frees
what uploads went through (`leave_shown`).

A frame the toolkit knows to be the same doesn't get that far. Where a rebuild declared what is on
screen and is shown as the last frame was (`same_shown`, `slab/same_decl.blood`), it is neither
projected nor encoded: `ShellCore.encode_again` hands the last buffers over. If those are also what the
last present left on the screen, `present_frame` has the bit `UI_PRESENT_SAME`, and the host shows its
frame again (`ui_gpu_show_again`) without shaping or sorting anything to compare. The bit is only a
hint. Frames that the toolkit can't tell are the same still go through the comparison.

## Shaders by what a frame draws (`linux/shaders.wgsl.inc`, `wgpu_linux.c`)

Checking the whole shader file and making six pipelines took the card's thread longer than anything
else of ours. Rectangles and letters are made with the card. Strokes, pictures, triangles and holes
wait for the first frame that has one (`pipeline`), and each is given only its `// part:` of the file.

## Whether text is in cells (`host/text.blood`, `slab/layout.blood`)

Every layout asked for the metrics of the body font at 13 points to learn whether it was in a
terminal. In a window that's known, and asking loaded the system's font, and Fontconfig to find it.

## Descriptors, several windows and the app id on Linux (`linux/shell_linux.c`, `wayland_linux.c`, `app/runner.blood`)

- `blood_ui_watch_fd` returned 0, so `Shell.fd` fell back to waking the app every 4 ms, and each wake
  drew a frame: an app that watches one folder used 5% of a core at rest. A thread now sleeps in epoll
  on the descriptors and wakes the window that asked. Same contract as the Mac's.
- With two windows open `Runner` woke 60 times a second, as each window has its own connection and only
  one was waited on. The Wayland wait now covers every window's; an app says so with
  `Runner.set_shared_wait(true)` and then sleeps until something happens.
- `ui_gpu_create` makes a Vulkan instance, not one of every backend: the adapter is asked of Vulkan
  anyway, and loading Mesa's OpenGL held the first window up for 0.2 s. It also leaves out NVIDIA's
  driver where its kernel module isn't loaded: that took 0.5 s to find no card.
- `blood_ui_app_takes_quit_key`: Ctrl+Q closed the window in front, not the app, when there were several.
- `blood_ui_set_app_id`, which `app` declares for itself so that the host's ABI stays as it is: the app id was the window's title in lower case, which
  no launcher entry or window rule can name.
`View.edit_cursor` marks a custom `on_input` editor as a text field and gives the window the
caret's local rectangle for input methods. Only the currently focused mark enables composition.

On Wayland, `Window.raise(token)` sends a forwarded XDG activation token to the compositor.
Pass `""` to request a new token from the last real pointer press or key press, even if it
occurred in another window. The request uses that window's seat and surface. `Window.activation_token()`
requests a token for a child launch from the current window's input. If it returns `true`,
`Shell.on_activation_token(msg)` (or `EV_ACTIVATION_TOKEN` in a raw event loop) signals completion;
`Window.take_activation_token()` returns the token once, or `None` on denial or a 400 ms timeout.
One child-launch request can be outstanding per source window. `ui.raise_at`,
`ui.request_activation_token_at`, and `ui.take_activation_token_at` take `Runner.window_handle(id)`.
All calls run on the UI thread. The regular Wayland poll delivers replies; no round-trip is used.
The shared Wayland wait includes the other windows' drop pipes and activation deadlines.

## An opacity that a spring moves (`slab/motion.blood`, `routing/projection.blood`)

A message that came while a spring faded something in started a transition to the opacity of that
moment. Frames the spring asks for start no tracks, so that opacity was the last one shown: Mdow's
sidebar stayed at nine tenths when the window lost the keyboard on the way. `Tracks.follow_opacity`
sends such a transition on to what the style says now, when what it says has just changed: a fade on
its way elsewhere goes on.

## A picture that flies (`gpu/encode.blood`, `slab/motion.blood`)

Mdow's picture grows out of the page into the preview while the page fades behind it.

- An image is cut to its own `Style.radius`, as a quad is, inside a rounded clip too. Only an
  ancestor's rounded clip rounded it before, and a clip doesn't scale the picture it holds as the
  picture flies.
- `View.shared_above(tag)` is `shared` for one that flies over the window. Until it lands it's drawn
  on the overlay layer, and its clip goes from what clipped the last holder to what clips it at rest.
  Without it, a picture flying back into a page is under the text after it and cut at the card's edge.
- A node whose parent is new takes its own entrance (`fade_enter`, `enter_dy`) when its transition is
  a `Curve`. Otherwise the parent brings it in, as before.

## A link in a text (`view.blood`, `routing/routes.blood`)

A page takes the presses and drags on its texts itself, to select them, so a link in one can't be a
control of its own: it would take the drag. `View.keys_only()` leaves the pointer to what is under
the node declared last. Tab still stops at it, Enter presses it and a screen reader finds it.

## A pinch on a touchpad (`linux/wayland_linux.c`, `window/core.blood`, `step.blood`, `view.blood`)

An enlarged picture zooms under a pinch, and the host didn't pass one on.

- On Wayland the host listens to `zwp_pointer_gestures_v1` where the compositor has it, and sends
  `EV_PINCH`: the scale since the last one, in 1/65536ths. X11, Windows and the Mac send none.
- It is `Input.Pinch`, offered to the `on_input` nodes under the pointer from the top down, as the
  wheel is, as `InputKind.Pinch { scale }`. When none takes it nothing happens: it never scrolls.
- The protocol's swipes, holds and a pinch's turn are left out. Nothing asks for them.

## What a screen reader is told (`part.blood`, `a11y.blood`, `view.blood`, `slab/memo.blood`, `step.blood`, `app/runner.blood`)

Blood's `ui` knows ten roles and a label. Mdow's screens have trees, tabs, menus, documents and
tables, and a reader asks for a field's words, its caret and where each letter stands.

- `View.part` says what the node declared last is (`.Tree`, `.Menuitem`, `.Region`, `.Heading` with a level),
  `View.traits` how it behaves (`OPENS`, `FOLDS`, `MODAL`), and `View.fact` the rest: a shortcut, a
  link's address, a number's range, a caret, letters' places. All are marks beside `View.describe`'s.
  A host that has no word for a part gets it in the node's value.
- `Access.snapshot` copies the tree to read on another thread, and `Access.changes` counts what a
  frame changed in it.
- `Runner.set_heard(false)` and `Scene.set_heard(false)`: with nobody listening no tree is built
  and compared, and `View.fact` does nothing. `View.heard` says which it is, for facts that cost
  something to work out. Scopes know it too.
- A box scrolled out of sight inside a clipped one counted as covered while any overlay was open,
  and left the tree. It stays (`a11y_tests.blood` asked for the opposite, and is changed).
- A memo played back kept a name's place, and a switch's or a dialog's value, from the first time.
  Mdow has no memo with a name in it: found while reading.
- `linux/a11y_linux.c`, a stub for AT-SPI that was compiled and never switched on, is gone with its
  hooks in `shell_linux.c` and its libdbus. `pkg/atspi` does this in Blood, over `pkg/dbus`.

## A focus asked for without its ring (`step.blood`)

What fades in can't have the keyboard in its first, clear frame, so the request waits. It came with the ring then,
whatever was asked: `Ephemera.pointer_focus` now holds while it waits. Mdow's opened picture gives its Close button
the keyboard so.

## What an overlay covered has the keyboard again (`step.blood`, `routing/`)

An overlay takes the focus from what it covers, and nothing gave it back: after Escape in a menu, Tab
began at the top of the window. The scene remembers what lost it (`Ephemera.covered`) and gives it
back once it's uncovered, unless something else has had the focus since.

## A caret that blinks (`gpu/paint_rect.blood`, `gpu/encode.blood`, `slab/slab.blood`, `slab/same_decl.blood`, `app/runner.blood`)

`View.paint_caret` marks a rectangle as a caret, and `Scene.hide_caret` takes such marks away and
brings them back with a paint: nothing is drawn or laid out again. It's drawn over the texts painted on its
row, where other marks lie under them. Whether carets are out goes from
frame to frame with the focus ring's look. `Runner.pass_on` goes on from `.On` without a draw, for a
message nothing was done for. Every message drew the page anew, and so did the timer of each blink.

## A smaller job for the PNG writer (`linux/wgpu_linux.c`)

A capture's deflate codes are made once and looked up, and opaque pixels change their byte order
sixteen at a time. The files are the same byte for byte.

## Looked at, not patched

- **Canvas caps (256 strokes, 128 triangles a canvas) and aliased triangle edges.** `kit` doesn't
  draw icons on a canvas: they are glyphs of an icon font, so they are antialiased and cost one
  glyph each. Charts stay well under the caps.
- **Custom SVG path icons.** Same answer: `kit/tools/icon_font.py` turns `icons.rs` into a font.

## The tests

`tools/test.sh pkg/ui` runs the vendored suite (plain `blood test` can't link or load it here; the
script says why). All of it passes. Five tests failed on Linux before the kit's patches. Each was either the host
being wrong, which is fixed, or a test asking for something no Linux machine has, which is changed
and says so where it was changed:

| Test | What it was | What changed |
|---|---|---|
| `round21_field_tests`, "end-to-end View.field IME" | **Host.** `blood_ui_set_ime_cursor` refused a headless window, so the caret was offered again every frame. | The host takes it ("Typing through an input method", above). |
| `rounded_clip_tests`, `rounded_clip_abi_nested_hit_and_metal` | **Host.** An offscreen frame was cleared to the dark backing a window on screen gets, so `read_pixels` and a saved PNG held that colour wherever nothing was drawn; the Mac's start clear. | `wgpu_linux.c` clears an offscreen frame to transparent. A window on screen keeps its backing. |
| `engine_layout_tests`, "a host change invalidates cached measurements" | **Both.** It registers "Menlo" and "Helvetica", which are on every Mac and no Linux machine. The names Linux can promise are Fontconfig's generic families, and the host refused those for a slot (while its measurer already took them for a one-off measure). | The host takes `sans-serif`, `serif`, `monospace` and `system-ui` for a slot, in the shaper and the measurer (`text_linux.c`, `wgpu_linux.c`). The test asks for the Mac's two on a Mac and the generic two elsewhere. |
| `s_tier_layout_tests`, "P0-2 theme-bold" | **Test.** It expects twelve bold Ws to be wider than twelve regular ones. In Arial, and so in the Liberation Sans a Linux machine answers for sans-serif, W is the same width in both. The host does use the bold face. | The test's text is "Billing title fill", wider in bold in every family. |
| `mac_shell_tests`, "macOS shell syncs NSWindow appearance" | **Test.** It asserts `set_glass` succeeds; glass behind a window is the Mac's (`CAP_GLASS`). | The test expects `set_glass` to answer what `CAP_GLASS` says. |

Other fork-shaped expectations in the tests: all five Style-size pins (`overscroll_tests`,
`scale_xy_tests`, `phase0_contract_tests`, `slab_tests`, `slab_motion_tests`) say 480 bytes; `window_host_tests`
expects the runner's `vec_lift_opt` in close/prune and looks for clip handling in `prepare_frame`;
`linux_shell_tests` expects the horizontal wheel on X11 buttons 6/7, omits the absent `a11y_linux.c`
probes, uses the fork's 64th-pixel sizing clamp check, and adapts the internal `text_linux.c` and
clipboard-stub probes to the fork's face/run-cache shapes and file-drop/activation hooks; fast hover
keeps `hover_opacity` and `pressed_opacity` on the sync-hover path. The fork's motion settle
thresholds restore the 0.0.25 fade timings in `slab_motion_tests`.

`pkg/ui/linux_shell_tests.blood` compiles the Linux host with `-Wall -Wextra -Wshadow -Werror` and
links it with a fixed list of files; it passes, which is why new protocol code is
included from `wayland_linux.c`.

With Blood 0.0.26, `tools/test.sh ui --all-reaching` selects workspace member `ui` by
`Package.name` rather than every file under `pkg/ui`, so the tests of the nested packages
`ui.tokens`, `ui.doc`, `ui.authority`, `ui.handoff` and `ui.render_plan` are not picked by that
command. They still exist and pass when run by package name (`tools/test.sh ui.tokens`, etc.);
the 0.0.26 run picks 1,918 tests where 0.0.25 picked 1,961 (see `perf/round26.md`).
- `pump.blood` (new): `Scene.input_with` in steps (`begin_routing`, `Router.drawn`, `begin_handling`,
  `end_handling`), so a caller's handlers may touch the outside world. The closures `input_with` takes can't.
- `Scene.input_mods` (`step.blood`): the modifiers held with the input being routed. A plain press sends its
  message with no word of them, and Mdow opens a link pressed with Control held in a new tab.
- `linux/text_linux.c` keeps the runs it shaped (`RunCache`), by slot, size and bytes, and shapes only
  text that wasn't in the frames before. Two arenas of 256 KB take turns. A new scale, face or list of
  features empties it.
- `View.unasked(key)` (`view.blood`): in a draw made only to ask one node's `on_input`, whether that node is
  outside child `key`, so that what takes long to declare can be left out. `InputRequest.within` holds the ids
  the node stood in when last shown, in a fixed inline `Trail` of up to 16 ids so warm probes allocate nothing.
- `View.font_box` keeps each font's finished box in the measure cache until the host's faces change, instead of
  looking up its seven measures every time.
- A rebuild that declares exactly what is on screen (`slab/same_decl.blood`) is finished as a paint: no layout, no
  accessibility tree. Only the runner allows it (`Scene.measures_with`), and only for the same window size and faces
  with nothing moving, leaving or being edited. The step still reports a rebuild.
- `linear_to_srgb_u8` looks a colour up among the bytes' own values before it works one out with `pow`.
- `blood_ui_trim_memory` (Linux) gives free memory back to the system and has glibc go on doing so. The text atlas
  isn't cleared when it's made: `calloc` and a new texture are clear already.
- `takes_input` looks a node up in the marks once for what was two searches.
- `Scene.rect_near` is `rect_of` for many nodes asked for in the order they were drawn: it looks from the last one
  found on.
- The Linux renderer draws through `bgpu` (`pkg/bgpu-native`, `vendor/bgpu`) in place of `wgpu-native`, and is given
  SPIR-V made from `shaders.wgsl.inc` ahead of time (`pkg/shaders`). `bgpu` allocates on Blood's heap, so the nine
  functions that reach it through the host lost `@budget(max_heap_allocs: 0)`. `gpu_names` keeps the linker from
  dropping what C calls.

## The Mac's host (`mac/`)

- `metal_mac.m`, `shaders.metal.inc` and its built library are the ones made for Mrow in Blood: fonts from files, with
  their weight, slant and features, and colour emoji. `#italic` and `#fallback` are read from a font's name here too.
- `ui_metal_measure_box` answers `View.font_box`, `font_routes` and `route_box`, as the Linux host does. Without it text
  stood too high in its line.
- A line is placed once, from the box's middle, and to a whole pixel (`single_line_origin`).
- Colours are mixed in sRGB (`blend_srgb`), as on Linux.
- Icons are drawn without font smoothing (`draws_icons`), and an emoji is as wide as its text is tall (`copy_emoji_font`).
  Upstream's tests of its own renderer's insides (subpixel bins, `--metal-startup`) are left out, `smoke_mac.m`
  doesn't judge `text_shift` and `evicted`, and stem weight by polarity is tested on Windows alone.
- `shell_mac.m` has the calls Mdow makes beside the toolkit's own (`Wake` in `app/run.blood`).
- `desk_mac.m` and `web_mac.m` are Mdow's own (`PORTING.md`, "Platforms"). While they run, the app's menu bar takes the
  toolkit's place (`ui_shell_own_menus`), keys go to the menus inside Edit too, and AppKit doesn't save windows.
- `desk_mac.m` reads the system's scroll bar style and paging preference (`AppleShowScrollBars`,
  `NSScroller.preferredScrollerStyle`, `AppleScrollerPagingBehavior`), sends them on the desk queue as `'b'`, and follows
  `NSPreferredScrollerStyleDidChangeNotification`.
- A press isn't passed on to AppKit (`mouseDown:`): the title bar lies under the view, and moved the window by any press.
- Between two events the wait for the next one can open a pop-up menu (`ui_shell_menu_soon`), and what moves in
  the windows goes on under it. The menu takes the pointer and the release of the button that opened it, so the app is told
  that they left (`ui_shell_menu_opens`), and the press that closes it on its own button isn't passed on.
- `View.edit_cursor` also says whether words are selected in the field, for its Cut and Copy.
- `UiMetalView` shows AppKit's tooltips for a rect the pointer is already in (`showTip:`), as WebKit does.
- The next eligible window gets the keyboard when the key window closes (upstream `detach_appkit`);
  `pass_keyboard_on` still handles hiding a window.
- `blood_ui_field_offsets` answers `View.bidi_levels` with ICU's levels, from `libicucore`. A run the app has sorted right
  to left (alignment 3) is drawn that way, signs mirrored and its last space at the left.
- The accessibility tree is built from the first time something looks inside a window (`looked_inside`), as `set_heard`
  does it on Linux.

## Any host

- What `View.tell` says in a draw between two inputs is kept when the frame takes that draw as its own (`post_told` in
  `step.blood`). It was lost, or came with the next event.

## Private state

The engine records keep their fields private. Where Mdow reads one, it asks a method: `View.target_id`
(what a following press or input attaches to), `SemTree.nodes()` and `SemTree.bytes()` (the tree and names a
reader sees), `Runner.frame_count(slot)`, and `kit.ImageZoom.shown` in `kit`. `Document`'s text and revision,
`Fence`'s serial and `Runner.live` have no outside readers.

With Blood 0.0.28, `blood test ui` (default scope) picks 1,556 tests (all passing, 2 Windows-only
skipped); `tools/test.sh ui --all-reaching` picks 2,020 (all passing, 2 skipped), and the nested
packages are run separately. The fork
test adaptations in this round are `linux_shell_tests` (wheel expectations, `emit_wrapped` slice
and fork leading-edge assertions, `UI_EV_FILE_DROP = 24`), `field/offsets_tests` (Android file
block removed), `mac_smoke_tests` (our version), `mac/shell_mac.m`/`mac/smoke_mac.m` no-notch
wheel packing, and the existing fork-shaped pins listed above.
