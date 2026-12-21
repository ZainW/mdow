# Mdow

Mdow on [Rune](https://github.com/anomalyco/rune), the app the site offers for Linux and macOS.

On the Mac, run the bundle rather than the bare binary when you need Finder's "Open With", the
Dock icon or the app icon. `cargo run` is fine for everything else.

## Not on Linux yet

Printing and PDF export (WebKit does them on the Mac), Share, Speech, Look Up, full screen from inside the app, and a window app ID (Rune doesn't set one, so docks show a generic icon for the running window). A second launch opens a second window rather than handing its files to the first.

## Differs or missing

- **Scrolling** drops a frame or two in a 900-frame glide on a quiet machine, and more when the CPU is busy: Rune redraws the window each frame while it scrolls, where AppKit lets the compositor move what's already drawn.
- **Selection and VoiceOver** reach only the rows near the viewport (Rune builds no others); ⌘A and copy are handled for the whole document, but a drag across a long document can't select rows that have scrolled out.
- **Look Up** opens Dictionary rather than AppKit's inline popover; Services and Writing Tools don't apply to Rune text.
- **Updates**: no Sparkle yet, so it doesn't update itself. Releases sign and notarize it (`.github/workflows/release.yml`).
