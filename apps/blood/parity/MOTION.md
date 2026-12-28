# Motion

How Mdow moves in Rust and in Blood, and how the two were compared. The Rust app is the specification.

## How to run

```sh
tools/build.sh --dev -o bin/mdow
uv run tools/motion.py --list                     # the interactions, from tools/motion_plays.py
uv run tools/motion.py menu-close split-open --why
uv run tools/motion.py --all --jobs 4 --markdown results.md
```

Both apps draw with no window on a clock of 60 frames a second, get the same input at the same times, and are compared
frame by frame from the trigger to rest. Each interaction leaves `sheet.png` (Rust above, Blood below, the difference
under them) and `row.json`. A play whose frames before the trigger differ is played again, up to four times, and then
fails. All of one run's 4,568 Blood frames came out the same in a second run. Of Rust's, 14 didn't, all late in two
companion plays.

**One frame late.** The toolkit's own fades (a page, a menu or a sheet coming or going) start one frame later than
Rune's, at most 0.127 of opacity 33 ms in. What the app times itself with `v.spring` doesn't. Of the
two patches to the toolkit, the second removes it.

## What moves

Springs are seconds, in / out, with no bounce unless one is named. Rust paths are in `apps/rune/src`, and `kit-core`,
`motion`, `runtime` and `headless` are Rune's crates at `ad90f01`. Blood paths are in `apps/blood`.

| What | Rust | Its parameters | Blood | Same? |
|---|---|---|---|---|
| Sidebar, card's place and fade | `ui.rs:53`, `:437` | .3; fade .3 / .24; by keys at once | `app/frame.blood:363` | yes |
| Companion | `app.rs:1951` | .3 / .24; by keys at once | `app/frame.blood:366` | yes |
| Page on a tab or link | `ui.rs:391` | fades in .3, the old one gone at once | `app/frame.blood:302` | one frame late |
| Split View | `ui.rs:391` | .3 / .24 | `app/frame.blood:419` | yes; the closed half is one frame late |
| Settings, Shortcuts, connect | `sheets.rs:69` | .3 / .24 | `app/frame.blood:319` | one frame late |
| Menus | `kit-core overlays/popover.rs:32` | there at once, out .25 | `kit/menus.blood:352` | out one frame late |
| Submenus | `kit-core overlays/menu/wiring.rs:15`, `headless menu_aim.rs` | open after 200 ms, take over after 100 ms, wait for a pointer on its way | `kit/menus.blood`, `SUB_OPENS_NS`, `MenuAim` | same rules, by tests; not filmed |
| Tooltips | `ui.rs:25`, `runtime init.rs:91` | after .5 s, at once within .3 s of another | `kit/floats.blood:212` | yes |
| Tab opens, closes | `kit-core shell/tab_strip/tab.rs:421` | .25 / .2, scale .95 | `kit/tabs.blood:235` | fades, but no scale |
| Tabs close up | `kit-core shell/tab_strip/tab.rs:269` | .4 | `kit/tabs.blood:238` | yes |
| Tab dragged | `kit-core shell/tab_strip/layout.rs:265`, `tab.rs:443` | others .25; lifted 1.03, .3 bounce .16 | `kit/tabs.blood:199`, `:272` | yes |
| Quick Open | `quick_open.rs:464` | none | `app/frame.blood` | yes |
| Find bar | `ui.rs:495` | paper at once, what's in it .3; out at once | `app/frame.blood:308` | yes |
| Theme picker | `themes.rs:411` | page fades in .3 | `app/frame.blood:308` | "Keep" a frame early |
| Another theme or appearance | `app.rs:622` | at once | `look/theme.blood:55` | yes |
| Outline marker, sidebar rows | `sidebar.rs` | at once | `app/sidebar.blood` | yes |
| Switch | `kit-core controls/switch.rs:221`, `tokens/kit.rs:342` | .25, colour through OKLab | `app/sheets.blood:257` | yes |
| Segments | `kit-core controls/segmented.rs` | .25 | `app/sheets.blood:348` | yes |
| Stepper held | `sheets.rs:14` | 400 ms, then every 60 ms | `app/sheets.blood:131` | yes |
| Hover | `kit-core tokens/kit/helpers.rs:102` | in at once, out .1 s eased | toolkit | in yes, out at once |
| Press | `kit-core tokens/kit/helpers.rs:111` | in .1 s; gone as the pointer leaves | toolkit | at once, and stays |
| Focus ring | `ui.rs:20` | at once, for keys only | `kit/controls.blood` | yes |
| Toast | `ui.rs:140` | .25 / .18, from 8 pt below | `kit/toasts.blood:48` | yes |
| Picture opens, goes back | `zoom.rs:188`, `reader/blocks.rs:784` | .3 / .24, between its places | `kit/zoom.blood` | yes |
| Picture's zoom and pan | `kit-core image_zoom/glide.rs:8` | .3 | `kit/zoom.blood:33` | yes |
| `<details>` | `reader/blocks.rs:424` | opens at once, text out .24 | `reader/blocks.blood:271` | yes |
| Text size | `app.rs` | at once | `app/commands.blood` | yes |
| Wheel, Page Down, arrows, overscroll | Rune's scroll | see `page-down`, `line-held`, `wheel-end` | `kit/rows.blood` | yes, except `page-end` |
| Scroll bar | `kit-core scroll_bar/style.rs:29` | .14 / .28 | `kit/page.blood:336` | yes |
| Caret | Rune | .5 s, starts again at any key | `app/frame.blood:114` | yes |
| A reply being written | `companion/view.rs:1306`, `runtime motion/reveal_phase.rs:182` | a word .18 s, 5.5 to 20 ms apart | `kit/reveal.blood:7` | same numbers, by tests; not filmed |
| Spinner | `kit-core feedback/radar.rs:17` | a turn 1.8 s, 30 steps a second | `kit/controls.blood:258` | same turn, drawn at every frame; not filmed |
| Less motion | `motion props.rs:42` | everything stays put and fades, .18 s ease-in-out | `app/app.blood`, `Wane` | what goes, yes; what comes takes .3 s |

