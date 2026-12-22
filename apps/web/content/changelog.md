---
title: Changelog
description: What's new in Mdow
---

# Changelog

## v2.2.0

Latest release.

- Experimental: read your Notion pages in Mdow. It's off until you turn it on in Settings, under Experimental
- Connect with `ntn`, Notion's CLI, if you have it, or with a token you make in Notion
- Find Notion pages by title in Quick Open, or press ⇧⌘K (Ctrl+Shift+K) to search Notion alone. Pasting a Notion link opens that page
- Notion pages open like any other document, with an outline, find, tabs and split view, and stay readable without a connection
- Ask the companion about a Notion page. Mdow only reads from Notion and never changes anything there

## v2.1.0

- Mdow for Windows: the same native app as on Mac and Linux, for Windows 10 and 11 on x64. The installer needs no administrator, adds Mdow to the Start menu and "Open with", and replaces the earlier Electron app
- The Windows installer isn't signed yet, so Windows may warn you the first time: choose More info, then Run anyway
- On Windows, a document can't make your computer contact a network share through its pictures
- Quick Open no longer lists files whose only match is in the folders above the one you have open
- On Linux desktops where Mdow draws its own window buttons, the header leaves room for them
- Downloads are named for the system they're for, with one `SHA256SUMS.txt` to check them all

## v2.0.0

- Fully native on Mac and Linux: one app on both, written in Rust and drawn by Rune's GPU renderer, with no Electron and no web view behind your markdown
- The Mac app is now named `Mdow.app` and replaces `Mdow Rune.app`. Your settings carry over the first time it starts, and you can delete the old app
- Search every document in the open folder from the sidebar with ⇧⌘F (Ctrl+Shift+F), and move through the results with the arrow keys
- Click a picture to open it large, zoom and pan it, and step through the others in the document
- Mermaid diagrams are drawn by a new native renderer, and collapsible `<details>` sections and definition lists now display properly
- Code is coloured much faster, with new lexers for about 80 languages, and each block shows its language above the code with a Copy button that stays put
- Faster where it was slow: large tables open nearly twice as fast, long documents open over 10% sooner, pictures and formulas appear about three times sooner, zooming a very long document takes half the time, and folder search answers twice as fast once it has read the folder
- The reader keeps the exact line you were on when you switch tabs, go back, split the pane, show or hide the sidebar, or reload a file that changed above you
- The scroll bar holds still in long documents instead of jumping as pages load, and a document you open in the same tab no longer flashes the one before it
- On Linux, opening a file while Mdow is running hands it to the window you already have, docks and launchers show Mdow's own icon for it, and the pop-up menus are drawn in the app's style
- Quick Open ranks what you typed better, so a heading that contains the word comes before a command that merely has its letters
- Everything works from the keyboard: Return presses the focused button, Tab reaches pictures, Copy buttons and collapsible sections, and one clear focus ring shows where you are
- In a small window the sidebar gives way before the document does, and Find fits the pane it searches
- The companion has one place to accept or decline an edit, follows your Omarchy theme, and Escape no longer declines an edit you haven't read
- On Omarchy, panels, buttons and menus follow your theme's corners, and every colour is checked for contrast against the theme's own background
- Quick Open, Settings, the sidebar and the welcome screen are tidied throughout, and messages now say what happened and what to do next
- Linux builds come as an AppImage only; the Flatpak is no longer made

## v1.18.0

- Mdow for Linux is now a full release, not a preview: every version ships an AppImage and a Flatpak beside the Mac app, on the download page and GitHub Releases
- The download page offers Linux visitors the AppImage directly
- The chat beside your documents now works with Claude, Codex and Cursor as well as OpenCode. Reads inside the folder run, edits come back as diffs to accept or decline, and anything else is declined
- The chat streams long answers much faster and stays smooth in long conversations
- The earlier Swift app for Mac (`Mdow.app`) and the GTK app for Linux are retired. The Swift app no longer gets updates, so move to `Mdow Rune.app` from the download page

## v1.17.0

- Mdow is now one app on Mac and Linux, drawn by its own GPU renderer instead of a different toolkit on each
- On Mac it is a new download, `Mdow Rune.app`, which installs beside the earlier app and keeps its own settings
- On Linux it replaces the GTK preview: it opens faster, scrolls without dropped frames and uses about half the memory
- On Omarchy it takes its colours and corners from your theme, and `omarchy theme set` recolours open windows at once, diagrams and formulas included
- Documents full of code blocks open with far less memory, and their code is coloured sooner
- A line ending inside a paragraph no longer forces a line break, so text wrapped at 80 columns in its file flows to the reading width
- This version doesn't update itself yet: get new versions from the download page. The earlier Mac app keeps updating itself for now
- Not on Linux yet: printing and PDF export

