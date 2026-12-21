//! A window's state: its tabs (each with a folder, one or two panes and their history), the
//! sidebar, find, Quick Open and the sheets, and every command the menus and keys run.

use crate::doc::{self, Block, Doc};
use crate::files::{self, ErrorKind, LinkTarget, Scan};
use crate::media::Media;
use crate::prefs::{self, Appearance, Prefs, ReadingWidth, SidebarMode};
use crate::reader::{self, Match};
use crate::sidebar::FilesTree;
use crate::watch::Watcher;
use crate::windows;
use rune::{TextEdit, Tx};
use rune_kit::shell::TabDragState;
use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

/// Everything a menu item, a key or another window can ask a window to do.
// Some of these are only sent by the Mac's menu bar and web views.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    Open(Vec<PathBuf>),
    OpenDialog,
    OpenFolderDialog,
    OpenRecent(usize),
    ClearRecents,
    NewWindow,
    NewTab,
    CloseTab,
    CloseWindow,
    /// Leave the app (Ctrl+Q on Linux; the Mac's menu bar has its own Quit).
    Quit,
    Reload,
    ShowInFinder,
    OpenInEditor,
    CopyPath,
    Find,
    /// Search the folder's documents, in the sidebar.
    FindInFolder,
    FindNext,
    FindPrevious,
    UseSelectionForFind,
    ToggleSidebar,
    Sidebar(SidebarMode),
    ToggleCompanion,
    ToggleSplit,
    ActualSize,
    ZoomIn,
    ZoomOut,
    ReadingWidth(ReadingWidth),
    ToggleAppearance,
    FullScreen,
    Back,
    Forward,
    PreviousHeading,
    NextHeading,
    QuickOpen,
    NextTab,
    PreviousTab,
    SelectTab(usize),
    Settings,
    Shortcuts,
    JumpToSelection,
    Print,
    ExportPdf,
    PageSetup,
    Share,
    StartSpeaking,
    StopSpeaking,
    /// A link clicked in an HTML page: (pane, URL, ⌘ held).
    OpenUrl(u64, String, bool),
}

impl Cmd {
    /// Whether it still runs while Quick Open, a sheet or an opened picture covers the window.
    /// The rest act on the document behind it, out of the reader's sight.
    fn reaches_past_a_layer(&self) -> bool {
        matches!(
            self,
            Cmd::Open(_)
                | Cmd::OpenUrl(..)
                | Cmd::QuickOpen
                | Cmd::CloseTab
                | Cmd::CloseWindow
                | Cmd::NewWindow
                | Cmd::Quit
                | Cmd::Settings
                | Cmd::Shortcuts
        )
    }

    /// Whether holding its shortcut runs it again and again: moving does, a toggle or a close
    /// happens once a press.
    pub fn repeats(&self) -> bool {
        matches!(
            self,
            Cmd::NextTab
                | Cmd::PreviousTab
                | Cmd::NextHeading
                | Cmd::PreviousHeading
                | Cmd::FindNext
                | Cmd::FindPrevious
                | Cmd::ZoomIn
                | Cmd::ZoomOut
                | Cmd::Back
                | Cmd::Forward
        )
    }
}

/// Where a pane is reading.
#[derive(Clone, Debug, PartialEq)]
pub struct Location {
    pub path: PathBuf,
    pub row: usize,
}

pub struct LoadedDoc {
    pub path: PathBuf,
    pub doc: Arc<Doc>,
    /// Gaps above each row, in units of the body size.
    pub gaps: Vec<f64>,
    /// An HTML file, shown by WebKit as the page itself.
    pub html: bool,
    pub error: Option<ErrorKind>,
    /// Bumped on every reload, so rows rebuild.
    pub version: u64,
    pub modified: Option<SystemTime>,
    /// The `<details>` the reader opened or closed, by id: the rest are as the document has them.
    pub toggled: HashSet<usize>,
    /// Each row's texts as find searches them, made once the find bar first opens on it.
    pub find_texts: Arc<std::sync::OnceLock<Vec<Vec<String>>>>,
}

impl LoadedDoc {
    pub fn load(path: &Path, version: u64) -> LoadedDoc {
        let started = std::time::Instant::now();
        let path = files::normalize(path);
        let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        let html = files::is_html(&path);
        let (doc, error) = match files::read_document(&path) {
            Ok(text) => (doc::parse(&text, &path), None),
            Err(e) => (Doc::default(), Some(e)),
        };
        // The Mac shows the page itself in a web view. Elsewhere there's no WebKit to lean on,
        // so the page is read as a document: converted to markdown and drawn like any other.
        let html = html && crate::platform::MAC;
        let gaps = doc::gaps(&doc.blocks);
        crate::perf::note(&format!("parse {}", files::display_name(&path)), started);
        LoadedDoc {
            path,
            doc: Arc::new(doc),
            gaps,
            html,
            error,
            version,
            modified,
            toggled: HashSet::new(),
            find_texts: Default::default(),
        }
    }

    pub fn title(&self) -> String {
        self.doc.title.clone().unwrap_or_else(|| files::display_name(&self.path))
    }

    /// This document read again in place of `old`, with the `<details>` the reader opened or
    /// closed there kept while it has as many: they're known only by their place.
    pub fn keeping(self, old: Option<LoadedDoc>) -> LoadedDoc {
        match old {
            Some(old) if old.doc.details == self.doc.details => {
                LoadedDoc { toggled: old.toggled, ..self }
            }
            _ => self,
        }
    }
}

pub struct Pane {
    pub id: u64,
    pub doc: Option<LoadedDoc>,
    pub back: Vec<Location>,
    pub forward: Vec<Location>,
    /// The rows on screen, from the virtual list.
    pub visible: Range<usize>,
    /// An anchor to scroll to once the document has rendered.
    pub pending_anchor: Option<String>,
    /// A row to scroll to once the document has rendered (Back and Forward).
    pub pending_row: Option<usize>,
}

impl Pane {
    fn new(id: u64) -> Pane {
        Pane {
            id,
            doc: None,
            back: Vec::new(),
            forward: Vec::new(),
            visible: 0..0,
            pending_anchor: None,
            pending_row: None,
        }
    }

    pub fn path(&self) -> Option<&Path> {
        self.doc.as_ref().map(|d| d.path.as_path())
    }

    /// The heading the reader is in: the last one at or above the top visible row.
    pub fn current_heading(&self) -> Option<usize> {
        let doc = self.doc.as_ref()?;
        let top = self.visible.start;
        let heads = &doc.doc.headings;
        let i = heads.partition_point(|h| h.row <= top);
        if i == 0 { (!heads.is_empty()).then_some(0) } else { Some(i - 1) }
    }
}

pub struct Tab {
    pub id: u64,
    pub panes: Vec<Pane>,
    /// The pane that has the keyboard (0, or 1 in a split).
    pub focus: usize,
    pub folder: Option<PathBuf>,
    pub scan: Option<Scan>,
    pub files: FilesTree,
    /// How much of the width the first pane of a split takes.
    pub split: f32,
}

impl Tab {
    /// The index of the pane with the keyboard.
    fn focused(&self) -> usize {
        self.focus.min(self.panes.len() - 1)
    }
    pub fn pane(&self) -> &Pane {
        &self.panes[self.focused()]
    }
    pub fn pane_mut(&mut self) -> &mut Pane {
        let i = self.focused();
        &mut self.panes[i]
    }
    pub fn title(&self) -> String {
        match self.pane().doc.as_ref() {
            Some(d) => files::display_name(&d.path),
            None => "New Tab".into(),
        }
    }
}

pub struct FindState {
    pub query: TextEdit,
    pub pane: u64,
    pub matches: Vec<Match>,
    pub current: Option<usize>,
    /// For an HTML page, whether WebKit found the text (it gives no count).
    pub web_found: Option<bool>,
}