Rust has no thinking shimmer. Streaming, the spinner and the model menu need an agent or a search at work, which can't be
played on a clock without calling one, so those rows compare the source and rest on Blood's tests.

## Results

`Pixels` is the worst frame's mean difference (0 to 255) over the part that changes, less what differs at rest anyway.
"Before" is the app at `blood/0.0.25`. "Patched" has two patches to `pkg/ui` that aren't in this branch:

- `ui-1-paint` draws a fading card without its shadow showing through, and fades text as Rust does.
- `ui-2-timing` starts fades a frame earlier, gives them .18 s with less motion, eases a hover out and a press in over
  .1 s, and shows a press only while the pointer is on the control. 13 of the toolkit's own motion tests pin the opposite.

| 119 interactions | Before | Now | With `ui-1-paint` | With both patches |
|---|---|---|---|---|
| Pixels, summed | 1126 | 351 | 302 | 193 |
| At 1.0 or less | 33 | 56 | 58 | 84 |

The numbers above and below are from before the toolkit mixed colours and drew shadows as Rust does (`PIXELS.md`), which is
what `ui-1-paint` was for. Without either patch the same 119 plays now sum to 291, 59 of them at 1.0 or less, and what a
play rests on differs by 0.12 on average, where it was 0.93.

What's left, by how much it shows:

- `press-hold`, `hover-*`, `over-*`, `tooltip-brief`: Rust eases a hover out and a press in over .1 s, and the toolkit
  switches at once. `ui-2-timing.patch`.
- `split-close`, `menu-close`, `tab-*`, `*-still`: the toolkit's fades start a frame late, and those with less motion take
  .3 s, not .18. `ui-2-timing.patch`.
- `page-end`: Rust guesses the height of pictures it hasn't loaded, and lands elsewhere.
- `tab-new`: Rust's new tab also grows from .95.
- `picture-close` and `picture-reverse` say 111 and 76 pt moved: while it flies, Rust's tree moves the page's own picture,
  and Blood's has the flight as another. What's drawn agrees.
