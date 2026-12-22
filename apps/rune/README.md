# Mdow

Mdow on [Rune](https://github.com/anomalyco/rune), the app the site offers for macOS, Windows and Linux.

On the Mac, run the bundle rather than the bare binary when you need Finder's "Open With", the
Dock icon or the app icon. `cargo run` is fine for everything else.

## Not on Windows or Linux yet

Printing and PDF export (WebKit does them on the Mac), Share, Look Up, and full screen from inside the app.

## Differs or missing

- **Scrolling** drops a frame or two in a 900-frame glide on a quiet machine, and more when the CPU is busy: Rune redraws the window each frame while it scrolls, where AppKit lets the compositor move what's already drawn.
- **VoiceOver** reaches only the rows near the viewport: Rune builds no others.
- **Services and Writing Tools** don't apply to Rune text.
- **Updates**: no Sparkle yet, so it doesn't update itself. Releases sign and notarize it (`.github/workflows/release.yml`).
