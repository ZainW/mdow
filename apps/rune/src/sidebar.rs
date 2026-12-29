//! The sidebar: the Outline (it follows the reading position), the Files of the tab's folder
//! with a filter, Recents, or Search across the folder, with Settings and a light/dark switch at
//! the bottom.

use crate::app::{App, Cmd};
use crate::files::{self, FileEntry, TreeNode};
use crate::icons;
use crate::prefs::{self, SidebarMode};
use crate::theme::{self, Palette};
use crate::ui::chrome_button;
use rune::{El, GrowthSpec, ScrollSpec, Tx, col, el, icon, row, text};
use rune_kit::headless::{TabItem, Tabs};
use rune_kit::{ScrollBar, Tree, TreeItem, TreeModel, TreeSelectCause, TreeStyle};
use std::path::{Path, PathBuf};

const FILES_TREE: &str = "files";

pub fn view(s: &App, p: &Palette, k: &rune_kit::Kit) -> El {
    let mode = s.prefs.sidebar_mode;
    let mut tabs = Tabs::new("sidebar-modes")
        .label("Sidebar")
        .selected(SidebarMode::ALL.iter().position(|m| *m == mode).unwrap_or(0))
        .tablist(row().gap(2.0).px(8.0).pb(6.0))
        .on_select_tx(|s: &mut App, i, _id: &str, tx: &mut Tx| {
            if let Some(m) = SidebarMode::ALL.get(i).copied() {
                s.prefs = prefs::update(|pr| pr.sidebar_mode = m);
                if m == SidebarMode::Search && tx.press_point().is_some() {
                    let q = &mut s.folder_search.query;
                    q.focused = true;
                    let n = q.text.len();
                    q.set_selection(0, n);
                }
            }
        });
    for m in SidebarMode::ALL {
        let on = m == mode;
        let glyph = match m {
            SidebarMode::Outline => &icons::OUTLINE,
            SidebarMode::Files => &icons::FOLDER,
            SidebarMode::Recents => &icons::CLOCK,
            SidebarMode::Search => &icons::SEARCH,
        };
        let tab = row()
            .key(format!("sidebar-{}", m.name().to_lowercase()))
            .w(0.0)
            .h(28.0)
            .grow(1.0)
            .center()
            .radius(p.r(6.0))
            .fill(if on { p.selected } else { rune::Color::TRANSPARENT })
            .hover(p.hover)
            .press(p.selected)
            .help(m.name())
            .child(icon(glyph, 15.0).color(if on { p.text } else { p.secondary }));
        tabs = tabs.tab(
            TabItem::new(m.name(), m.name())
                .controls("sidebar-panel")
                .trigger(k.focus_ring(tab, 2.0, -2.0)),
        );
    }
    let content = match mode {
        SidebarMode::Outline => outline(s, p, k),
        SidebarMode::Files => files_view(s, p, k),
        SidebarMode::Recents => recents(s, p, k),
        SidebarMode::Search => crate::folder_search::view(s, p, k),
    };
    let dark = p.dark;
    let footer = row()
        .w_full()
        .px(8.0)
        .py(8.0)
        .gap(4.0)
        .center_y()
        .border_sides([0.5, 0.0, 0.0, 0.0], p.line)
        .child(
            chrome_button(&icons::GEAR, "Settings")
                .shortcut(crate::platform::keys("mod+comma"))
                .on_press(|s: &mut App, tx: &mut Tx| s.run(Cmd::Settings, tx))
                .build(k)
                .key("settings"),
        )
        .child(el().grow(1.0))
        .child(
            chrome_button(
                if dark { &icons::SUN } else { &icons::MOON },
                if dark { "Switch to Light" } else { "Switch to Dark" },
            )
            .on_press(|s: &mut App, tx: &mut Tx| s.run(Cmd::ToggleAppearance, tx))
            .build(k)
            .key("appearance"),
        );
    col()
        .key("sidebar")
        .w(s.sidebar_width())
        .h_full()
        .min_h(0.0)
        .pt(2.0)
        .child(tabs.build_tablist())
        .child(
            col()
                .key("sidebar-panel")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .role("tabpanel")
                .label(mode.name())
                .child(content.instant_entrances().transition(rune::Transition::none())),
        )
        .child(footer)
}

