//! Quick Open (⌘K): headings of the open document, files in the folder and recents, Notion's
//! pages, and commands, ranked by fuzzy match. Up and Down move, Return opens, Escape closes.
//! ⇧⌘K has Notion's pages alone.

use crate::app::{App, Cmd, QuickOpen};
use crate::files;
use crate::icons;
use crate::notion::{self, Status, library::Entry};
use crate::platform::SHOW_IN_FILES;
use crate::recents::{self, Kind};
use crate::theme::{self, Palette};
use rune::{El, Icon, Key, KeyEvent, Tx, col, el, icon, row, text};
use rune_kit::ScrollBar;
use rune_kit::headless::score_combobox_match;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Heading(u64, usize),
    File(PathBuf),
    /// A Notion page, by its id.
    Notion(String),
    /// Asks Notion for what's typed.
    SearchNotion,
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

const OPEN_IN_EDITOR: &str = "Open in Editor";
const COPY_PATH: &str = "Copy Path";
const OPEN_FROM_NOTION: &str = "Open from Notion…";

const COMMANDS: &[Command] = &[
    ("Open…", "mod+o", || Cmd::OpenDialog),
    ("Open Folder…", "mod+shift+o", || Cmd::OpenFolderDialog),
    ("New Tab", "mod+t", || Cmd::NewTab),
    ("New Window", "mod+n", || Cmd::NewWindow),
    ("Find in Document…", "mod+f", || Cmd::Find),
    ("Find in Folder…", "mod+shift+f", || Cmd::FindInFolder),
    (OPEN_FROM_NOTION, "mod+shift+k", || Cmd::OpenFromNotion),
    ("Toggle Sidebar", "mod+ctrl+s", || Cmd::ToggleSidebar),
    ("Show Outline", "mod+ctrl+1", || Cmd::Sidebar(crate::prefs::SidebarMode::Outline)),
    ("Show Files", "mod+ctrl+2", || Cmd::Sidebar(crate::prefs::SidebarMode::Files)),
    ("Show Recents", "mod+ctrl+3", || Cmd::Sidebar(crate::prefs::SidebarMode::Recents)),
    ("Show Search", "mod+ctrl+4", || Cmd::Sidebar(crate::prefs::SidebarMode::Search)),
    ("Toggle Companion", "mod+alt+0", || Cmd::ToggleCompanion),
    ("Toggle Split View", "mod+\\", || Cmd::ToggleSplit),
    ("Zoom In", "mod+plus", || Cmd::ZoomIn),
    ("Zoom Out", "mod+-", || Cmd::ZoomOut),
    ("Actual Size", "mod+0", || Cmd::ActualSize),
    ("Change Theme…", "mod+shift+l", || Cmd::Themes),
    ("Toggle Light and Dark", "", || Cmd::ToggleAppearance),
    ("Reload", "mod+r", || Cmd::Reload),
    (SHOW_IN_FILES, "mod+alt+r", || Cmd::ShowInFinder),
    (OPEN_IN_EDITOR, "mod+shift+e", || Cmd::OpenInEditor),
    (COPY_PATH, "mod+alt+c", || Cmd::CopyPath),
    ("Clear Recents", "", || Cmd::ClearRecents),
    ("Settings…", "mod+comma", || Cmd::Settings),
    ("Keyboard Shortcuts", "mod+/", || Cmd::Shortcuts),
];

