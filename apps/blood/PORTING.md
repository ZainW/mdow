# Mdow in Blood: the contract

`apps/blood` is Mdow (`apps/rune`, Rust on Rune) written again in Blood 0.0.19. The goal is parity:
the same features, words, layout, colours, keys, files and tests. The Rust source is the
specification. When this file and the Rust source disagree about behaviour, the Rust source wins.

There is no Rune for Blood. The UI is drawn with Blood's own `ui` toolkit, vendored and patched under
`pkg/ui` (patches: `pkg/ui/PATCHES.md`), through `kit` (`kit/README.md` maps Rune's calls to it). So
logic ports closely, and views are rebuilt: same tree, sizes and words, different calls.

`pkg/ui`, `kit`, `pkg/diagrams`, `pkg/highlights`, `pkg/svg`, `pkg/dbus` and `pkg/desktop` were
copied from the Blood port of Mrow, another app on Rune. Its worktrees are being worked in by other
agents: read them, never write to them.

## Packages

| Package | Namespace | Rust source | May depend on |
|---|---|---|---|
| `doc` | `doc`, `doc.html` | `doc.rs`, `doc/html.rs` | std, Blood's packages |
| `data` | `data.files`, `data.prefs`, `data.search`, `data.watch`, `data.platform`, `data.omarchy`, `data.rex` | `files.rs`, `prefs.rs`, the engine half of `folder_search.rs`, `watch.rs`, `platform.rs`, `omarchy.rs`, `rex_themes.rs` | `doc` |
| `look` | `look` | `theme.rs`, `highlight.rs` | `data`, `doc`, `kit`, `highlights` |
| `companion` | `companion`, `companion.<module>` | `companion/*` less `view`, `picker`, `settings`, `icons` | `data` |
| `notion` | `notion`, `notion.<module>` | `notion/*` less `settings` | `data`, `doc` |
| `media` | `media`, `media.export`, `media.tex` | `media.rs`, `export.rs` | `look`, `data`, `doc`, `svg` |
| `kit` | `kit` | what Mdow uses of rune-kit and Rune | `ui` |
| `reader` | `reader`, `reader.<module>` | `reader/*`, `LoadedDoc` from `app.rs`, `zoom.rs`'s walk over pictures | `kit`, `look`, `media`, `data`, `doc`, `highlights`, `diagrams` |
| `mdow` (in `app/`) | `mdow`, `mdow.<module>` | everything else | all |

- Blood has no imports: other namespaces are written in full. One Rust file is one Blood file of the
  same name; tests sit beside it in `<name>_tests.blood`. Split a file past about 1,500 lines.
- **Public names are Rust's**: `files::scan_folder` is `data.files.scan_folder`, `Doc` is `doc.Doc`.
  Views are written against your package by someone reading only the Rust, so keep names, argument
  order and meaning, and list every difference in the package's `README.md`.
- Mark every item `pub` or `priv`.

## How Rust shapes translate

- **State.** `mdow.App` is one window, as in Rust. What Rust keeps in statics (settings, open windows,
  Notion, Omarchy's theme) is a field of `mdow.Shared`. `mdow.Desk` holds the `Shared` and every `App`.
  No package keeps a global: it offers a struct (`data.prefs.Store`, `notion.Notion`) for `Shared` to own.
- **Views** only read: `view(g: mdow.Shared, s: mdow.App, p: look.Palette, mut v: ui.View<mdow.Msg>)`.
- **Handlers.** A closure can't be stored, so each UI module has a `Msg` and
  `on(mut g: mdow.Shared, mut s: mdow.App, move m: Msg, mut tx: mdow.Tx)`. `mdow.Msg` wraps them.
  `mdow.Tx` stands for Rune's `Tx` and has its method names.
- **Files in a handler.** `app/turn.blood` lets handlers name `std.sys.Fs` and the like in `needs`, so
  what Rust reads at once is read at once.
- **Background work.** `thread::spawn(closure)` becomes a value: push a `Job`, a worker runs
  `run(job) -> Landed`, the loop hands it to `land(landed)`. Long-lived work (an agent process, an
  event stream) sends many `Landed`. Tests read the jobs pushed; nothing sleeps.
- **The outside world** is a service in `needs` (`std.sys.{Fs, Clock, Env, Process, Net}` or the
  package's own), so tests give fakes. Never widen `needs` to `std.sys.Host`.
- **Time** is an argument (`now`), never read inside logic.
- `Rc`/`Arc` go: one owner, views borrow. Don't clone a document to draw it.
- **Errors for a person** are `str`, word for word Rust's. Failures are typed, never swallowed.
- **Text** a person or screen reader gets is copied exactly, curly quotes and all. Paths are `str`.

## Writing a view

- A module in `app/` has `Msg`, `on(mut g, mut s, move m, mut tx)` and `view(g, s, p, …, mut v: ui.View<mdow.Msg>)`. Inside,
  draw with `v.scope("name", |move m: Msg| -> mdow.Msg { .Sidebar(move m) }) { mut v => … }`, or send `mdow.Msg` straight.
  `app/msg.blood` hands each module its messages. A button that runs a command sends `.Run(cmd)`.
- Keys are Rust's, word for word (`sidebar-toggle`, `t-2`, `outline-0`): scripts, tests, focus and scrolling find elements by them.
- `p: look.Palette` has Rust's colours; `p.kit()` and `p.controls()` give `kit` its own. Sizes, gaps and radii are the numbers
  in the Rust source; where Rust gets them from Rune Kit (a control's height), read them off the reference's tree.
- Handlers change state and ask for the rest through `tx` (`tx.focus(key, ring)`, `tx.scroll_into_view(key)`, `tx.copy_text`).
  A text field's state is a `kit.TextEdit` in the app; `apply` its `EditAct` in `on`.
- Draw one scene and look at it: `blood build mdow.main --dev -o bin/mdow`, then from `parity/docs`:
  `LD_LIBRARY_PATH=$B/bin/lib $B/bin/mdow --snap out.png --tree out.json --theme dark --settle --scene settings README.md`
  (`B` is `apps/blood`). `tools/parity.py settings` scores it. Put the two pictures side by side, crop, and look:
  a score doesn't see a wrong icon. Both themes, and hover, focus and pressed where Rust has them.
- Tests: `app/rig.blood` is Rune's headless `Runtime` (`Rig.click("sidebar-toggle")`, `Rig.key`, `Rig.presented`, `Rig.update`).

## Who writes which screen

The core (`app/` apart from these files) compiles, builds and captures; these draw nothing yet. Each is
rebuilt from its Rust file until its scenes match the reference in light and dark.

| Branch | Files in `app/` | Rust | Scenes |
|---|---|---|---|
| `view-shell` | `frame`, `pages`, `popups`, `find` | `app.rs`, `ui.rs`, `menu.rs` | `reader*`, `dark-memo`, `page-*`, `no-sidebar`, `split`, the header in all |
| `view-sidebar` | `sidebar`, `folder_search`, `welcome`, `quick_open` | the same names | `files`, `recents`, `search`, `welcome`, `quick-open`, the sidebar in all |
| `view-settings` | `sheets`, `themes`, `notion_settings`, `companion_settings` | `sheets.rs`, `themes.rs`, `notion/settings.rs`, the companion's settings | `settings`, `themes*`, `shortcuts`, `notion*` that show Settings |
| `view-companion` | `companion_view` (and `companion_picker`), `zoom` | `companion/view.rs`, `companion/picker.rs`, `zoom.rs` | `companion`, `companion-demo`, `notion-companion`, `image-zoom` |

`apps/rune/src/tests.rs` is shared out by what a test presses, by its place in the file (1 to 69):

- shell: 1-8, 22, 23, 25-27, 29-33, 36-39, 41-45, 47, 49-53, 56, 57, 60, 64, 65, 67
- sidebar: 9-21, 24, 28, 48, 58, 59, 61, 62, 66, 68, and the tests in `sidebar.rs`, `folder_search.rs`, `quick_open.rs`
- settings: 46, 69, and the tests in `sheets.rs`, `themes.rs`, `notion/settings.rs`
- companion: 34, 35, 40, 54, 55, 63, and the tests in `companion/view.rs`, `companion/picker.rs`

12 needs a web view, which Linux doesn't have. A test already ported in the package that has the logic (`data`, `doc`, …)
isn't ported twice. Put them in `app/<module>_tests.blood`. A test that needs another writer's screen is written now, run
once that screen is merged, and named in the report until then.

The core is everyone's: when a screen shows a bug in it, fix it where it is, in a commit of its own (`fix(blood): …`), as
small as it can be. Merge `blood/port` often (`git merge blood/port`), and run `tools/setup.sh` once.

What costs the most time in Blood here:

- `if s.x() is .Some(p) { s.change(p) }` is refused (`p` borrows `s`): copy what's needed out first, then change.
- `for x in std.mem.take(mut v)` lends its elements; `let all = std.mem.take(mut v); for x in move all` owns them.
- A closure passed to a function that isn't expandable can't move what it captured, use services, or be passed on through
  two functions; a `service` with a layer does all of that.
- `blood check` passing isn't the end: `blood build` lowers too, and refuses more. Build often.
- `priv` is per file.
- An enum's variant after `match` needs its dot; a bare name binds.

## What isn't Blood

Use as much Blood as possible: look in `/tmp/opencode/blood/pkg` for a package, then write it. Compiling
the Rust to something and running that isn't a port. What isn't Blood is listed here with its reason:

- `pkg/ui/linux`, `wgpu-native`, HarfBuzz and FreeType: the host under Blood's own toolkit.
- Programs the Rust app starts too (`opencode`, `claude`, `codex`, `ntn`, `xdg-open`, `xdg-mime`,
  `gtk-launch`, `omarchy-launch-editor`).
- `curl`, for HTTPS that carries a token (Notion). Blood's TLS says it is unaudited and not for
  production. Give it the token on stdin (`--config -`), never in its arguments. Pictures and the local
  companion server carry no secret of the user's and go through `pkg/http`.

## Platforms

Linux x86-64 on Wayland. Keep the Rust source's macOS and Windows branches where pure code has them
(paths, key labels, words), behind `std.os.target()`; build and test nothing for them. What the Rust
app doesn't do on Linux (printing, PDF export, Share, Look Up, web views, speech) isn't done here.

## Files and safety

- This app keeps its own folders: `mdow-blood` where the Rust app has `mdow` (config, cache, data), and
  app id `com.zain.mdow-blood`. Formats stay the same JSON. Never read, write or delete the user's
  `mdow` folders. Tests and captures set `XDG_CONFIG_HOME`, `XDG_DATA_HOME` and `XDG_CACHE_HOME` to a
  scratch folder, for the Rust app too.
- Never call Notion's API or send a prompt to a real agent or model. Test against fakes.
- Fixtures are fictional: no real names, hosts or data.
- `pkg/ui` changes only for what Mdow can't do without, with a line in `pkg/ui/PATCHES.md`.
- `/tmp` is memory: anything over 100 MB goes under `~/.cache/mdow-blood-parity/scratch/<branch>/`,
  and is deleted when done.

## Working

- Setup once per worktree: `. /tmp/opencode/env.sh && cd apps/blood && tools/setup.sh && blood pkg lock --offline || blood pkg lock`.
- Read `~/.blood/default/share/skill/SKILL.md` and its `references/` first; `blood guide <topic>`,
  `blood map --sig 'std.text.*'` and `blood show --docs NAME` answer the rest. Blood's source is in
  `/tmp/opencode/blood`. Don't write to it.
- Tests run through `tools/test.sh` (same arguments as `blood test`), which links with lld and finds
  `libwgpu_native.so`. Don't work round a failure with `--release` or `BLOOD_TEST_VM=1`.
- The machine is shared and busy: check and test only what you own while you work, one command at a
  time, and don't build the Rust app. Its release build is `~/.cache/mdow-blood-parity/rust-target/release/mdow`.
- Before handing over: `blood check` and `blood lint` on what you own with nothing refused, and tests
  passing. Port every Rust test, named by the same sentence. Never weaken an assertion to make it
  pass. List each test that can't carry over, with the reason.
- `str.trim` and friends know only ASCII, and `str.lower` differs from Rust's `to_lowercase` on "Σ": where
  Rust's Unicode behaviour can be seen, match it (`data.space`).
- Comments as the Rust file has them: plain, and only where they say why. No TODOs, and no stubs that
  pretend. What can't be done is said in the report.
- Commit to your own branch in small conventional commits (`feat(blood): …`). Touch only files you own;
  if you need a change elsewhere, make the smallest one and call it out.

## Parity

`~/.cache/mdow-blood-parity/ref/{light,dark}/<name>.{png,json}` is each scene drawn by the Rust app at 2x
with its element tree: role, label, text and rect in points. The Blood binary takes the same flags.
`tools/parity.py` draws the same scenes and scores words, roles and places.

**A pattern binds a copy.** `if s.find is .Some(f) { f.current = 1 }` and `let .Some(f) = s.find else`
check, and the change is lost (`match` refuses it, `is` and `let` don't). Take it and put it back, or
use `App.find_mut` and its like. `python3 -I tools/copies.py app companion data notion reader media kit look`
lists the places that look like it.