/// For a sidebar field's `on_unmount`: a field that leaves the sidebar gives up the keys, and
/// the document takes them unless another field has them by now.
pub fn keys_to_document(
    field: fn(&mut App) -> &mut rune::TextEdit,
) -> impl Fn(&mut App, &mut Tx) + 'static {
    move |s: &mut App, tx: &mut Tx| {
        if !std::mem::take(&mut field(s).focused) {
            return;
        }
        if !s.files_filter.focused && !s.folder_search.query.focused {
            tx.focus(crate::reader::scroll_key(s.tab().pane().id), false);
        }
    }
}

fn section_title(label: &str, p: &Palette) -> El {
    text(label.to_string())
        .font(theme::ui(11.0, 600.0))
        .color(p.tertiary)
        .truncate()
        .help_when_truncated(label.to_string())
        .px(18.0)
        .pt(8.0)
        .pb(4.0)
}

/// A panel with nothing to list, saying why.
pub fn empty(label: &str, p: &Palette) -> El {
    col().w_full().grow(1.0).min_h(0.0).px(18.0).pt(14.0).child(
        text(label.to_string()).font(theme::ui(12.0, 400.0).lh(17.0)).color(p.tertiary).wrap(),
    )
}

fn sidebar_row(key: String, label: String, depth: usize, selected: bool, p: &Palette) -> El {
    row()
        .key(key)
        .w_full()
        .h(26.0)
        .center_y()
        .gap(6.0)
        .pl(10.0 + depth as f32 * 12.0)
        .pr(8.0)
        .radius(p.r(6.0))
        .role("treeitem")
        .label(label.clone())
        .level(depth as u32 + 1)
        .focusable(true)
        .focus_selected(selected)
        .focus_ring(2.0, -2.0, p.accent)
        .fill(if selected { p.selected } else { rune::Color::TRANSPARENT })
        .hover(p.hover)
        .press(p.selected)
        .child(
            text(label.clone())
                .font(theme::ui(12.5, 400.0))
                .color(if selected { p.text } else { p.secondary })
                .truncate()
                .help_when_truncated(label)
                .grow(1.0)
                .min_w(0.0),
        )
}

fn outline(s: &App, p: &Palette, k: &rune_kit::Kit) -> El {
    let pane = s.tab().pane();
    let Some(doc) = pane.doc.as_ref() else {
        if pane.path().is_some() {
            return empty("The outline appears with the page.", p);
        }
        return empty("Open a document to see its outline.", p);
    };
    if doc.error.is_some() {
        if s.notion_page().is_some_and(|id| crate::notion::reading(&id).is_under_way()) {
            return empty("The outline appears with the page.", p);
        }
        return empty("No outline: this document couldn’t be opened.", p);
    }
    if doc.html {
        return empty("HTML pages have no outline.", p);
    }
    let heads = &doc.doc.headings;
    if heads.is_empty() {
        return empty("This document has no headings.", p);
    }
    let current = pane.current_heading();
    let min_level = heads.iter().map(|h| h.level).min().unwrap_or(1);
    let pane_id = pane.id;
    let rows = col()
        .key("outline-rows")
        .w_full()
        .px(8.0)
        .role("tree")
        .label("Outline")
        .focus_group()
        .growth(GrowthSpec::default())
        .virtual_rows(
            heads.len(),
            26.0,
            move |_s: &App, i| format!("outline-{i}").into(),
            move |s: &App, i| {
                let Some(doc) = s.pane(pane_id).and_then(|p| p.doc.as_ref()) else { return col() };
                let Some(h) = doc.doc.headings.get(i) else { return col() };
                let p = s.palette();
                let depth = (h.level - min_level) as usize;
                let row_index = h.row;
                let link = format!(
                    "{}#{}",
                    doc.path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    h.slug
                );
                sidebar_row(format!("outline-{i}"), h.text.clone(), depth, current == Some(i), &p)
                    .on_press(move |s: &mut App, tx: &mut Tx| {
                        s.scroll_to_row(pane_id, row_index, tx)
                    })
                    .on_secondary_press(move |_s: &mut App, press, tx: &mut Tx| {
                        let link = link.clone();
                        let menu = rune::PopupMenu::new()
                            .item(rune::PopupItem::new("link", "Copy Link to Heading"));
                        tx.popup_menu(
                            menu,
                            press,
                            move |_s: &mut App, picked: Option<&str>, tx: &mut Tx| {
                                if picked == Some("link") {
                                    tx.copy(link.clone());
                                }
                            },
                        );
                    })
            },
        )
        .virtual_row_labels(move |s: &App, i| {
            let doc = s.pane(pane_id).and_then(|p| p.doc.as_ref());
            doc.and_then(|d| d.doc.headings.get(i)).map_or("".into(), |h| h.text.as_str().into())
        })
        .virtual_rows_version((doc.version, current, p.id));
    col()
        .key("outline")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(rows)
        .scroll_bar(k)
}

