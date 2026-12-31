# Pixels

How near a screen at rest is to the Rust app's. What moves is in [`MOTION.md`](MOTION.md), how it's drawn in
[`pkg/ui/PATCHES.md`](../pkg/ui/PATCHES.md) under "Pixels as Rune draws them".

## How to run

```sh
tools/build.sh --dev -o bin/mdow
for k in 1 1.25 1.5 2; do                                  # pixels to a point
  tools/refs.sh --ref ~/.cache/mdow-blood-parity/ref-$k --scale $k     # once, with the Rust app
  python3 -I tools/parity.py --all --jobs 4 --ref ~/.cache/mdow-blood-parity/ref-$k --out ~/.cache/mdow-blood-parity/out-$k
done
```

The scenes are in `scenes.txt`: 267 pictures, light and dark. `off` is the share of a picture's pixels that differ by more
than 8 of 255 in any colour (`--threshold`). `--out` has each picture and `summary.json`.

## Results

| Pixels to a point | Mean off | Worst | Which |
|---|---|---|---|
| 1 | 0.028% | 0.066% | `folder`, light |
| 1.25 | 0.029% | 0.078% | `diagrams-2`, dark |
| 1.5 | 0.022% | 0.070% | `diagrams-1`, dark |
| 2 | 0.015% | 0.051% | `page-3`, light |

No picture is over 0.1% at any of them. `quick-open*` is left out of the all-scenes table above: it shows the folder the app was built in, so it differs from
one checkout to the next.

The bar scenes (`outline-bars`, `settings-bars`, `quick-open-bars`, `themes-bars`, `files-bars`,
`search-bars`) scroll a plain area just before the picture, inside the 750 ms hold. Their bar
geometry was checked point for point against Rust's tree: the tracks, 6 pt thumbs and their
offsets agreed within 0.1 pt (the one 0.06 pt difference is `search-bars`'s thumb). At 2x their
pixel means were 0.013–0.086 and off shares 0.013–0.067 %, in both themes. `files-bars` uses a
330 pt tall window so the six-file tree overflows there; the small height is why its role score
is lower than the others.

## What still differs

By how much of it there is:

- Icons. Rust draws each of an icon's shapes by one of several rules of Skia's, and Blood fills them all by one: the area
  of the shape, its lines ending on quarters of a pixel above 18 pixels. Only edge pixels differ.
- Inline code in the companion is 0.1% too wide.
- A side of a split view whose edge falls on the middle of a pixel stops one column short of Rust's. Since 0.0.26 Blood's
  shaders leave out a pixel whose middle is right on the far edge of a clip. It's 33 pixels of `split-long` at 1.
- A few labels in the Mermaid diagrams and the count in the find bar, by a fraction of a pixel across.

Letters are drawn from the same fonts by FreeType here and by Rune's own code there, so another version of FreeType can
change these numbers. They're from Linux.

## On a Mac

At 2, on an Apple silicon Mac against the Rust app's own Mac build, with `--rust` and `--binary` naming the two apps'
executables: half the pictures are under 0.05% off, and the mean is 0.11%. What differs beyond the list above:

- Menus, 0.5% to 4%. Both apps open the system's own in a window. In a picture without one the Rust app leaves them
  out, and this one draws them.
- Chinese, 1.9%, and Hebrew and Arabic, 1.5%: the Mac's own fallback fonts here, Rune's choice there.
- A page of emoji, 0.2%: ☎ and ✔ as text come from another of the Mac's fonts, and one in inline code has 3 points
  less around it. And the arrow and ⌘ in a shortcut.
- Formulas, whose strokes are slightly thinner.
