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
  (Swedish puts ä last). Thai and Lao marks in orders no word has can sort differently. Scripts outside the generated
  tables sort after the tabled ones by code point. All Unicode decimal digits count in numeric runs.
- `lowercase` handles "Σ" at a word's end by letters and marks, without the whole of Unicode's Case_Ignorable.
- Folders are `mdow-blood`, and the app id is `com.zain.mdow-blood`.
- `platform.home` reads `HOME` (or `USERPROFILE`), so an unset one is empty; Rust falls back to the passwd entry. On
  Windows a relative `APPDATA`/`LOCALAPPDATA` falls back under the home folder; Rust takes it as given. `platform.keeps_windows`
  is always true; the Mac app asks its native host. On a Mac, settings are migrated from `Mdow Rune` into `Mdow Blood`,
  never from Rust Mdow's `Mdow` folder.
- Omarchy's rounding comes from Hyprland's socket with a 5 second cap, where Rust runs `hyprctl` without a timeout. A change
  that leaves the same palette (a comment, `light.mode` that doesn't change the mode) still bumps the revision and redraws.
- `Desktop` says when an editor, file or folder couldn't be opened. Rust ignores it.
- Search keeps its cache in the jobs instead of behind a lock. Rust's timing notes (`perf`) aren't written.
- `texts` and `reader.texts` say the same twice, because `reader` depends on `data`. `reader/search_tests.blood` holds
  them together.
- Watching is Linux only. Blood re-lists a folder that turns up inside a watched one, and every watched folder after an
  inotify overflow, so events between a scan and its watch aren't lost; Rust relies only on what the OS reports. A removed
  folder's watch is dropped and made again when it comes back. `changes()` reads at most 16 buffers at a time.
