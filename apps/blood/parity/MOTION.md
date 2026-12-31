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
fails. The companion's agent in these plays is a made-up one, `tools/motion_agent.py`: nothing is sent anywhere.

## How the toolkit answers

`pkg/ui` has its own way of starting a fade, letting go of a hover and showing a press. An app that has to move like
another toolkit's asks for that with `ui.Feel` (`pkg/ui/slab/feel.blood`), which is off by default. Mdow's is `FEEL` in
`app/frame.blood`:

| Setting | What it does |
|---|---|
| `leads` | what a message starts is a step on its way in the first frame that shows it |
| `together` | what leaves inside something that leaves goes with it |
| `still_secs` .18 | with less motion, a fade is eased over .18 s |
| `lift_secs` .1 | a hover goes over .1 s; it lights up at once |
| `press_secs` .1, `release_secs` .25 | the springs a press comes and goes on, whatever the hover does |
| `press_follows` | what's held looks pressed only under the pointer |

## What moves

Springs are seconds, in / out, with no bounce unless one is named. Rust paths are in `apps/rune/src`, and `kit-core`,
`motion`, `runtime` and `headless` are Rune's crates at `ad90f01`. Blood paths are in `apps/blood`.

| What | Rust | Its parameters | Blood | Same? |
|---|---|---|---|---|
| Sidebar, card's place and fade | `ui.rs:53`, `:437` | .3; fade .3 / .24; by keys at once | `app/frame.blood`, `ROOM` | yes |
| Companion | `app.rs:1951` | .3 / .24; by keys at once | `app/frame.blood`, `body` | yes |
| Companion's "Starting", setup, greeting and chat | `companion/view.rs`, `runtime commit/apply/exits/retire.rs` | cross in .3 / .24 when something done here changes them; at once when an agent's answer does | `app/companion_view.blood`, `screens` | yes; those with "Starting" or the setup in them by tests and by eye, since a capture never starts an agent |
| Page on a tab or link | `ui.rs:391` | fades in .3, the old one gone at once | `app/frame.blood`, `page` | yes |
| Split View | `ui.rs:391` | .3 / .24 | `app/frame.blood`, `card`, `gone_halves` | yes |
| Settings, Shortcuts, connect | `sheets.rs:69` | .3 / .24 | `app/frame.blood`, `fading` | nearly: see below |
| Menus | `kit-core overlays/popover.rs:32` | there at once, out .25 | `kit/menus.blood`, `menu` | yes |
| Submenus | `kit-core overlays/menu/wiring.rs:15`, `headless menu_aim.rs` | open after 200 ms, take over after 100 ms, wait for a pointer on its way | `kit/menus.blood`, `SUB_OPENS_NS`, `MenuAim` | same rules, by tests; not filmed |
| Tooltips | `ui.rs:25`, `runtime init.rs:91` | after .5 s, at once within .3 s of another | `kit/floats.blood`, `TIP_DELAY_NS` | yes |
| Tab opens, closes | `kit-core shell/tab_strip/tab.rs:421` | .25 / .2, scale .95 | `kit/tabs.blood`, `tab_slot`, `tab_gone` | yes |
| Tabs close up | `kit-core shell/tab_strip/tab.rs:269` | .4 | `kit/tabs.blood`, `PLACE` | yes |
| Tab dragged | `kit-core shell/tab_strip/layout.rs:265`, `tab.rs:443` | others .25; lifted 1.03, .3 bounce .16 | `kit/tabs.blood`, `ASIDE` | yes |
| Quick Open | `quick_open.rs:464` | none | `app/frame.blood` | yes |
| Find bar | `ui.rs:495` | paper at once, what's in it .3; out at once | `app/frame.blood`, `APPEARS` | yes |
| Theme picker | `themes.rs:411` | page fades in .3 | `app/frame.blood`, `APPEARS` | yes |
| Another theme or appearance | `app.rs:622` | at once | `look/theme.blood` | yes |
| Outline marker, sidebar rows | `sidebar.rs` | at once | `app/sidebar.blood` | yes |
| Sidebar's Files and Outline | `sidebar.rs` | fill .3, icon .15 | `app/sidebar.blood`, `TAB_LIT`, `TAB_INK` | yes |
| Switch | `kit-core controls/switch.rs:221`, `tokens/kit.rs:342` | .25, colour through OKLab | `app/sheets.blood`, `CONTROL` | yes, up to 3 levels of 255 on its way |
| Segments | `kit-core controls/segmented.rs` | .25 | `app/sheets.blood`, `CONTROL` | yes |
| Stepper held | `sheets.rs:14` | 400 ms, then every 60 ms | `app/sheets.blood`, `poll` | yes |
| Hover | `kit-core tokens/kit/helpers.rs:102` | in at once, out .1 s eased | `FEEL` | yes |
| Press | `kit-core tokens/kit/helpers.rs:111` | in .1, out .25; goes as the pointer leaves | `FEEL` | yes |
| Focus ring | `ui.rs:20` | at once, for keys only | `kit/controls.blood`, `focus_ring` | yes |
| Toast | `ui.rs:140` | .25 / .18, from 8 pt below | `kit/toasts.blood`, `TOAST_RISE` | yes |
| Picture opens, goes back | `zoom.rs:188`, `reader/blocks.rs:784` | .3 / .24, between its places | `kit/zoom.blood`, `FLIGHT` | yes |
| Picture's zoom and pan | `kit-core image_zoom/glide.rs:8` | .3 | `kit/zoom.blood`, `zoom_spring` | yes |
| `<details>` | `reader/blocks.rs:424` | opens at once, text out .24 | `reader/blocks.blood`, `FOLDS` | yes |
| Text size | `app.rs` | at once | `app/commands.blood` | yes |
| Wheel, Page Down, End, arrows, overscroll | Rune's scroll | see `page-down`, `page-end`, `line-held`, `wheel-end` | `kit/rows.blood`, `GLIDE` | yes |
| Scroll bar | `kit-core scroll_bar/style.rs:29`, `bar.rs` | fade .14 / .28, widen .12, hold 750 ms, hover hit delay 140 ms, track page 90 % after 300 ms then every 60 ms | `kit/bar.blood`, `BAR_FADE`, `BAR_WIDEN`, `BAR_HOLD`, `REVEAL_DELAY`, `PAGE_DELAY`, `PAGE_EVERY` | yes; rows and plain `kit.scrolled` areas share the bar and its state |
| Caret | Rune | .5 s, starts again at any key, over the letters | `app/frame.blood`, `BLINK` | yes |
| A reply being written | `companion/view.rs:1306`, `runtime motion/reveal_phase.rs:182` | a word .18 s, 5.5 to 20 ms apart | `kit/reveal.blood`, `REVEAL` | yes, for an answer in one piece; pieces by tests |
| Spinner | `kit-core feedback/radar.rs:17` | a turn 1.8 s, 30 steps a second | `kit/controls.blood`, `spinner` | yes |
| Less motion | `motion props.rs:42` | everything stays put and fades, .18 s ease-in-out | `FEEL`; `app/app.blood`, `Wane` | yes |