pub struct QuickOpen {
    pub query: TextEdit,
    pub selected: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sheet {
    Settings,
    Shortcuts,
}

pub struct Toast {
    pub text: String,
    /// Seconds it has left to show, from when `until` was last unset.
    left: f64,
    /// When it goes; unset until `poll` starts it, and while the window is behind another.
    until: Option<f64>,
    announced: bool,
}

/// How long a toast shows, and one that says something went wrong.
const TOAST: f64 = 4.0;
const TOAST_PROBLEM: f64 = 6.0;

/// A changed document, waiting for its save to finish before it's read again.
struct Reload {
    path: PathBuf,
    due: f64,
    /// When the first of a run of changes came: a file written without pause still reloads.
    since: f64,
    /// It was missing or empty at `due`, and gets one more look before it's shown that way.
    doubted: bool,
}

/// The wait after a document's last change, and the longest a run of changes puts it off.
const RELOAD_WAIT: f64 = 0.1;
const RELOAD_WAIT_MAX: f64 = 1.0;
/// The wait before believing that a document with text in it is now empty or gone.
const RELOAD_DOUBT: f64 = 0.3;

pub struct App {
    /// This window's key in `windows`.
    pub key: String,
    /// A Settings or Keyboard Shortcuts window rather than a document window.
    pub panel: Option<Sheet>,
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub tab_drag: TabDragState,
    pub prefs: Prefs,
    prefs_revision: u64,
    pub media: Media,
    /// Bumped when an image or formula lands, so rows that show it rebuild.
    pub media_revision: u64,
    pub files_filter: TextEdit,
    pub folder_search: crate::folder_search::FolderSearch,
    pub find: Option<FindState>,
    pub find_revision: u64,
    /// The row find searches from: where the reader was as it opened, or the match last stepped
    /// to. Typing scrolls to matches, so the view's own place drifts.
    find_origin: usize,
    /// Find opened with the last search, and its current match hasn't been scrolled to.
    find_unvisited: bool,
    /// What find last searched for, and the match it was on, by pane and document version.
    last_find: String,
    last_match: Option<(u64, u64, usize)>,
    /// Scroll to find's current match once the document's rows are laid out.
    pub reveal_find: bool,
    /// A folder-search hit in an HTML page, for its pane's web view to select once it exists.
    pub web_reveal: Option<crate::webview::Reveal>,
    /// The tab last scrolled into the tab strip's view.
    shown_tab: Option<u64>,
    pub quick_open: Option<QuickOpen>,
    pub sheet: Option<Sheet>,
    pub toast: Option<Toast>,
    /// The picture open large, and how far it's zoomed and panned.
    pub zoomed: Option<crate::zoom::Zoomed>,
    /// The picture ← or → went to, while it loads.
    pub zoom_next: Option<crate::zoom::Zoomed>,
    pub picture_zoom: rune_kit::ImageZoom,
    pub companion: crate::companion::Companion,
    pub watcher: Watcher,
    pub copied_code: Option<(usize, f64)>,
    pub waker: Option<rune::Waker>,
    /// Where each HTML pane is drawn, and in which appearance.
    pub web_rects: std::collections::HashMap<u64, ([f32; 4], bool)>,
    /// The `say` process reading the document aloud.
    speech: Option<std::process::Child>,
    /// The pane whose whole document ⌘A selected, until the selection changes.
    pub select_all: Option<u64>,
    select_all_rows: Range<usize>,
    pub clock: f64,
    pub focused: bool,
    /// The window's width when it was last drawn, for what has to give way in a narrow one.
    pub window_width: std::cell::Cell<f32>,
    next_id: u64,
    reloads: Vec<Reload>,
    watch_dirty: bool,
    assets_dirty: bool,
    /// The theme assets were last requested for.
    assets_palette: Option<u32>,
    theme_revision: u64,
    assets_font: f32,
    started: bool,
    frame_saved: bool,
    submenus_dirty: bool,
    actions_done: usize,
    menu_recents: Vec<PathBuf>,
    saved_session: Vec<PathBuf>,
}

thread_local! {
    /// The appearance the last view was drawn in, so `poll` can make formulas to match.
    pub static DRAWN_DARK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The narrowest the document's card gets before the sidebar gives way to the companion.
const SQUEEZED_CARD: f32 = 280.0;

impl App {
    pub fn new(key: String, paths: Vec<PathBuf>) -> App {
        let prefs = prefs::get();
        let mut app = App {
            key,
            panel: None,
            tabs: Vec::new(),
            active: 0,
            tab_drag: TabDragState::new(),
            prefs_revision: prefs::revision(),
            prefs,
            media: Media::default(),
            media_revision: 0,
            files_filter: TextEdit::new(""),
            folder_search: Default::default(),
            find: None,
            find_revision: 0,
            find_origin: 0,
            find_unvisited: false,
            last_find: String::new(),
            last_match: None,
            reveal_find: false,
            web_reveal: None,
            shown_tab: None,
            quick_open: None,
            sheet: None,
            toast: None,
            zoomed: None,
            zoom_next: None,
            picture_zoom: rune_kit::ImageZoom::new(),
            companion: Default::default(),
            watcher: Watcher::default(),
            copied_code: None,
            waker: None,
            web_rects: Default::default(),
            speech: None,
            select_all: None,
            select_all_rows: 0..0,
            clock: 0.0,
            focused: false,
            window_width: std::cell::Cell::new(f32::INFINITY),
            next_id: 1,
            reloads: Vec::new(),
            watch_dirty: true,
            assets_dirty: true,
            assets_palette: None,
            theme_revision: 0,
            assets_font: 0.0,
            started: false,
            frame_saved: false,
            submenus_dirty: true,
            actions_done: 0,
            menu_recents: Vec::new(),
            saved_session: Vec::new(),
        };
        app.add_tab();
        for path in paths {
            app.open_or_select(&path);
        }
        app
    }

    fn id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// The index of the tab in front.
    fn front(&self) -> usize {
        self.active.min(self.tabs.len() - 1)
    }
    pub fn tab(&self) -> &Tab {
        &self.tabs[self.front()]
    }
    pub fn tab_mut(&mut self) -> &mut Tab {
        let i = self.front();
        &mut self.tabs[i]
    }

    pub fn pane(&self, id: u64) -> Option<&Pane> {
        self.tabs.iter().flat_map(|t| t.panes.iter()).find(|p| p.id == id)
    }
    fn pane_mut(&mut self, id: u64) -> Option<&mut Pane> {
        self.tabs.iter_mut().flat_map(|t| t.panes.iter_mut()).find(|p| p.id == id)
    }

    pub fn dark(&self) -> bool {
        DRAWN_DARK.with(|d| d.get())
    }

    /// The palette the window draws in: the setting's, as `ui::view` picks it.
    pub fn palette(&self) -> crate::theme::Palette {
        crate::theme::current(self.prefs.appearance, self.dark())
    }

    /// Whether the sidebar is drawn. In a window too narrow for both it gives way to the
    /// companion, so the document stays readable; the setting is left alone, and the sidebar
    /// comes back with the room.
    pub fn sidebar_shown(&self) -> bool {
        let needed = self.prefs.sidebar_width + crate::companion::MIN_WIDTH + SQUEEZED_CARD;
        self.prefs.sidebar_open && !(self.companion.open && self.window_width.get() < needed)
    }

    /// The widest the sidebar may be: its own limit, or what leaves the document its room
    /// beside the companion at its narrowest (the companion gives way first).
    pub fn sidebar_max_width(&self) -> f32 {
        let (min, max) = prefs::SIDEBAR_WIDTHS;
        let companion = if self.companion.open { crate::companion::MIN_WIDTH } else { 0.0 };
        (self.window_width.get() - companion - crate::companion::MIN_CARD).clamp(min, max)
    }

    /// The width the sidebar draws at: the setting's, or less in a narrow window.
    pub fn sidebar_width(&self) -> f32 {
        self.prefs.sidebar_width.min(self.sidebar_max_width())
    }

    /// Closes the companion if the sidebar, just asked for, is hidden to make room for it.
    fn make_room_for_sidebar(&mut self) -> bool {
        let hidden = self.prefs.sidebar_open && !self.sidebar_shown();
        if hidden {
            self.companion.hide();
        }
        hidden
    }

    // MARK: Setup and polling

    pub fn setup(&mut self, waker: rune::Waker) {
        windows::register(&self.key, waker.clone());
        self.waker = Some(waker.clone());
        self.media.setup(waker.clone());
        self.watcher.setup(waker.clone());
        self.companion.setup(waker);
    }

    pub fn poll(&mut self, now: f64, tx: &mut Tx) -> bool {
        self.clock = now;
        let mut changed = false;
        if !self.started {
            self.started = true;
            tx.set_title(self.window_title());
            crate::platform::set_appearance(self.prefs.appearance);
        }
        if self.key == windows::MAIN && self.submenus_dirty && !rune::is_headless() {
            // Rune makes its menus as the first window starts; the submenus go in after.
            if crate::platform::install_submenus() {
                self.submenus_dirty = false;
                crate::platform::refresh_submenus(&self.prefs.recents, self.prefs.reading_width);
            }
        }
        // MDOW_ACTIONS, one step a second after launch.
        if self.key == windows::MAIN && !rune::is_headless() {
            let steps = crate::actions::steps();
            if self.actions_done < steps.len() {
                if now > 1.0 + self.actions_done as f64 {
                    let (step, arg) = steps[self.actions_done].clone();
                    self.actions_done += 1;
                    crate::actions::run(self, &step, &arg, tx);
                    changed = true;
                }
                tx.wake_after(std::time::Duration::from_millis(250));
            }
        }
        if !self.frame_saved && !rune::is_headless() {
            self.frame_saved = rune_mac::remember_frame(&self.key);
        }
        for cmd in windows::take(&self.key) {
            self.run(cmd, tx);
            changed = true;
        }
        if prefs::revision() != self.prefs_revision {
            self.prefs_revision = prefs::revision();
            let recents_before = std::mem::take(&mut self.menu_recents);
            let appearance = self.prefs.appearance;
            self.prefs = prefs::get();
            if self.prefs.appearance != appearance {
                tx.color_motion(rune::Spring::NONE);
            }
            self.companion.follow_default(self.panel.is_some());
            if self.key == windows::MAIN
                && let Some(newest) = self.prefs.recents.first()
                && recents_before.first() != Some(newest)
            {
                crate::platform::note_recent(newest);
            }
            self.submenus_dirty = true;
            self.menu_recents = self.prefs.recents.clone();
            crate::platform::set_appearance(self.prefs.appearance);
            self.refresh_find();
            changed = true;
        }
        if self.prefs.font_size() != self.assets_font {
            self.assets_font = self.prefs.font_size();
            self.assets_dirty = true;
        }
        if self.media.poll() {
            self.media_revision += 1;
            changed = true;
        }
        // A theme change (the setting, the system's, or `omarchy theme set`) redraws the window
        // and the diagrams and formulas in it.
        if crate::omarchy::revision() != self.theme_revision {
            self.theme_revision = crate::omarchy::revision();
            tx.color_motion(rune::Spring::NONE);
            changed = true;
        }
        let palette = self.palette().id;
        if self.assets_palette != Some(palette) {
            self.assets_palette = Some(palette);
            self.assets_dirty = true;
        }
        if self.assets_dirty {
            self.assets_dirty = false;
            self.request_assets();
        }
        let changes = self.watcher.changes();
        if !changes.is_empty() && self.handle_changes(&changes, tx) {
            changed = true;
        }
        if !self.reloads.is_empty() && self.reload_changed(tx) {
            changed = true;
        }
        if self.watch_dirty {
            self.watch_dirty = false;
            self.update_watches();
        }
        if let Some((_, at)) = self.copied_code
            && now - at > 1.5
        {
            self.copied_code = None;
            changed = true;
        }
        if self.poll_toast(tx) {
            changed = true;
        }
        self.scroll_pending(tx);
        if self.sync_derived(tx) {
            changed = true;
        }
        // The main window's tabs come back at the next launch.
        if self.key == windows::MAIN && !rune::is_headless() {
            let open = self.tabs.iter().filter_map(|t| t.pane().path());
            if !open.eq(self.saved_session.iter().map(PathBuf::as_path)) {
                self.saved_session = self.session();
                let session = self.saved_session.clone();
                prefs::update(|p| p.session = vec![session]);
            }
        }
        if let Some(f) = self.find.as_mut()
            && let Some(found) = crate::webview::found(&self.key, f.pane)
        {
            f.web_found = Some(found);
            changed = true;
        }
        if let Some(child) = self.speech.as_mut()
            && child.try_wait().ok().flatten().is_some()
        {
            self.speech = None;
        }
        if self.companion.poll(tx) {
            changed = true;
        }
        if self.picture_zoom.gliding() && self.picture_zoom.poll(now, tx) {
            changed = true;
        }
        changed
    }

    /// Says a new toast to screen readers and takes it away when its time is up. The time only
    /// runs while the window has focus, so it isn't missed behind another one.
    fn poll_toast(&mut self, tx: &mut Tx) -> bool {
        let (now, focused) = (self.clock, self.focused);
        let Some(t) = self.toast.as_mut() else { return false };
        if !t.announced {
            t.announced = true;
            tx.announce(t.text.clone(), rune::LiveRegion::Polite);
        }
        if !focused {
            if let Some(until) = t.until.take() {
                t.left = (until - now).max(0.0);
            }
            return false;
        }
        let until = *t.until.get_or_insert(now + t.left);
        if now < until {
            tx.wake_at(until);
            return false;
        }
        self.toast = None;
        // No input caused this, and Rune would cut it.
        tx.animated();
        true
    }

    /// Scrolls waiting for a document's rows to be laid out: to an anchor, to a row (Back and
    /// Forward), and to find's match in a document folder search opened.
    fn scroll_pending(&mut self, tx: &mut Tx) {
        let pending: Vec<(u64, Option<String>, Option<usize>)> = self
            .tabs
            .iter()
            .flat_map(|t| t.panes.iter())
            .filter(|p| p.pending_anchor.is_some() || p.pending_row.is_some())
            .map(|p| (p.id, p.pending_anchor.clone(), p.pending_row))
            .collect();
        for (pane, anchor, row) in pending {
            if let Some(p) = self.pane_mut(pane) {
                p.pending_anchor = None;
                p.pending_row = None;
            }
            if let Some(anchor) = anchor {
                self.scroll_to_anchor(pane, &anchor, tx);
            }
            if let Some(row) = row {
                self.scroll_to_row(pane, row, tx);
            }
        }
        if self.reveal_find {
            self.reveal_find = false;
            self.reveal_match(tx);
        }
    }

    /// Brings what follows the tabs and their documents up to date with them. Checking each
    /// frame costs a few comparisons, and catches every place the tabs and documents change.
    fn sync_derived(&mut self, tx: &mut Tx) -> bool {
        let mut changed = false;
        // A tab that opens or comes forward scrolls into the tab strip's view.
        let front = self.front();
        let id = self.tabs[front].id;
        if self.shown_tab != Some(id) {
            self.shown_tab = Some(id);
            tx.scroll_into_view_in("tabs-scroll", format!("t-{id}"));
        }
        // Find closes as the pane it searches does, or another tab comes in front.
        if self.find.as_ref().is_some_and(|f| self.tab().panes.iter().all(|p| p.id != f.pane)) {
            self.close_find();
            changed = true;
        }
        // The Files tree in front follows the filter and the document; the others catch up as
        // they come forward.
        let tab = &mut self.tabs[front];
        let doc = tab.panes[tab.focused()].path();
        if let Some(folder) = &tab.folder
            && tab.files.sync(folder, &self.files_filter.text, doc)
        {
            changed = true;
        }
        let tab = &self.tabs[front];
        let paths = || {
            let mut paths = Vec::new();
            if let Some(scan) = &tab.scan {
                files::flatten_files(&scan.tree, &mut paths);
            }
            paths
        };
        if self.folder_search.poll(tab.folder.as_deref(), paths, self.waker.clone()) {
            changed = true;
        }
        self.sync_web_views();
        // Rows scrolled into view after ⌘A are selected too.
        if let Some(id) = self.select_all
            && let Some(p) = self.pane(id)
            && p.visible != self.select_all_rows
        {
            self.select_all_rows = p.visible.clone();
            tx.select_all_text(reader::rows_key(id));
        }
        if self.sync_zoom(tx) {
            changed = true;
        }
        changed
    }

    fn request_assets(&mut self) {
        use reader::blocks::Wanted;
        let (p, st) = (self.palette(), self.read_style());
        let mut wanted = Vec::new();
        for tab in &self.tabs {
            for pane in &tab.panes {
                if let Some(d) = &pane.doc {
                    for b in &d.doc.blocks[near(&pane.visible, d.doc.blocks.len())] {
                        reader::blocks::wanted(b, &st, &mut wanted);
                    }
                }
            }
        }
        for w in &wanted {
            match w {
                Wanted::Image(src) => self.media.request_image(src),
                Wanted::Math(tex, size) => self.media.request_math(tex, &p, *size),
                Wanted::InlineMath(tex, size) => self.media.request_inline_math(tex, &p, *size),
            }
        }
        self.media.retain(&wanted.iter().map(|w| w.key(p.id)).collect());
    }

    fn update_watches(&mut self) {
        let mut files = HashSet::new();
        let mut folders = HashSet::new();
        let mut dirs = HashSet::new();
        for tab in &self.tabs {
            for pane in &tab.panes {
                if let Some(p) = pane.path() {
                    files.insert(p.to_path_buf());
                }
            }
            // FSEvents watches a whole tree at once. inotify needs a watch per folder, and a
            // recursive one would walk all of it, hidden and ignored folders too (all of a home
            // folder, on the main thread): so only the folders the scan read.
            if crate::platform::MAC {
                folders.extend(tab.folder.clone());
            } else if let Some(scan) = &tab.scan {
                dirs.extend(scan.dirs.iter().cloned());
            }
        }
        self.watcher.set(files, folders, dirs);
    }

    pub(crate) fn handle_changes(&mut self, changes: &[PathBuf], tx: &mut Tx) -> bool {
        let mut changed = false;
        let reload = self.prefs.reload_on_change;
        // FSEvents reports resolved paths (/private/tmp, not /tmp), so compare those.
        let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let changes: Vec<PathBuf> = changes.iter().map(|c| real(c)).collect();
        let mut rescans = Vec::new();
        let front = self.front();
        for (ti, tab) in self.tabs.iter().enumerate() {
            let (Some(folder), Some(scan)) = (tab.folder.as_deref(), tab.scan.as_ref()) else {
                continue;
            };
            let real_folder = real(folder);
            // The scan lists paths under the folder as it was opened.
            let paths: Vec<PathBuf> = changes
                .iter()
                .filter_map(|c| c.strip_prefix(&real_folder).ok())
                .map(|rel| folder.join(rel))
                .collect();
            if paths.iter().any(|p| scan.changed_by(folder, p)) {
                rescans.push(ti);
            } else if ti == front && paths.iter().any(|p| scan.lists_document(p)) {
                // An edit leaves the listing as it was, but not what search finds.
                self.folder_search.rescan();
            }
        }
        for ti in rescans {
            self.rescan_tab(ti);
            changed = true;
        }
        if !reload {
            return changed;
        }
        let open: HashSet<PathBuf> = self
            .tabs
            .iter()
            .flat_map(|t| t.panes.iter())
            .filter_map(Pane::path)
            .filter(|path| changes.contains(&real(path)))
            .map(Path::to_path_buf)
            .collect();
        for path in open {
            let now = self.clock;
            let i = self.reloads.iter().position(|r| r.path == path).unwrap_or_else(|| {
                self.reloads.push(Reload { path, due: now, since: now, doubted: false });
                self.reloads.len() - 1
            });
            let r = &mut self.reloads[i];
            r.due = (now + RELOAD_WAIT).min((r.since + RELOAD_WAIT_MAX).max(now));
            r.doubted = false;
            tx.wake_at(r.due);
        }
        if changed {
            self.refresh_find();
            tx.set_title(self.window_title());
        }
        changed
    }

    /// Reads the documents whose changes have settled again. One that had text and is now empty
    /// or missing is likely mid-save, so it stays as it was until a second look agrees: showing
    /// it empty would lose the reader's place.
    fn reload_changed(&mut self, tx: &mut Tx) -> bool {
        let now = self.clock;
        let mut changed = false;
        for mut r in std::mem::take(&mut self.reloads) {
            if now < r.due {
                tx.wake_at(r.due);
                self.reloads.push(r);
                continue;
            }
            let modified = std::fs::metadata(&r.path).and_then(|m| m.modified()).ok();
            let stale: Vec<u64> = self
                .tabs
                .iter()
                .flat_map(|t| t.panes.iter())
                .filter(|p| {
                    p.doc.as_ref().is_some_and(|d| {
                        d.path == r.path && (modified.is_none() || d.modified != modified)
                    })
                })
                .map(|p| p.id)
                .collect();
            if stale.is_empty() {
                continue;
            }
            let had_text = stale.iter().any(|id| {
                self.pane(*id)
                    .and_then(|p| p.doc.as_ref())
                    .is_some_and(|d| d.error.is_none() && !d.doc.blocks.is_empty())
            });
            if had_text
                && !r.doubted
                && files::read_document(&r.path).map_or(true, |text| text.is_empty())
            {
                r.doubted = true;
                r.due = now + RELOAD_DOUBT;
                tx.wake_at(r.due);
                self.reloads.push(r);
                continue;
            }
            for id in stale {
                let version = self.id();
                if let Some(p) = self.pane_mut(id) {
                    // Keeps the reader's place: rows keep their keys, so the virtual list holds
                    // the row at the top of the view while the content under it changes. Open
                    // details stay open.
                    p.doc = Some(LoadedDoc::load(&r.path, version).keeping(p.doc.take()));
                }
            }
            self.assets_dirty = true;
            changed = true;
        }
        if changed {
            // Left open with nothing to draw, it would go on covering the window.
            if self.zoomed.is_some_and(|z| !crate::zoom::shows(self, z)) {
                self.zoomed = None;
            }
            self.refresh_find();
            tx.set_title(self.window_title());
        }
        changed
    }

    /// Scans tab `ti`'s folder again, keeping the Files tree's open folders, and searches it
    /// again.
    fn rescan_tab(&mut self, ti: usize) {
        let tab = &mut self.tabs[ti];
        if let Some(folder) = &tab.folder {
            let scan = files::scan_folder(folder);
            tab.files.rescan(&scan.tree);
            tab.scan = Some(scan);
        }
        self.folder_search.rescan();
        // New folders in it need watching.
        self.watch_dirty = true;
    }

    // MARK: Opening

    pub fn add_tab(&mut self) -> usize {
        let id = self.id();
        let pane = self.id();
        // A new tab shows the same folder, kept current by the watcher: no need to read it again.
        let (folder, scan) = match self.tabs.get(self.active) {
            Some(t) => (t.folder.clone(), t.scan.clone()),
            None => (None, None),
        };
        let files = scan.as_ref().map(|s| FilesTree::new(&s.tree)).unwrap_or_default();
        self.tabs.push(Tab {
            id,
            panes: vec![Pane::new(pane)],
            focus: 0,
            folder,
            scan,
            files,
            split: 0.5,
        });
        self.active = self.tabs.len() - 1;
        self.active
    }

    /// Shows document `path` in pane `pane`, keeping its history, or with `new_tab` (⌘ held) in
    /// a new tab, or the tab in front while it's empty; scrolled to `anchor`.
    pub fn open_document(
        &mut self,
        pane: u64,
        path: &Path,
        anchor: Option<String>,
        new_tab: bool,
        tx: &mut Tx,
    ) {
        let pane = if new_tab {
            self.active = self.tab_for_new_document(true);
            self.tab().pane().id
        } else {
            pane
        };
        self.navigate(pane, path, anchor, true);
        tx.set_title(self.window_title());
    }

    /// [`App::open_document`] in the pane in front.
    pub fn open_in_front(&mut self, path: &Path, new_tab: bool, tx: &mut Tx) {
        let pane = self.tab().pane().id;
        self.open_document(pane, path, None, new_tab, tx);
    }

    /// The tab a newly opened document goes in: an empty current tab, else (with "open in
    /// tabs") a new one, else the current one. An already open document is selected instead.
    fn tab_for_new_document(&mut self, force_new: bool) -> usize {
        if self.tab().pane().doc.is_none() {
            return self.active;
        }
        if force_new || self.prefs.open_in_tabs { self.add_tab() } else { self.active }
    }

    pub fn open_paths(&mut self, paths: &[PathBuf], tx: &mut Tx) {
        for p in paths {
            self.open_or_select(p);
        }
        tx.set_title(self.window_title());
    }

    /// Opens `path`, or brings it forward if this window shows it already (opening a folder
    /// shows its README, which may be the next path).
    fn open_or_select(&mut self, path: &Path) {
        let path = files::normalize(path);
        if let Some(ti) = self
            .tabs
            .iter()
            .position(|t| t.panes.iter().any(|pane| pane.path() == Some(path.as_path())))
        {
            self.active = ti;
            return;
        }
        if path.is_dir() {
            self.set_folder(&path);
            return;
        }
        self.active = self.tab_for_new_document(false);
        let id = self.tab().pane().id;
        self.navigate(id, &path, None, true);
    }

    pub fn set_folder(&mut self, folder: &Path) {
        let folder = files::normalize(folder);
        let scan = files::scan_folder(&folder);
        let first = first_document(&scan.tree, &folder);
        let tab = self.tab_mut();
        tab.folder = Some(folder.clone());
        tab.files = FilesTree::new(&scan.tree);
        tab.scan = Some(scan);
        self.prefs = prefs::update(|p| {
            p.note_recent(&folder);
            p.sidebar_open = true;
            p.sidebar_mode = SidebarMode::Files;
        });
        if self.tab().pane().doc.is_none()
            && let Some(first) = first
        {
            let id = self.tab().pane().id;
            self.navigate(id, &first, None, true);
        }
        self.watch_dirty = true;
    }

    /// Shows `path` in pane `id`, keeping history.
    pub fn navigate(&mut self, id: u64, path: &Path, anchor: Option<String>, record: bool) {
        crate::perf::mark(format!("open {}", files::display_name(path)));
        let path = files::normalize(path);
        let version = self.id();
        let Some(pane) = self.pane_mut(id) else { return };
        if pane.path() == Some(path.as_path()) {
            if let Some(a) = anchor {
                pane.pending_anchor = Some(a);
            }
            return;
        }
        if record && let Some(d) = &pane.doc {
            pane.back.push(Location { path: d.path.clone(), row: pane.visible.start });
            pane.forward.clear();
        }
        let loaded = LoadedDoc::load(&path, version);
        let ok = loaded.error.is_none();
        pane.doc = Some(loaded);
        pane.visible = 0..0;
        pane.pending_anchor = anchor;
        self.find_origin = 0;
        if ok {
            self.prefs = prefs::update(|p| p.note_recent(&path));
        }
        self.assets_dirty = true;
        self.watch_dirty = true;
        self.refresh_find();
    }

    pub fn open_link(&mut self, pane: u64, href: &str, tx: &mut Tx) {
        let Some(path) = self.pane(pane).and_then(|p| p.path().map(Path::to_path_buf)) else {
            return;
        };
        if let Some(label) = href.strip_prefix("#fnref-") {
            let row = self
                .pane(pane)
                .and_then(|p| p.doc.as_ref())
                .and_then(|d| d.doc.blocks.iter().position(|b| block_refers(b, label)));
            if let Some(row) = row {
                self.scroll_to_row(pane, row, tx);
            }
            return;
        }
        if let Some(label) = href.strip_prefix("#fn-") {
            tx.scroll_into_view(format!("fn-{pane}-{label}"));
            return;
        }
        match files::resolve_link(href, &path) {
            LinkTarget::Anchor(anchor) => self.scroll_to_anchor(pane, &anchor, tx),
            LinkTarget::External(url) => {
                let _ = tx.open_url(&url);
            }
            LinkTarget::Document(target, anchor) => {
                if !target.exists() {
                    self.show_missing(&target);
                    return;
                }
                self.open_document(pane, &target, anchor, tx.mods().cmd, tx);
                let view = reader::scroll_key(self.tab().pane().id);
                tx.scroll_to_instant(view.clone(), 0.0, 0.0);
                // The link went with its document.
                tx.focus(view, false);
            }
            LinkTarget::File(target) => {
                if target.exists() {
                    crate::platform::open_with_default_app(&target);
                } else {
                    self.show_missing(&target);
                }
            }
        }
    }

    pub fn scroll_to_anchor(&mut self, pane: u64, anchor: &str, tx: &mut Tx) {
        let Some(row) = self.pane(pane).and_then(|p| p.doc.as_ref()).and_then(|d| {
            d.doc
                .anchors
                .get(anchor)
                .copied()
                .or_else(|| d.doc.anchors.get(&doc::slugify(anchor)).copied())
        }) else {
            return;
        };
        self.scroll_to_row(pane, row, tx);
    }

    pub fn scroll_to_row(&mut self, pane: u64, row: usize, tx: &mut Tx) {
        let key = reader::row_key(pane, row);
        tx.scroll_into_view(key.clone());
        tx.scroll_key_to(key, 0.0);
    }

    pub fn rows_visible(&mut self, pane: u64, range: Range<usize>) -> bool {
        let Some(p) = self.pane_mut(pane) else { return false };
        let before = p.current_heading();
        p.visible = range;
        let changed = p.current_heading() != before;
        self.request_assets();
        changed
    }

    pub fn show_toast(&mut self, text: String) {
        self.toast = Some(Toast { text, left: TOAST, until: None, announced: false });
    }

    /// The toast for a link to a file that isn't there, up for longer.
    pub fn show_missing(&mut self, path: &Path) {
        self.show_toast(format!("Couldn’t find {}.", files::display_name(path)));
        if let Some(t) = self.toast.as_mut() {
            t.left = TOAST_PROBLEM;
        }
    }

    pub fn window_title(&self) -> String {
        match self.tab().pane().doc.as_ref() {
            Some(d) => d.title(),
            None => "Mdow".into(),
        }
    }

    // MARK: Tabs

    pub fn select_tab(&mut self, i: usize, tx: &mut Tx) {
        if i < self.tabs.len() {
            crate::perf::mark(format!("switch to tab {}", i + 1));
            self.active = i;
            self.close_find();
            tx.set_title(self.window_title());
        }
    }

    pub fn close_tab(&mut self, i: usize, tx: &mut Tx) {
        if i >= self.tabs.len() {
            return;
        }
        if self.tabs.len() == 1 {
            if self.tabs[0].pane().doc.is_none() {
                tx.close_window();
                return;
            }
            // Closing the last tab leaves an empty one, as a browser window would.
            self.tabs.clear();
            self.add_tab();
        } else {
            self.tabs.remove(i);
            if self.active > i || self.active >= self.tabs.len() {
                self.active = self.active.saturating_sub(1);
            }
        }
        self.close_find();
        self.watch_dirty = true;
        tx.set_title(self.window_title());
    }

    // MARK: Find

    /// How documents are set right now (the column width doesn't matter to the sizes of the
    /// pictures and formulas in them).
    pub fn read_style(&self) -> reader::blocks::ReadStyle {
        reader::blocks::ReadStyle {
            size: self.prefs.font_size(),
            body_family: self.prefs.body_font.family(),
            code_family: self.prefs.code_font.family(),
            line: self.prefs.line_spacing.multiple(),
            column: 600.0,
        }
    }

    /// Lays pane `id`'s web view over it, below the find bar while that's open.
    pub fn place_web(&self, id: u64) {
        let Some(([x, y, w, h], dark)) = self.web_rects.get(&id).copied() else { return };
        let Some(path) =
            self.pane(id).and_then(|p| p.doc.as_ref()).filter(|d| d.html).map(|d| d.path.clone())
        else {
            return;
        };
        let top = if self.find.as_ref().is_some_and(|f| f.pane == id) { 56.0 } else { 0.0 };
        let rect = [x, y + top, w, (h - top).max(1.0)];
        crate::webview::place(
            &self.key,
            id,
            &path,
            rect,
            dark,
            self.prefs.darken_html,
            self.prefs.zoom,
        );
    }

    /// Shows the web views of the tab in front's HTML panes, hides the rest, and drops those of
    /// panes that are gone.
    fn sync_web_views(&mut self) {
        let front: Vec<u64> = self
            .tab()
            .panes
            .iter()
            .filter(|p| p.doc.as_ref().is_some_and(|d| d.html && d.error.is_none()))
            .map(|p| p.id)
            .collect();
        let alive: Vec<u64> = self
            .tabs
            .iter()
            .flat_map(|t| t.panes.iter())
            .filter(|p| p.doc.as_ref().is_some_and(|d| d.html))
            .map(|p| p.id)
            .collect();
        crate::webview::retain_panes(&self.key, &alive);
        for id in &front {
            self.place_web(*id);
        }
        crate::webview::sync(&self.key, &front, self.covered());
        // A folder-search hit waits for its page's web view; another document in the pane
        // cancels it.
        if let Some(r) = self.web_reveal.take()
            && self
                .pane(r.pane)
                .and_then(|p| p.doc.as_ref())
                .is_some_and(|d| d.html && d.path == r.path)
            && !crate::webview::reveal(&self.key, &r, self.waker.clone())
        {
            self.web_reveal = Some(r);
        }
    }

    /// The document in front as a page for WebKit to print, or None for an HTML page (WebKit
    /// prints the page itself).
    fn print_page(&self) -> Option<PathBuf> {
        let d = self.tab().pane().doc.as_ref()?;
        if d.html {
            return None;
        }
        crate::export::write_temp(&d.doc, &d.path, self.prefs.body_font.family())
    }

    /// ⌘A: select every text of the pane in front's document.
    pub fn select_all(&mut self, tx: &mut Tx) -> bool {
        let pane = self.tab().pane();
        if pane.doc.as_ref().is_none_or(|d| d.error.is_some()) {
            return false;
        }
        let (id, visible) = (pane.id, pane.visible.clone());
        self.select_all = Some(id);
        self.select_all_rows = visible;
        tx.select_all_text(reader::rows_key(id));
        true
    }

    /// ⌘C after ⌘A: the whole document, including rows that aren't on screen.
    pub fn copy_all(&mut self, tx: &mut Tx) -> bool {
        let pane = self.tab().pane();
        let (Some(id), Some(doc)) = (self.select_all, pane.doc.as_ref()) else { return false };
        if id != pane.id {
            return false;
        }
        tx.copy(reader::plain_text(doc));
        true
    }

    /// Closes find, keeping what it searched for: it opens with it again, and Find Next goes on.
    pub fn close_find(&mut self) {
        let Some(f) = self.find.take() else { return };
        let version = self.pane(f.pane).and_then(|p| p.doc.as_ref()).map(|d| d.version);
        self.last_match = version
            .zip(f.current)
            .filter(|_| !self.find_unvisited)
            .map(|(version, current)| (f.pane, version, current));
        self.last_find = f.query.text.clone();
    }

    /// Opens find with the last search in it, on the match it left, else the first from the
    /// reader's place. Nothing scrolls until a step or an edit asks for a match.
    fn open_find(&mut self) {
        let pane = self.tab().pane();
        let (id, version) = (pane.id, pane.doc.as_ref().map(|d| d.version));
        self.find = Some(FindState {
            query: TextEdit::new(&self.last_find),
            pane: id,
            matches: Vec::new(),
            current: None,
            web_found: None,
        });
        self.refresh_find();
        let left = self
            .last_match
            .filter(|(pane, v, _)| *pane == id && Some(*v) == version)
            .map(|(.., current)| current);
        self.find_unvisited = left.is_none();
        let first = self.first_match_from_origin();
        if let Some(f) = self.find.as_mut() {
            f.current = left.filter(|c| *c < f.matches.len()).or(first);
        }
    }

    /// The first match at or below where find started, else the document's first.
    fn first_match_from_origin(&self) -> Option<usize> {
        let f = self.find.as_ref().filter(|f| !f.matches.is_empty())?;
        Some(f.matches.iter().position(|m| m.row >= self.find_origin).unwrap_or(0))
    }

    pub fn refresh_find(&mut self) {
        let Some(f) = self.find.as_ref() else { return };
        let query = f.query.text.clone();
        // The pane it opened in: picking the other half of a split doesn't move it there.
        let Some(pane) = self.pane(f.pane) else { return };
        let matches = pane.doc.as_ref().map(|d| reader::find(d, &query)).unwrap_or_default();
        let Some(find) = self.find.as_mut() else { return };
        find.current = if matches.is_empty() {
            None
        } else {
            Some(find.current.unwrap_or(0).min(matches.len() - 1))
        };
        find.matches = matches;
        self.find_revision += 1;
    }

    /// The pane in front shows an HTML page.
    pub fn front_is_html(&self) -> bool {
        self.tab().pane().doc.as_ref().is_some_and(|d| d.html && d.error.is_none())
    }

    /// Find is searching an HTML page, which WebKit does.
    pub fn finds_in_html(&self) -> bool {
        self.find
            .as_ref()
            .and_then(|f| self.pane(f.pane))
            .and_then(|p| p.doc.as_ref())
            .is_some_and(|d| d.html && d.error.is_none())
    }

    fn find_in_page(&mut self, backwards: bool) {
        let Some(f) = self.find.as_mut() else { return };
        let pane = f.pane;
        let query = f.query.text.clone();
        if query.is_empty() {
            f.web_found = None;
            return;
        }
        crate::webview::find(&self.key, pane, &query, backwards, self.waker.clone());
    }

    /// After typing: the first match at or below where find started.
    pub fn find_changed(&mut self, tx: &mut Tx) {
        if self.finds_in_html() {
            self.find_in_page(false);
            return;
        }
        self.find_unvisited = false;
        self.refresh_find();
        let first = self.first_match_from_origin();
        if let Some(f) = self.find.as_mut() {
            f.current = first;
        }
        self.reveal_match(tx);
    }

    pub fn find_step(&mut self, forward: bool, tx: &mut Tx) {
        if self.finds_in_html() {
            self.find_in_page(!forward);
            return;
        }
        let unvisited = std::mem::take(&mut self.find_unvisited);
        let Some(f) = self.find.as_mut() else { return };
        let n = f.matches.len();
        if n == 0 {
            return;
        }
        f.current = Some(match f.current {
            None => 0,
            Some(c) if forward && unvisited => c,
            Some(c) if forward => (c + 1) % n,
            Some(c) => (c + n - 1) % n,
        });
        if let Some(m) = f.current.and_then(|c| f.matches.get(c)) {
            self.find_origin = m.row;
        }
        self.find_revision += 1;
        self.reveal_match(tx);
    }

    /// Opens or closes the `<details>` numbered `id` in pane `pane`'s document.
    pub fn toggle_details(&mut self, pane: u64, id: usize) {
        let version = self.id();
        let Some(doc) = self.pane_mut(pane).and_then(|p| p.doc.as_mut()) else { return };
        if !doc.toggled.remove(&id) {
            doc.toggled.insert(id);
        }
        doc.version = version;
    }

    fn reveal_match(&mut self, tx: &mut Tx) {
        let Some(f) = self.find.as_ref() else { return };
        let Some(m) = f.current.and_then(|c| f.matches.get(c)).cloned() else { return };
        let pane = f.pane;
        // A match inside closed details opens them.
        let closed: Vec<usize> = self
            .pane(pane)
            .and_then(|p| p.doc.as_ref())
            .and_then(|d| d.doc.blocks.get(m.row).map(|b| (d, b)))
            .map(|(d, b)| {
                reader::blocks::details_around(b, m.text)
                    .into_iter()
                    .filter(|(id, open)| *open == d.toggled.contains(id))
                    .map(|(id, _)| id)
                    .collect()
            })
            .unwrap_or_default();
        for id in closed {
            self.toggle_details(pane, id);
        }
        let key = reader::row_key(pane, m.row);
        tx.scroll_into_view(key);
        tx.scroll_center("find-current");
    }

    // MARK: Headings

    fn heading_step(&mut self, forward: bool, tx: &mut Tx) {
        let pane = self.tab().pane();
        let id = pane.id;
        let Some(doc) = pane.doc.as_ref() else { return };
        let top = pane.visible.start;
        let heads = &doc.doc.headings;
        let target = if forward {
            heads.iter().find(|h| h.row > top).map(|h| h.row)
        } else {
            heads.iter().rev().find(|h| h.row < top).map(|h| h.row)
        };
        if let Some(row) = target {
            self.scroll_to_row(id, row, tx);
        }
    }

    // MARK: History

    fn history(&mut self, forward: bool, tx: &mut Tx) {
        let version = self.id();
        let pane = self.tab_mut().pane_mut();
        let id = pane.id;
        let Some(loc) = (if forward { pane.forward.pop() } else { pane.back.pop() }) else {
            return;
        };
        if let Some(d) = &pane.doc {
            let here = Location { path: d.path.clone(), row: pane.visible.start };
            if forward { pane.back.push(here) } else { pane.forward.push(here) }
        }
        pane.doc = Some(LoadedDoc::load(&loc.path, version));
        pane.visible = 0..0;
        // The new rows aren't laid out yet; `poll` scrolls once they are.
        pane.pending_row = Some(loc.row);
        self.find_origin = loc.row;
        self.assets_dirty = true;
        self.watch_dirty = true;
        self.refresh_find();
        tx.set_title(self.window_title());
        tx.focus(reader::scroll_key(id), false);
    }

    pub fn can_go(&self, forward: bool) -> bool {
        let p = self.tab().pane();
        if forward { !p.forward.is_empty() } else { !p.back.is_empty() }
    }

    /// Moves the document in front by `by` points, as ↑ and ↓ do. Whether there's one to move.
    pub fn scroll_document(&mut self, by: f32, tx: &mut Tx) -> bool {
        let pane = self.tab().pane();
        if pane.doc.as_ref().is_none_or(|d| d.html || d.error.is_some()) {
            return false;
        }
        let view = reader::scroll_key(pane.id);
        let rows = reader::rows_key(pane.id);
        // Reads run in the order they're asked for, after this handler and before its frame.
        let top = std::rc::Rc::new(std::cell::Cell::new(None));
        let found = top.clone();
        tx.read_layout(view.clone(), move |_: &mut App, rect, _| {
            found.set(rect.map(|r| r[1]));
        });
        tx.read_layout(rows, move |_: &mut App, rect, tx| {
            if let (Some(top), Some([_, y, ..])) = (top.get(), rect) {
                tx.scroll_to_y(view, top - y + by);
            }
        });
        true
    }

    // MARK: Commands

    /// Whether Quick Open, a sheet or an opened picture covers the window.
    pub fn covered(&self) -> bool {
        self.quick_open.is_some() || self.sheet.is_some() || self.zoomed.is_some()
    }

    /// Puts the keyboard in the sidebar's search field, with its text selected.
    fn focus_folder_search(&mut self) {
        let q = &mut self.folder_search.query;
        q.focused = true;
        let n = q.text.len();
        q.set_selection(0, n);
    }

    pub fn run(&mut self, cmd: Cmd, tx: &mut Tx) {
        if self.panel.is_some() {
            match cmd {
                Cmd::CloseTab | Cmd::CloseWindow => tx.close_window(),
                Cmd::Settings | Cmd::Shortcuts => crate::open_panel(if cmd == Cmd::Settings {
                    Sheet::Settings
                } else {
                    Sheet::Shortcuts
                }),
                // Everything else is for the document window behind it.
                other => {
                    let target = windows::document_target();
                    windows::send(&target, other);
                }
            }
            return;
        }
        if self.covered() && !cmd.reaches_past_a_layer() {
            return;
        }
        // A button's change moves into place; a shortcut's is there on the next frame.
        let from_keys = tx.press_point().is_none();
        match cmd {
            Cmd::Open(paths) => self.open_paths(&paths, tx),
            Cmd::OpenDialog => {
                let options =
                    rune::FileDialogOptions { title: "Open".into(), ..Default::default() }
                        .filter("Documents", &["md", "markdown", "mdx", "html", "htm"]);
                tx.open_file(options, |s: &mut App, result, tx| {
                    if let Ok(Some(path)) = result {
                        s.open_paths(&[path], tx);
                    }
                });
            }
            Cmd::OpenFolderDialog => {
                let options =
                    rune::FileDialogOptions { title: "Open Folder".into(), ..Default::default() };
                tx.open_folder(options, |s: &mut App, result, tx| {
                    if let Ok(Some(path)) = result {
                        s.set_folder(&path);
                        tx.set_title(s.window_title());
                    }
                });
            }
            Cmd::OpenRecent(i) => {
                if let Some(p) = self.prefs.recents.get(i).cloned() {
                    self.open_paths(&[p], tx);
                }
            }
            Cmd::ClearRecents => {
                self.clear_recents();
            }
            Cmd::NewWindow => crate::open_new_window(Vec::new()),
            Cmd::NewTab => {
                self.add_tab();
                self.quick_open = None;
                tx.set_title(self.window_title());
            }
            Cmd::CloseTab => {
                if self.zoomed.is_some() {
                    self.zoomed = None;
                } else if self.sheet.is_some() {
                    self.sheet = None;
                } else if self.quick_open.is_some() {
                    self.quick_open = None;
                } else {
                    let i = self.active;
                    self.close_tab(i, tx);
                }
            }
            Cmd::CloseWindow => tx.close_window(),
            Cmd::Quit => {
                // Quitting skips the window's close handler, so do what it does.
                self.save_session();
                self.companion.shutdown();
                tx.quit();
            }
            Cmd::Reload => {
                self.rescan_tab(self.front());
                let version = self.id();
                let pane = self.tab_mut().pane_mut();
                if let Some(path) = pane.path().map(Path::to_path_buf) {
                    pane.doc = Some(LoadedDoc::load(&path, version));
                }
                let id = self.tab().pane().id;
                if self.front_is_html() {
                    crate::webview::reload(&self.key, id);
                }
                self.assets_dirty = true;
                self.refresh_find();
            }
            Cmd::ShowInFinder => {
                if let Some(p) = self.tab().pane().path() {
                    crate::platform::reveal_in_files(p);
                }
            }
            Cmd::OpenInEditor => {
                if let Some(p) = self.tab().pane().path() {
                    crate::platform::open_in_editor(p);
                }
            }
            Cmd::CopyPath => {
                if let Some(p) = self.tab().pane().path() {
                    tx.copy(p.display().to_string());
                    self.show_toast("Path copied".into());
                }
            }
            Cmd::Find => {
                let pane = self.tab().pane();
                let (id, top) = (pane.id, pane.visible.start);
                self.find_origin = top;
                match self.find.as_mut() {
                    None => self.open_find(),
                    Some(f) if f.pane != id => {
                        f.pane = id;
                        self.refresh_find();
                        self.find_unvisited = true;
                        let first = self.first_match_from_origin();
                        if let Some(f) = self.find.as_mut() {
                            f.current = first;
                        }
                    }
                    Some(_) => {}
                }
                if let Some(f) = self.find.as_mut() {
                    f.query.focused = true;
                    let n = f.query.text.len();
                    f.query.set_selection(0, n);
                }
                if let Some(d) = self.tab().pane().doc.as_ref() {
                    reader::prepare_find(d);
                }
            }
            Cmd::FindInFolder => {
                self.prefs = prefs::update(|p| {
                    p.sidebar_open = true;
                    p.sidebar_mode = SidebarMode::Search;
                });
                self.make_room_for_sidebar();
                let selected =
                    tx.text_selection().map(|s| s.text().trim().to_string()).unwrap_or_default();
                if !selected.is_empty() && !selected.contains('\n') {
                    self.folder_search.query.replace_text(&selected);
                }
                self.focus_folder_search();
                if from_keys {
                    tx.instant();
                }
            }
            Cmd::FindNext | Cmd::FindPrevious => {
                if self.find.is_none() {
                    self.run(Cmd::Find, tx);
                }
                self.find_step(cmd == Cmd::FindNext, tx);
            }
            Cmd::UseSelectionForFind => {
                let selected =
                    tx.text_selection().map(|s| s.text().to_string()).unwrap_or_default();
                if !selected.trim().is_empty() {
                    self.run(Cmd::Find, tx);
                    if let Some(f) = self.find.as_mut() {
                        f.query.replace_text(selected.trim());
                    }
                    self.find_changed(tx);
                }
            }
            Cmd::ToggleSidebar => {
                if !self.make_room_for_sidebar() {
                    self.prefs = prefs::update(|p| p.sidebar_open = !p.sidebar_open);
                    self.make_room_for_sidebar();
                }
                // Hidden, the field would take the keyboard again as it came back.
                self.folder_search.query.focused &= self.prefs.sidebar_open;
                if from_keys {
                    tx.instant();
                }
            }
            Cmd::Sidebar(mode) => {
                let shown = self.sidebar_shown();
                self.prefs = prefs::update(|p| {
                    if shown && p.sidebar_mode == mode {
                        p.sidebar_open = false;
                    } else {
                        p.sidebar_open = true;
                        p.sidebar_mode = mode;
                    }
                });
                self.make_room_for_sidebar();
                if mode == SidebarMode::Search && self.prefs.sidebar_open {
                    self.focus_folder_search();
                } else {
                    self.folder_search.query.focused = false;
                }
                if from_keys {
                    tx.instant();
                }
            }
            Cmd::ToggleCompanion => {
                let doc = self.tab().pane().path().map(Path::to_path_buf);
                let folder = self.tab().folder.clone();
                self.companion.toggle(doc.as_deref(), folder.as_deref());
                self.folder_search.query.focused &= self.sidebar_shown();
                if from_keys {
                    tx.instant();
                } else if !self.companion.open {
                    // The card fills the panel's room as fast as the panel fades from it.
                    tx.motion(rune::Spring::new(0.24, 0.0));
                }
            }
            Cmd::ToggleSplit => {
                let id = self.id();
                let tab = self.tab_mut();
                if tab.panes.len() > 1 {
                    tab.panes.truncate(1);
                    tab.focus = 0;
                } else {
                    let mut pane = Pane::new(id);
                    if let Some(path) = tab.pane().path().map(Path::to_path_buf) {
                        pane.doc = Some(LoadedDoc::load(&path, id));
                    }
                    tab.panes.push(pane);
                    tab.focus = 1;
                }
                self.assets_dirty = true;
                self.watch_dirty = true;
            }
            Cmd::ActualSize => {
                self.prefs = prefs::update(|p| p.zoom = 1.0);
                tx.instant();
            }
            Cmd::ZoomIn => {
                self.prefs = prefs::update(|p| p.zoom_in());
                tx.instant();
            }
            Cmd::ZoomOut => {
                self.prefs = prefs::update(|p| p.zoom_out());
                tx.instant();
            }
            Cmd::ReadingWidth(w) => {
                self.prefs = prefs::update(|p| p.reading_width = w);
            }
            Cmd::ToggleAppearance => {
                let dark = self.dark();
                self.prefs = prefs::update(|p| {
                    p.appearance = if dark { Appearance::Light } else { Appearance::Dark }
                });
                crate::platform::set_appearance(self.prefs.appearance);
                // Text and paper would meet at the same grey on the way.
                tx.color_motion(rune::Spring::NONE);
            }
            Cmd::FullScreen => rune_mac::toggle_full_screen(),
            Cmd::Back => self.history(false, tx),
            Cmd::Forward => self.history(true, tx),
            Cmd::PreviousHeading => self.heading_step(false, tx),
            Cmd::NextHeading => self.heading_step(true, tx),
            Cmd::QuickOpen => {
                if self.quick_open.is_some() {
                    self.quick_open = None;
                } else {
                    let mut query = TextEdit::new("");
                    query.focused = true;
                    self.quick_open = Some(QuickOpen { query, selected: 0 });
                    // An opened picture would cover it.
                    self.zoomed = None;
                }
            }
            Cmd::NextTab => {
                let i = (self.active + 1) % self.tabs.len();
                self.select_tab(i, tx);
            }
            Cmd::PreviousTab => {
                let i = (self.active + self.tabs.len() - 1) % self.tabs.len();
                self.select_tab(i, tx);
            }
            Cmd::SelectTab(i) => {
                // ⌘9 is the last tab, as in browsers.
                let i = if i >= 8 { self.tabs.len() - 1 } else { i };
                self.select_tab(i, tx);
            }
            Cmd::Print => {
                if self.tab().pane().doc.as_ref().is_some_and(|d| d.error.is_none()) {
                    let title = self.window_title();
                    let page = self.print_page();
                    crate::webview::print(&self.key, self.tab().pane().id, page, None, &title);
                }
            }
            Cmd::ExportPdf => {
                let Some(d) = self.tab().pane().doc.as_ref().filter(|d| d.error.is_none()) else {
                    return;
                };
                let stem = d
                    .path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or("Document".into());
                let options = rune::FileDialogOptions {
                    title: "Export as PDF".into(),
                    directory: d.path.parent().map(Path::to_path_buf),
                    file_name: Some(format!("{stem}.pdf")),
                    ..Default::default()
                }
                .filter("PDF", &["pdf"]);
                tx.save_file(options, |s: &mut App, result, _tx| {
                    if let Ok(Some(path)) = result {
                        let title = s.window_title();
                        let page = s.print_page();
                        crate::webview::print(&s.key, s.tab().pane().id, page, Some(path), &title);
                    }
                });
            }
            Cmd::PageSetup => crate::webview::page_setup(),
            Cmd::Share => {
                if let Some(p) = self.tab().pane().path() {
                    tx.share(rune::Share::new().file(p), "more", |_: &mut App, _, _| {});
                }
            }
            Cmd::StartSpeaking => {
                // The selection, else the whole document, read by the system voice.
                let selected = tx
                    .text_selection()
                    .map(|s| s.text().to_string())
                    .filter(|t| !t.trim().is_empty());
                let text =
                    selected.or_else(|| self.tab().pane().doc.as_ref().map(reader::plain_text));
                if let Some(text) = text {
                    self.stop_speaking();
                    self.speech = crate::platform::speak(&text);
                }
            }
            Cmd::StopSpeaking => self.stop_speaking(),
            Cmd::JumpToSelection => {
                // The row the selection starts in: its key is the first path segment like
                // `p{pane}r{row}`.
                let row = tx.text_selection().and_then(|sel| {
                    sel.texts().iter().find(|t| t.is_selected()).and_then(|t| {
                        t.path()
                            .split('/')
                            .find(|seg| seg.starts_with('p') && seg.contains('r'))
                            .map(str::to_string)
                    })
                });
                if let Some(key) = row {
                    tx.scroll_center(key);
                }
            }
            Cmd::OpenUrl(pane, url, new_tab) => self.open_url_from_page(pane, &url, new_tab, tx),
            Cmd::Settings | Cmd::Shortcuts => {
                let kind = if cmd == Cmd::Settings { Sheet::Settings } else { Sheet::Shortcuts };
                if rune::is_headless() {
                    self.sheet = if self.sheet == Some(kind) { None } else { Some(kind) };
                } else {
                    crate::open_panel(kind);
                }
            }
        }
    }

    /// The document's context menu, at `press`: copying and looking up the selection, the
    /// code block under the pointer (`code`), and speech.
    pub fn reader_menu(&mut self, code: Option<String>, press: rune::PointerPress, tx: &mut Tx) {
        let selected =
            tx.text_selection().map(|s| s.text().to_string()).filter(|t| !t.trim().is_empty());
        let mut menu = rune::PopupMenu::new();
        if code.is_some() {
            menu = menu.item(rune::PopupItem::new("code", "Copy Code Block").symbol("doc.on.doc"));
        }
        if let Some(text) = &selected {
            let short: String = text.trim().chars().take(24).collect();
            let shown =
                if text.trim().chars().count() > 24 { format!("{short}…") } else { short };
            menu = menu.item(rune::PopupItem::new("copy", "Copy"));
            // Dictionary is the Mac's.
            if crate::platform::MAC {
                menu = menu.item(rune::PopupItem::new("lookup", format!("Look Up “{shown}”")));
            }
            menu = menu.item(rune::PopupItem::new("google", "Search with Google"));
        }
        menu = menu.item(rune::PopupItem::new("all", "Select All"));
        // So is the system voice.
        if crate::platform::MAC {
            menu = menu.separator().item(if self.speech.is_some() {
                rune::PopupItem::new("stop", "Stop Speaking")
            } else {
                rune::PopupItem::new("speak", "Start Speaking")
            });
        }
        tx.popup_menu(menu, press, move |s: &mut App, picked: Option<&str>, tx: &mut Tx| {
            let encode = |t: &str| -> String {
                t.trim()
                    .bytes()
                    .map(|b| match b {
                        b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => {
                            (b as char).to_string()
                        }
                        b' ' => "+".to_string(),
                        _ => format!("%{b:02X}"),
                    })
                    .collect()
            };
            match picked {
                Some("code") => {
                    if let Some(c) = &code {
                        tx.copy(c.clone());
                    }
                }
                Some("copy") => {
                    if let Some(t) = &selected {
                        tx.copy(t.clone());
                    }
                }
                Some("lookup") => {
                    if let Some(t) = &selected {
                        let _ = tx.open_url(&format!("dict://{}", encode(t).replace('+', "%20")));
                    }
                }
                Some("google") => {
                    if let Some(t) = &selected {
                        let _ =
                            tx.open_url(&format!("https://www.google.com/search?q={}", encode(t)));
                    }
                }
                Some("all") => {
                    s.select_all(tx);
                }
                Some("speak") => s.run(Cmd::StartSpeaking, tx),
                Some("stop") => s.run(Cmd::StopSpeaking, tx),
                _ => {}
            }
        });
    }

    /// A file's context menu in the sidebar; `recent` adds the Recents items.
    pub fn file_menu(
        &mut self,
        path: PathBuf,
        recent: bool,
        press: rune::PointerPress,
        tx: &mut Tx,
    ) {
        let mut menu = rune::PopupMenu::new();
        if !path.is_dir() {
            menu = menu
                .item(rune::PopupItem::new("open", "Open"))
                .item(rune::PopupItem::new("tab", "Open in New Tab"))
                .separator();
        } else if recent {
            menu = menu.item(rune::PopupItem::new("open", "Open")).separator();
        }
        menu = menu
            .item(rune::PopupItem::new("finder", crate::platform::label("Show in Finder")))
            .item(rune::PopupItem::new("path", "Copy Path"));
        if recent {
            menu = menu
                .separator()
                .item(rune::PopupItem::new("remove", "Remove from Recents"))
                .item(rune::PopupItem::new("clear", "Clear Recents"));
        }
        tx.popup_menu(menu, press, move |s: &mut App, picked: Option<&str>, tx: &mut Tx| {
            match picked {
                Some("open") => s.open_paths(std::slice::from_ref(&path), tx),
                Some("tab") => s.open_in_front(&path, true, tx),
                Some("finder") => crate::platform::reveal_in_files(&path),
                Some("path") => tx.copy(path.display().to_string()),
                Some("remove") => {
                    let p = path.clone();
                    s.prefs = prefs::update(|pr| pr.recents.retain(|r| *r != p));
                }
                Some("clear") => s.clear_recents(),
                _ => {}
            }
        });
    }

    fn clear_recents(&mut self) {
        self.prefs = prefs::update(|p| p.recents.clear());
        self.show_toast("Cleared recents".into());
    }

    fn stop_speaking(&mut self) {
        if let Some(mut child) = self.speech.take() {
            let _ = child.kill();
        }
    }

    /// A link clicked in an HTML page: other documents open in Mdow, the rest in their apps.
    fn open_url_from_page(&mut self, pane: u64, url: &str, new_tab: bool, tx: &mut Tx) {
        let Some(path) = url.strip_prefix("file://") else {
            let _ = tx.open_url(url);
            return;
        };
        let (path, anchor) = match path.split_once('#') {
            Some((p, a)) => (p, Some(doc::percent_decode(a))),
            None => (path, None),
        };
        let path = PathBuf::from(doc::percent_decode(path));
        if !files::is_document(&path) {
            if path.exists() {
                crate::platform::open_with_default_app(&path);
            }
            return;
        }
        self.open_document(pane, &path, anchor, new_tab, tx);
    }

    /// The tabs to restore at the next launch.
    pub fn session(&self) -> Vec<PathBuf> {
        self.tabs.iter().filter_map(|t| t.pane().path().map(Path::to_path_buf)).collect()
    }

    pub fn save_session(&mut self) {
        if self.key != windows::MAIN || rune::is_headless() {
            return;
        }
        let session = self.session();
        self.saved_session = session.clone();
        self.prefs = prefs::update(|p| p.session = vec![session]);
    }

    /// Back to one empty tab, as a closed window comes back.
    pub fn reset(&mut self) {
        self.tabs.clear();
        self.add_tab();
        self.find = None;
        self.last_find.clear();
        self.quick_open = None;
        self.sheet = None;
        self.companion.shutdown();
        self.watch_dirty = true;
        // The tabs just saved stay the session: the empty window isn't one to restore.
        self.saved_session = self.session();
    }

    /// Splits the current tab with `path` in the second pane (the `split` scene).
    pub fn open_split_of(&mut self, path: &Path) {
        let id = self.id();
        let tab = self.tab_mut();
        let mut pane = Pane::new(id);
        pane.doc = Some(LoadedDoc::load(path, id));
        tab.panes.truncate(1);
        tab.panes.push(pane);
        tab.focus = 1;
        self.assets_dirty = true;
    }
}

fn first_document(tree: &[files::TreeNode], folder: &Path) -> Option<PathBuf> {
    // A README at the top of the folder, else the first document.
    for name in ["README.md", "readme.md", "Readme.md", "index.md"] {
        let p = folder.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    fn first(nodes: &[files::TreeNode]) -> Option<PathBuf> {
        for n in nodes {
            match &n.children {
                None => return Some(n.path.clone()),
                Some(c) => {
                    if let Some(p) = first(c) {
                        return Some(p);
                    }
                }
            }
        }
        None
    }
    first(tree)
}

/// Rows either side of the visible ones whose pictures and formulas are made before they scroll
/// into view. A long document has thousands; making them all at once held up opening it.
const ASSET_ROWS: usize = 60;

/// The rows of a document `len` rows long near `visible`, for `request_assets`.
fn near(visible: &Range<usize>, len: usize) -> Range<usize> {
    let end = (visible.end.max(visible.start) + ASSET_ROWS).min(len);
    visible.start.saturating_sub(ASSET_ROWS).min(end)..end
}

/// Whether `b` holds a reference to footnote `label`.
fn block_refers(b: &Block, label: &str) -> bool {
    fn inlines(list: &[doc::Inline], label: &str) -> bool {
        list.iter().any(|i| {
            matches!(i, doc::Inline::FootnoteRef(l) if l == label) || inlines(i.children(), label)
        })
    }
    b.inlines().any(|i| inlines(i, label)) || b.children().flatten().any(|b| block_refers(b, label))
}