## v1.16.3

- Mermaid diagrams now follow a theme change in every tab on Mac, including documents that were in the background when the theme changed

## v1.16.2

- Mdow for Windows and Linux moves to Electron 45, with a newer Chromium underneath
- Mdow Native picks up newer markdown and diagram libraries: marked 18.1 and Pele 1.8
- The app and the site run on newer foundations: React 19.3, Vite 8.3, TypeScript 7 and Tailwind 4.3, with refreshed lint and format tooling

## v1.16.1

- On Mac, Mdow is now a native app: rebuilt in Swift on AppKit and TextKit, with no web view. It replaces the Electron version on Mac: get it from the download page and move `Mdow.app` to Applications over the old one
- A calm look of its own: the document sits on a sheet of warm paper (or neutral ink in dark mode), set in Charter, with tabs in the header and a quiet sidebar for the outline, files and recents
- Tables, task lists, alerts, footnotes, syntax-highlighted code, Mermaid diagrams and math render natively, and HTML files open with JavaScript off
- Quick Open (⌘K), a find bar that counts matches, split view, back and forward per tab, and live reload that keeps your place
- The OpenCode companion comes along: ask about a document and approve every suggested edit as a diff
- Signed, notarized and self-updating, for Apple Silicon Macs on macOS 15 or newer
- The Electron app carries on for Windows and Linux. Mdow Native for Mac is retired; Mdow Native carries on for Linux

## v1.15.1

- Mdow Native for Linux no longer needs libfuse2 installed to run its AppImage
- Mdow Native runs on Bun 1.4.3 on macOS and Linux

## v1.15.0

- Mdow Native opens very large tables about twice as fast, with a much shorter pause on open, and uses about half the memory while they're open
- Scrolling in Mdow Native does far less work: the scrollbar is drawn by the native renderer, and hovering over code blocks no longer interrupts a scroll
- Mdow Native starts faster and ships React's production build
- The Mdow Native scrollbar sits off the window edge like a macOS overlay scrollbar and is easier to see in dark mode
- Mdow Native runs on the latest gpuix renderer, which skips unchanged updates and paces frames to the display on macOS

## v1.14.0

- Mermaid diagrams render with Pele: all diagrams in a document draw about 4× faster with far less CPU and memory
- Diagrams follow the app theme, and switching between light and dark restyles them instantly instead of redrawing
- Mdow Native draws every Mermaid diagram type, including pie, gantt, mindmap, timeline, git graph and charts, and shows where a broken diagram's error is
- The desktop app ships about 2.5 MB less diagram code, and Mdow Native uses about 100 MB less memory on diagram-heavy documents

## v1.13.1

- Mdow Native stays responsive while opening large Markdown files and uses less memory until search is needed

## v1.13.0

- The desktop companion now runs on OpenCode 2 and uses the models you have signed in to there
- Ask the companion to change a document: each suggested edit appears right in the reader, like tracked changes, with changed words marked and Accept or Decline
- Edits waiting in another document show a dot on its tab and in the folder sidebar, plus a Review button that takes you there
- The companion chat is redesigned: one-click suggestions, @-mention documents, links that open documents in Mdow, a model picker in the message box, and New chat
- Every edit needs your approval, and the companion never runs shell commands

## v1.12.0

- Mdow Native stays smooth on big documents: long lists, tables and code blocks draw only what's on screen, so a 3,000-item list or 1,500-row table scrolls at full frame rate instead of 4 fps
- Mdow Native renders bold and heading weights correctly, and shapes text faster, with static font cuts
- Mdow Native draws Mermaid diagrams, with Show source and Copy buttons
- Mdow Native reads much more of HTML: page titles, inline SVG charts, Mermaid blocks, figures and details, plus an Open in Browser button
- Mdow Native has an overlay scrollbar, smooth keyboard scrolling, End and outline jumps that land exactly, and an outline that follows your reading
- Mdow Native matches the desktop app's design, shows a drop zone while you drag files over the window, and bundles its fonts on Linux
- Opening a multi-megabyte document on desktop shows its first pages right away while the rest loads