Rust has no thinking shimmer. Submenus aren't filmed: the companion's model menu needs a real agent's list of models, and
Rust's others are in the Mac's own menu bar.

## Results

`Pixels` is the worst frame's mean difference (0 to 255) over the part that changes, less what differs at rest anyway,
which is `Resting`. "Before" is the first film of `blood/0.0.25`; what has no number there wasn't filmed then.

| 119 interactions filmed both times | Before | Now |
|---|---|---|
| Pixels, summed | 1126 | 64 |
| At 1.0 or less | 33 | 99 |

What's left, by how much it shows:

- `over-switch-*`, `settings-switch`: a switch's knob stands on another part of a pixel as it slides, so its edges differ.
- `settings-*`, `shortcuts-open`, `sheet-still`: about 2 levels while the sheet fades. Only captures draw Settings and
  Shortcuts in the window. In use both apps open them as windows of their own.
- `page-end`: Rust slides a page it jumped to onto whole pixels over .08 s, from less than half of one off. Blood is on
  them from the first frame.
- The sidebar and the companion are up to 1.3 at the edge of the card as it moves, .11 pt from Rust's.

What says it differs and isn't copied, since it's the Rust app's or the tool's own:

- `spinner`: the seconds beside it. Rust counts them on the real clock, so its picture says 7 or 8.
- `zoom-text`, `settings-stepper`: Rust wraps the lines one frame after the letters grow.
- `page-end`, `picture-*`: Rust draws no picture in the first frame after the trigger, so that frame isn't counted.
- `picture-close` and `picture-reverse` say 111 and 76 pt moved: while it flies, Rust's tree moves the page's own picture,
  and Blood's has the flight as another. What's drawn agrees.

