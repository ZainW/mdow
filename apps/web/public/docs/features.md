---
title: Features
description: What makes Mdow special
category: Guide
order: 4
---

# Features

## Native and GPU-rendered

Mdow is written in Rust on Rune, a UI framework with its own GPU renderer. There's no browser engine behind the page. Each top-level block is its own virtual row, so long documents open and scroll as easily as short ones.

## AI companion

Ask about the focused document, an open folder, or files and folders picked with `@` tags, with Claude Code, Codex, Cursor or OpenCode. Citations link back to the source files, and any edit an agent suggests comes back as a diff for you to accept or decline. See the [AI companion guide](/docs/ai-companion).

## Tabbed reading

Open multiple documents at once and switch between them from the tab bar. Close tabs with a click or keyboard shortcut, reorder them with drag and drop, and reopen recent files from the Recents sidebar, Quick Open, or File › Open Recent on the Mac. More windows are a ⌘N (Ctrl+N) away.

![Mdow with several tabs open and the Outline sidebar](/screenshots/outline-light.webp)

## Side-by-side reading

Split view (`⌘\` or `Ctrl+\`) puts a second pane beside the first, in the same tab. It starts on the document you're reading; pick a file from the sidebar or Quick Open to show it in the pane you're in, and keep notes beside the spec or two versions of a page side by side.

## Syntax highlighting

Code blocks get syntax colours for every grammar bat ships, a language label, and a copy button on hover, in both light and dark themes.

![Mdow rendering a document with syntax highlighting and Mermaid](/screenshots/reading-light.webp)

## Mermaid diagrams

Mermaid blocks are drawn natively, in the theme's colours, right where you wrote them. No browser or JavaScript is involved.

## Math

`$$…$$` and ` ```math ` blocks, and inline math, are typeset natively with STIX Two Math.

## Light and dark themes

Mdow follows your system's appearance, or you can pick Light or Dark in Settings. Light is warm paper, dark is neutral ink, with one clay accent.

## Omarchy themes

On Omarchy, with Appearance on Automatic, Mdow takes its colours from the current theme and its corners from Hyprland. Run `omarchy theme set` and open windows recolour, diagrams and formulas included.

## HTML documents

Open local `.html` and `.htm` files alongside Markdown. On the Mac, Mdow shows the page itself in a web view with the page's scripts turned off, and can darken pages that have no dark look of their own. On Linux, the page is read as a document: converted to Markdown and drawn like any other.

## File tree sidebar

Open a folder and browse its contents in a collapsible tree view. Click any Markdown or HTML file to view it instantly, filter the tree by name, and switch between Outline, Files, Recents and Search from the sidebar.

## Quick Open

Press `Cmd+K` (or `Ctrl+K` on Linux) to open Quick Open. Jump to a heading in the open document, a file in the open folder or a recent one, or run a command: open a folder, toggle the sidebar or split view, switch between light and dark, open settings, and more without leaving the keyboard. See the [shortcuts page](/docs/shortcuts) for the full list.

## Find in document

Press `Cmd+F` (or `Ctrl+F`) to search within the current document. Matches are highlighted and counted as you type; `Cmd+G` and `Shift+Cmd+G` (`Ctrl+G`, `Ctrl+Shift+G`) step between them.

## Search in folder

Press `Cmd+Shift+F` (or `Ctrl+Shift+F` on Linux) to search every document in the open folder from the sidebar. Results are grouped by file, one line per match. Click a match to open the document at it, with find filled in so `Cmd+G` steps through the rest.

## Live file watching

When you edit a file in your text editor, Mdow picks up changes automatically and refreshes the view, keeping your place. Turn this off with Settings › Reload when the file changes.

## Text width

Choose how wide the reading column is (Narrow, Standard, Wide or Full) in Settings, or from View › Text Width on the Mac.

## Drag and drop

Drop `.md`, `.markdown`, `.mdx`, `.html`, or `.htm` files anywhere in the window to open them instantly. You can also drop a folder to browse supported documents from the sidebar.

## Print and PDF

On the Mac, print a document or export it as a PDF with real, selectable text from the File menu. Printing and PDF export aren't on Linux yet.