/// A tab's Files tree: its open folders, selection and keyboard cursor over the tab's scan.
#[derive(Default)]
pub struct FilesTree {
    pub model: TreeModel<FileEntry>,
    /// The filter's text, the query it makes and the document the model last followed (`sync`).
    filter: String,
    query: String,
    doc: Option<PathBuf>,
}

impl FilesTree {
    pub fn new(nodes: &[TreeNode]) -> FilesTree {
        FilesTree { model: files::tree_model(nodes), ..FilesTree::default() }
    }

    /// A new scan of the same folder; folders open before stay open.
    pub fn rescan(&mut self, nodes: &[TreeNode]) {
        fn open(m: &TreeModel<FileEntry>, parent: Option<&str>, out: &mut Vec<String>) {
            for id in m.children(parent) {
                if m.is_branch(id) {
                    if m.is_expanded(id) {
                        out.push(id.to_owned());
                    }
                    open(m, Some(id), out);
                }
            }
        }
        // Under a filter a folder shows open for the filter's sake; its own state is beneath.
        self.model.clear_filter();
        let mut ids = Vec::new();
        open(&self.model, None, &mut ids);
        *self = FilesTree::new(nodes);
        for id in ids {
            self.model.set_expanded(&id, true);
        }
    }

    /// Applies the filter, and selects `doc` when it changes (it isn't otherwise selected while
    /// the keyboard moves through the tree). Returns whether anything changed.
    pub fn sync(&mut self, root: &Path, filter: &str, doc: Option<&Path>) -> bool {
        let mut changed = false;
        let query = if filter == self.filter {
            None
        } else {
            self.filter = filter.to_string();
            Some(filter.trim().to_lowercase()).filter(|q| *q != self.query)
        };
        if let Some(query) = query {
            if query.is_empty() {
                self.model.clear_filter();
            } else {
                self.model.filter(|e| files::filter_keeps(e, root, &query));
            }
            self.query = query;
            changed = true;
        }
        if doc != self.doc.as_deref() {
            self.doc = doc.map(Path::to_path_buf);
            match doc.map(files::tree_id).filter(|id| self.model.contains(id)) {
                Some(id) => self.model.select(&id),
                None => self.model.clear_selection(),
            }
            changed = true;
        }
        changed
    }

    fn first_document(&self) -> Option<&FileEntry> {
        (0..self.model.visible_len())
            .filter_map(|i| self.model.get(self.model.visible_id(i)?))
            .find(|e| !e.dir)
    }

    /// Selects the document again at the next `sync`.
    fn follow_doc(&mut self) {
        self.doc = None;
    }
}

/// A click on a row: a document opens here, or in a new tab with ⌘, and the reader gets the
/// keys back. A folder opens or closes (the tree did that) and the document stays selected.
fn clicked(s: &mut App, id: &str, tx: &mut Tx) {
    let Some(entry) = s.tab().files.model.get(id) else { return };
    let (path, dir) = (entry.path.clone(), entry.dir);
    let new_tab = tx.mods().cmd;
    if dir || new_tab {
        s.tab_mut().files.follow_doc();
    }
    if dir {
        return;
    }
    s.open_in_front(&path, new_tab, tx);
    tx.blur();
}

fn clear_filter(s: &mut App) {
    s.files_filter.replace_text("");
    s.sync_files();
}

