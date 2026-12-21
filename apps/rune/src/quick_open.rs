//! Quick Open (⌘K): headings of the open document, files in the folder and recents, and
//! commands, ranked by fuzzy match. Up and Down move, Return opens, Escape closes.

use crate::app::{App, Cmd, QuickOpen};
use crate::files;
use crate::icons;
use crate::theme::{self, Palette};
use rune::{El, Icon, Key, KeyEvent, Tx, col, icon, row, text};
use rune_kit::ScrollBar;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub enum Action {
    Heading(u64, usize),
    File(PathBuf),
    Command(Cmd),
}

#[derive(Clone, Debug)]
pub struct Item {
    pub title: String,
    pub detail: String,
    pub glyph: &'static Icon,
    pub hint: String,
    pub action: Action,
}

/// A command's title, shortcut and what it runs.
type Command = (&'static str, &'static str, fn() -> Cmd);

const COMMANDS: &[Command] = &[
    ("Open…", "⌘O", || Cmd::OpenDialog),
    ("Open Folder…", "⇧⌘O", || Cmd::OpenFolderDialog),
    ("New Tab", "⌘T", || Cmd::NewTab),
    ("New Window", "⌘N", || Cmd::NewWindow),
    ("Find in Document…", "⌘F", || Cmd::Find),
    ("Find in Folder…", "⇧⌘F", || Cmd::FindInFolder),
    ("Toggle Sidebar", "⌃⌘S", || Cmd::ToggleSidebar),
    ("Show Outline", "⌃⌘1", || Cmd::Sidebar(crate::prefs::SidebarMode::Outline)),
    ("Show Files", "⌃⌘2", || Cmd::Sidebar(crate::prefs::SidebarMode::Files)),
    ("Show Recents", "⌃⌘3", || Cmd::Sidebar(crate::prefs::SidebarMode::Recents)),
    ("Show Search", "⌃⌘4", || Cmd::Sidebar(crate::prefs::SidebarMode::Search)),
    ("Toggle Companion", "⌥⌘0", || Cmd::ToggleCompanion),
    ("Toggle Split View", "⌘\\", || Cmd::ToggleSplit),
    ("Zoom In", "⌘+", || Cmd::ZoomIn),
    ("Zoom Out", "⌘-", || Cmd::ZoomOut),
    ("Actual Size", "⌘0", || Cmd::ActualSize),
    ("Toggle Light and Dark", "", || Cmd::ToggleAppearance),
    ("Reload", "⌘R", || Cmd::Reload),
    ("Show in Finder", "⌥⌘R", || Cmd::ShowInFinder),
    ("Open in Editor", "⇧⌘E", || Cmd::OpenInEditor),
    ("Copy Path", "⌥⌘C", || Cmd::CopyPath),
    ("Clear Recents", "", || Cmd::ClearRecents),
    ("Settings…", "⌘,", || Cmd::Settings),
    ("Keyboard Shortcuts", "⌘/", || Cmd::Shortcuts),
];

/// What a result is, before it's made into an `Item`: a heading's index, a file, or a command's
/// index in `COMMANDS`.
enum Pick<'a> {
    Heading(usize),
    File(&'a Path),
    Command(usize),
}

/// The files of a scanned folder, in the tree's order.
fn tree_files<'a>(nodes: &'a [files::TreeNode], out: &mut Vec<&'a Path>) {
    for node in nodes {
        match &node.children {
            Some(children) => tree_files(children, out),
            None => out.push(&node.path),
        }
    }
}

