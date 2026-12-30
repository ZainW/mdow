# Mdow in Blood: the 0.0.28 round

The worktree is `blood/0.0.28` under
`/home/zain/.local/share/opencode/worktree/ab4393/mdow-blood-28`, starting from main at
`3e16fe0f`. The vendored copies are from Blood v0.0.28
(`c3b7430d145ebedb7248e0b92a86780d14c8c211`). `now` is this tree's
`bin/mdow-release` (13,261,576 bytes; round 26 was 13,071,016 bytes, +190,560 / +1.46%).

## What changed

Commits on this branch (the three vendored merges first, then the app and test follow-ups):

- `a82a3ce8` update vendored `md` to 0.0.28 (three-way merge; our ANSI-renderer deletion and all
  local parser/reader patches kept; upstream BTreeMap reference bookkeeping, scan `PendingGap`,
  stream handling and new tests taken)
- `a6b71026` update vendored `svg` to 0.0.28 (three-way merge; our CSS/paint/limits/dash/pattern/
  filter patches kept; upstream `span_hash`, `clear_span_indexes`, `decode_event_attrs`/probe
  root changes and new tests taken)
- `d996b520` update vendored `ui` to 0.0.28 (three-way merge; Linux/Wayland/X11 host, Linux
  `text_linux.c`, Mac renderer files and deleted vendor dirs/files kept; upstream field/field-stop,
  alert, Mac shell and Windows changes merged; wheel notch kept off in Mdow's hosts)
- `28193ffe` `fix(blood/svg)`: charge hidden/unknown element attribute counts and bytes in
  `render_subtree` like `apply_element` (matches upstream `limits_tests`), and adapt upstream 0.0.28
  tests to fork behaviour
- `fa9ede9b` `build(blood)`: pin Blood 0.0.28 in `workspace.blood`, refresh `package.lock`
  (`13 verified dependencies`, tag `v0.0.28`), README and PORTING
- `d68126d0` `fix(blood)`: adapt app/media to 0.0.28 TLS and `std.Clone` ownership (`app/package`,
  `media/package`, `media/work`, `app/main`, test providers, `pkg/diagrams/chart/date.blood`)
- `3dc89299` `fix(blood/ui)`: adapt 0.0.28 merge tests and Mac no-notch wheel packing
- `5d7586e7` `fix(blood)`: write out the remote worker forks in `app/run.blood` (see below)
- the docs commit that adds this file and updates the PATCHES/version notes

## Vendored merge decisions and refused/judged hunks

### `md`

- Kept our deletion of `render_ansi.blood`, `render_ansi_tests.blood` and the ANSI test assertions
  (upstream still ships them; Mdow uses the event stream only).
- Took upstream 0.0.28's parser changes and new tests; all local `math_dollars`, `Inline.Math`,
  reader/table/email/alert/footnote/casefold patches remain. `PATCHES.md` records the merge.

### `svg`

- Refused upstream's `PaintFallback` / `parse_paint_with_fallback` refactor in `color.blood`: our
  span-based fallback (`fill_alt`/`stroke_alt`) is equivalent and already supports fallback.
- Kept `style_parse_tests.blood` (upstream deleted it) and `fork_test_helpers.blood`.
- Fixed hidden/unknown element budget accounting in `svg.blood` (`render_subtree` now charges
  `attrs.len()` and `attr_bytes_cost(name+val)` like `apply_element`); upstream's
  `tag and attribute bytes` limit test passes.
- Adapted upstream 0.0.28 tests that asserted upstream-only internals/behaviour, keeping their
  invariants and limits:
  - `raster_tests`: tiny-skia four-line coverage alphas (triangle boundary 159 instead of 128;
    clipped wide diagonal 4×191 / 8×128 / 4×64; truncated cubic column 1 = 191).
  - `parse_tests`: CSS `<style>` stylesheets and `hsl()` are supported by this fork (stylesheet test
    expects CSS green; `hsl(0,0,0)` is valid black).
  - `stroke_tests`: `stroke-dasharray`/`stroke-dashoffset` are supported (dash pattern pinned;
    round-cap corner/antialias pixels pinned to tiny-skia's coverage).
  - `gradient_tests`: empty/cyclic paint servers use the fork's fallback colour (RED) rather than
    painting nothing; `url(#empty) red` falls back to RED.
  - `limits_tests`: composite layers are pooled (live/alloc budgets still checked; second live
    layer refused when no pooled canvas is free), and budget-truncated curve edges count `cap + 1`
    like lines.
- `PATCHES.md` records the merge.

### `ui`

- **Wheel scrolling stays exactly 0.0.26's on every Mdow app path.** Upstream 0.0.28 added
  `Input.Wheel.notch`/`page`, `motion.WheelDeltaKind`, `ScrollAt.wheel` and the engine's
  notched-wheel ease. Those engine pieces and upstream's synthetic `wheel_ease_tests` are kept,
  but Mdow's hosts never set `UI_WHEEL_NOTCH`:
  - Linux/Wayland/X11 (`linux/wayland_linux.c`, `linux/x11_linux.c`) keep the fork's wheel gains
    (2.4 wheel / 12 touchpad), 24 pt per notch on X11, horizontal wheel and the ignored
    `axis_discrete` override; no notch bit is sent.
  - Mac `mac/shell_mac.m` `pack_wheel_mods` returns only `UI_WHEEL_PRECISE` for precise deltas and
    never sets `UI_WHEEL_NOTCH`.
  - Mdow app code never constructs `Input.Wheel` with `notch: true`; `kit/rows` keeps its own
    glide/ease, so there is no second easing and no distance/notch change on documents, sidebar,
    menus, code blocks, Quick Open or companion.
  - Tests pinning this: `linux_shell_tests` asserts exact scroll mods (no notch) and distances
    (24 pt X11, 2.4/12 Wayland gains, `axis_discrete` ignored, finger/continuous `UI_WHEEL_PRECISE`);
    `mac/smoke_mac.m`'s phase test pins `pack_wheel_mods` with no notch. Windows keeps upstream's
    notch bit (Mdow does not build or run there).
- **Linux `text_linux.c` kept whole.** Upstream 0.0.28 extracted helpers into `ui_clips.h` and added
  wrapped-line `text_align` and RTL leading-space trimming in `emit_wrapped`; refused to preserve
  0.0.26/Rune wrapped text (lines stay at the box leading edge). `linux_shell_tests`'s
  `emit_wrapped` probe slices the fork's `norm_line_metrics` and pins that leading-edge behaviour
  (cases 8/9 adapted), keeping the 64-line/rect-bottom/line-height tests.
- **Linux/Wayland/X11 host kept the fork's behaviour** (wheel gains/deltas, horizontal wheel, IME,
  file drop, activation token, `MAX_IMAGE_DIM`, shell hooks); took upstream `blood_ui_show_alert`
  stubs. `ui_host_abi.h` keeps upstream `UI_EV_ALERT = 21` and renumbers fork events to
  `UI_EV_FILE_DROP = 24`, `UI_EV_ACTIVATION_TOKEN = 25`, `UI_EV_PINCH = 26` (matching
  `window/drop.blood`, `window/activation.blood`, `window/core.blood`, and the embedded define in
  `linux_shell_tests`). `step.blood` takes upstream's `next_wheel_probe` routing and extends it to
  `Input.Pinch`.
- **Upstream 0.0.27/28 changes checked for Mdow visibility and neutralised:**
  - Scroll/List `border_w` inset: kept upstream code/tests; no `v.scroll`/`v.list` in
    `app`/`kit`/`reader`/`notion`/`media`/`doc`/`data`/`companion` sets `border_w` (all 0), so no
    Mdow screen moves.
  - Centred single-line field caret/selection and word boundaries at punctuation: kept upstream
    code/tests; Mdow uses its own `kit/fields.blood` editor and `kit/text.blood` word logic, and
    has no `View.field`/`ui.edit_step`/`ui.edit_run` calls, so no visible change.
  - Wrapped line `text_align`/RTL trimming refused as above (pinned by test).
- **Mac files.** `mac/metal_mac.m` stays the fork's renderer with `MAX_IMAGES = UI_MAX_IMAGES` and
  ABI stubs `ui_metal_atlas_overflows`/`ui_metal_dropped_glyphs` returning 0. Upstream changed no
  shader source (`mac/shaders.metal.inc` unchanged; only the `shaders_metallib.inc` generator
  comment and upstream's metallib hash changed), so the fork's metallib (`e9b6ed...`) was kept and
  not rebuilt. Upstream deleted `build-shaders.sh` and `mac/build-metallib.sh` (moved into
  `blood-dev`); both kept here because the README/tests use them. `mac/shell_mac.m` merges
  upstream alert/headless/policy changes with the fork's desk/web/drop/tip/own-menus/
  `pass_keyboard_on` patches. `mac/smoke_mac.m` takes upstream checks (wheel expectations adapted to
  no notch). `mac_smoke_tests.blood` stays at our 0.0.26 version (upstream renderer-internal
  subpixel/kern tests left out). `mac_alert_tests.blood` kept (asserts `UI_EV_ALERT == 21`);
  `mac_shell_tests.blood` takes upstream app-menu/close-key tests and helper updates.
- **Deleted vendor dirs/files stay deleted**: `android/`, `web/`, `terminal/`, `examples/`,
  `desktop/`, `android_vk_tests.blood`, `linux/a11y_linux.c`, `linux/shaders_wgsl.h`. The Android
  block of the new upstream `field/offsets_tests.blood` was removed (that host is not vendored);
  Linux/Windows/iOS source checks remain.

## App upgrade

- `workspace.blood`: all `Grant` entries gained `source: .Blood`; the old transitive
  `Grant { via: ["http", "tls"], caps: [.Fs] }` was removed; toolchain pinned `"0.0.28"`.
- `package.lock`: regenerated by `blood pkg lock`; all 13 deps verified at `v0.0.28`
  (`c3b7430d...`).
- `tls.Tls` / `crypto.Crypto` needs: `app/package.blood` and `media/package.blood` gained
  `Dep { name: "tls", source: .Blood, caps: [.Fs] }`; `media/work.blood`'s `Web` bundle includes
  `tls.Tls`; `app/main.blood` provides `tls.Unaudited` for `http.ClientFetch` (Notion/media HTTPS;
  the toolchain's pure-Blood TLS 1.3 layer). Test and plain-HTTP scopes (`media_tests`,
  `sheets_tests` `SettingsWork`, `notion_tests`, `notion_settings_tests` `Work.Real`) provide
  `tls.Disabled`; companion's local HTTP server uses `http.TlsNone` and needs no `tls` dep. No
  `crypto.Crypto` need surfaced (no direct crypto caller in the app); `vendor/bgpu` was not changed
  (it compiled as vendored).
- `std.Clone` repeat fills: `pkg/diagrams/chart/date.blood:261` now clones the sliced `str` before
  pushing (`digits[1..digits.len()].clone()`), the only 0.0.28 `Clone` ownership refusal found.
- `blood rewrite --to 0.0.28 --from 0.0.26`: `0 files would change, 376 notes`; the relevant
  `http.ClientFetch`/TLS notes were handled; the rest were dot-call false positives
  (`.close`/`.open`/`.pid` etc.).
- `app/run.blood`: Blood 0.0.28's BIR ownership pass rejects a capturing `fork` inside a loop in
  `mdow.run` (`UseUninit: reading from an uninitialized or already-moved slot` at later forks).
  The 12 remote-fetcher forks are written out explicitly (one per `media.REMOTE_THREADS`), which
  builds; all other loop forks in the repo were unaffected.
- Version references updated in `README.md` (3 places), `PORTING.md`, `pkg/ui/README.md`;
  `.github/workflows/blood.yml` reads the version from `package.lock` (already `v0.0.28`), so no CI
  edit was needed.

## Verification

- `blood check`: `ok: check`.
- `blood lint`: rc 1 with 0 errors, 16 warnings and 380 advice; warnings are all in untouched
  files (6 `sleep_in_test` in `companion/acp_tests.blood`, `companion/service_tests.blood`,
  `data/platform_tests.blood`; 7 `unused_closure_param` in `app/find_tests.blood`,
  `app/folder_search_tests.blood`; 3 `unwired_export` in `kit/zoom.blood`, `kit/edit_line.blood`,
  `media/media.blood`). The output matched the earlier snapshot on this branch, and no changed
  file has a warning. (The last two `unwired_export`s existed on main in untouched files; 0.0.28's
  linter reports them too.)
- Full package run via `/run/user/1000/lintests.sh` (all `failed=0 refused=0`):

  | package | round 26 (main) | now (lintests) |
  | --- | ---: | ---: |
  | mdow | 284 | 322 |
  | companion | 136 | 137 |
  | data | 65 | 78 |
  | doc | 41 | 41 |
  | kit | 95 | 115 |
  | look | 19 | 19 |
  | media | 39 | 47 |
  | notion | 59 | 66 |
  | atspi | 27 | 27 |
  | dbus | 49 | 49 |
  | desktop | 26 | 27 |
  | diagrams | 546* | 582* (lintests default 267) |
  | highlights | 4 | 4 |
  | md | 123 | 125 |
  | secrets | 25 | 25 |
  | shaders | — | 1 |
  | svg | 126 | 201 |
  | ui | 1,918* | 2,020* (lintests default 1,556, 2 skipped) |
  | ui.app | — | 37 |
  | ui.authority | 27 | 27 |
  | ui.doc | 31 | 36 |
  | ui.handoff | 18 | 18 |
  | ui.render_plan | 20 | 20 |
  | ui.tokens | 72 | 74 |
  | reader | 40 | 40 |
  | bnaga | — | 17 |

  `*` = `tools/test.sh <pkg> --all-reaching` (round 26's figures for `ui` and `diagrams` were
  also `--all-reaching`). The lintests script runs default scope for every package; its `ui`
  default run was 1,556 picked / 1,556 executed / 1,556 passed, 0 failed, 2 Windows-only skipped;
  `tools/test.sh ui --all-reaching` was 2,020 picked / 2,020 executed / 2,020 passed, 0 failed,
  2 skipped; `tools/test.sh diagrams --all-reaching` was 582 passed. No test was skipped or
  weakened to pass; test adaptations are the named ones above (fork behaviour pins, Android file
  block removed because the host isn't vendored, and upstream Mac renderer-internal tests left out
  of `mac_smoke_tests.blood`).
- Release build: `tools/build.sh --release -o bin/mdow-release` -> `ok: built mdow.main ->
  bin/mdow-release`, 13,261,576 bytes (round 26 13,071,016; +190,560 / +1.46%, about 13.26 MB).
  The build emitted the toolchain's Clang 23.1.5 loop-vectorization warning; the binary built and
  ran.
- README snap: `bin/mdow-release --snap /run/user/1000/up28/readme.png README.md` exited 0; the
  image was inspected and shows the normal README scene (sidebar, heading, Install section with
  "Blood 0.0.28" in the body, no layout/rendering errors).

## Compared with 0.0.26 and with Rust

Everything here was run after the round, `main` being `4aa27a7c` on 0.0.26.

- **Pictures, Linux** (`tools/parity.py --all`, light and dark, at 1, 1.25, 1.5 and 2): 249 of 253 are the same bytes as
  main's at each. The other four are `quick-open*`, which shows the folder the app was built in. Against Rust the
  means and the worst are main's: 0.028, 0.029, 0.022 and 0.015% off, no picture over 0.08%. The 14 `*-bars` pictures
  have no reference in those folders and weren't compared.
- **Pictures, Mac** (GitHub's, at 2): 261 of 267 are the same pixels as the last 0.0.26 run's. The other six are the
  companion's, and none has a pixel more than 8 of 255 away.
- **Motion** (`tools/motion.py --all`, Linux): main's figures but for `ask-still`'s fade (0.001 to 0.002) and `answer`,
  which now rests in the same frame as Rust's.
- **Speed** (`tools/bench.py`, Linux, 15 rounds by turns, medians): the window shows in 11.4 ms (main 11.7, Rust 20.3),
  `long.md` opens in 13.1 (15.5, 45.4), all the actions take 591 million instructions (613, 843), and scrolling it 345 a
  second (358, 414). Memory is within 1 MB of main's. A hover read 35 ms of processor time a second against main's 27,
  with no more instructions (58.7 and 59.1 million).
- **The web:** pictures over HTTPS load, and an expired certificate, a self-signed one and one for another host are
  refused, as in Rust.
- **The Mac's tests** found two faults in the merge, both mended in `46e030b1`: the renderer took no notice of
  `kern=0`, which Mdow doesn't use, and the keyboard was passed on twice when a window closed. Upstream's way of
  doing it stays, and `pass_keyboard_on` is for a window that hides.

## Not checked

- `shaders_metallib.inc` wasn't built again: upstream changed no shader source.
- Windows, which Mdow in Blood doesn't run on.
- The Mac's motion and speed.

## User-visible differences

- Intended: none on Linux/Mac Mdow app paths. Wheel distance/notch/glide, wrapped text layout,
  screens, fonts and motion are kept at the 0.0.26 baseline; the upstream Scroll/List `border_w`,
  single-line field centring/selection, punctuation word-boundary and wrapped `text_align`/RTL
  changes do not touch Mdow's own widgets/fields/word logic.
- Network TLS: the app root now provides `tls.Unaudited` (pure-Blood TLS 1.3, the toolchain's
  non-FFI layer) because `http.ClientFetch` now requires `tls.Tls`; 0.0.26's http path also used
  pure-Blood TLS. Notion's requests go through `curl`, so only web pictures use it.
- `README.md` now says Blood 0.0.28 in its Install text (visible in the README snap).
