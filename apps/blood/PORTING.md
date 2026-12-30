# Mdow in Blood: the contract

`apps/blood` is Mdow (`apps/rune`, Rust on Rune) written again in Blood 0.0.26. The goal is parity:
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
| `doc` | `doc`, `doc.html` | `doc.rs`, `doc/html.rs` | `md` |
| `data` | `data.files`, `data.prefs`, `data.search`, `data.watch`, `data.platform`, `data.omarchy`, `data.rex`, and small ones for text (`data.texts`, `data.paths`, `data.collate`, `data.fold`, `data.space`) | `files.rs`, `prefs.rs`, the engine half of `folder_search.rs`, `watch.rs`, `platform.rs`, `omarchy.rs`, `rex_themes.rs` | `doc`, `desktop` |
| `look` | `look` | `theme.rs`, `highlight.rs` | `data`, `doc`, `kit`, `highlights`, `ui` |
| `companion` | `companion`, `companion.<module>` | `companion/*` less `view`, `picker`, `settings`, `icons` | `data`, `http` |
| `notion` | `notion`, `notion.<module>` | `notion/*` less `settings` | `data`, `doc`, `md`, `secrets`, `http` |
| `media` | `media`, `media.export`, `media.tex`, `media.sheet` | `media.rs`, `export.rs`, and the `latex-rust` crate in `tex/` | `look`, `data`, `doc`, `svg`, `diagrams`, `image`, `rational`, `http`, `ui` |
| `kit` | `kit` | what Mdow uses of rune-kit and Rune | `ui` |
| `reader` | `reader`, `reader.<module>` | `reader/*`, `LoadedDoc` from `app.rs`, `zoom.rs`'s walk over pictures | `kit`, `look`, `media`, `data`, `doc`, `highlights`, `diagrams`, `ui` |
| `mdow` (in `app/`) | `mdow`, `mdow.<module>` | everything else | all of them |
| `secrets` (in `pkg/secrets`) | `secrets`, `secrets.linux` | Rune's `credentials` store (`secret_service.rs`, `secret_service/dbus.rs`, `apple.rs`) | `dbus` |
| `pkg/*` | their own | Blood's packages with patches (`ui`, `md`, `svg`, `abi`), those copied from Mrow (`desktop`, `dbus`, `diagrams`, `highlights`), `secrets` for the keychain, and `atspi`, for screen readers | each other |

- Blood has no imports: other namespaces are written in full. One Rust file is one Blood file of the
  same name, or several where it was long (`app.rs` is `app`, `desk`, `frame`, `pages`, …); tests sit beside it in `<name>_tests.blood`. Split a file past about 1,500 lines.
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
  `run(job, mut out: Vec<Landed>)`, the loop hands each `Landed` to `land(landed)`. The companion's
  long-lived work runs on tasks of its own (`companion.service.serve`), which send `Landed` as it comes. Tests read the jobs pushed; nothing sleeps.