/// The ranked results for the current query. Everything is scored first and only the results
/// shown become items: a folder can hold thousands of files, scored on every keystroke.
pub fn items<'a>(s: &'a App, query: &str) -> Vec<Item> {
    let q = query.trim();
    let mut scored: Vec<(f64, usize, Pick)> = Vec::new();
    let mut push = |score: f64, pick: Pick<'a>, order: usize| {
        if q.is_empty() || score > 0.0 {
            scored.push((score, order, pick));
        }
    };
    let pane = s.tab().pane();
    let headings = pane.doc.as_ref().map(|d| &d.doc.headings[..]).unwrap_or_default();
    for (i, h) in headings.iter().enumerate() {
        push(files::fuzzy_score(q, &h.text) * 1.2, Pick::Heading(i), i);
    }
    let mut seen = std::collections::HashSet::new();
    let mut paths: Vec<&Path> = Vec::new();
    if let Some(scan) = s.tab().scan.as_ref() {
        tree_files(&scan.tree, &mut paths);
    }
    paths.extend(s.prefs.recents.iter().filter(|p| p.is_file()).map(PathBuf::as_path));
    for (i, path) in paths.into_iter().enumerate() {
        if !seen.insert(path) {
            continue;
        }
        let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
        let full = path.to_string_lossy();
        let score = (files::fuzzy_score(q, &name) * 1.5).max(files::fuzzy_score(q, &full));
        push(score, Pick::File(path), 1000 + i);
    }
    for (i, (title, _, _)) in COMMANDS.iter().enumerate() {
        push(files::fuzzy_score(q, crate::platform::label(title)), Pick::Command(i), 100_000 + i);
    }
    if q.is_empty() {
        // With nothing typed: the outline first, then files, then commands, as listed.
        scored.sort_by_key(|(_, order, _)| *order);
    } else {
        scored.sort_by(|a, b| {
            b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal).then(a.1.cmp(&b.1))
        });
    }
    scored
        .into_iter()
        .take(60)
        .map(|(_, _, pick)| match pick {
            Pick::Heading(i) => {
                let h = &headings[i];
                Item {
                    title: h.text.clone(),
                    detail: String::new(),
                    glyph: &icons::HASH,
                    hint: format!("H{}", h.level),
                    action: Action::Heading(pane.id, h.row),
                }
            }
            Pick::File(path) => Item {
                title: files::display_name(path),
                detail: files::display_dir(path),
                glyph: &icons::DOC,
                hint: String::new(),
                action: Action::File(path.to_path_buf()),
            },
            Pick::Command(i) => {
                let (title, hint, cmd) = COMMANDS[i];
                Item {
                    title: crate::platform::label(title).to_string(),
                    detail: String::new(),
                    glyph: &icons::COMMAND,
                    hint: crate::platform::label(hint).to_string(),
                    action: Action::Command(cmd()),
                }
            }
        })
        .collect()
}

/// Runs the selected item; a file opens in a new tab with `new_tab` (⌘ held).
fn choose(s: &mut App, new_tab: bool, tx: &mut Tx) {
    let query = s.quick_open.as_ref().map(|q| q.query.text.clone()).unwrap_or_default();
    let selected = s.quick_open.as_ref().map_or(0, |q| q.selected);
    let list = items(s, &query);
    let Some(item) = list.get(selected).cloned() else { return };
    s.quick_open = None;
    match item.action {
        Action::Heading(pane, row) => s.scroll_to_row(pane, row, tx),
        Action::File(path) => s.open_in_front(&path, new_tab, tx),
        Action::Command(cmd) => s.run(cmd, tx),
    }
}