fn filter_key(s: &mut App, ev: &rune::KeyEvent, tx: &mut Tx) -> bool {
    let filtering = !s.files_filter.text.trim().is_empty();
    match &ev.key {
        rune::Key::Enter if filtering => {
            let Some(path) = s.tab().files.first_document().map(|e| e.path.clone()) else {
                return true;
            };
            s.open_in_front(&path, ev.mods.cmd, tx);
            tx.blur();
            true
        }
        rune::Key::Down => {
            let model = &mut s.tab_mut().files.model;
            if model.visible_len() == 0 {
                return false;
            }
            if model.cursor().is_none_or(|id| model.visible_row(id).is_none())
                && let Some(first) = model.visible_id(0).map(str::to_owned)
            {
                model.select(&first);
            }
            tx.focus(FILES_TREE, true);
            true
        }
        rune::Key::Escape if !s.files_filter.text.is_empty() => {
            clear_filter(s);
            true
        }
        _ => false,
    }
}

fn tree_style(p: &Palette, k: &rune_kit::Kit) -> TreeStyle {
    let mut style = TreeStyle::from_kit(k)
        .chevron_only_folders(true)
        .chevron(&icons::CHEVRON_DOWN)
        .chevron_colors(p.tertiary, p.tertiary)
        .label(theme::ui(12.5, 400.0), p.secondary, p.text)
        .hover(p.hover)
        .gap(6.0)
        .radius(p.r(6.0));
    style.row_height = 26.0;
    style.indent = 12.0;
    style.padding = 8.0;
    style.guides = false;
    style.selected = p.selected;
    style
}

fn files_view(s: &App, p: &Palette, k: &rune_kit::Kit) -> El {
    let tab = s.tab();
    let Some(folder) = tab.folder.as_ref() else {
        return empty("Open a folder to browse its documents.", p).gap(10.0).child(
            rune_kit::Button::new("Open Folder…")
                .on_press(|s: &mut App| crate::windows::send(&s.key, Cmd::OpenFolderDialog))
                .build(k)
                .key("files-open-folder"),
        );
    };
    let Some(scan) = tab.scan.as_ref() else { return empty("Reading the folder…", p) };
    let filtering = !s.files_filter.text.trim().is_empty();
    let mut filter = rune_kit::TextInput::new(&s.files_filter)
        .placeholder("Filter documents")
        .label("Filter documents")
        .leading_icon(&icons::SEARCH)
        .on_edit(|s: &mut App| &mut s.files_filter)
        .on_change(|s: &mut App, _tx: &mut Tx| {
            s.sync_files();
        })
        .on_key(filter_key);
    if !s.files_filter.text.is_empty() {
        filter = filter.clear_button().clear_button_label("Clear Filter").on_action(
            |s: &mut App, _tx: &mut Tx| {
                clear_filter(s);
                s.files_filter.focused = true;
            },
        );
    }
    let filter = filter
        .build(k)
        .key("files-filter")
        .on_unmount(keys_to_document(|s: &mut App| &mut s.files_filter));
    let count = tab.files.model.visible_len();
    let icon_color = p.tertiary;
    let list = Tree::new(
        |s: &App| &s.tab().files.model,
        |s: &mut App| &mut s.tab_mut().files.model,
        FileEntry::label,
    )
    .row(move |e: &FileEntry, _| {
        let item = TreeItem::new(e.name.clone());
        if e.dir { item } else { item.icon(&icons::DOC).icon_color(icon_color) }
    })
    .on_select_with(|s: &mut App, id, cause, tx| {
        // The keyboard only moves the selection; Return opens.
        if cause == TreeSelectCause::Pointer {
            clicked(s, id, tx);
        }
    })
    .on_open(|s: &mut App, id, tx| {
        let Some(path) = s.tab().files.model.get(id).map(|e| e.path.clone()) else { return };
        s.open_in_front(&path, false, tx);
    })
    .on_menu(|s: &mut App, id, press, tx| {
        if let Some(path) = s.tab().files.model.get(id).map(|e| e.path.clone()) {
            s.file_menu(path, false, press, tx);
        }
    })
    .style(tree_style(p, k))
    .name("Files")
    .scroll_bar(true)
    .build(s, k)
    .grow(1.0)
    .min_h(0.0);
    let list = col().w_full().grow(1.0).min_h(0.0).px(8.0).child(list);
    let name = files::display_name(folder);
    let mut c = col()
        .key("files-panel")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(row().px(8.0).pb(6.0).child(filter.grow(1.0)))
        .child(section_title(&name, p));
    if count == 0 {
        c = c.child(empty(
            if filtering { "No matching documents." } else { "No documents in this folder." },
            p,
        ));
    } else {
        c = c.child(list);
    }
    if scan.truncated {
        c = c.child(
            text(format!(
                "Showing the first {} documents.",
                crate::folder_search::count(files::MAX_FILES)
            ))
            .font(theme::ui(11.0, 400.0).lh(16.0))
            .color(p.tertiary)
            .wrap()
            .px(18.0)
            .py(4.0),
        );
    }
    c
}

