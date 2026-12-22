---
title: Features
description: What Mdow does, feature by feature
category: Guide
order: 4
---

# Features

## Native and GPU-rendered

Mdow is written in Rust on Rune, a UI framework with its own GPU renderer. Markdown is never shown in a web view. Each top-level block is its own virtual row, so long documents open and scroll as easily as short ones.

## AI companion

Ask about the focused document, an open folder, or files and folders picked with `@` tags, with Claude Code, Codex, Cursor or OpenCode. Each answer lists the files it read, and any edit an agent suggests comes back as a diff for you to accept or decline. See the [AI companion guide](/docs/ai-companion).

## Tabbed reading

Open multiple documents at once and switch between them from the tab bar. Close tabs with a click or keyboard shortcut, reorder them with drag and drop, and reopen recent files from the Recents sidebar, Quick Open, or File › Open Recent on the Mac. More windows are a ⌘N (Ctrl+N) away.

![Mdow with several tabs open and the Outline sidebar](/screenshots/outline-light.webp)

## Side-by-side reading

Split view (`⌘\`, or `Ctrl+\` on Windows and Linux) puts a second pane beside the first, in the same tab. It starts on the document you're reading; pick a file from the sidebar or Quick Open to show it in the pane you're in, and keep notes beside the spec or two versions of a page side by side.

## Syntax highlighting

Code blocks get syntax colours for about 80 languages, a language label, and a copy button on hover. Other languages show as plain text.

![Mdow rendering a document with syntax highlighting and Mermaid](/screenshots/reading-light.webp)

## Mermaid diagrams

Mermaid blocks are drawn natively, in the theme's colours, right where you wrote them. That covers flowcharts, sequence, state, class, entity-relationship, gantt, pie, mindmap, timeline and git graph diagrams, among others. No browser or JavaScript is involved.

## Math

`$$…$$` and ` ```math ` blocks, and inline math, are typeset natively with STIX Two Math.

## Pictures

Click a picture to open it large. Pinch, double-click or use Ctrl and the wheel to zoom, drag to pan, and press the left and right arrows for the document's other pictures.

## Light and dark themes

Mdow follows your system's appearance, or you can pick Light or Dark in Settings. Light is warm paper, dark is neutral ink, with one clay accent.

Settings › Appearance also has 41 themes from Rex, Superlogical's terminal multiplexer, beside Mdow's own. Open Light theme or Dark theme to see them, and pick one for each: Mdow switches between the two as your system does. Code, diagrams and formulas take the theme's colours.

To see a theme on the page you're reading, choose Change Theme… from the View menu on the Mac or from Quick Open, or press `⇧⌘L` (`Ctrl+Shift+L`). A list opens in the sidebar's place. The arrow keys try each theme on, and so does resting the pointer on one. Return or a click keeps it, and Escape goes back to the one you had. Type to search by name, or type "light" or "dark" for one side.

## Omarchy themes

On Omarchy, with Appearance on Automatic, Mdow takes its colours from the current theme and its corners from Hyprland. Run `omarchy theme set` and open windows recolour, diagrams and formulas included. Picking a theme in Mdow's Settings turns Automatic off; choose Automatic again to go back to Omarchy's.

## HTML documents

Open local `.html` and `.htm` files alongside Markdown. On the Mac, Mdow shows the page itself in a web view with the page's scripts turned off, and can darken pages that have no dark look of their own. On Windows and Linux, the page is read as a document: converted to Markdown and drawn like any other.

## File tree sidebar

Open a folder and browse its contents in a collapsible tree view. Click any Markdown or HTML file to view it instantly, filter the tree by name, and switch between Outline, Files, Recents and Search from the sidebar.

## Quick Open

Press `⌘K` (`Ctrl+K`) to open Quick Open. Jump to a heading in the open document, a file in the open folder or a recent one, or run a command: open a folder, toggle the sidebar or split view, switch between light and dark, open settings, and more without leaving the keyboard. See the [shortcuts page](/docs/shortcuts) for the full list.

## Notion

Read your Notion pages in Mdow, and ask the companion about them. This is experimental and off until you turn it on in Settings, under Experimental. Then connect in one of two ways:

- **With `ntn`**, [Notion's CLI](https://developers.notion.com/cli/get-started/overview), if it's installed. Choose **Connect**: Mdow uses the login `ntn` has, or opens your browser to log in.
- **With a token.** Choose **Get a Token…**, make a personal access token with the Notion API capability, and paste it in.

If Notion won't let you do either, ask your workspace's admin. Once you're connected:

- **Find a page** by its title in Quick Open, next to your files, or press `⇧⌘K` (`Ctrl+Shift+K`) to search Notion alone. Pasting a Notion link opens that page. Quick Open searches the titles on your computer; only the Notion search sends what you type to Notion.
- **Read it** like any other document, with an outline, find, tabs and split view. Links to other Notion pages open in Mdow. Databases open in Notion.
- **Ask about it** in the companion, which reads the page but can't change it. Asking sends the page to the AI you've chosen.

Mdow only reads from Notion. With `ntn`, everything is asked for through it, and Mdow never sees its login. A token is kept in your computer's keychain. Page titles and the pages you open are saved on your computer, so they open at once and without a connection, and are brought up to date as you read. Turning Notion off keeps them; disconnect first to delete them. When you disconnect, `ntn` stays logged in.

## Find in document

Press `⌘F` (`Ctrl+F`) to search within the current document. Matches are highlighted and counted as you type; `⌘G` and `⇧⌘G` (`Ctrl+G` and `Ctrl+Shift+G`) step between them.

## Search in folder

Press `⇧⌘F` (`Ctrl+Shift+F`) to search every document in the open folder from the sidebar. Results are grouped by file, one line per match. Click a match to open the document at it, with find filled in so `⌘G` (`Ctrl+G`) steps through the rest.

## Live file watching

When you edit a file in your text editor, Mdow picks up changes automatically and refreshes the view, keeping your place. Turn this off with Settings › Reload when the file changes.

## Text width

Choose how wide the reading column is (Narrow, Standard, Wide or Full) in Settings, or from View › Text Width on the Mac.

## Drag and drop

Drop `.md`, `.markdown`, `.mdx`, `.html`, or `.htm` files anywhere in the window to open them instantly. You can also drop a folder to browse supported documents from the sidebar.

## Print and PDF

On the Mac, print a document or export it as a PDF with real, selectable text from the File menu. Printing and PDF export aren't on Windows or Linux yet.