pub fn view(s: &App, q: &QuickOpen, p: &Palette, k: &rune_kit::Kit, window_height: f32) -> El {
    let list = items(s, &q.query.text);
    let selected = q.selected.min(list.len().saturating_sub(1));
    let field = rune_kit::TextInput::new(&q.query)
        .placeholder("Search headings, documents and commands")
        .label("Quick Open")
        .active_descendant((!list.is_empty()).then(|| format!("qo-{selected}")))
        .leading_icon(&icons::SEARCH)
        .plain()
        .text_style(theme::ui(15.0, 400.0))
        .on_edit(|s: &mut App| &mut s.quick_open.as_mut().expect("quick open is open").query)
        .on_change(|s: &mut App, _tx: &mut Tx| {
            if let Some(q) = s.quick_open.as_mut() {
                q.selected = 0;
            }
        })
        .on_key(|s: &mut App, ev: &KeyEvent, tx: &mut Tx| {
            // Only Up and Down need the results: every other key would score them for nothing.
            let n = match ev.key {
                Key::Up | Key::Down => {
                    let query =
                        s.quick_open.as_ref().map(|q| q.query.text.clone()).unwrap_or_default();
                    items(s, &query).len()
                }
                _ => 0,
            };
            let Some(q) = s.quick_open.as_mut() else { return false };
            match &ev.key {
                Key::Down => {
                    q.selected = if n == 0 { 0 } else { (q.selected + 1) % n };
                    tx.scroll_into_view(format!("qo-{}", q.selected));
                    true
                }
                Key::Up => {
                    q.selected = if n == 0 { 0 } else { (q.selected + n - 1) % n };
                    tx.scroll_into_view(format!("qo-{}", q.selected));
                    true
                }
                Key::Enter => {
                    choose(s, ev.mods.cmd, tx);
                    true
                }
                Key::Escape => {
                    s.quick_open = None;
                    true
                }
                _ => false,
            }
        })
        .build(k)
        .key("quick-open-field");

    let mut rows = col().w_full().px(6.0).py(6.0).role("listbox").label("Results");
    if list.is_empty() {
        rows = rows.child(
            text("No matches").font(theme::ui(13.0, 400.0)).color(p.tertiary).px(12.0).py(10.0),
        );
    }
    for (i, item) in list.iter().enumerate() {
        let on = i == selected;
        let mut r = row()
            .key(format!("qo-{i}"))
            .w_full()
            .h(36.0)
            .gap(10.0)
            .center_y()
            .px(10.0)
            .radius(p.r(6.0))
            .role("option")
            .label(item.title.clone())
            .checked(on)
            .fill(if on { p.accent_soft } else { rune::Color::TRANSPARENT })
            .press(p.selected)
            // The highlight is where the arrow keys are, not trailing behind them.
            .motion(rune::Spring::NONE)
            .on_pointer_move_local(move |s: &mut App, _, tx: &mut Tx| match s.quick_open.as_mut() {
                // One highlight, for the pointer and the keys. Only a pointer that moves takes
                // it: rows scrolled under a still one leave it with the keys.
                Some(q) if q.selected != i => q.selected = i,
                _ => tx.live_only(),
            })
            .child(icon(item.glyph, 15.0).color(if on { p.accent } else { p.tertiary }))
            .child(
                text(item.title.clone())
                    .font(theme::ui(13.5, 500.0))
                    .color(p.text)
                    .truncate()
                    .help_when_truncated(item.title.clone())
                    .min_w(0.0)
                    .shrink(),
            )
            .child(
                text(item.detail.clone())
                    .font(theme::ui(11.5, 400.0))
                    .color(p.tertiary)
                    .truncate_middle()
                    .help_when_truncated(item.detail.clone())
                    .min_w(0.0)
                    .grow(1.0),
            );
        if !item.hint.is_empty() {
            r = r.child(text(item.hint.clone()).font(theme::ui(11.5, 500.0)).color(p.tertiary));
        }
        rows = rows.child(r.on_press_tx(move |s: &mut App, tx: &mut Tx| {
            if let Some(q) = s.quick_open.as_mut() {
                q.selected = i;
            }
            choose(s, tx.mods().cmd, tx);
        }));
    }
    let radius = p.r(12.0);
    let panel = col()
        .key("quick-open")
        .w(600.0)
        .radius(radius)
        .fill(p.elevated)
        .shadow(18.0, 48.0, p.shadow)
        // Clipped inside, so the panel's own shadow isn't.
        .child(
            col()
                .w_full()
                .clip_rounded(radius)
                .child(
                    row()
                        .w_full()
                        .px(10.0)
                        .py(6.0)
                        .border_sides([0.0, 0.0, 0.5, 0.0], p.line)
                        .child(field.grow(1.0)),
                )
                .child(
                    col()
                        .key("quick-open-list")
                        .w_full()
                        // Ten rows and part of the next, which says there's more; fewer when the
                        // window is too short to show them below the field.
                        .h((list.len().max(1) as f32 * 36.0 + 12.0)
                            .min(390.0)
                            .min(window_height - 160.0))
                        .scroll(rune::ScrollSpec { stick_bottom: false })
                        .child(rows)
                        .scroll_bar(k),
                ),
        )
        .child(theme::ring(radius, p.float_line()));
    col()
        .key("quick-open-backdrop")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .pt(72.0)
        .modal(true, |s: &mut App| s.quick_open = None)
        .label("Quick Open")
        .instant_entrances()
        .transition(rune::Transition::none())
        .child(row().w_full().justify_center().child(panel))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Mods, Runtime};

    #[test]
    fn the_pointer_and_the_keys_move_one_highlight() {
        let env = Env { system_dark: false, scale: 2.0 };
        let app = App::new("test".into(), Vec::new());
        let mut rt = Runtime::new(app, crate::ui::view, (1100.0, 800.0), env);
        rt.frame(0.0);
        rt.update(|s, tx| s.run(Cmd::QuickOpen, tx));
        rt.frame(1.0 / 60.0);
        let selected = |rt: &Runtime<App>| rt.state.quick_open.as_ref().unwrap().selected;
        let key = |rt: &mut Runtime<App>, key| {
            rt.key(KeyEvent { key, mods: Mods::default() });
            rt.frame(1.0 / 60.0);
        };
        assert_eq!(selected(&rt), 0);
        let (x, y) = rt.find("qo-3").unwrap();
        rt.pointer_move(x, y);
        rt.frame(1.0 / 60.0);
        assert_eq!(selected(&rt), 3);
        // Far enough down that the list scrolls under the pointer, which hasn't moved.
        for _ in 0..12 {
            key(&mut rt, Key::Down);
        }
        assert_eq!(selected(&rt), 15);
        let tree = rt.accessibility_json().to_string();
        assert!(tree.contains("qo-15"), "the field names the highlighted row");
        rt.pointer_move(x, y + 1.0);
        rt.frame(1.0 / 60.0);
        assert_ne!(selected(&rt), 15, "it moved, so it has the highlight again");
    }

    #[test]
    fn the_panel_is_whole_on_its_first_frame_and_gone_on_its_last() {
        let env = Env { system_dark: false, scale: 2.0 };
        let app = App::new("test".into(), Vec::new());
        let mut rt = Runtime::new(app, crate::ui::view, (1100.0, 800.0), env);
        rt.frame(0.0);
        rt.frame(1.0);
        let shown = |rt: &Runtime<App>| -> Vec<_> {
            rt.elements().into_iter().map(|e| (e.key, e.label, e.opacity)).collect()
        };
        let before = shown(&rt).len();
        rt.update(|s, tx| s.run(Cmd::QuickOpen, tx));
        rt.frame(0.0);
        let first = shown(&rt);
        rt.frame(1.0);
        assert_eq!(first, shown(&rt), "nothing fades in");
        rt.update(|s, _| s.quick_open = None);
        rt.frame(0.0);
        rt.frame(0.0);
        assert_eq!(rt.elements().len(), before);
    }

    #[test]
    fn headings_show_their_level_where_commands_show_their_keys() {
        let dir = crate::tests::TempDir::new("quick-open");
        std::fs::write(dir.join("a.md"), "# One\n\n### Three\n").unwrap();
        let app = App::new("test".into(), vec![dir.join("a.md")]);
        let shown: Vec<_> =
            items(&app, "").into_iter().take(2).map(|i| (i.title, i.detail, i.hint)).collect();
        let row = |t: &str, h: &str| (t.to_string(), String::new(), h.to_string());
        assert_eq!(shown, [row("One", "H1"), row("Three", "H3")]);
    }
}
