//! The sidebar: the Outline (it follows the reading position), the Files of the tab's folder
//! with a filter, Recents, or Search across the folder, with Settings and a light/dark switch at
//! the bottom.

use crate::app::{App, Cmd, OpenIn};
use crate::files::{self, FileEntry, TreeNode};
use crate::icons;
use crate::prefs::{self, SidebarMode};
use crate::theme::{self, Palette};
use crate::ui::chrome_button;
use rune::{El, GrowthSpec, ScrollSpec, Tx, col, el, icon, row, text};
use rune_kit::headless::{TabItem, Tabs};
use rune_kit::{ScrollBar, Tree, TreeItem, TreeModel, TreeStyle};
use std::path::{Path, PathBuf};

pub fn view(s: &App, p: &Palette, k: &rune_kit::Kit) -> El {
    let mode = s.prefs.sidebar_mode;
    let mut tabs = Tabs::new("sidebar-modes")
        .label("Sidebar")
        .selected(SidebarMode::ALL.iter().position(|m| *m == mode).unwrap_or(0))
        .tablist(row().gap(2.0).px(10.0).pb(6.0))
        .on_select(|s: &mut App, i, _id: &str| {
            if let Some(m) = SidebarMode::ALL.get(i).copied() {
                s.prefs = prefs::update(|pr| pr.sidebar_mode = m);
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
        let mut tab = row()
            .key(format!("sidebar-{}", m.name().to_lowercase()))
            .h(26.0)
            .grow(1.0)
            .center()
            .gap(5.0)
            .radius(6.0)
            .fill(if on { p.selected } else { rune::Color::TRANSPARENT })
            .hover(p.hover)
            .child(icon(glyph, 14.0).color(if on { p.text } else { p.secondary }));
        // Four names don't fit a narrow sidebar: the others go by their icons.
        tab = if on {
            tab.child(text(m.name()).font(theme::ui(11.5, 600.0)).color(p.text))
        } else {
            tab.help(m.name())
        };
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
        .px(10.0)
        .py(8.0)
        .gap(4.0)
        .center_y()
        .border_sides([1.0, 0.0, 0.0, 0.0], p.line)
        .child(
            chrome_button(
                "settings",
                &icons::GEAR,
                crate::platform::label("Settings (⌘,)"),
                p,
                true,
                None,
            )
            .on_press_tx(|s: &mut App, tx: &mut Tx| s.run(Cmd::Settings, tx)),
        )
        .child(el().grow(1.0))
        .child(
            chrome_button(
                "appearance",
                if dark { &icons::SUN } else { &icons::MOON },
                if dark { "Light Mode" } else { "Dark Mode" },
                p,
                true,
                None,
            )
            .on_press_tx(|s: &mut App, tx: &mut Tx| s.run(Cmd::ToggleAppearance, tx)),
        );
    col()
        .key("sidebar")
        .w(s.prefs.sidebar_width)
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
                .child(content),
        )
        .child(footer)
}

fn section_title(label: &str, p: &Palette) -> El {
    text(label.to_uppercase())
        .font(rune::TextStyle { tracking: 0.5, ..theme::ui(10.5, 600.0) })
        .color(p.tertiary)
        .px(18.0)
        .pt(8.0)
        .pb(4.0)
}

fn empty(label: &str, p: &Palette) -> El {
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(18.0)
        .pt(14.0)
        .child(text(label.to_string()).font(theme::ui(12.0, 400.0)).color(p.tertiary).wrap())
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
        .radius(6.0)
        .role("treeitem")
        .label(label.clone())
        .level(depth as u32 + 1)
        .focusable(true)
        .focus_selected(selected)
        .focus_ring(2.0, -2.0, p.accent.alpha(0.6))
        .fill(if selected { p.selected } else { rune::Color::TRANSPARENT })
        .hover(p.hover)
        .child(
            text(label)
                .font(theme::ui(12.5, if selected { 600.0 } else { 400.0 }))
                .color(if selected { p.text } else { p.secondary })
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        )
}

fn outline(s: &App, p: &Palette, k: &rune_kit::Kit) -> El {
    let pane = s.tab().pane();
    let Some(doc) = pane.doc.as_ref() else {
        return empty("Open a document to see its outline.", p);
    };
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
                    .on_press_tx(move |s: &mut App, tx: &mut Tx| {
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
    /// The filter and the document the model last followed (`sync`).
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
    pub fn sync(&mut self, root: &Path, query: &str, doc: Option<&Path>) -> bool {
        let query = query.trim().to_lowercase();
        let mut changed = false;
        if query != self.query {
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
    if new_tab {
        s.open_path(&path, OpenIn::NewTab);
    } else {
        let pane = s.tab().pane().id;
        s.navigate(pane, &path, None, true);
    }
    tx.set_title(s.window_title());
    tx.blur();
}

fn tree_style(p: &Palette, k: &rune_kit::Kit) -> TreeStyle {
    let mut style = TreeStyle::from_kit(k)
        .chevron_only_folders(true)
        .chevron(&icons::CHEVRON_DOWN)
        .chevron_colors(p.tertiary, p.tertiary)
        .label(theme::ui(12.5, 400.0), p.secondary, p.text)
        .hover(p.hover)
        .gap(6.0)
        .radius(6.0);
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
        return col()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .gap(10.0)
            .child(
                text("Open a folder to browse its documents.")
                    .font(theme::ui(12.0, 400.0))
                    .color(p.tertiary)
                    .wrap()
                    .px(18.0)
                    .pt(14.0),
            )
            .child(
                rune_kit::Button::new("Open Folder…")
                    .on_press(|s: &mut App| crate::windows::send(&s.key, Cmd::OpenFolderDialog))
                    .build(k)
                    .key("files-open-folder")
                    .mx(18.0),
            );
    };
    let Some(scan) = tab.scan.as_ref() else { return empty("Reading the folder…", p) };
    let filtering = !s.files_filter.text.trim().is_empty();
    let filter = rune_kit::TextInput::new(&s.files_filter)
        .placeholder("Filter")
        .label("Filter files")
        .leading_icon(&icons::SEARCH)
        .on_edit(|s: &mut App| &mut s.files_filter)
        .build(k)
        .key("files-filter");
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
    .on_select(|s: &mut App, id, tx| {
        // The keyboard only moves the selection; Return opens.
        if tx.press_point().is_some() {
            clicked(s, id, tx);
        }
    })
    .on_open(|s: &mut App, id, tx| {
        let Some(path) = s.tab().files.model.get(id).map(|e| e.path.clone()) else { return };
        let pane = s.tab().pane().id;
        s.navigate(pane, &path, None, true);
        tx.set_title(s.window_title());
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
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(row().px(10.0).pb(6.0).child(filter.grow(1.0)))
        .child(section_title(&name, p));
    if count == 0 {
        c = c.child(empty(
            if filtering { "No matching files." } else { "No documents in this folder." },
            p,
        ));
    } else {
        c = c.child(list);
    }
    if scan.truncated {
        c = c.child(
            text(format!("Showing the first {} files.", files::MAX_FILES))
                .font(theme::ui(11.0, 400.0))
                .color(p.tertiary)
                .px(18.0)
                .py(4.0),
        );
    }
    c
}

fn recents(s: &App, p: &Palette, k: &rune_kit::Kit) -> El {
    let recents = &s.prefs.recents;
    if recents.is_empty() {
        return empty("Documents and folders you open show up here.", p);
    }
    let mut c = col().w_full().px(8.0).role("list").label("Recents").focus_group();
    for (i, path) in recents.iter().enumerate() {
        let dir = path.is_dir();
        let label = files::display_name(path);
        let detail = files::display_dir(path);
        let path = path.clone();
        c = c.child(
            col()
                .key(format!("recent-{i}"))
                .w_full()
                .px(10.0)
                .py(5.0)
                .radius(6.0)
                .hover(p.hover)
                .role("button")
                .label(label.clone())
                .help(path.display().to_string())
                .focusable(true)
                .focus_ring(2.0, -2.0, p.accent.alpha(0.6))
                .child(
                    row()
                        .gap(6.0)
                        .center_y()
                        .child(
                            icon(if dir { &icons::FOLDER } else { &icons::DOC }, 13.0)
                                .color(p.tertiary),
                        )
                        .child(
                            text(label)
                                .font(theme::ui(12.5, 500.0))
                                .color(p.text)
                                .truncate()
                                .grow(1.0)
                                .min_w(0.0),
                        ),
                )
                .child(
                    text(detail).font(theme::ui(11.0, 400.0)).color(p.tertiary).truncate().pl(19.0),
                )
                .on_secondary_press({
                    let path = path.clone();
                    move |s: &mut App, press, tx: &mut Tx| {
                        s.file_menu(path.clone(), true, press, tx)
                    }
                })
                .on_press_tx(move |s: &mut App, tx: &mut Tx| {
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