- **The outside world** is a service in `needs` (`std.sys.{Fs, Clock, Env, Process, Net, …}` or the
  package's own), so tests give fakes. Never widen `needs` to `std.sys.Host`.
- **Time** is an argument (`now`), never read inside logic.
- `Rc`/`Arc` go: one owner, views borrow. Don't clone a document to draw it.
- **Errors for a person** are `str`, word for word Rust's. Failures are typed, never swallowed.
- **Text** a person or screen reader gets is copied exactly, curly quotes and all. Paths are `str`.

## Writing a view

- A module in `app/` has `Msg`, `on(mut g, mut s, move m, mut tx)` and `view(g, s, p, …, mut v: ui.View<mdow.Msg>)`. Inside,
  draw with `v.scope("name", |move m: Msg| -> mdow.Msg { .Sidebar(move m) }) { mut v => … }`, or send `mdow.Msg` straight.
  `app/msg.blood` hands each module its messages. A button that runs a command sends `.Run(cmd)`.
  Three differ: `zoom.on` needs no `g`, `pages.on` also takes the pane, and `companion_settings` only draws.
- Keys are Rust's, word for word (`sidebar-toggle`, `t-2`, `outline-0`): scripts, tests, focus and scrolling find elements by them.
- `p: look.Palette` has Rust's colours; `p.kit()` and `p.controls()` give `kit` its own. Sizes, gaps and radii are the numbers
  in the Rust source; where Rust gets them from Rune Kit (a control's height), read them off the reference's tree.
- Handlers change state and ask for the rest through `tx` (`tx.focus(key, ring)`, `tx.scroll_into_view(key)`, `tx.copy_text`).
  A text field's state is a `kit.TextEdit` in the app; `apply` its `EditAct` in `on`.
- Draw one scene and look at it: `tools/build.sh --dev -o bin/mdow`, then from `parity/docs`:
  `$B/bin/mdow --snap out.png --tree out.json --theme dark --settle --scene settings README.md`
  (`B` is `apps/blood`). `tools/parity.py settings` scores it. Put the two pictures side by side, crop, and look:
  a score doesn't see a wrong icon. Both themes, and hover, focus and pressed where Rust has them.
- Tests: `app/rig.blood` is Rune's headless `Runtime` (`Rig.key`, `Rig.presented`, `Rig.update`; `Rig.click("sidebar-toggle")` is in `rig_tests.blood`).

## What costs the most time in Blood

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

- `pkg/ui/linux`, HarfBuzz, FreeType, FriBidi and Fontconfig: the host under Blood's own toolkit.
- Programs the Rust app starts too (`opencode`, `claude`, `codex`, `cursor-agent`, `ntn`, `xdg-open`, `xdg-mime`,
  `gtk-launch`, `omarchy-launch-editor`, `ps`, `env` and your login shell).
- `curl`, for HTTPS that carries a token (Notion). Blood's TLS says it is unaudited and not for
  production. Give it the token on stdin (`--config -`), never in its arguments. Pictures and the local
  companion server carry no secret of the user's and go through `pkg/http`.
- The macOS Keychain calls in `pkg/secrets/mac/keychain_mac.m`: the Security framework's C API, as
  Rust's `credentials/apple.rs` uses it, adapted from Blood v0.0.25 `ui.desktop`. Untested on a Mac
  from this Linux worktree.

The Notion token is kept in the system keychain (`pkg/secrets`), never in a file.

## Platforms

Linux x86-64 on Wayland, and macOS on Apple silicon. Keep the Rust source's Windows branches where pure
code has them (paths, key labels, words), behind `std.os.target()`; build and test nothing for them.

What Mdow needs of a Mac beyond a window is native code in `pkg/ui/mac`: `desk_mac.m` has the menu bar, the
pop-up menus, the panels, Share, Look Up, speech and the watching of folders, `web_mac.m` HTML pages, printing and PDF.
`app/mac.blood` binds both as the service `mdow.mac.Host`:

- The Mac tells things through one queue, a line each, which `heard` reads and `Desk.hear_mac` acts on.
- A handler asks with `Effect.Mac(Ask)`; `perform` in `app/run.blood` does it after the handler, so tests see
  what was asked and nothing native runs in them.
- `follow` keeps the menu bar, the recent documents and the watched folders as the windows have them.
  With the menu bar up, `fallback_key` handles only the keys no menu item has.
- Menus and tooltips are the system's own in a window (`App.tell_mac`), and so is the Cut, Copy and Paste menu of a
  text field, which `desk_mac.m` opens by itself. A capture (`--snap`) draws them as Linux does.
- Closing the last window hides it, and the app stays until Quit.

Linux tests run all of `app/mac.blood` but `Host` itself. The native half has no tests: try it in a real window.

Scroll bar preferences travel the same way. On the Mac `desk_mac.m` reads `AppleShowScrollBars`,
the preferred scroller style and `AppleScrollerPagingBehavior`, follows
`NSPreferredScrollerStyleDidChangeNotification`, and sends a `'b'` line that `mac.blood`/`Desk.hear_mac`
put into `Shared.scroll_bars_always` and `Shared.scroll_jumps`. On Linux the settings portal supplies
`org.gnome.desktop.interface overlay-scrolling` (and `SettingChanged`); when the portal doesn't
answer, the worker reads the same key through GSettings. A capture or headless run never asks: bars
fade there.

## Files and safety

- This app keeps its own folders: `mdow-blood` where the Rust app has `mdow` (config, cache, data), and
  app id `com.zain.mdow-blood`. Formats stay the same JSON. Never read, write or delete the user's
  `mdow` folders. Captures and live runs set `XDG_CONFIG_HOME`, `XDG_DATA_HOME` and `XDG_CACHE_HOME`
  to a scratch folder, for the Rust app too; tests keep settings in memory or a temporary folder.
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
- Tests run through `tools/test.sh` (same arguments as `blood test`), which links with lld. Don't work round a failure with `--release` or `BLOOD_TEST_VM=1`.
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