/// What a result is, before it's made into an `Item`: a heading's index, a file, or a command's
/// index in `COMMANDS`.
enum Pick<'a> {
    Heading(usize),
    File(&'a Path),
    Notion(&'a Entry),
    Command(usize),
}

/// How well a Notion page answers a search for `words`: each has to be somewhere in its title, or
/// in where it lives. A workspace has too many titles for letters that are merely in order. On the
/// scale of `score_combobox_match`.
fn score_words(words: &[&str], title: &str, place: impl Fn() -> String) -> Option<f64> {
    let title = title.to_lowercase();
    let mut above: Option<String> = None;
    let mut score = 0.0;
    let mut covered = 0;
    for word in words {
        let run = (word.chars().count() * 22) as f64;
        let starts =
            |at: usize| title[..at].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
        // A match where a word starts beats one inside another word.
        let mut at = None;
        for (i, _) in title.match_indices(word) {
            at = at.or(Some(false));
            if starts(i) {
                at = Some(true);
                break;
            }
        }
        match at {
            Some(start) => {
                score += run + if start { 0.0 } else { -12.0 };
                covered += word.chars().count();
            }
            None => {
                let above = above.get_or_insert_with(|| place().to_lowercase());
                if !above.contains(word) {
                    return None;
                }
                score += run * 0.3;
            }
        }
    }
    let rest = title.chars().count().saturating_sub(covered) as f64;
    Some(score - rest.min(40.0) * 0.5)
}

fn notion_item(e: &Entry, place: String, now: i64) -> Item {
    Item {
        title: e.title.clone(),
        detail: place,
        glyph: &icons::NOTION,
        hint: notion::library::ago(e.edited, now),
        action: Action::Notion(e.id.clone()),
    }
}

/// What a pasted address of a Notion page offers: that page alone.
fn linked(query: &str) -> Option<Item> {
    let link = notion::Link::parse(query).filter(|_| notion::is_on())?;
    if !matches!(notion::status(), Status::On | Status::Connecting) {
        return Some(connect_item("Connect Notion to read this page…"));
    }
    let library = notion::library();
    let known = library.get(&link.id).filter(|e| !e.title.is_empty());
    Some(match known {
        Some(e) => notion_item(e, library.place(e), notion::library::now()),
        None => Item {
            title: "Open this Notion page".into(),
            detail: String::new(),
            glyph: &icons::NOTION,
            hint: String::new(),
            action: Action::Notion(link.id),
        },
    })
}

fn connect_item(title: &str) -> Item {
    Item {
        title: title.into(),
        detail: String::new(),
        glyph: &icons::NOTION,
        hint: String::new(),
        action: Action::Command(Cmd::ConnectNotion),
    }
}

/// How many Notion pages are offered before anything is typed.
const RECENT_PAGES: usize = 40;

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
    if let Some(item) = linked(query) {
        return vec![item];
    }
    let q = query.trim().to_lowercase();
    let notion_only = s.quick_open.as_ref().is_some_and(|q| q.notion_only);
    if notion_only && matches!(notion::status(), Status::Off | Status::Expired) {
        return vec![connect_item("Connect Notion…")];
    }
    let titles = s.quick_open.as_ref().map(|q| &*q.titles);
    let score = |text: &str, weight: f64| {
        score_combobox_match(&q, text).map(|score| f64::from(score) * weight)
    };
    let mut scored: Vec<(f64, usize, Pick)> = Vec::new();
    let mut push = |score: Option<f64>, pick: Pick<'a>, order: usize| {
        scored.extend(score.map(|score| (score, order, pick)));
    };
    let pane = s.tab().pane();
    let headings = pane.doc.as_ref().filter(|_| !notion_only);
    let headings = headings.map(|d| &d.doc.headings[..]).unwrap_or_default();
    for (i, h) in headings.iter().enumerate() {
        push(score(&h.text, 1.2), Pick::Heading(i), i);
    }
    // The folders above the open one are the same for every file, and with enough letters in them
    // (`C:\Users\…\AppData\…`) any search would match.
    let above = s.tab().folder.as_deref().and_then(Path::parent);
    let mut seen = std::collections::HashSet::new();
    let mut paths: Vec<&Path> = Vec::new();
    if !notion_only {
        if let Some(scan) = s.tab().scan.as_ref() {
            tree_files(&scan.tree, &mut paths);
        }
        let looked = s.quick_open.as_ref().map_or_else(recents::known, |q| q.recents.clone());
        let recents = s.prefs.recents.iter().map(PathBuf::as_path);
        paths.extend(recents.filter(|p| looked.kind(p) == Kind::File));
    }
    let known = |path: &Path| titles?.get(&notion::page_id(path)?);
    for (i, path) in paths.into_iter().enumerate() {
        if !seen.insert(path) {
            continue;
        }
        if let Some(page) = known(path) {
            // Searched with the rest of Notion's.
            if q.is_empty() {
                push(Some(0.0), Pick::Notion(page), 1000 + i);
            }
            continue;
        }
        let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
        let shown = match above.and_then(|above| path.strip_prefix(above).ok()) {
            Some(rest) => rest.to_path_buf(),
            None => Path::new(&files::display_dir(path)).join(&*name),
        };
        let typed = if cfg!(windows) { score(&files::slashed(&shown), 1.0) } else { None };
        let scores = [score(&name, 1.5), score(&shown.to_string_lossy(), 1.0), typed];
        let best = scores.into_iter().flatten().reduce(f64::max);
        push(best, Pick::File(path), 1000 + i);
    }
    if let Some(titles) = titles {
        if q.is_empty() && notion_only {
            for (i, page) in titles.recent(RECENT_PAGES).into_iter().enumerate() {
                push(Some(0.0), Pick::Notion(page), 1000 + i);
            }
        } else if !q.is_empty() {
            let words: Vec<&str> = q.split_whitespace().collect();
            for (i, page) in titles.pages().enumerate() {
                let score = score_words(&words, &page.title, || titles.place(page));
                // One opened before is likelier meant, and a task less so than a document.
                let weight = match () {
                    _ if page.opened > 0 => 1.5,
                    _ if titles.is_tracked(page) => 0.9,
                    _ => 1.35,
                };
                push(score.map(|s| s * weight), Pick::Notion(page), 50_000 + i);
            }
        }
    }
    let page_open = s.notion_page().is_some();
    for (i, (title, _, _)) in COMMANDS.iter().enumerate() {
        if *title == OPEN_FROM_NOTION && !notion::is_on() {
            continue;
        }
        if !notion_only && let Some(title) = command_title(title, page_open) {
            push(score(title, 1.0), Pick::Command(i), 100_000 + i);
        }
    }
    if q.is_empty() {
        // With nothing typed: the outline first, then files, then commands, as listed.
        scored.sort_by_key(|(_, order, _)| *order);
    } else {
        scored.sort_by(|a, b| {
            b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal).then(a.1.cmp(&b.1))
        });
    }
    let now = notion::library::now();
    let mut items: Vec<Item> = scored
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
            Pick::Notion(page) => {
                let place = titles.map(|t| t.place(page)).unwrap_or_default();
                notion_item(page, place, now)
            }
            Pick::Command(i) => {
                let (title, hint, cmd) = COMMANDS[i];
                Item {
                    title: command_title(title, page_open).unwrap_or(title).to_string(),
                    detail: String::new(),
                    glyph: &icons::COMMAND,
                    hint: crate::platform::keys(hint),
                    action: Action::Command(cmd()),
                }
            }
        })
        .collect();
    if !notion_only && notion::searchable(query) {
        items.push(Item {
            title: format!("Search Notion for “{}”", query.trim()),
            detail: String::new(),
            glyph: &icons::NOTION,
            hint: String::new(),
            action: Action::SearchNotion,
        });
    }
    // What Notion itself found and the titles here didn't, last: they come while the list is
    // being read, and nothing in it should move.
    if notion_only
        && !q.is_empty()
        && let Some(found) = notion::found(query.trim())
    {
        let library = notion::library();
        for page in found {
            let listed = |i: &Item| matches!(&i.action, Action::Notion(id) if *id == page.id);
            if !items.iter().any(listed) {
                items.push(notion_item(&page, library.place(&page), now));
            }
        }
    }
    items
}

