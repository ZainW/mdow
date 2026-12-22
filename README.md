# Mdow

_A quiet place to read markdown._

Mdow is a fast markdown viewer for macOS, Windows and Linux. Open files, browse folders, and read rendered markdown with syntax highlighting, Mermaid diagrams, and a local AI companion.

## Features

- **Tabbed reading** — open multiple files at once
- **Folder browsing** — sidebar with full directory tree
- **Syntax highlighting** — for about 80 languages, with Rune's own lexers
- **Mermaid diagrams and math** — drawn natively, inline
- **Quick Open** — jump to headings, files and commands with `⌘K` (`Ctrl+K` on Windows and Linux)
- **Find in document** — highlight and step through matches with `⌘F` (`Ctrl+F`)
- **Search in folder** — find text across every document in the open folder with `⇧⌘F` (`Ctrl+Shift+F`)
- **Dark & light themes** — follows your system preference, with 41 more themes from Rex to pick from
- **File watching** — live updates when files change on disk
- **Drag & drop** — drop `.md`, `.markdown`, `.mdx`, `.html`, or `.htm` files to view them
- **AI companion** — ask about your documents with Claude Code, Codex, Cursor or OpenCode, using the agent you already have installed

## Install

Download the latest release from the [Releases](https://github.com/ZainW/mdow/releases) page.

| Platform | Format                           |
| -------- | -------------------------------- |
| macOS    | `Mdow-<version>-macOS-Apple-Silicon.zip` |
| Windows  | `Mdow-<version>-Windows-x64-Setup.exe` |
| Linux    | `Mdow-<version>-Linux-x64.AppImage` |

Mdow is one app on all three (`apps/rune`): Rust on [Rune](https://github.com/anomalyco/rune), drawn
by its own GPU renderer, for Apple Silicon Macs on macOS 15 or newer, 64-bit Windows 10 and 11, and x64 Linux. On
Omarchy it takes its colours from the current theme.

## Development

This is a pnpm monorepo. The website lives in `apps/web` and the app in `apps/rune` (a Cargo
crate).

```sh
# Install dependencies
pnpm install

# Website: dev server, type check, lint, format, tests
pnpm run dev
pnpm run typecheck
pnpm run lint
pnpm run fmt
pnpm run test

# The app: on Windows use cargo in apps/rune, as the scripts need bash: run, test, install
pnpm run dev:rune README.md
pnpm run test:rune
pnpm run install:rune
```

## License

MIT
