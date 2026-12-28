# data

What Mdow reads and keeps: documents and folders, settings, file watching, the desktop, Omarchy's theme and
folder search. No views. Paths are `str`; anything that reads or starts something names the service it `needs`.

| Namespace | From Rust | What it has |
|---|---|---|
| `data.files` | `files.rs` | Kinds of document, reading, `scan_folder`, links, breadcrumbs, the file filter |
| `data.prefs` | `prefs.rs` | `Prefs` and its choices; `Store` opens, changes and saves them |
| `data.watch` | `watch.rs` | `Watcher`, on inotify |
| `data.platform` | `platform.rs` | Folders, key labels, `window_fit`, and `Desktop`: open, reveal, pick |
| `data.omarchy` | `omarchy.rs` | The theme's settings, and following them |
| `data.rex` | `rex_themes.rs` | The 41 Rex themes as data (generated) |
| `data.search` | `folder_search.rs` | The search without its view |
| `data.texts` | `reader/blocks.rs`, `reader/inline.rs` | A document's texts, as find counts them |
| `data.paths`, `data.collate`, `data.fold`, `data.space` | `std::path`, Rune, `str` | Rust's path rules, name order, find's matching, Unicode white space and lowercase |

## Calling it

- **Settings:** `Store.open(headless)`, `get()`, `update({ mut p => … })`, `revision()`.
- **Watching:** `Watcher.new()`, `set(files, dirs)`, then `changes()` when `fd()` can be read. `close()` at the end.
- **Search:** `FolderSearch.poll(…)` each frame returns whether to look again. It leaves jobs to run; a worker gives each
  to `run(job, mut out)`, and the app hands what comes out to `land`. A job is at most 1 MiB of documents, so
  a new query waits only for the stretch being read.
- **Omarchy:** `start(headless)`; when `fd()` can be read or `due()` has passed, `poll(now)`. If that returns true, either
  `reload()`, or `load()` on a worker and `land` with what it returns (`None` when there's no theme). The app makes the palette: `look.omarchy(theme)`.
- **Desktop:** provide `Desktop.Live(std.sys.Env.snapshot())`.

## Differences from Rust

- **The file tree.** `files::tree_model` has no counterpart here: it makes a Rune Kit model. `FilesTree` in
  `app/sidebar.blood` stands for it, from `Scan.tree`, `FileEntry`, `tree_id` and `filter_keeps`.
- `display_dir(path, home)` takes the home folder. Notion's titles, places and icons, and `glyph`, are the app's.
- A failed read is `Unread { kind }`. Its `kind` has Rust's `title` and `body`.
- Names that aren't UTF-8 are left out of a scan. Rust lists them with replacement characters.
- `shows_in_automatic`, `pick_theme` and `wear_theme` take `omarchy: bool`, whether there's an Omarchy theme to follow.
- A save is flushed to disk before and after it is renamed. Rust writes beside the old settings and renames without flushing.
- Settings that are a JSON array are unreadable (the defaults); serde takes the fields in order. Half a surrogate pair in a
  string is read as U+FFFD; serde refuses the file.
- Names sort in the root order of ICU 78, whatever the language. Rune does too, except that some languages change it
  (Swedish puts ä last). Thai and Lao marks in orders no word has can sort differently.
- `lowercase` handles "Σ" at a word's end by letters and marks, without the whole of Unicode's Case_Ignorable.
- Folders are `mdow-blood`, and the app id is `com.zain.mdow-blood`.
- `Desktop` says when an editor, file or folder couldn't be opened. Rust ignores it.
- Search keeps its cache in the jobs instead of behind a lock. Rust's timing notes (`perf`) aren't written.
- `texts` and `reader.texts` say the same twice, because `reader` depends on `data`. `reader/search_tests.blood` holds
  them together.
- Watching is Linux only.