## v1.11.2

- Mdow Native is rebuilt in React on gpuix and Bun, replacing the Rust GPUI beta; it keeps the same settings, recents, and open tabs
- Mdow Native updates itself: a banner offers new versions, and Mdow → Check for Updates… checks on demand
- Mdow Native has a full menu bar, opens files from Finder and "Open With", and keeps ⌘W for closing tabs
- Mdow Native renders GitHub alerts, footnotes, images, tables, and syntax-highlighted code, and opens HTML files
- Mdow Native for Linux now ships as an AppImage
- v1.11.0 and v1.11.1 were tagged but never published: the release checks ran without Bun, then the Sparkle migration feed could not be signed

## v1.10.0

- Huge documents open about 5× faster: a 3 MB file renders fully in under a second, 9 MB in about 1.5 s
- Syntax highlighting and Mermaid diagrams render as you scroll to them, nearest first
- Large files parse in the background so the window stays responsive
- Outline jumps, links, tab switches, and live reload land exactly where you left off, even in huge files
- Live reload is faster and only re-renders the parts of the document that changed
- In-document search no longer rewrites the page and stays fast on huge files; the search bar floats instead of pushing the document down
- The outline stays fast with tens of thousands of headings and follows your reading position
- Opening a file from Finder while Mdow is closed now opens it in front instead of losing it
- No theme flash on launch, and a smaller, faster app startup
- Fixed unreadable menu highlights, invisible sequence-diagram labels, and a Settings dialog that could not scroll
- Better contrast, focus rings, and reduced-motion support across the app

## v1.9.3

- Fixed Mac Electron `CSC_NAME` so electron-builder no longer rejects the `Developer ID Application:` prefix that blocked v1.9.2
- v1.9.2 published Windows, Linux, and Native beta artifacts; the Mac Electron app did not
- Fixed Mac Electron release signing so the `.dmg` and `.zip` publish after electron-builder 26.15.3 failed to unlock its temporary keychain
- Centered the reading column and rendered Mermaid as ink-on-paper SVG
- Mac Native includes a Sparkle updater (disabled until signing keys are added)
- Fixed Mac Restart after an in-app update so Squirrel.Mac finishes the swap before the app quits
- Upgraded desktop and website dependencies, including Electron 44 and Wrangler

## v1.9.2

- Fixed Mac Electron release signing so the `.dmg` and `.zip` publish after electron-builder 26.15.3 failed to unlock its temporary keychain
- v1.9.1 published Windows, Linux, and Native beta artifacts; the Mac Electron app did not
- Centered the reading column and rendered Mermaid as ink-on-paper SVG
- Mac Native includes a Sparkle updater (disabled until signing keys are added)
- Fixed Mac Restart after an in-app update so Squirrel.Mac finishes the swap before the app quits
- Upgraded desktop and website dependencies, including Electron 44 and Wrangler

## v1.9.1

- Centered the reading column and rendered Mermaid as ink-on-paper SVG
- Mac Native includes a Sparkle updater (disabled until signing keys are added)
- Fixed Mac Restart after an in-app update so Squirrel.Mac finishes the swap before the app quits
- Upgraded desktop and website dependencies, including Electron 44 and Wrangler

## v1.9.0

- Native settings now switch the reading face; Inter, Geist, Charter, and JetBrains Mono ship in the app
- Native chrome: traffic-light clearance, sidebar toggle in the titlebar, double-click to zoom, and a finished command palette
- Opening an already-open file activates its tab instead of reloading
- Cmd+N opens a new window; the dock icon restores the last session when no windows are open
- Debug Native launches as Mdow Native.app so Cmd+Tab and the dock show the right name

## v1.8.1

- Native Recents no longer lists the same file twice when macOS keeps both `/var` and `/private/var` paths

## v1.8.0

- Native GPUI sidebar header is now Recents, Folder, and Outline, the palette opens workspace files, and settings preview the reading face
- Electron no longer animates sidebar, palette, find, or tab scroll on every use
- Added a separately distributed Mdow Native GPUI beta for Linux x64

## v1.7.2

- Native GPUI beta now includes find, command palette, settings, shortcuts, and sidebar modes
- Restores tabs, preferences, and window bounds across launches
- Virtualized the reader so large documents stay responsive
- Opens local HTML in a native viewer without a webview
- Fixed the GitHub Release workflow so Windows, macOS, and Linux artifacts all publish
- Fixed clippy errors that blocked the native Mac beta artifacts