fn recents(s: &App, p: &Palette, k: &rune_kit::Kit) -> El {
    let recents = &s.prefs.recents;
    if recents.is_empty() {
        return empty("Documents and folders you open appear here.", p);
    }
    let mut c = col().w_full().px(8.0).role("list").label("Recents").focus_group();
    let known = crate::recents::known();
    for (i, path) in recents.iter().enumerate() {
        let glyph = files::glyph(path, known.kind(path));
        let label = files::display_name(path);
        let detail = files::display_dir(path);
        let help = if crate::notion::page_id(path).is_some() {
            label.clone()
        } else {
            path.display().to_string()
        };
        let path = path.clone();
        c = c.child(
            col()
                .key(format!("recent-{i}"))
                .w_full()
                .px(10.0)
                .py(6.0)
                .radius(p.r(6.0))
                .hover(p.hover)
                .press(p.selected)
                .role("button")
                .label(label.clone())
                .help(help)
                .focusable(true)
                .focus_ring(2.0, -2.0, p.accent)
                .child(
                    row().gap(6.0).center_y().child(icon(glyph, 13.0).color(p.tertiary)).child(
                        text(label)
                            .font(theme::ui(12.5, 500.0))
                            .color(p.text)
                            .truncate()
                            .grow(1.0)
                            .min_w(0.0),
                    ),
                )
                .child(
                    text(detail)
                        .font(theme::ui(11.0, 400.0))
                        .color(p.tertiary)
                        .truncate_middle()
                        .pl(19.0),
                )
                .on_secondary_press({
                    let path = path.clone();
                    move |s: &mut App, press, tx: &mut Tx| {
                        s.file_menu(path.clone(), true, press, tx)
                    }
                })
                .on_press(move |s: &mut App, tx: &mut Tx| {
                    s.open_paths(std::slice::from_ref(&path), tx)
                }),
        );
    }
    col()
        .key("recents")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(c)
        .scroll_bar(k)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::TempDir;
    use rune::{Env, Key, KeyEvent, Mods, Runtime};

    fn folder() -> TempDir {
        let dir = TempDir::new("sidebar");
        std::fs::create_dir_all(dir.join("guide")).unwrap();
        std::fs::write(dir.join("README.md"), "# Readme\n\n## Usage\n\nA needle.\n").unwrap();
        std::fs::write(dir.join("guide/intro.md"), "# Intro\n\nA needle.\n").unwrap();
        dir
    }

    fn runtime(dir: &Path, mode: SidebarMode) -> Runtime<App> {
        let env = Env { system_dark: false, scale: 2.0 };
        let app = App::new("test".into(), vec![dir.join("README.md")]);
        let mut rt = Runtime::new(app, crate::ui::view, (1100.0, 800.0), env);
        rt.poll = Some(|s, now, tx| s.poll(now, tx));
        rt.update(|s, _| {
            s.set_folder(dir);
            s.prefs = prefs::update(|p| {
                p.sidebar_open = true;
                p.sidebar_mode = mode;
            });
        });
        rt.frame(0.0);
        rt
    }

    fn press(rt: &mut Runtime<App>, key: Key) {
        rt.key(KeyEvent { key, mods: Mods::default() });
        rt.frame(1.0 / 60.0);
    }

    fn focused(rt: &mut Runtime<App>) -> Option<String> {
        let mut out = None;
        rt.update(|_, tx| out = tx.focused().map(str::to_owned));
        out
    }

    fn rect(rt: &Runtime<App>, key: &str) -> [f32; 4] {
        let all = rt.elements();
        all.iter().find(|e| !e.exiting && e.key.as_deref() == Some(key)).expect(key).rect
    }

    #[test]
    fn typing_in_the_outline_finds_a_heading_that_is_not_drawn() {
        let dir = TempDir::new("outline-type");
        let mut text: String = (0..300).map(|i| format!("# Part {i}\n\n")).collect();
        text.push_str("# Zebra\n");
        std::fs::write(dir.join("long.md"), text).unwrap();
        let app = App::new("main".into(), vec![dir.join("long.md")]);
        let env = Env { system_dark: false, scale: 2.0 };
        let mut rt = Runtime::new(app, crate::ui::view, (1100.0, 800.0), env);
        rt.update(|s, _| s.prefs.sidebar_mode = crate::prefs::SidebarMode::Outline);
        rt.frame(1.0);
        assert!(rt.find("outline-300").is_none());
        rt.update(|_, tx| tx.focus("outline-0", true));
        rt.frame(1.0);
        rt.key(KeyEvent { key: Key::Text("z".into()), mods: Mods::default() });
        rt.frame(1.0);
        rt.frame(1.0);
        assert!(rt.find("outline-300").is_some());
    }

    #[test]
    fn the_tabs_share_the_width_and_stay_put() {
        let dir = folder();
        let mut rt = runtime(&dir, SidebarMode::Outline);
        let tabs = ["sidebar-outline", "sidebar-files", "sidebar-recents", "sidebar-search"];
        for width in [240.0, 180.0] {
            rt.update(|s, _| s.prefs = prefs::update(|p| p.sidebar_width = width));
            rt.frame(1.0);
            let before = tabs.map(|t| rect(&rt, t));
            assert!(before.iter().all(|r| (r[2] - before[0][2]).abs() < 0.6), "{before:?}");
            assert!(before[3][0] + before[3][2] <= width - 7.5, "the last one fits");
            for tab in tabs {
                rt.click(tab);
                rt.frame(1.0);
                assert_eq!(tabs.map(|t| rect(&rt, t)), before, "after {tab}");
            }
        }
    }

    #[test]
    fn one_list_replaces_another_in_a_frame() {
        let dir = folder();
        let mut rt = runtime(&dir, SidebarMode::Outline);
        rt.frame(1.0);
        for tab in ["sidebar-files", "sidebar-recents", "sidebar-search", "sidebar-outline"] {
            rt.click(tab);
            rt.frame(0.0);
            let shown = |rt: &Runtime<App>| -> Vec<_> {
                let all = rt.elements().into_iter().filter(|e| !e.exiting || e.opacity > 0.0);
                all.map(|e| (e.key, e.label, e.opacity)).collect()
            };
            let first = shown(&rt);
            rt.frame(1.0);
            assert_eq!(first, shown(&rt), "{tab}");
        }
    }

    #[test]
    fn a_click_on_search_is_ready_to_type_but_the_arrows_stay_on_the_tabs() {
        let dir = folder();
        let mut rt = runtime(&dir, SidebarMode::Recents);
        rt.update(|_, tx| tx.focus("sidebar-recents", true));
        press(&mut rt, Key::Right);
        assert_eq!(rt.state.prefs.sidebar_mode, SidebarMode::Search);
        assert_eq!(focused(&mut rt).as_deref(), Some("sidebar-search"));
        assert!(!rt.state.folder_search.query.focused);

        rt.click("sidebar-files");
        rt.frame(1.0 / 60.0);
        rt.click("sidebar-search");
        rt.frame(1.0 / 60.0);
        assert!(rt.state.folder_search.query.focused);
    }

    #[test]
    fn escape_empties_a_field_before_it_leaves() {
        let dir = folder();
        let mut rt = runtime(&dir, SidebarMode::Files);
        rt.update(|s, _| {
            s.files_filter.replace_text("intro");
            s.files_filter.focused = true;
        });
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Escape);
        assert_eq!(
            (rt.state.files_filter.text.as_str(), rt.state.files_filter.focused),
            ("", true)
        );
        press(&mut rt, Key::Escape);
        assert!(!rt.state.files_filter.focused);

        rt.update(|s, _| {
            s.prefs = prefs::update(|p| p.sidebar_mode = SidebarMode::Search);
            s.folder_search.query.replace_text("needle");
            s.folder_search.query.focused = true;
        });
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Escape);
        let q = &rt.state.folder_search.query;
        assert_eq!((q.text.as_str(), q.focused), ("", true));
        press(&mut rt, Key::Escape);
        assert!(!rt.state.folder_search.query.focused);
    }

    #[test]
    fn the_clear_button_empties_the_filter_and_keeps_the_keys() {
        let dir = folder();
        let mut rt = runtime(&dir, SidebarMode::Files);
        let clear = |rt: &Runtime<App>| {
            let all = rt.elements();
            all.iter().find(|e| e.label.as_deref() == Some("Clear Filter")).map(|e| e.rect)
        };
        assert_eq!(clear(&rt), None, "nothing to clear");
        rt.update(|s, _| s.files_filter.replace_text("intro"));
        rt.frame(1.0 / 60.0);
        let [x, y, w, h] = clear(&rt).expect("a clear button");
        rt.pointer_down(x + w / 2.0, y + h / 2.0);
        rt.pointer_up(x + w / 2.0, y + h / 2.0);
        rt.frame(1.0 / 60.0);
        assert_eq!(
            (rt.state.files_filter.text.as_str(), rt.state.files_filter.focused),
            ("", true)
        );
    }

    #[test]
    fn return_in_the_filter_opens_its_first_document_and_down_enters_the_tree() {
        let dir = folder();
        let mut rt = runtime(&dir, SidebarMode::Files);
        rt.update(|s, _| s.files_filter.focused = true);
        rt.frame(1.0 / 60.0);
        let open = |rt: &Runtime<App>| rt.state.window_title();
        press(&mut rt, Key::Enter);
        assert_eq!(open(&rt), "README.md", "an empty filter opens nothing");

        for key in "intro".chars().map(|c| Key::Text(c.to_string())).chain([Key::Enter]) {
            rt.key(KeyEvent { key, mods: Mods::default() });
        }
        rt.frame(1.0 / 60.0);
        assert_eq!(open(&rt), "intro.md", "past the folder it's in");
        assert!(!rt.state.files_filter.focused, "the reader has the keys");

        rt.update(|s, _| {
            s.files_filter.replace_text("readme");
            s.files_filter.focused = true;
        });
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Down);
        assert_eq!(focused(&mut rt).as_deref(), Some(FILES_TREE));
        press(&mut rt, Key::Enter);
        assert_eq!(open(&rt), "README.md", "the tree's first row was selected");
    }

    #[test]
    fn search_results_take_the_keyboard() {
        let dir = folder();
        let mut rt = runtime(&dir, SidebarMode::Search);
        rt.update(|s, _| s.folder_search.query.replace_text("needle"));
        for _ in 0..300 {
            rt.frame(1.0 / 60.0);
            if rt.state.folder_search.results.is_some() && !rt.state.folder_search.running {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let intro = files::normalize(&dir.join("guide/intro.md"));
        let file = format!("search-file-{}", intro.display());
        rt.update(|_, tx| tx.focus(file.clone(), true));
        press(&mut rt, Key::Enter);
        assert!(rt.state.folder_search.collapsed.contains(&intro), "folded");
        press(&mut rt, Key::Enter);
        assert!(rt.state.folder_search.collapsed.is_empty(), "and open again");
        press(&mut rt, Key::Down);
        press(&mut rt, Key::Enter);
        assert_eq!(rt.state.window_title(), "intro.md", "a match opens");
    }

    #[test]
    fn a_document_that_wont_open_isnt_said_to_have_no_headings() {
        let dir = folder();
        let mut rt = runtime(&dir, SidebarMode::Outline);
        std::fs::remove_file(dir.join("README.md")).unwrap();
        rt.update(|s, tx| s.run(Cmd::Reload, tx));
        rt.frame(1.0 / 60.0);
        let shown = rt.accessibility_json().to_string();
        assert!(shown.contains("No outline: this document couldn’t be opened."));
        assert!(!shown.contains("has no headings"));
    }
}