| Interaction | Before | Now | Resting | Rest, Rust / Blood (ms) | Moved (pt) | Faded | One app only (frames) |
|---|---|---|---|---|---|---|---|
| `sidebar-close` | 6.74 | 1.03 | 0.03 | 617 / 467 | 0.11 | 0.005 | 0 |
| `sidebar-open` | 7.82 | 1.14 | 0.04 | 617 / 467 | 0.11 | 0.000 | 0 |
| `sidebar-key` | 21.57 | 0.00 | 0.03 | 0 / 0 | 0.00 | 0.000 | 0 |
| `sidebar-reverse` | 7.66 | 1.18 | 0.05 | 700 / 583 | 0.07 | 0.000 | 0 |
| `sidebar-reverse-open` | 8.30 | 1.27 | 0.03 | 683 / 567 | 0.07 | 0.008 | 0 |
| `sidebar-thrice` | 6.55 | 1.00 | 0.17 | 700 / 683 | 0.06 | 0.006 | 0 |
| `sidebar-still-open` | 1.32 | 0.06 | 0.04 | 167 / 167 | 0.00 | 0.000 | 0 |
| `companion-still-open` | 0.29 | 0.72 | 0.03 | 167 / 700 | 0.00 | 0.000 | 0 |
| `companion-still` | 13.81 | 1.16 | 0.02 | 167 / 167 | 0.00 | 0.000 | 0 |
| `find-still` | 2.65 | 0.13 | 0.13 | 167 / 167 | 0.00 | 0.000 | 0 |
| `split-still` | 41.30 | 0.34 | 0.04 | 167 / 167 | 0.00 | 0.000 | 0 |
| `details-still` | 24.17 | 0.07 | 0.05 | 167 / 167 | 0.00 | 0.000 | 0 |
| `sidebar-still` | 0.03 | 0.03 | 0.03 | 150 / 0 | 0.00 | 0.000 | 9 |
| `sidebar-mode` | 18.38 | 0.20 | 0.23 | 267 / 400 | 0.00 | 0.000 | 0 |
| `companion-open` | 1.63 | 0.72 | 0.03 | 700 / 700 | 0.00 | 0.000 | 0 |
| `companion-close` | 3.83 | 1.03 | 0.02 | 350 / 383 | 0.00 | 0.005 | 0 |
| `companion-reverse` | 1.72 | 0.73 | 0.02 | 433 / 500 | 0.12 | 0.009 | 0 |
| `companion-key` | 7.42 | 0.01 | 0.03 | 700 / 700 | 0.00 | 0.000 | 0 |
| `spinner` |  | 3.45 | 9.70 | 1200 / 1200 | 0.00 | 0.000 | 0 |
| `ask` |  | 0.60 | 0.26 | 700 / 700 | 0.00 | 0.001 | 0 |
| `ask-still` |  | 0.79 | 0.27 | 167 / 700 | 0.00 | 0.001 | 0 |
| `chat-new` |  | 0.97 | 0.05 | 700 / 400 | 0.00 | 0.000 | 0 |
| `chat-new-still` |  | 0.99 | 0.05 | 167 / 167 | 0.00 | 0.000 | 0 |
| `answer` |  | 0.01 | 0.37 | 1000 / 1000 | 0.00 | 0.000 | 0 |
| `answer-still` |  | 0.11 | 0.28 | 0 / 1000 | 0.00 | 0.000 | 0 |
| `sidebar-drag` | 0.10 | 0.01 | 0.07 | 250 / 250 | 0.00 | 0.000 | 0 |
| `tab-new` | 5.57 | 0.17 | 0.08 | 617 / 617 | 0.01 | 0.000 | 0 |
| `tab-new-many` | 5.78 | 0.20 | 0.09 | 683 / 667 | 0.02 | 0.000 | 0 |
| `tab-select` | 14.87 | 0.37 | 0.05 | 433 / 467 | 0.00 | 0.000 | 0 |
| `tab-close` | 15.33 | 0.47 | 0.04 | 700 / 467 | 0.01 | 0.004 | 13 |
| `tab-close-two` | 19.44 | 0.66 | 0.65 | 700 / 550 | 0.02 | 0.002 | 5 |
| `tab-press` | 27.69 | 0.32 | 0.05 | 400 / 467 | 0.00 | 0.000 | 0 |
| `tab-hover-out` | 5.67 | 0.00 | 0.07 | 0 / 0 | 0.00 | 0.000 | 0 |
| `tab-close-press` | 6.11 | 0.74 | 0.12 | 700 / 683 | 0.02 | 0.000 | 0 |
| `tab-hover` | 7.50 | 0.01 | 0.08 | 0 / 0 | 0.00 | 0.000 | 0 |
| `tab-drag` | 26.83 | 0.34 | 0.05 | 983 / 1000 | 0.63 | 0.000 | 0 |
| `tab-drag-back` | 28.06 | 0.33 | 0.06 | 800 / 783 | 0.02 | 0.000 | 0 |
| `quick-open` | 0.80 | 0.15 | 0.13 | 500 / 500 | 0.00 | 0.000 | 0 |
| `quick-open-close` | 0.04 | 0.04 | 0.02 | 267 / 0 | 0.00 | 0.000 | 0 |
| `quick-open-type` | 0.33 | 0.04 | 0.07 | 600 / 600 | 0.00 | 0.000 | 0 |
| `settings-open` | 22.24 | 2.13 | 0.08 | 700 / 400 | 0.00 | 0.000 | 0 |
| `settings-close` | 21.75 | 2.27 | 0.02 | 283 / 317 | 0.00 | 0.000 | 0 |
| `settings-reverse` | 22.24 | 3.71 | 0.02 | 350 / 367 | 0.00 | 0.127 | 0 |
| `shortcuts-open` | 21.86 | 2.08 | 0.08 | 700 / 400 | 0.00 | 0.000 | 0 |
| `sheet-still` | 22.40 | 2.05 | 0.08 | 167 / 167 | 0.00 | 0.000 | 0 |
| `menu-open` | 0.85 | 0.10 | 0.09 | 83 / 83 | 0.00 | 0.000 | 0 |
| `menu-close` | 12.35 | 0.27 | 0.01 | 300 / 333 | 0.00 | 0.000 | 0 |
| `menu-close-keys` | 11.93 | 0.26 | 0.01 | 300 / 333 | 0.00 | 0.000 | 0 |
| `quick-open-click-close` | 0.00 | 0.10 | 0.22 | 500 / 0 | 0.00 | 0.000 | 0 |
| `settings-click-close` | 21.67 | 2.21 | 0.07 | 500 / 317 | 0.00 | 0.000 | 0 |
| `menu-reverse` | 12.67 | 0.29 | 0.02 | 367 / 400 | 0.00 | 0.000 | 0 |
| `menu-hover` | 0.17 | 0.20 | 0.27 | 100 / 100 | 0.00 | 0.000 | 0 |
| `menu-leave` | 7.21 | 0.57 | 0.11 | 100 / 100 | 0.00 | 0.000 | 0 |
| `menu-keys` | 0.03 | 0.01 | 0.26 | 200 / 200 | 0.00 | 0.000 | 0 |
| `menu-context` | 9.04 | 0.15 | 0.15 | 83 / 83 | 0.00 | 0.000 | 0 |
| `tooltip` | 15.16 | 0.19 | 0.21 | 200 / 200 | 0.00 | 0.000 | 0 |
| `tooltip-next` | 1.12 | 0.09 | 0.16 | 83 / 83 | 0.00 | 0.000 | 0 |
| `tooltip-leave` | 0.83 | 0.07 | 0.05 | 83 / 83 | 0.00 | 0.000 | 0 |
| `tooltip-brief` | 6.66 | 0.56 | 0.29 | 283 / 283 | 0.00 | 0.000 | 0 |
| `themes-open` | 9.48 | 0.86 | 0.15 | 500 / 500 | 0.00 | 0.005 | 0 |
| `themes-close` | 16.91 | 0.04 | 0.02 | 317 / 467 | 0.00 | 0.952 | 0 |
| `find-open` | 2.61 | 0.14 | 0.13 | 500 / 500 | 0.00 | 0.000 | 0 |
| `find-close` | 0.00 | 0.00 | 0.00 | 0 / 0 | 0.00 | 0.000 | 0 |
| `find-next` | 3.01 | 0.01 | 0.36 | 1200 / 1200 | 0.00 | 0.000 | 0 |
| `toast` | 11.17 | 0.70 | 0.19 | 600 / 333 | 0.00 | 0.000 | 0 |
| `hover-in` | 0.19 | 0.09 | 0.37 | 0 / 0 | 0.00 | 0.000 | 0 |
| `hover-out` | 6.66 | 0.56 | 0.29 | 83 / 83 | 0.00 | 0.000 | 0 |
| `hover-quick` | 2.78 | 0.36 | 0.20 | 183 / 183 | 0.00 | 0.000 | 0 |
| `press-hold` | 11.58 | 1.19 | 0.11 | 383 / 367 | 0.00 | 0.000 | 0 |
| `press-quick` |  | 1.20 | 0.11 | 233 / 217 | 0.00 | 0.000 | 0 |
| `press-back` |  | 1.19 | 0.11 | 583 / 567 | 0.00 | 0.000 | 0 |
| `row-hover` | 2.39 | 0.49 | 0.02 | 217 / 200 | 0.00 | 0.000 | 0 |
| `row-select` | 0.78 | 0.31 | 0.05 | 1000 / 967 | 0.00 | 0.000 | 0 |
| `focus-ring` | 0.48 | 0.07 | 0.08 | 200 / 200 | 0.00 | 0.000 | 0 |
| `wheel` | 0.01 | 0.00 | 0.04 | 800 / 800 | 0.00 | 0.000 | 0 |
| `wheel-many` | 0.01 | 0.32 | 0.02 | 1000 / 1000 | 0.00 | 0.000 | 0 |
| `wheel-end` | 0.00 | 0.00 | 0.00 | 0 / 0 | 0.00 | 0.000 | 0 |
| `page-down` | 12.33 | 0.81 | 0.02 | 100 / 450 | 0.00 | 0.000 | 0 |
| `line-down` | 0.19 | 0.00 | 0.03 | 250 / 200 | 0.00 | 0.000 | 0 |
| `line-held` | 20.88 | 0.01 | 0.04 | 250 / 117 | 0.00 | 0.000 | 0 |
| `page-end` | 67.56 | 0.91 | 0.04 | 233 / 600 | 0.00 | 0.000 | 0 |
| `scroll-bar` | 1.23 | 0.73 | 0.04 | 1000 / 1017 | 0.00 | 0.000 | 0 |
| `scroll-bar-hover` | 0.00 | 0.00 | 0.00 | 0 / 0 | 0.00 | 0.000 | 0 |
| `caret` | 82.11 | 0.05 | 0.16 | 2100 / 2100 | 0.00 | 0.000 | 0 |
| `zoom-text` | 2.02 | 2.23 | 0.06 | 17 / 0 | 0.00 | 0.000 | 0 |
| `split-open` | 31.14 | 0.18 | 0.09 | 400 / 400 | 0.00 | 0.000 | 0 |
| `split-drag` | 0.28 | 0.76 | 0.51 | 300 / 250 | 0.15 | 0.000 | 0 |
| `page-other` | 1.14 | 0.12 | 0.30 | 67 / 67 | 0.00 | 0.000 | 0 |
| `details-open` | 0.81 | 0.20 | 0.23 | 0 / 0 | 0.00 | 0.000 | 0 |
| `details-close` | 22.81 | 0.10 | 0.05 | 283 / 317 | 0.00 | 0.000 | 0 |
| `details-reverse` | 9.73 | 0.75 | 0.74 | 383 / 417 | 0.00 | 0.000 | 0 |
| `picture-open` | 1.50 | 0.80 | 0.06 | 700 / 417 | 0.00 | 0.952 | 0 |
| `picture-close` | 3.91 | 1.10 | 0.07 | 467 / 317 | 111.41 | 0.000 | 0 |
| `picture-reverse` | 3.32 | 0.12 | 0.07 | 550 / 400 | 75.94 | 0.922 | 0 |
| `picture-pinch` | 0.11 | 0.14 | 0.22 | 150 / 333 | 0.00 | 0.000 | 0 |
| `picture-step` | 13.16 | 0.21 | 0.27 | 433 / 433 | 0.00 | 0.000 | 0 |
| `picture-twice` | 16.76 | 0.22 | 0.23 | 467 / 467 | 0.00 | 0.000 | 0 |
| `picture-pan` | 0.01 | 0.00 | 0.24 | 33 / 100 | 0.00 | 0.000 | 0 |
| `settings-segment` | 0.80 | 0.00 | 0.02 | 350 / 317 | 0.00 | 0.000 | 0 |
| `settings-stepper` | 14.69 | 2.15 | 0.22 | 950 / 800 | 2.94 | 0.000 | 0 |
| `settings-switch` | 16.03 | 1.81 | 0.02 | 350 / 350 | 0.00 | 0.000 | 0 |
| `over-close` | 5.52 | 1.21 | 0.22 | 333 / 333 | 0.00 | 0.000 | 0 |
| `over-segment` | 9.23 | 0.77 | 0.09 | 333 / 333 | 0.00 | 0.000 | 0 |
| `over-segment-on` | 0.00 | 0.00 | 0.00 | 0 / 0 | 0.00 | 0.000 | 0 |
| `over-theme` | 0.00 | 0.00 | 0.00 | 0 / 0 | 0.00 | 0.000 | 0 |
| `over-button` | 4.70 | 0.16 | 0.09 | 333 / 333 | 0.00 | 0.000 | 0 |
| `over-dropdown` | 5.12 | 0.23 | 0.12 | 333 / 317 | 0.00 | 0.000 | 0 |
| `over-stepper` | 6.49 | 0.37 | 0.36 | 333 / 333 | 0.00 | 0.000 | 0 |
| `over-switch-on` | 1.58 | 1.51 | 0.02 | 333 / 333 | 0.00 | 0.000 | 0 |
| `over-switch-off` | 1.99 | 1.99 | 0.00 | 100 / 0 | 0.00 | 0.000 | 0 |
| `over-mode` | 5.75 | 0.75 | 0.09 | 333 / 317 | 0.00 | 0.000 | 0 |
| `over-mode-on` | 5.23 | 0.66 | 0.35 | 317 / 317 | 0.00 | 0.000 | 0 |
| `over-foot` | 6.66 | 0.53 | 0.67 | 333 / 333 | 0.00 | 0.000 | 0 |
| `over-file` | 6.27 | 0.90 | 0.02 | 333 / 317 | 0.00 | 0.000 | 0 |
| `over-recent` | 4.74 | 0.79 | 0.10 | 333 / 317 | 0.00 | 0.000 | 0 |
| `over-find` | 5.86 | 0.92 | 0.08 | 333 / 333 | 0.00 | 0.000 | 0 |
| `over-quick-open` | 0.16 | 0.14 | 0.45 | 500 / 17 | 0.00 | 0.000 | 0 |
| `over-theme-row` | 0.03 | 0.02 | 0.03 | 500 / 133 | 0.00 | 0.600 | 0 |
| `over-zoom` | 0.02 | 0.01 | 0.23 | 333 / 333 | 0.00 | 0.001 | 0 |
| `over-link` | 0.28 | 0.00 | 0.06 | 250 / 250 | 0.00 | 0.000 | 0 |
| `over-code` | 0.00 | 0.00 | 0.00 | 0 / 0 | 0.00 | 0.000 | 0 |
| `scroll-in-fade` | 10.91 | 0.48 | 0.03 | 700 / 467 | 0.00 | 0.000 | 0 |
| `split-close` | 37.91 | 0.42 | 0.04 | 400 / 400 | 0.00 | 0.000 | 0 |
| `menu-still` | 13.19 | 0.27 | 0.02 | 467 / 467 | 0.00 | 0.000 | 0 |
| `tab-close-still` | 16.44 | 0.81 | 0.04 | 167 / 167 | 0.00 | 0.004 | 9 |
| `tab-select-still` | 15.76 | 0.23 | 0.05 | 167 / 167 | 0.00 | 0.000 | 0 |
| `wheel-still` | 0.10 | 0.11 | 0.04 | 183 / 0 | 0.00 | 0.000 | 0 |
| `picture-still` | 21.55 | 0.25 | 0.06 | 167 / 167 | 0.00 | 0.983 | 0 |