## v1.7.1

- Native GPUI beta now includes find, command palette, settings, shortcuts, and sidebar modes
- Restores tabs, preferences, and window bounds across launches
- Virtualized the reader so large documents stay responsive
- Opens local HTML in a native viewer without a webview
- Fixed the GitHub Release workflow so Windows, macOS, and Linux artifacts all publish

## v1.7.0

- Native GPUI beta now includes find, command palette, settings, shortcuts, and sidebar modes
- Restores tabs, preferences, and window bounds across launches
- Virtualized the reader so large documents stay responsive
- Opens local HTML in a native viewer without a webview

## v1.6.2

- Hold ⌘ (macOS) or Ctrl (Windows/Linux) to glance at a keyboard cheat sheet without dimming the document
- Upgraded remaining desktop and web dependencies
- Polished docs and copy to match the current app

## v1.6.1

- Upgraded the comark markdown engine to 0.6 with API compatibility fixes
- Updated all desktop and web dependencies to their latest compatible versions
- Removed unused dependencies for leaner builds and a deduplicated lockfile

## v1.6.0

- Added a separately distributed Mdow Native GPUI beta for Apple Silicon Macs
- Added a local, read-only AI Companion for asking questions about Markdown documents through installed ACP providers
- Added focused-document, open-folder, and `@`-tagged context with clickable source citations
- Streamed Markdown answers alongside collapsible thinking and tool activity in drawer and expanded views
- Hardened long responses, cancellation, multi-window routing, provider fallback, and custom executable setup

## v1.5.2

- Updated desktop and website dependencies, including Electron, TypeScript, Vite, and build tooling
- Moved installs to pnpm 11's Rust-based engine for faster dependency setup
- Kept Electron native dependency preparation reliable under the new install engine

## v1.5.1

- Fixed Open Recent from the app menu so recent files open reliably
- Added command palette actions for files, folders, search, layout, settings, and shortcuts
- Added folder sidebar filtering with match counts
- Refreshed docs and shortcut references for the current desktop app

## v1.5.0

- Open and render HTML documents alongside Markdown documents
- Added sandboxed HTML previews for local files and document links
- Added side-by-side document panes with pane targeting from tabs
- Expanded coverage for HTML loading, split panes, tab actions, and renderer CSP

## v1.4.1

- Added a native macOS beta build under the download page beta section
- Published native Mac beta ZIP artifacts from the tagged release workflow
- Kept the Electron macOS build as the recommended stable download

## v1.4.0

- Redesigned sidebar mode navigation with a simpler, more focused menu
- Added coverage for menu shortcuts and destroyed-window handling
- Prevented stale folder scans from updating sidebar state after navigation
- Bounded render caches for steadier memory use during long reading sessions
- Fixed Mermaid SVG caching so edited diagrams rerender with the latest source

## v1.3.0

- Improved desktop startup performance and memory behavior
- Reduced large-document rendering work with lazy markdown features
- Tightened folder/sidebar loading behavior and markdown render caching
- Updated desktop and web dependencies

## v1.2.1

- Enabled the automatic update settings flow on macOS
- Documented the in-app update download and restart flow across supported platforms

## v1.2.0

- App-wide error boundary and clearer startup/read error handling
- TTL-based render cache eviction for steadier memory use
- Refined desktop scaling, spacing, typography, and warm paper palette
- Restored the smaller Geist Mono font asset for leaner packages
- Web theme switching fixes with system preference sync
- Markdown rendering split into focused components and hooks

## v1.1.0

- macOS code signing and notarization — no more Gatekeeper warnings
- Multi-window support
- Vault UX and security improvements
- New UI primitives and Lucide icons
- Document loading skeleton and content fade-in
- Performance improvements

## v1.0.5

- Improved tab bar accessibility and keyboard navigation
- Zoom indicator with stable layout across zoom levels
- Refined sidebar modes (Recents, Outline, Folder)
- Command palette and search polish
- Settings for theme, content font, and code font

## v1.0.0

Initial release.

- Markdown rendering with md4x (WASM)
- Syntax highlighting for 30+ languages via Shiki
- Mermaid diagram support
- Light and dark themes
- File tree sidebar with folder browsing
- Tabbed reading for multiple documents
- Drag-and-drop file opening
- Command palette (`Cmd+K`) and find in document (`Cmd+F`)
- Available for macOS, Windows, and Linux