- `caret`: Rust draws it over the letter beside it, Blood under it. It turns on the same frames.
- `picture-*`, `settings-stepper`, `zoom-text`: Rust leaves the picture or a formula out of one frame. Not copied.

| Interaction | Before | Now | Patched | Rest, Rust / Blood (ms) | Moved (pt) | Faded | One app only (frames) |
|---|---|---|---|---|---|---|---|
| `sidebar-close` | 6.74 | 0.50 | 0.49 | 617 / 467 | 0.11 | 0.005 | 0 |
| `sidebar-open` | 7.82 | 0.78 | 0.78 | 617 / 467 | 0.11 | 0.000 | 0 |
| `sidebar-key` | 21.57 | 0.00 | 0.00 | 0 / 0 | 0.00 | 0.000 | 0 |
| `sidebar-reverse` | 7.66 | 0.52 | 0.51 | 700 / 583 | 0.07 | 0.000 | 0 |
| `sidebar-reverse-open` | 8.30 | 0.87 | 0.87 | 683 / 567 | 0.07 | 0.008 | 0 |
| `sidebar-thrice` | 6.55 | 0.45 | 0.43 | 700 / 683 | 0.06 | 0.006 | 0 |
| `sidebar-still-open` | 1.32 | 0.33 | 0.07 | 167 / 483 | 0.00 | 0.176 | 0 |
| `companion-still-open` | 0.29 | 0.07 | 0.00 | 167 / 700 | 0.00 | 0.176 | 0 |
| `companion-still` | 13.81 | 1.74 | 1.33 | 167 / 167 | 0.00 | 0.000 | 0 |
| `find-still` | 2.65 | 1.66 | 1.48 | 167 / 417 | 0.00 | 0.176 | 0 |
| `split-still` | 41.30 | 6.73 | 1.38 | 167 / 467 | 0.00 | 0.176 | 0 |
| `details-still` | 24.17 | 3.85 | 1.12 | 167 / 167 | 0.00 | 0.000 | 0 |
| `sidebar-still` | 0.03 | 0.03 | 0.03 | 150 / 0 | 0.00 | 0.000 | 9 |
| `sidebar-mode` | 18.38 | 1.21 | 1.19 | 267 / 267 | 0.00 | 0.000 | 0 |
| `companion-open` | 1.63 | 0.44 | 0.44 | 700 / 700 | 0.00 | 0.000 | 0 |
| `companion-close` | 3.83 | 1.50 | 1.07 | 350 / 383 | 0.00 | 0.005 | 2 |
| `companion-reverse` | 1.72 | 0.43 | 0.42 | 433 / 500 | 0.33 | 0.009 | 2 |
| `companion-key` | 7.42 | 0.01 | 0.01 | 700 / 700 | 0.00 | 0.000 | 0 |
| `sidebar-drag` | 0.10 | 0.10 | 0.10 | 250 / 250 | 0.00 | 0.000 | 0 |
| `tab-new` | 5.57 | 0.57 | 0.06 | 617 / 633 | 8.91 | 0.153 | 1 |
| `tab-new-many` | 5.78 | 0.66 | 0.04 | 683 / 617 | 7.27 | 0.153 | 1 |
| `tab-select` | 14.87 | 2.72 | 0.11 | 433 / 483 | 0.00 | 0.127 | 1 |
| `tab-close` | 15.33 | 2.72 | 0.02 | 700 / 483 | 0.01 | 0.127 | 13 |
| `tab-close-two` | 19.44 | 4.09 | 0.42 | 700 / 567 | 0.02 | 0.127 | 6 |
| `tab-press` | 27.69 | 2.76 | 0.06 | 400 / 483 | 0.00 | 0.127 | 1 |
| `tab-hover-out` | 5.67 | 0.00 | 0.00 | 0 / 0 | 0.00 | 0.000 | 0 |
| `tab-close-press` | 6.11 | 0.55 | 0.54 | 700 / 683 | 0.02 | 0.000 | 0 |
| `tab-hover` | 7.50 | 0.00 | 0.00 | 0 / 0 | 0.00 | 0.000 | 0 |
| `tab-drag` | 26.83 | 2.61 | 0.09 | 983 / 950 | 0.63 | 0.127 | 1 |
| `tab-drag-back` | 28.06 | 2.73 | 0.10 | 800 / 800 | 0.02 | 0.127 | 1 |
| `quick-open` | 0.80 | 0.80 | 0.80 | 500 / 500 | 0.00 | 0.000 | 0 |
| `quick-open-close` | 0.04 | 0.04 | 0.04 | 267 / 0 | 0.00 | 0.000 | 0 |
| `quick-open-type` | 0.33 | 0.33 | 0.33 | 600 / 600 | 0.00 | 0.000 | 0 |
| `settings-open` | 22.24 | 4.52 | 3.13 | 700 / 483 | 0.00 | 0.127 | 1 |
| `settings-close` | 21.75 | 4.78 | 3.15 | 283 / 333 | 0.00 | 0.121 | 2 |
| `settings-reverse` | 22.24 | 5.12 | 4.55 | 350 / 383 | 0.00 | 0.218 | 3 |
| `shortcuts-open` | 21.86 | 4.41 | 3.11 | 700 / 450 | 0.00 | 0.127 | 1 |
| `sheet-still` | 22.40 | 5.09 | 2.85 | 167 / 483 | 0.00 | 0.176 | 0 |
| `menu-open` | 0.85 | 0.85 | 0.68 | 83 / 0 | 0.00 | 0.000 | 0 |
| `menu-close` | 12.35 | 4.40 | 0.87 | 300 / 333 | 0.00 | 0.153 | 1 |
| `menu-close-keys` | 11.93 | 4.37 | 0.90 | 300 / 333 | 0.00 | 0.153 | 1 |
| `quick-open-click-close` | 0.00 | 0.00 | 0.00 | 500 / 0 | 0.00 | 0.000 | 0 |
| `settings-click-close` | 21.67 | 4.72 | 3.09 | 500 / 333 | 0.00 | 0.121 | 2 |
| `menu-reverse` | 12.67 | 4.27 | 0.87 | 367 / 400 | 0.00 | 0.153 | 1 |
| `menu-hover` | 0.17 | 0.17 | 0.17 | 100 / 100 | 0.00 | 0.000 | 0 |
| `menu-leave` | 7.21 | 0.45 | 0.45 | 100 / 100 | 0.00 | 0.000 | 0 |
| `menu-keys` | 0.03 | 0.03 | 0.03 | 200 / 200 | 0.00 | 0.000 | 0 |
| `menu-context` | 9.04 | 0.81 | 0.81 | 83 / 83 | 0.00 | 0.000 | 0 |
| `tooltip` | 15.16 | 2.70 | 2.70 | 200 / 200 | 0.00 | 0.000 | 0 |
| `tooltip-next` | 1.12 | 1.12 | 0.10 | 83 / 0 | 0.00 | 0.000 | 0 |
| `tooltip-leave` | 0.83 | 0.83 | 0.07 | 83 / 0 | 0.00 | 0.000 | 0 |
| `tooltip-brief` | 6.66 | 6.66 | 0.59 | 283 / 200 | 0.00 | 0.000 | 0 |
| `themes-open` | 9.48 | 2.45 | 2.35 | 500 / 500 | 0.00 | 0.005 | 1 |
| `themes-close` | 16.91 | 0.08 | 0.01 | 317 / 467 | 0.00 | 0.952 | 0 |
| `find-open` | 2.61 | 1.48 | 1.48 | 500 / 500 | 0.00 | 0.000 | 0 |
| `find-close` | 0.00 | 0.00 | 0.00 | 0 / 0 | 0.00 | 0.000 | 0 |
| `find-next` | 3.01 | 0.45 | 0.45 | 1200 / 1200 | 0.00 | 0.000 | 0 |
| `toast` | 11.17 | 2.76 | 2.64 | 600 / 333 | 0.00 | 0.000 | 0 |
| `hover-in` | 0.19 | 0.19 | 0.19 | 0 / 0 | 0.00 | 0.000 | 0 |
| `hover-out` | 6.66 | 6.66 | 0.59 | 83 / 0 | 0.00 | 0.000 | 0 |
| `hover-quick` | 2.78 | 2.78 | 0.28 | 183 / 100 | 0.00 | 0.000 | 0 |
| `press-hold` | 11.58 | 11.58 | 2.50 | 383 / 300 | 0.00 | 0.000 | 0 |
| `row-hover` | 2.39 | 2.39 | 1.48 | 217 / 133 | 0.00 | 0.000 | 0 |
| `row-select` | 0.78 | 0.54 | 0.53 | 1000 / 1000 | 0.00 | 0.000 | 0 |
| `focus-ring` | 0.48 | 0.48 | 0.48 | 200 / 200 | 0.00 | 0.000 | 0 |
| `wheel` | 0.01 | 0.01 | 0.01 | 800 / 800 | 0.00 | 0.000 | 0 |
| `wheel-many` | 0.01 | 0.26 | 0.25 | 1000 / 1000 | 0.00 | 0.000 | 0 |
| `wheel-end` | 0.00 | 0.00 | 0.00 | 0 / 0 | 0.00 | 0.000 | 0 |
| `page-down` | 12.33 | 0.69 | 0.67 | 100 / 450 | 0.00 | 0.000 | 0 |
| `line-down` | 0.19 | 0.20 | 0.20 | 250 / 200 | 0.00 | 0.000 | 0 |
| `line-held` | 20.88 | 0.10 | 0.10 | 250 / 167 | 0.00 | 0.000 | 0 |
| `page-end` | 67.56 | 67.93 | 67.93 | 233 / 600 | 0.00 | 0.000 | 9 |
| `scroll-bar` | 1.23 | 1.23 | 1.23 | 1000 / 1017 | 0.00 | 0.000 | 0 |
| `scroll-bar-hover` | 0.00 | 0.00 | 0.00 | 0 / 0 | 0.00 | 0.000 | 0 |
| `caret` | 82.11 | 29.11 | 29.11 | 2100 / 2100 | 0.00 | 0.000 | 0 |
| `zoom-text` | 2.02 | 2.02 | 2.02 | 17 / 17 | 0.00 | 0.000 | 0 |
| `split-open` | 31.14 | 4.51 | 1.24 | 400 / 450 | 0.00 | 0.000 | 0 |
| `split-drag` | 0.28 | 0.28 | 0.47 | 300 / 300 | 0.19 | 0.000 | 0 |
| `page-other` | 1.14 | 1.14 | 0.07 | 67 / 50 | 0.00 | 0.000 | 0 |
| `details-open` | 0.81 | 0.81 | 0.81 | 0 / 0 | 0.00 | 0.000 | 0 |
| `details-close` | 22.81 | 3.83 | 1.06 | 283 / 267 | 0.00 | 0.000 | 0 |
| `details-reverse` | 9.73 | 2.21 | 1.12 | 383 / 367 | 0.00 | 0.000 | 0 |
| `picture-open` | 1.50 | 1.50 | 0.67 | 700 / 483 | 0.00 | 0.952 | 1 |
| `picture-close` | 3.91 | 2.30 | 0.63 | 467 / 400 | 111.41 | 0.121 | 1 |
| `picture-reverse` | 3.32 | 1.50 | 0.78 | 550 / 517 | 75.94 | 0.922 | 3 |
| `picture-pinch` | 0.11 | 0.11 | 0.11 | 150 / 350 | 0.00 | 0.000 | 0 |
| `picture-step` | 13.16 | 0.48 | 0.48 | 433 / 433 | 0.00 | 0.000 | 0 |
| `picture-twice` | 16.76 | 0.49 | 0.49 | 467 / 467 | 0.00 | 0.000 | 0 |
| `picture-pan` | 0.01 | 0.01 | 0.01 | 33 / 33 | 0.00 | 0.000 | 0 |
| `settings-segment` | 0.80 | 0.00 | 0.00 | 350 / 367 | 0.00 | 0.000 | 0 |
| `settings-stepper` | 14.69 | 2.07 | 2.07 | 950 / 800 | 2.94 | 0.000 | 0 |
| `settings-switch` | 16.03 | 3.07 | 3.07 | 350 / 400 | 0.00 | 0.000 | 0 |
| `over-close` | 5.52 | 5.52 | 0.51 | 333 / 250 | 0.00 | 0.000 | 0 |
| `over-segment` | 9.23 | 6.07 | 0.56 | 333 / 250 | 0.00 | 0.000 | 0 |
| `over-segment-on` | 0.00 | 0.00 | 0.00 | 0 / 0 | 0.00 | 0.000 | 0 |
| `over-theme` | 0.00 | 0.00 | 0.00 | 0 / 0 | 0.00 | 0.000 | 0 |
| `over-button` | 4.70 | 4.70 | 0.44 | 333 / 250 | 0.00 | 0.000 | 0 |
| `over-dropdown` | 5.12 | 5.12 | 0.26 | 333 / 250 | 0.00 | 0.000 | 0 |
| `over-stepper` | 6.49 | 6.49 | 0.58 | 333 / 250 | 0.00 | 0.000 | 0 |
| `over-switch-on` | 1.58 | 1.16 | 1.16 | 333 / 250 | 0.00 | 0.000 | 0 |
| `over-switch-off` | 1.99 | 1.99 | 1.99 | 100 / 0 | 0.00 | 0.000 | 0 |
| `over-mode` | 5.75 | 5.75 | 2.68 | 333 / 250 | 0.00 | 0.000 | 0 |
| `over-mode-on` | 5.23 | 5.23 | 2.42 | 317 / 250 | 0.00 | 0.000 | 0 |
| `over-foot` | 6.66 | 6.66 | 0.74 | 333 / 250 | 0.00 | 0.000 | 0 |
| `over-file` | 6.27 | 6.27 | 2.83 | 333 / 250 | 0.00 | 0.000 | 0 |
| `over-recent` | 4.74 | 4.74 | 2.03 | 333 / 250 | 0.00 | 0.000 | 0 |
| `over-find` | 5.86 | 5.86 | 0.49 | 333 / 250 | 0.00 | 0.000 | 0 |
| `over-quick-open` | 0.16 | 0.16 | 0.16 | 500 / 17 | 0.00 | 0.000 | 0 |
| `over-theme-row` | 0.03 | 0.03 | 0.03 | 500 / 133 | 0.00 | 0.600 | 0 |
| `over-zoom` | 0.02 | 0.02 | 0.01 | 333 / 250 | 0.00 | 0.001 | 0 |
| `over-link` | 0.28 | 0.28 | 0.28 | 250 / 250 | 0.00 | 0.000 | 0 |
| `over-code` | 0.00 | 0.00 | 0.00 | 0 / 0 | 0.00 | 0.000 | 0 |
| `scroll-in-fade` | 10.91 | 2.08 | 0.19 | 700 / 483 | 0.00 | 0.127 | 1 |
| `split-close` | 37.91 | 7.49 | 1.28 | 400 / 467 | 0.00 | 0.127 | 1 |
| `menu-still` | 13.19 | 5.93 | 0.87 | 467 / 633 | 0.00 | 0.183 | 3 |
| `tab-close-still` | 16.44 | 4.41 | 0.00 | 167 / 483 | 0.00 | 0.176 | 9 |
| `tab-select-still` | 15.76 | 4.20 | 0.04 | 167 / 483 | 0.00 | 0.176 | 0 |
| `wheel-still` | 0.10 | 0.10 | 0.10 | 183 / 0 | 0.00 | 0.000 | 0 |
| `picture-still` | 21.55 | 6.02 | 3.61 | 167 / 417 | 0.00 | 0.983 | 1 |