/// What command `title` is called while a Notion page is in front, or `None` if it does nothing
/// for one that another command doesn't.
fn command_title(title: &'static str, page_open: bool) -> Option<&'static str> {
    match title {
        SHOW_IN_FILES if page_open => Some("Open in Notion"),
        COPY_PATH if page_open => Some("Copy Link"),
        OPEN_IN_EDITOR if page_open => None,
        _ => Some(title),
    }
}

/// Goes by what's known of the recents now, with the highlight on the item it was on: rows above
/// it may have come or gone. If the item itself is gone, it's on the row that took its place, or
/// the last one.
pub fn answered(s: &mut App, tx: &mut Tx) {
    let known = recents::known();
    let stale = |q: &&QuickOpen| !q.notion_only && q.recents != known;
    let Some(q) = s.quick_open.as_ref().filter(stale) else { return };
    let (query, was) = (q.query.text.clone(), q.selected);
    let mut before = items(s, &query);
    let on = (was < before.len()).then(|| before.swap_remove(was).action);
    if let Some(q) = s.quick_open.as_mut() {
        q.recents = known;
    }
    let list = items(s, &query);
    let now = list.iter().position(|item| Some(&item.action) == on.as_ref());
    let now = now.unwrap_or(was.min(list.len().saturating_sub(1)));
    if let Some(q) = s.quick_open.as_mut().filter(|_| now != was) {
        q.selected = now;
        tx.scroll_into_view(format!("qo-{now}"));
    }
}

/// Runs the selected item; a file opens in a new tab with `new_tab` (⌘ held).
fn choose(s: &mut App, new_tab: bool, tx: &mut Tx) {
    let query = s.quick_open.as_ref().map(|q| q.query.text.clone()).unwrap_or_default();
    let selected = s.quick_open.as_ref().map_or(0, |q| q.selected);
    let list = items(s, &query);
    // The one that's highlighted: the list may have become shorter since it was chosen.
    let selected = selected.min(list.len().saturating_sub(1));
    let Some(item) = list.get(selected).cloned() else { return };
    s.quick_open = None;
    match item.action {
        Action::Heading(pane, row) => s.scroll_to_row(pane, row, tx),
        Action::File(path) => s.open_in_front(&path, new_tab, tx),
        Action::Notion(id) => s.open_in_front(&notion::page_path(&id), new_tab, tx),
        Action::SearchNotion => s.search_notion(&query),
        Action::Command(cmd) => s.run(cmd, tx),
    }
}

fn pointer_moved_over(s: &mut App, i: usize, tx: &mut Tx) {
    match s.quick_open.as_mut() {
        Some(q) if q.selected != i => q.selected = i,
        _ => tx.live_only(),
    }
}

pub fn view(
    s: &App,
    q: &QuickOpen,
    p: &Palette,
    k: &rune_kit::Kit,
    window_height: f32,
    layer: &mut Vec<El>,
) {
    let list = items(s, &q.query.text);
    let selected = q.selected.min(list.len().saturating_sub(1));
    let connected = notion::status() == Status::On;
    let mut field = rune_kit::TextInput::new(&q.query)
        .placeholder(match (q.notion_only, connected) {
            (true, _) => "Search Notion or paste a link",
            (false, true) => "Search documents, headings, Notion and commands",
            (false, false) => "Search headings, documents and commands",
        })
        .label(if q.notion_only { "Open from Notion" } else { "Quick Open" })
        .active_descendant((!list.is_empty()).then(|| format!("qo-{selected}")))
        .leading_icon(&icons::SEARCH)
        .plain()
        .text_style(theme::ui(15.0, 400.0))
        .on_edit(|s: &mut App| &mut s.quick_open.as_mut().expect("quick open is open").query)
        .on_change(|s: &mut App, _tx: &mut Tx| {
            if let Some(q) = s.quick_open.as_mut() {
                q.query_changed();
                // Files are deleted in other apps while this is up.
                if !q.notion_only {
                    recents::ask(&s.prefs.recents);
                }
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
        });
    if q.waiting() {
        field = field.trailing(
            text("Searching Notion…").font(theme::ui(11.5, 400.0)).color(p.tertiary).pr(6.0),
        );
    }
    let field = field.build(k).key("quick-open-field");

    let mut rows = col().w_full().px(6.0).py(6.0).role("listbox").label("Results");
    if list.is_empty() {
        rows = rows.child(
            text(if q.waiting() || (q.notion_only && notion::account().listing) {
                "Looking in Notion…"
            } else {
                "No matches"
            })
            .font(theme::ui(13.0, 400.0))
            .color(p.tertiary)
            .px(12.0)
            .py(10.0),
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
            .motion(rune::Spring::NONE)
            .on_pointer_move_local(move |s: &mut App, _, tx: &mut Tx| pointer_moved_over(s, i, tx))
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
        rows = rows.child(r.on_press(move |s: &mut App, tx: &mut Tx| {
            if let Some(q) = s.quick_open.as_mut() {
                q.selected = i;
            }
            choose(s, tx.mods().cmd, tx);
        }));
    }
    let radius = p.r(12.0);
    let panel = col()
        .w(600.0)
        .radius(radius)
        .fill(p.elevated)
        .shadow(18.0, 48.0, p.shadow)
        // Clipped inside, so the panel's own shadow isn't.
        .child(
            col()
                .w_full()
                .border(1.0, p.float_line())
                .radius(radius)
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
                        .h((list.len().max(1) as f32 * 36.0 + 12.0)
                            .min(390.0)
                            .min(window_height - 160.0))
                        .scroll(rune::ScrollSpec { stick_bottom: false })
                        .child(rows)
                        .scroll_bar(k),
                ),
        );
    let instant = |e: El| e.instant_entrances().transition(rune::Transition::none());
    rune_kit::headless::Dialog::new("quick-open")
        .content_key("quick-open")
        .open(true)
        .label("Quick Open")
        .on_close(|s: &mut App| s.quick_open = None)
        .scrim(instant(el()))
        .layer_box(instant(col().pt(72.0).items_center()))
        .content(panel)
        .build(layer);
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Mods, Runtime};

    #[test]
    fn a_name_beats_a_folder_and_a_run_beats_scattered_letters() {
        let temp = crate::tests::TempDir::new("rank");
        // Letters above the open folder don't count.
        let dir = temp.join("r e a d m e/docs");
        std::fs::create_dir_all(dir.join("readme")).unwrap();
        for name in ["readme/notes.md", "r-e-a-d-m-e.md", "README.md", "other.md"] {
            std::fs::write(dir.join(name), "").unwrap();
        }
        let mut app = App::new("test".into(), Vec::new());
        app.set_folder(&dir);
        let titles: Vec<_> = items(&app, "Readme").into_iter().map(|i| i.title).collect();
        assert_eq!(titles[0], "README.md");
        assert!(titles.contains(&"notes.md".into()) && !titles.contains(&"other.md".into()));
    }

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
