//! A window's state: its tabs (each with a folder, one or two panes and their history), the
//! sidebar, find, Quick Open and the sheets, and every command the menus and keys run.

use crate::doc::{self, Block, Doc};
use crate::files::{self, ErrorKind, LinkTarget, Scan};
use crate::media::Media;
use crate::notion;
use crate::prefs::{self, Appearance, Prefs, ReadingWidth, SidebarMode};
use crate::reader::{self, Match};
use crate::recents;
use crate::sidebar::FilesTree;
use crate::watch::Watcher;
use crate::windows;
use rune::{TextEdit, Tx};
use rune_kit::CopyButtonState;
use rune_kit::headless::{ToastEffect, ToastEvent, ToastPage, ToastStack};
use rune_kit::shell::TabDragState;
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError, channel};
use std::time::{Duration, Instant, SystemTime};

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
    /// Reload one pane's file, whichever pane has the keyboard.
    ReloadPane(u64),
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
    /// Try themes on the document, from a panel in the sidebar's place.
    Themes,
    FullScreen,
    Back,
    Forward,
    PreviousHeading,
    NextHeading,
    QuickOpen,
    /// Quick Open, for Notion's pages only.
    OpenFromNotion,
    /// Settings, where Notion is connected.
    ConnectNotion,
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
    /// A message for the window from another thread or callback.
    Toast(String),
}

impl Cmd {
    fn reaches_past_a_layer(&self) -> bool {
        matches!(
            self,
            Cmd::Open(_)
                | Cmd::OpenUrl(..)
                | Cmd::QuickOpen
                | Cmd::OpenFromNotion
                | Cmd::CloseTab
                | Cmd::CloseWindow
                | Cmd::NewWindow
                | Cmd::Quit
                | Cmd::Settings
                | Cmd::Themes
                | Cmd::ConnectNotion
                | Cmd::Shortcuts
        )
    }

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
    pub offset: f64,
}

#[derive(Clone)]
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
    /// The file's length: read again shorter, it may be half-written.
    pub len: u64,
    /// When it may reload again, on the app's clock: later the longer the last one took.
    pub rest: f64,
    /// The `<details>` the reader opened or closed, by id: the rest are as the document has them.
    pub toggled: HashSet<usize>,
    /// Names each row to Rune, which keeps the place in the page by them. A reload keeps the
    /// names of the rows it leaves alone or edits, wherever they move to.
    pub rows: Arc<[u32]>,
    /// Each row's texts as find searches them, made once the find bar first opens on it.
    pub find_texts: Arc<std::sync::OnceLock<Vec<Vec<String>>>>,
}

/// When the file at `path` was last written, and its length.
fn stamp(path: &Path) -> (Option<SystemTime>, u64) {
    std::fs::metadata(path).map_or((None, 0), |m| (m.modified().ok(), m.len()))
}

impl LoadedDoc {
    pub fn load(path: &Path, version: u64) -> LoadedDoc {
        let path = files::normalize(path);
        let started = Instant::now();
        let stamp = stamp(&path);
        let loaded = LoadedDoc::new(&path, version, stamp, &files::read_document(&path));
        crate::perf::note(&format!("parse {}", files::display_name(&path)), started);
        loaded
    }

    /// The document at `path` with `text`, or why there's none.
    fn new(
        path: &Path,
        version: u64,
        (modified, len): (Option<SystemTime>, u64),
        text: &Result<String, ErrorKind>,
    ) -> LoadedDoc {
        let html = files::is_html(path);
        let (doc, error) = match text {
            Ok(text) => (doc::parse(text, path), None),
            Err(e) => (Doc::default(), Some(*e)),
        };
        // The Mac shows the page itself in a web view. Elsewhere there's no WebKit to lean on,
        // so the page is read as a document: converted to markdown and drawn like any other.
        let html = html && crate::platform::MAC;
        let gaps = doc::gaps(&doc.blocks);
        LoadedDoc {
            path: path.to_path_buf(),
            rows: (0..doc.blocks.len() as u32).collect(),
            doc: Arc::new(doc),
            gaps,
            html,
            error,
            version,
            modified,
            len,
            rest: 0.0,
            toggled: HashSet::new(),
            find_texts: Default::default(),
        }
    }

    pub fn title(&self) -> String {
        self.doc.title.clone().unwrap_or_else(|| files::display_name(&self.path))
    }

    pub fn keeping(self, old: Option<LoadedDoc>) -> LoadedDoc {
        let Some(old) = old else { return self };
        let rows = reader::kept_rows(&old, &self);
        let html = self.html || old.html;
        let toggled =
            if old.doc.details == self.doc.details { old.toggled } else { HashSet::new() };
        LoadedDoc { rows, toggled, html, ..self }
    }
}

/// How long the window waits for the document of a tab that comes forward. Later than that, it
/// shows when it comes.
const FORWARD_WAIT: Duration = Duration::from_millis(if cfg!(test) { 5 } else { 100 });

#[cfg(test)]
thread_local! {
    pub static NO_READ_THREAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// What a thread has read: a document, or none for one that isn't there.
pub(crate) type Read = (PathBuf, Option<LoadedDoc>);

pub struct Pane {
    pub id: u64,
    pub doc: Option<LoadedDoc>,
    pub back: Vec<Location>,
    pub forward: Vec<Location>,
    /// The rows on screen, from the virtual list.
    pub visible: Range<usize>,
    place: Vec<rune::ScrollAnchor>,
}

impl Pane {
    fn new(id: u64) -> Pane {
        Pane {
            id,
            doc: None,
            back: Vec::new(),
            forward: Vec::new(),
            visible: 0..0,
            place: Vec::new(),
        }
    }

    pub fn path(&self) -> Option<&Path> {
        self.doc.as_ref().map(|d| d.path.as_path())
    }

    /// Its document is one of the last session's that a thread is still to read.
    fn opening(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| d.error == Some(ErrorKind::Opening))
    }

    fn first_left(&self, place: &[rune::ScrollAnchor]) -> Option<usize> {
        let doc = self.doc.as_ref()?;
        place
            .iter()
            .position(|a| reader::row_name(&a.key).is_some_and(|name| doc.rows.contains(&name)))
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
    /// What's in `folder`, shared by every tab on it.
    pub scan: Option<Arc<Scan>>,
    /// The Files tree of `scan`, made when it's first asked for (`files`): a new scan takes the
    /// old one away.
    files: OnceCell<FilesTree>,
    /// The folders that were open in the one before.
    open: Vec<String>,
    /// How much of the width the first pane of a split takes.
    pub split: f32,
}

impl Tab {
    pub fn files(&self) -> &FilesTree {
        self.files.get_or_init(|| {
            FilesTree::new(self.scan.as_ref().map_or(&[], |s| s.tree.as_slice()), &self.open)
        })
    }

    pub fn files_mut(&mut self) -> &mut FilesTree {
        self.files();
        self.files.get_mut().expect("made just now")
    }

    /// Folders open in the Files tree stay open.
    fn set_scan(&mut self, scan: Arc<Scan>) {
        if let Some(mut files) = self.files.take() {
            self.open = files.open_folders();
        }
        self.scan = Some(scan);
    }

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
    /// Only Notion's pages.
    pub notion_only: bool,
    /// Notion's titles as they were when the query last changed, so no result moves by itself.
    pub titles: Arc<notion::library::Library>,
    /// What the results go by, so that a key finds the list that was drawn.
    pub recents: Arc<recents::Known>,
    /// The query changed, and Notion hasn't been asked for it yet.
    asking: bool,
    ask_at: Option<f64>,
}

/// How long typing pauses before Notion is asked.
const ASK_WAIT: f64 = 0.25;
/// Wakes a window whose remote pictures wait for a server that may have fallen silent.
const REMOTE_WAKE: rune::WakeKey = rune::WakeKey::new(1);

impl QuickOpen {
    pub fn new(query: &str, notion_only: bool) -> QuickOpen {
        let mut query = TextEdit::new(query);
        query.focused = true;
        notion::list();
        let titles = notion::titles();
        if !notion_only {
            recents::look(&prefs::get().recents, recents::ALL);
        }
        let recents = recents::known();
        QuickOpen { query, selected: 0, notion_only, titles, recents, asking: false, ask_at: None }
    }

    pub fn query_changed(&mut self) {
        self.selected = 0;
        self.titles = notion::titles();
        self.recents = recents::known();
        self.ask_at = None;
        // Only a search of Notion's own goes to Notion: this one may be for a private file.
        self.asking = self.notion_only && notion::searchable(&self.query.text);
        if self.asking {
            notion::search_again();
        }
    }

    /// Whether Notion's own answer for the query is still to come.
    pub fn waiting(&self) -> bool {
        self.asking
    }

    fn poll(&mut self, now: f64, tx: &mut Tx) -> bool {
        // The first titles arrive while it's open, just after connecting; and Notion may be turned
        // off in another window.
        if self.titles.entries().is_empty() || !notion::is_on() {
            self.titles = notion::titles();
        }
        if !self.asking {
            return false;
        }
        let query = self.query.text.trim();
        if notion::found(query).is_some() || notion::status() != notion::Status::On {
            self.asking = false;
            return true;
        }
        let due = *self.ask_at.get_or_insert(now + ASK_WAIT);
        if now >= due {
            notion::search(query);
        } else {
            tx.wake_at(due);
        }
        false
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sheet {
    Settings,
    Shortcuts,
}

const TOAST: f64 = 4.0;
const TOAST_PROBLEM: f64 = 6.0;

/// A changed document is looked at once it's been left alone this long, or a `RELOAD_WAIT` after the
/// first change. One that may be half-written waits until it's `due`.
const RELOAD_LOOK: f64 = 0.03;

/// A file written this lately may have been written again under the same time, which some disks
/// keep to 2 s: a stick's, and a wait of a second on top.
const STAMP_DOUBT: std::time::Duration = std::time::Duration::from_secs(4);

/// How long to leave a document alone after a reload that took `took`. One of a long document can
/// cost a frame of a scroll, so they take a thirtieth of the time at most, until that would keep
/// it waiting too long.
pub(crate) fn reload_rest(took: f64) -> f64 {
    (took * 30.0).min(RELOAD_WAIT_MAX)
}

struct Reload {
    path: PathBuf,
    due: f64,
    since: f64,
    doubted: bool,
    /// The document itself changed, and not only a folder it's in.
    named: bool,
    /// It's shorter than what shows, so it isn't looked at before it's `due`.
    shorter: bool,
}

/// What changed in a folder. Once it settles a thread looks at it, and scans the folder again if
/// need be; what changes meanwhile is looked at after.
pub(crate) struct Rescan {
    pub folder: PathBuf,
    changed: HashSet<PathBuf>,
    /// Some changes were missed, or may be, so it's scanned whatever these are.
    missed: bool,
    due: f64,
    since: f64,
    pub running: Option<Receiver<Option<Scan>>>,
    /// The changes the one running looks at, and whether some were missed.
    asked: Arc<(HashSet<PathBuf>, bool)>,
}

#[cfg(test)]
thread_local! {
    /// Asks for more stack than there is, so that a scan's thread can't start.
    pub static NO_THREAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

const RELOAD_WAIT: f64 = 0.1;
const RELOAD_WAIT_MAX: f64 = 1.0;
const RELOAD_DOUBT: f64 = 0.3;

/// When to look at what changed at `now`, and first at `since`: once it's been quiet a moment, or
/// has gone on too long.
fn settled(now: f64, since: f64) -> f64 {
    (now + RELOAD_WAIT).min((since + RELOAD_WAIT_MAX).max(now))
}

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
    pub files_filter: TextEdit,
    pub folder_search: crate::folder_search::FolderSearch,
    pub find: Option<FindState>,
    find_origin: usize,
    pub find_unvisited: bool,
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
    pub themes: Option<crate::themes::ThemePicker>,
    /// The themes unfolded in Settings: the dark ones, or the light.
    pub themes_shown: Option<bool>,
    pub edge_drag: rune_kit::headless::SplitDragState,
    pub toasts: ToastStack<String>,
    /// The pop-up menu Rune asked for where the system draws none of its own.
    pub popup: Option<rune::PopupMenuRequest>,
    /// The picture open large, and how far it's zoomed and panned.
    pub zoomed: Option<crate::zoom::Zoomed>,
    /// The picture ← or → went to, while it loads.
    pub zoom_next: Option<crate::zoom::Zoomed>,
    pub picture_zoom: rune_kit::ImageZoom,
    pub companion: crate::companion::Companion,
    /// The Notion token, as it's typed in Settings.
    pub notion_token: rune::SecretInput,
    notion_revision: u64,
    /// The Notion pages in front, and whether this window was too, when they were last looked at.
    notion_front: (Vec<String>, bool),
    /// The page whose saved copy the reader was told is out of date.
    notion_told: Option<String>,
    pub watcher: Watcher,
    pub copied_code: usize,
    pub copy: CopyButtonState,
    pub waker: Option<rune::Waker>,
    /// Where each HTML pane is drawn, and in which appearance.
    pub web_slots: std::collections::HashMap<u64, rune::NativeView>,
    /// The `say` process reading the document aloud.
    speech: Option<rune_speech::Speech>,
    pub clock: f64,
    pub focused: bool,
    pub window_width: std::cell::Cell<f32>,
    /// The display's pixels per point.
    scale: f32,
    next_id: u64,
    reloads: Vec<Reload>,
    pub(crate) rescans: Vec<Rescan>,
    watch_dirty: bool,
    assets_dirty: bool,
    /// The theme assets were last requested for.
    assets_palette: Option<u32>,
    theme_revision: u64,
    assets_font: f32,
    /// The most pixels pictures were last requested for.
    assets_fit: f32,
    started: bool,
    frame_saved: bool,
    actions_done: usize,
    menu_recents: Vec<PathBuf>,
    /// The recents shown in the page or the sidebar when the disk was last asked about them, and
    /// whether this window was in front.
    looked: Option<(bool, Vec<PathBuf>)>,
    /// How many of them those show.
    looked_for: usize,
    recents_revision: u64,
    saved_session: Vec<PathBuf>,
    /// The last session's documents that threads are still to read, and whether one has been
    /// asked for by itself, its tab having come forward. Panes show these as `ErrorKind::Opening`.
    /// One that's opened meanwhile is read at once, and no longer among them: so nobody has
    /// scrolled in any of these yet, and a late answer is for nobody.
    reading: HashMap<PathBuf, bool>,
    pub(crate) reads: (mpsc::Sender<Read>, mpsc::Receiver<Read>),
    /// Files have changed since the window opened: what's read may be from before.
    files_changed: bool,
}

thread_local! {
    /// The appearance the last view was drawn in, so `poll` can make formulas to match.
    pub static DRAWN_DARK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The system's own light or dark, whatever the window is drawn in.
    pub static SYSTEM_DARK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

const SQUEEZED_CARD: f32 = 280.0;

/// What the pictures of `docs` are kept under.
fn pictures_in(docs: &[Arc<Doc>], st: &reader::blocks::ReadStyle) -> HashSet<String> {
    let mut wanted = Vec::new();
    let blocks = docs.iter().flat_map(|doc| &doc.blocks);
    blocks.for_each(|b| reader::blocks::wanted(b, st, &mut wanted));
    wanted.iter().map(|w| w.key(0)).collect()
}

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
            files_filter: TextEdit::new(""),
            folder_search: Default::default(),
            find: None,
            find_origin: 0,
            find_unvisited: false,
            last_find: String::new(),
            last_match: None,
            reveal_find: false,
            web_reveal: None,
            shown_tab: None,
            quick_open: None,
            sheet: None,
            themes: None,
            themes_shown: None,
            edge_drag: Default::default(),
            toasts: ToastStack::default(),
            popup: None,
            zoomed: None,
            zoom_next: None,
            picture_zoom: rune_kit::ImageZoom::new(),
            companion: Default::default(),
            notion_token: rune::SecretInput::empty(),
            notion_revision: 0,
            notion_front: Default::default(),
            notion_told: None,
            watcher: Watcher::default(),
            copied_code: 0,
            copy: CopyButtonState::new(),
            waker: None,
            web_slots: Default::default(),
            speech: None,
            clock: 0.0,
            focused: false,
            window_width: std::cell::Cell::new(f32::INFINITY),
            scale: 1.0,
            next_id: 1,
            reloads: Vec::new(),
            rescans: Vec::new(),
            watch_dirty: true,
            assets_dirty: true,
            assets_palette: None,
            theme_revision: 0,
            assets_font: 0.0,
            assets_fit: f32::INFINITY,
            started: false,
            frame_saved: false,
            actions_done: 0,
            menu_recents: Vec::new(),
            looked: None,
            looked_for: 0,
            recents_revision: 0,
            saved_session: Vec::new(),
            reading: HashMap::new(),
            reads: mpsc::channel(),
            files_changed: false,
        };
        app.add_tab();
        for path in paths {
            app.open_or_select(&path);
        }
        app
    }

    /// The last session's tabs, with the last document that's still there in front. The others
    /// are read once the window is up.
    pub fn restore(key: String, mut paths: Vec<PathBuf>) -> App {
        if !prefs::get().open_in_tabs {
            // They all go in one tab, through its history.
            paths.retain(|p| p.exists());
            return App::new(key, paths);
        }
        while paths.last().is_some_and(|p| !p.exists()) {
            paths.pop();
        }
        let mut app = App::new(key, Vec::new());
        let Some(front) = paths.pop() else { return app };
        let front = files::normalize(&front);
        let mut paths: Vec<_> = paths.iter().map(|p| files::normalize(p)).collect();
        paths.retain(|path| app.reading.insert(path.clone(), false).is_none());
        for path in &paths {
            app.active = app.tab_for_new_document(false);
            if *path == front {
                // This earlier tab is the one that comes forward.
                app.show(path);
                continue;
            }
            let doc = app.load(path);
            let pane = app.tab_mut().pane_mut();
            pane.place = vec![rune::ScrollAnchor::new(reader::row_key(pane.id, 0), 0.0)];
            pane.doc = Some(doc);
        }
        app.prefs = prefs::update(|p| paths.iter().for_each(|path| p.note_recent(path)));
        app.open_or_select(&front);
        app
    }

    /// Reads the documents that `restore` left, in the order of their tabs.
    pub(crate) fn read_behind(&self) {
        let paths = self.session().into_iter().filter(|p| self.reading.contains_key(p));
        self.read_on_thread(paths.collect());
    }

    /// Reads `paths` on a thread, or here if there can't be one. Those that aren't there are told
    /// first, all together.
    fn read_on_thread(&self, paths: Vec<PathBuf>) {
        let (reads, waker) = (self.reads.0.clone(), self.waker.clone());
        let read = move || {
            let tell = |read: Read| {
                let _ = reads.send(read);
                waker.iter().for_each(|wake| wake());
            };
            let (there, gone): (Vec<_>, Vec<_>) = paths.into_iter().partition(|p| p.exists());
            gone.into_iter().for_each(|path| tell((path, None)));
            for path in there {
                let doc = LoadedDoc::load(&path, 0);
                tell((path, Some(doc)));
            }
        };
        // As much stack as the main thread has, for what's nested deep.
        let thread = std::thread::Builder::new().stack_size(8 << 20);
        #[cfg(test)]
        let thread = if NO_READ_THREAD.get() { thread.stack_size(1 << 60) } else { thread };
        if thread.spawn(read.clone()).is_err() {
            read();
        }
    }

    /// Takes in what the threads have read, after asking for the front tab's document if it's
    /// still to come. Returns whether that shows.
    fn take_reads(&mut self, tx: &mut Tx) -> bool {
        let mut until = Instant::now();
        let opening = self.tab().panes.iter().filter(|p| p.opening()).filter_map(Pane::path);
        let opening = opening.map(Path::to_path_buf).collect::<Vec<_>>();
        for path in opening {
            if self.reading.insert(path.clone(), true) == Some(false) {
                self.read_on_thread(vec![path]);
                until = Instant::now() + FORWARD_WAIT;
            }
        }
        let mut shows = false;
        while let Ok((path, doc)) =
            self.reads.1.recv_timeout(until.saturating_duration_since(Instant::now()))
        {
            // One that came forward may be read twice.
            let Some(asked) = self.reading.remove(&path) else { continue };
            let there = doc.is_some();
            if !there && !asked {
                let id = self.tab().id;
                self.tabs.retain(|t| !t.pane().opening() || t.pane().path() != Some(&path));
                self.active = self.tabs.iter().position(|t| t.id == id).unwrap_or(0);
                self.watch_dirty = true;
                shows = true;
                continue;
            }
            let doc = doc
                .unwrap_or_else(|| LoadedDoc::new(&path, 0, (None, 0), &Err(ErrorKind::NotFound)));
            if doc.error.is_none() {
                recents::opened(&path);
            }
            let shown = self.give_to_waiting(&doc);
            if shown && self.files_changed {
                let now = self.clock;
                self.reloads.push(Reload {
                    path: path.clone(),
                    due: now,
                    since: now,
                    doubted: false,
                    named: true,
                    shorter: false,
                });
            }
            self.assets_dirty = true;
            if self.tab().panes.iter().any(|p| p.path() == Some(&path)) {
                until = Instant::now();
                shows = true;
            }
        }
        if shows {
            self.refresh_find();
            tx.set_title(self.window_title());
        }
        shows
    }

    /// Shows `doc` in the panes that wait for it. Returns whether there are any.
    fn give_to_waiting(&mut self, doc: &LoadedDoc) -> bool {
        let mut shown = false;
        for pane in self.tabs.iter_mut().flat_map(|t| &mut t.panes) {
            if pane.opening() && pane.path() == Some(&doc.path) {
                self.next_id += 1;
                pane.doc = Some(LoadedDoc { version: self.next_id, ..doc.clone() });
                shown = true;
            }
        }
        shown
    }

    /// Document `path`: from the disk, unless a thread is still to read it, maybe from one that
    /// doesn't answer.
    fn load(&mut self, path: &Path) -> LoadedDoc {
        let version = self.id();
        if self.reading.contains_key(path) {
            LoadedDoc::new(path, version, (None, 0), &Err(ErrorKind::Opening))
        } else {
            LoadedDoc::load(path, version)
        }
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

    pub fn system_dark(&self) -> bool {
        SYSTEM_DARK.with(|d| d.get())
    }

    /// The palette the window draws in: the settings', or the theme being tried on.
    pub fn palette(&self) -> crate::theme::Palette {
        match &self.themes {
            Some(picker) => picker.palette(&self.prefs, self.system_dark()),
            None => crate::theme::current(&self.prefs, self.system_dark()),
        }
    }

    pub fn sidebar_shown(&self) -> bool {
        self.prefs.sidebar_open && !self.companion_hides_sidebar()
    }

    /// Whether the companion is open in a window too narrow for the sidebar as well.
    pub fn companion_hides_sidebar(&self) -> bool {
        let needed = self.prefs.sidebar_width + crate::companion::MIN_WIDTH + SQUEEZED_CARD;
        self.companion.open && self.window_width.get() < needed
    }

    pub fn sidebar_max_width(&self) -> f32 {
        let (min, max) = prefs::SIDEBAR_WIDTHS;
        let companion = if self.companion.open { crate::companion::MIN_WIDTH } else { 0.0 };
        (self.window_width.get() - companion - crate::companion::MIN_CARD).clamp(min, max)
    }

    pub fn sidebar_width(&self) -> f32 {
        self.prefs.sidebar_width.min(self.sidebar_max_width())
    }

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
        self.read_behind();
        notion::start();
    }

    pub fn poll(&mut self, now: f64, tx: &mut Tx) -> bool {
        self.clock = now;
        let mut changed = false;
        if !self.started {
            self.started = true;
            tx.set_title(self.window_title());
            windows::set_appearance(self.prefs.appearance);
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
        changed |= self.take_reads(tx);
        if prefs::revision() != self.prefs_revision {
            self.prefs_revision = prefs::revision();
            let recents_before = std::mem::take(&mut self.menu_recents);
            let look = self.prefs.look();
            self.prefs = prefs::get();
            if self.prefs.look() != look {
                tx.color_motion(rune::Spring::NONE);
            }
            self.companion.follow_default(self.panel.is_some());
            if self.key == windows::MAIN
                && let Some(newest) = self.prefs.recents.first()
                && recents_before.first() != Some(newest)
                && notion::page_id(newest).is_none()
            {
                crate::platform::note_recent(newest);
            }
            if self.key == windows::MAIN {
                crate::menu::refresh(&self.prefs);
            }
            self.menu_recents = self.prefs.recents.clone();
            windows::set_appearance(self.prefs.appearance);
            self.refresh_find();
            changed = true;
        }
        changed |= self.sync_recents(tx);
        if self.prefs.font_size() != self.assets_font {
            self.assets_font = self.prefs.font_size();
            self.assets_dirty = true;
        }
        let landed = self.media.poll();
        changed |= landed;
        self.assets_dirty |= std::mem::take(&mut self.media.again);
        // A theme change (the setting, the system's, or `omarchy theme set`) redraws the window
        // and the diagrams and formulas in it.
        if crate::omarchy::revision() != self.theme_revision {
            self.theme_revision = crate::omarchy::revision();
            tx.color_motion(rune::Spring::NONE);
            changed = true;
        }
        if let Some(picker) = self.themes.as_mut() {
            changed |= picker.poll(now, tx);
        }
        let palette = self.palette().id;
        if self.assets_palette != Some(palette) {
            if let Some(before) = self.assets_palette {
                self.media.recolored(before);
            }
            self.assets_palette = Some(palette);
            self.assets_dirty = true;
        }
        self.scale = tx.scale();
        self.assets_dirty |= std::mem::take(&mut self.media.short);
        if self.assets_dirty || self.assets_fit != self.picture_fit() {
            self.assets_dirty = false;
            self.request_assets();
        }
        if let Some(wait) = self.media.poll_in() {
            // Keyed, so each replaces the last, and none follows once nothing waits.
            tx.wake_after_key(REMOTE_WAKE, wait);
        }
        let mut changes = self.watcher.changes();
        if std::mem::take(&mut self.watcher.missed) {
            changes.extend(self.look_again(tx));
        }
        if !changes.is_empty() {
            self.handle_changes(&changes, tx);
        }
        if self.sync_notion(tx) {
            changed = true;
        }
        if !self.reloads.is_empty() && self.reload_changed(tx) {
            changed = true;
        }
        if !self.rescans.is_empty() && self.rescan_changed(tx) {
            changed = true;
        }
        let moved = std::mem::take(&mut self.watch_dirty);
        if moved {
            self.update_watches();
        }
        if moved || landed {
            self.let_pictures_go(moved);
        }
        if std::mem::take(&mut self.watcher.edited) {
            self.folder_search.rescan();
        }
        changed |= self.copy.poll(now);
        if self.poll_toast(tx) {
            changed = true;
        }
        if std::mem::take(&mut self.reveal_find) {
            self.reveal_match(tx);
        }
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
        if self.companion.poll(tx) {
            changed = true;
        }
        if self.picture_zoom.gliding() && self.picture_zoom.poll(now, tx) {
            changed = true;
        }
        changed
    }

    /// Asks what the recents are now as they come into view or change, and as the window comes
    /// forward: files are deleted in other apps.
    fn sync_recents(&mut self, tx: &mut Tx) -> bool {
        let listed = self.sidebar_shown() && self.prefs.sidebar_mode == SidebarMode::Recents;
        let shown = listed || self.tab().panes.iter().any(|p| p.doc.is_none());
        let looked = self.looked.as_ref().map(|(front, paths)| (*front, &paths[..]));
        let now =
            (shown && self.panel.is_none()).then_some((self.focused, &self.prefs.recents[..]));
        let enough = if listed { recents::ALL } else { crate::welcome::CARDS };
        if looked != now || self.looked_for != enough {
            self.looked = now.map(|(front, paths)| (front, paths.to_vec()));
            self.looked_for = enough;
            if let Some((_, paths)) = &self.looked {
                recents::look(paths, enough);
            }
        }
        let revision = recents::revision();
        let news = std::mem::replace(&mut self.recents_revision, revision) != revision;
        if news {
            crate::quick_open::answered(self, tx);
        }
        news
    }

    /// Keeps the Notion pages in front current, and shows what was read of them.
    fn sync_notion(&mut self, tx: &mut Tx) -> bool {
        let mut changed = notion::follow(self.prefs.experimental_notion);
        if self.panel.or(self.sheet) == Some(Sheet::Settings) {
            changed |= notion::settings::come_up(self, tx);
            notion::look_for_ntn();
        }
        if self.quick_open.as_ref().is_some_and(|q| q.notion_only) && !notion::is_on() {
            self.quick_open = None;
            changed = true;
        }
        if let Some(q) = self.quick_open.as_mut() {
            changed |= q.poll(self.clock, tx);
        }
        if let Some(url) = notion::login_to_open(false) {
            self.open_url(&url, tx);
        }
        let ids = self.tab().panes.iter().filter_map(|p| notion::page_id(p.path()?));
        let front = (ids.collect::<Vec<_>>(), self.focused);
        let revision = notion::revision();
        let news = revision != self.notion_revision;
        if front != self.notion_front || news {
            for id in &front.0 {
                if !self.notion_front.0.contains(id) {
                    notion::opened(id);
                    self.notion_told = None;
                }
                notion::read(id, false);
            }
            self.notion_front = front;
        }
        if !news {
            return changed;
        }
        self.notion_revision = revision;
        self.files_changed = true;
        let now = self.clock;
        for doc in self.tabs.iter().flat_map(|t| &t.panes).filter_map(|p| p.doc.as_ref()) {
            let modified = || std::fs::metadata(&doc.path).and_then(|m| m.modified()).ok();
            if notion::page_id(&doc.path).is_some()
                && !self.reading.contains_key(&doc.path)
                && modified() != doc.modified
                && self.reloads.iter().all(|r| r.path != doc.path)
            {
                self.reloads.push(Reload {
                    path: doc.path.clone(),
                    due: now,
                    since: now,
                    doubted: false,
                    named: false,
                    shorter: false,
                });
            }
        }
        for id in self.notion_front.0.clone() {
            let why = match notion::reading(&id) {
                notion::Reading::Failed(why) => why.to_string(),
                notion::Reading::Disconnected if notion::status() == notion::Status::Expired => {
                    "Notion isn’t connected any more. Connect again in Settings.".into()
                }
                _ => continue,
            };
            if notion::page_path(&id).is_file() && self.notion_told.as_ref() != Some(&id) {
                self.toast_for(format!("This is the saved copy. {why}"), TOAST_PROBLEM);
                self.notion_told = Some(id);
            }
        }
        // Pictures land after the text, and one that failed may have come this time.
        self.media.retry(notion::arrived);
        self.assets_dirty = true;
        true
    }

    fn poll_toast(&mut self, tx: &mut Tx) -> bool {
        let now = self.clock;
        let page = if self.focused { ToastPage::Shown } else { ToastPage::Hidden };
        self.toasts.step(ToastEvent::Page { page, now });
        let shown = self.toasts.entries().len();
        for effect in self.toasts.step(ToastEvent::Tick { now }) {
            if let ToastEffect::WakeAt(due) = effect {
                tx.wake_at(due);
            }
        }
        if self.toasts.entries().len() == shown {
            return false;
        }
        // No input caused this, and Rune would cut it.
        tx.animated();
        true
    }

    /// Brings what follows the tabs and their documents up to date with them. Checking each
    /// frame costs a few comparisons, and catches every place the tabs and documents change.
    fn sync_derived(&mut self, tx: &mut Tx) -> bool {
        let mut changed = false;
        // A tab that opens or comes forward scrolls into the tab strip's view.
        let front = self.front();
        let id = self.tabs[front].id;
        if self.shown_tab != Some(id) {
            if let Some(behind) = self.shown_tab.replace(id) {
                self.note_places(behind, tx);
            }
            tx.scroll_into_view_in("tabs-scroll", format!("t-{id}"));
        }
        self.scroll_to_places(tx);
        if self.find.as_ref().is_some_and(|f| self.tab().panes.iter().all(|p| p.id != f.pane)) {
            self.close_find();
            changed = true;
        }
        // The Files tree in front follows the filter and the document; the others catch up as
        // they come forward.
        if self.sync_files() {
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
        // The theme picker takes the sidebar's place.
        if !self.sidebar_shown()
            || self.themes.is_some()
            || self.prefs.sidebar_mode != SidebarMode::Search
        {
            self.folder_search.poll_hidden(tab.folder.as_deref());
        } else if self.folder_search.poll(tab.folder.as_deref(), paths, self.waker.clone()) {
            changed = true;
        }
        if self.sync_web_views() {
            changed = true;
        }
        if self.sync_zoom(tx) {
            changed = true;
        }
        changed
    }

    fn note_places(&self, behind: u64, tx: &mut Tx) {
        for pane in self.tabs.iter().filter(|t| t.id == behind).flat_map(|t| &t.panes) {
            let id = pane.id;
            tx.read_anchors(reader::rows_key(id), PLACE_ROWS, move |s: &mut App, place, _| {
                if let Some(pane) = s.pane_mut(id) {
                    pane.place = place;
                }
            });
        }
    }

    fn scroll_to_places(&mut self, tx: &mut Tx) {
        for pane in self.tab_mut().panes.iter_mut().filter(|p| !p.place.is_empty()) {
            let place = std::mem::take(&mut pane.place);
            if let Some(i) = pane.first_left(&place) {
                tx.scroll_to_anchor(place[i].clone());
            }
        }
    }

    /// Holds pane `id` at the first row on the page a reload in this handler leaves, if the top
    /// one goes. While it stays, Rune holds the page by it.
    fn hold_place(&self, id: u64, tx: &mut Tx) {
        tx.read_anchors(reader::rows_key(id), PLACE_ROWS, move |s: &mut App, place, tx| {
            if let Some(i) = s.pane(id).and_then(|p| p.first_left(&place)).filter(|i| *i > 0) {
                tx.scroll_to_anchor(place[i].clone());
            }
        });
    }

    pub fn sync_files(&mut self) -> bool {
        let front = self.front();
        let tab = &mut self.tabs[front];
        tab.files();
        let doc = tab.panes[tab.focused()].path();
        let (Some(folder), Some(files)) = (&tab.folder, tab.files.get_mut()) else {
            return false;
        };
        files.sync(folder, &self.files_filter.text, doc)
    }

    /// The most pixels a picture in a document is drawn across: its column's, were the window all
    /// document.
    fn picture_fit(&self) -> f32 {
        self.prefs.column_width(self.window_width.get()) * self.scale
    }

    fn request_assets(&mut self) {
        use reader::blocks::Wanted;
        let (p, st) = (self.palette(), self.read_style());
        let mut wanted = Vec::new();
        // The tab in front first, and in each document what's on screen, then what's below it.
        let (behind, front) = self.tabs.split_at(self.front());
        for pane in front.iter().chain(behind).flat_map(|tab| &tab.panes) {
            if let Some(d) = &pane.doc {
                let near = near(&pane.visible, d.doc.blocks.len());
                let top = pane.visible.start.clamp(near.start, near.end);
                for b in d.doc.blocks[top..near.end].iter().chain(&d.doc.blocks[near.start..top]) {
                    reader::blocks::wanted(b, &st, &mut wanted);
                }
            }
        }
        let first = self.assets_fit.is_infinite();
        self.assets_fit = self.picture_fit();
        self.media.fit = self.assets_fit;
        if first && cfg!(target_os = "linux") {
            // Wayland tells a window its scale only once it has drawn, too late for the pictures
            // it opens with, which would all be loaded twice.
            let densest = rune::displays().iter().fold(self.scale, |s, d| s.max(d.scale as f32));
            self.media.fit *= densest / self.scale;
        }
        for w in &wanted {
            match w {
                // The first frame hasn't said how wide the window is.
                Wanted::Image(_) if self.assets_fit.is_infinite() => {}
                // Still on its way from Notion.
                Wanted::Image(doc::ImageSrc::File(path)) if notion::awaits(path) => {}
                Wanted::Image(src) => self.media.queue_image(src),
                Wanted::Math(tex, size) => self.media.request_math(tex, &p, *size),
                Wanted::InlineMath(tex, size) => self.media.request_inline_math(tex, &p, *size),
            }
        }
        let palettes = [Some(p.id), self.media.before];
        let keys =
            palettes.into_iter().flatten().flat_map(|id| wanted.iter().map(move |w| w.key(id)));
        let keys: Vec<String> = keys.collect();
        self.media.fetch_in_order(&keys);
        self.media.retain(&keys.into_iter().collect());
    }

    /// Has the pictures of pane `id`'s document that couldn't be fetched tried again, as it's
    /// opened or reloaded.
    fn retry_pictures(&mut self, id: u64) {
        let st = self.read_style();
        let Some(doc) = self.pane(id).and_then(|p| Some(p.doc.as_ref()?.doc.clone())) else {
            return;
        };
        self.media.retry_remote(|| pictures_in(&[doc], &st));
        self.assets_dirty = true;
    }

    fn let_pictures_go(&mut self, changed: bool) {
        let st = self.read_style();
        let docs = self.tabs.iter().flat_map(|t| &t.panes).filter_map(|p| p.doc.as_ref());
        self.media.let_go(changed, || {
            let mut shown = Vec::new();
            docs.flat_map(|d| &d.doc.blocks)
                .for_each(|b| reader::blocks::wanted(b, &st, &mut shown));
            shown.iter().map(|w| w.key(0)).collect()
        });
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
            // FSEvents and Windows watch a whole tree at once. inotify needs a watch per folder, and a
            // recursive one would walk all of it, hidden and ignored folders too (all of a home
            // folder, on the main thread): so only the folders the scan read.
            if crate::platform::MAC || crate::platform::WINDOWS {
                folders.extend(tab.folder.clone());
            } else if let Some(scan) = &tab.scan {
                dirs.extend(scan.dirs.iter().cloned());
                self.watcher.known.extend(scan.known());
            }
        }
        self.watcher.set(files, folders, dirs);
    }

    /// After changes the watcher missed: reads the folders again, and gives every open document as
    /// changed. One that's as it was isn't loaded again.
    fn look_again(&mut self, tx: &mut Tx) -> Vec<PathBuf> {
        let folders: HashSet<PathBuf> = self.tabs.iter().filter_map(|t| t.folder.clone()).collect();
        for folder in folders {
            self.rescan(folder, tx).missed = true;
        }
        let panes = self.tabs.iter().flat_map(|t| &t.panes);
        panes.filter_map(|p| p.path().map(Path::to_path_buf)).collect()
    }

    pub(crate) fn handle_changes(&mut self, changes: &[PathBuf], tx: &mut Tx) {
        let now = self.clock;
        // FSEvents reports resolved paths (/private/tmp, not /tmp), so compare those.
        let real = files::real;
        let changes: Vec<PathBuf> = changes.iter().map(|c| real(c)).collect();
        let mut seen = HashSet::new();
        let mut found = Vec::new();
        for tab in &self.tabs {
            let (Some(folder), Some(scan)) = (tab.folder.as_deref(), tab.scan.as_ref()) else {
                continue;
            };
            if !seen.insert(folder) {
                continue;
            }
            let real_folder = real(folder);
            // The scan lists paths under the folder as it was opened.
            let paths: Vec<PathBuf> = changes
                .iter()
                .filter_map(|c| c.strip_prefix(&real_folder).ok())
                .map(|rel| folder.join(rel))
                .collect();
            if !paths.is_empty() {
                let lost = paths.iter().any(|p| scan.lost_folder(p));
                found.push((folder.to_path_buf(), paths, lost));
            }
        }
        for (folder, paths, lost) in found {
            // An edit leaves the listing as it was, but not what search finds.
            let tab = self.tab();
            if tab.folder.as_ref() == Some(&folder)
                && let Some(scan) = &tab.scan
                && paths.iter().any(|p| scan.lists_document(p))
            {
                self.folder_search.rescan();
            }
            let r = self.rescan(folder, tx);
            r.changed.extend(paths);
            r.missed |= lost;
        }
        if !self.prefs.reload_on_change {
            return;
        }
        self.files_changed = true;
        let open: HashSet<PathBuf> = self
            .tabs
            .iter()
            .flat_map(|t| t.panes.iter())
            .filter_map(Pane::path)
            .filter(|path| !self.reading.contains_key(*path))
            // A folder that changed may have been swapped for one without the document.
            .filter(|path| real(path).ancestors().any(|at| changes.iter().any(|c| c == at)))
            .map(Path::to_path_buf)
            .collect();
        for path in open {
            let named = changes.contains(&real(&path));
            let i = self.reloads.iter().position(|r| r.path == path).unwrap_or_else(|| {
                self.reloads.push(Reload {
                    path,
                    due: now,
                    since: now,
                    doubted: false,
                    named: false,
                    shorter: false,
                });
                self.reloads.len() - 1
            });
            let r = &mut self.reloads[i];
            r.due = settled(now, r.since);
            (r.doubted, r.shorter) = (false, false);
            r.named |= named;
            tx.wake_at(r.due);
        }
    }

    /// Has `folder` looked at once it settles, or after the look it's having.
    fn rescan(&mut self, folder: PathBuf, tx: &mut Tx) -> &mut Rescan {
        let now = self.clock;
        let i = self.rescans.iter().position(|r| r.folder == folder).unwrap_or_else(|| {
            self.rescans.push(Rescan {
                folder,
                changed: HashSet::new(),
                missed: false,
                due: now,
                since: now,
                running: None,
                asked: Default::default(),
            });
            self.rescans.len() - 1
        });
        let r = &mut self.rescans[i];
        if r.running.is_none() {
            r.due = settled(now, r.since);
            tx.wake_at(r.due);
        }
        r
    }

    fn rescan_changed(&mut self, tx: &mut Tx) -> bool {
        let now = self.clock;
        let mut changed = false;
        for mut r in std::mem::take(&mut self.rescans) {
            let Some(ti) = self.tabs.iter().position(|t| t.folder.as_ref() == Some(&r.folder))
            else {
                continue;
            };
            if let Some(found) = &r.running {
                let before = self.tabs[ti].scan.as_deref();
                let found = match found.try_recv() {
                    Err(TryRecvError::Empty) => {
                        self.rescans.push(r);
                        continue;
                    }
                    Ok(found) => found,
                    // It had no thread, or came to grief on it: done here.
                    Err(TryRecvError::Disconnected) => {
                        before.and_then(|scan| files::scan_changed(&r.folder, scan, &r.asked))
                    }
                };
                if let Some(scan) = found {
                    // One new to this scan may have been swapped for another since it was read.
                    // Only a new one, or a folder that keeps changing would never be done.
                    let new = |p: &PathBuf| {
                        scan.lists_folder(p) && !before.is_some_and(|b| b.lists_folder(p))
                    };
                    r.missed |= r.changed.iter().any(new);
                    self.take_scan(ti, scan);
                    changed = true;
                }
                r.running = None;
                if r.changed.is_empty() && !r.missed {
                    continue;
                }
                // Counted from here, so a slow disk rests between two scans.
                r.since = now;
                r.due = settled(now, now);
            }
            if now < r.due {
                tx.wake_at(r.due);
            } else if let Some(scan) = self.tabs[ti].scan.clone() {
                let (send, found) = channel();
                let (folder, waker) = (r.folder.clone(), self.waker.clone());
                r.asked = Arc::new((std::mem::take(&mut r.changed), r.missed));
                let asked = r.asked.clone();
                let look = move || {
                    let _ = catch_unwind(AssertUnwindSafe(|| {
                        let _ = send.send(files::scan_changed(&folder, &scan, &asked));
                    }));
                    drop(send);
                    if let Some(waker) = waker {
                        waker();
                    }
                };
                let thread = std::thread::Builder::new().name("scan".into());
                #[cfg(test)]
                let thread = if NO_THREAD.get() { thread.stack_size(1 << 60) } else { thread };
                if thread.spawn(look).is_err() {
                    tx.wake_at(now);
                }
                (r.missed, r.running) = (false, Some(found));
            }
            self.rescans.push(r);
        }
        changed
    }

    fn reload_changed(&mut self, tx: &mut Tx) -> bool {
        let now = self.clock;
        let mut changed = false;
        // A reload lets go of a selection across rows: they don't come faster while there's one.
        let selecting = tx
            .virtual_document_selection()
            .is_some_and(|s| s.start().row_index() != s.end().row_index());
        for mut r in std::mem::take(&mut self.reloads) {
            let docs = self.tabs.iter().flat_map(|t| &t.panes).filter_map(|p| p.doc.as_ref());
            let (mut rest, mut page) = (f64::INFINITY, false);
            for d in docs.filter(|d| d.path == r.path) {
                // One that has only just come in doesn't wait for another tab's rest.
                (rest, page) = (rest.min(d.rest), page || d.html);
            }
            // A web view starts a page over each time, so it isn't given one faster either.
            let mut look = r.due;
            if r.named && !page && !r.doubted && !r.shorter && !selecting {
                look = (look - RELOAD_WAIT + RELOAD_LOOK).min(r.since + RELOAD_WAIT);
            }
            let look = if rest.is_finite() { look.max(rest) } else { look };
            if now < look {
                tx.wake_at(look);
                self.reloads.push(r);
                continue;
            }
            let started = std::time::Instant::now();
            let stamp = stamp(&r.path);
            let recent = |at: SystemTime| at.elapsed().map_or(true, |t| t < STAMP_DOUBT);
            let doubt = stamp.0.is_none_or(|at| r.named && recent(at));
            let stale: Vec<u64> = self
                .tabs
                .iter()
                .flat_map(|t| t.panes.iter())
                .filter(|p| {
                    p.doc.as_ref().is_some_and(|d| {
                        d.path == r.path && (doubt || (d.modified, d.len) != stamp)
                    })
                })
                .map(|p| p.id)
                .collect();
            if stale.is_empty() {
                continue;
            }
            let shown = stale.iter().filter_map(|id| self.pane(*id)?.doc.as_ref());
            let shown = shown.map(|d| d.len).max();
            // Its length tells that already: a long one isn't read only to wait.
            if now < r.due && !r.doubted && stamp.1 > 0 && shown > Some(stamp.1) {
                r.shorter = true;
                tx.wake_at(r.due);
                self.reloads.push(r);
                continue;
            }
            let text = files::read_document(&r.path);
            let len = text.as_ref().map_or(0, |text| text.len() as u64);
            let shorter = shown > Some(len);
            if shorter && !r.doubted && (len == 0 || now < r.due) {
                r.doubted = true;
                if len == 0 {
                    r.due = r.due.max(now) + RELOAD_DOUBT;
                }
                tx.wake_at(r.due);
                self.reloads.push(r);
                continue;
            }
            // Loaded once for all the panes that show it.
            let loaded = LoadedDoc::new(&r.path, 0, stamp, &text);
            crate::perf::note(&format!("parse {}", files::display_name(&r.path)), started);
            let found = self.find.as_ref().is_some_and(|f| stale.contains(&f.pane));
            for id in stale {
                self.hold_place(id, tx);
                let version = self.id();
                let reload = if let Some(p) = self.pane_mut(id) {
                    let doc = LoadedDoc { version, ..loaded.clone() };
                    // A Notion page, opened before it was saved here.
                    let arrived =
                        doc.error.is_none() && p.doc.as_ref().is_some_and(|d| d.error.is_some());
                    let doc = doc.keeping(p.doc.take());
                    let reload = doc.html && doc.error.is_none();
                    p.doc = Some(doc);
                    if arrived && notion::page_id(&r.path).is_some() {
                        self.prefs = prefs::update(|p| p.note_recent(&r.path));
                        self.watch_dirty = true;
                    }
                    reload
                } else {
                    false
                };
                if reload {
                    crate::webview::reload(&self.key, id);
                }
            }
            if found {
                self.refresh_find();
            }
            let took = started.elapsed().as_secs_f64();
            let docs = self.tabs.iter_mut().flat_map(|t| &mut t.panes);
            for doc in docs.filter_map(|p| p.doc.as_mut()).filter(|d| d.path == r.path) {
                doc.rest = now + took + reload_rest(took);
            }
            self.assets_dirty = true;
            changed = true;
        }
        if changed {
            if self.zoomed.is_some_and(|z| !crate::zoom::shows(self, z)) {
                self.zoomed = None;
            }
            self.let_pictures_go(true);
            tx.set_title(self.window_title());
        }
        changed
    }

    /// Scans tab `ti`'s folder again, for every tab on it, keeping the Files trees' open folders.
    fn rescan_tab(&mut self, ti: usize) {
        if let Some(folder) = &self.tabs[ti].folder {
            self.take_scan(ti, files::scan_folder(folder));
        }
    }

    /// Shows a new `scan` of tab `ti`'s folder in every tab on it.
    fn take_scan(&mut self, ti: usize, scan: Scan) {
        if let Some(folder) = self.tabs[ti].folder.clone() {
            self.share_scan(&folder, scan);
        }
        // New folders in it need watching.
        self.watch_dirty = true;
    }

    /// Shows a new `scan` of `folder` in every tab on it, and searches it again.
    fn share_scan(&mut self, folder: &Path, scan: Scan) {
        // What was waiting is in it, and what a thread finds is older.
        self.rescans.retain(|r| r.folder != folder);
        let scan = Arc::new(scan);
        for tab in self.tabs.iter_mut().filter(|t| t.folder.as_deref() == Some(folder)) {
            tab.set_scan(scan.clone());
        }
        self.sync_files();
        self.folder_search.rescan();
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
        self.tabs.push(Tab {
            id,
            panes: vec![Pane::new(pane)],
            focus: 0,
            folder,
            scan,
            files: OnceCell::new(),
            open: Vec::new(),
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
            tx.instant();
            pane
        };
        self.note_place(pane, false, tx);
        self.navigate(pane, path);
        if let Some(anchor) = anchor {
            self.scroll_to_anchor(pane, &anchor, tx);
        }
        tx.set_title(self.window_title());
    }

    /// [`App::open_document`] in the pane in front.
    pub fn open_in_front(&mut self, path: &Path, new_tab: bool, tx: &mut Tx) {
        let pane = self.tab().pane().id;
        self.open_document(pane, path, None, new_tab, tx);
        // One that's there already stays as it is, but for the pictures it lacks.
        self.retry_pictures(self.tab().pane().id);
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
        self.note_place(self.tab().pane().id, false, tx);
        for p in paths {
            self.open_or_select(p);
        }
        tx.set_title(self.window_title());
    }

    /// Opens `path`, or brings it forward if this window shows it already (opening a folder
    /// shows its README, which may be the next path).
    fn open_or_select(&mut self, path: &Path) {
        let path = files::normalize(path);
        let mut panes =
            self.tabs.iter().enumerate().flat_map(|(ti, t)| t.panes.iter().map(move |p| (ti, p)));
        if let Some((ti, id)) =
            panes.find(|(_, p)| p.path() == Some(path.as_path())).map(|(ti, p)| (ti, p.id))
        {
            self.active = ti;
            self.retry_pictures(id);
            return;
        }
        if path.is_dir() {
            self.set_folder(&path);
            return;
        }
        self.active = self.tab_for_new_document(false);
        let id = self.tab().pane().id;
        self.navigate(id, &path);
    }

    pub fn set_folder(&mut self, folder: &Path) {
        let folder = files::normalize(folder);
        let scan = files::scan_folder(&folder);
        let first = first_document(&scan.tree, &folder);
        let tab = self.tab_mut();
        tab.folder = Some(folder.clone());
        (tab.files, tab.open) = Default::default();
        self.share_scan(&folder, scan);
        self.prefs = prefs::update(|p| {
            p.note_recent(&folder);
            p.sidebar_open = true;
            p.sidebar_mode = SidebarMode::Files;
        });
        if self.tab().pane().doc.is_none()
            && let Some(first) = first
        {
            let id = self.tab().pane().id;
            self.navigate(id, &first);
        }
        self.watch_dirty = true;
    }

    /// Shows `path` in the pane in front (the `notion-page` scene).
    pub fn show(&mut self, path: &Path) {
        let id = self.tab().pane().id;
        self.navigate(id, path);
    }

    /// Shows `path` in pane `id`, keeping history.
    fn navigate(&mut self, id: u64, path: &Path) {
        crate::perf::mark(format!("open {}", files::display_name(path)));
        let path = files::normalize(path);
        let version = self.id();
        let Some(pane) = self.pane_mut(id) else { return };
        let here = pane.path() == Some(path.as_path());
        if here && !pane.opening() {
            return;
        }
        if let Some(d) = pane.doc.as_ref().filter(|_| !here) {
            pane.back.push(Location { path: d.path.clone(), row: pane.visible.start, offset: 0.0 });
            pane.forward.clear();
        }
        let loaded = LoadedDoc::load(&path, version);
        let ok = loaded.error.is_none();
        pane.doc = Some(loaded);
        pane.visible = 0..0;
        pane.place = vec![rune::ScrollAnchor::new(reader::row_key(id, 0), 0.0)];
        self.find_origin = 0;
        // Other panes needn't wait for it any longer either.
        if self.reading.remove(&path).is_some()
            && let Some(doc) = self.pane(id).and_then(|p| p.doc.clone())
        {
            self.give_to_waiting(&doc);
        }
        if ok {
            if !here {
                self.prefs = prefs::update(|p| p.note_recent(&path));
            }
            recents::opened(&path);
        }
        self.retry_pictures(id);
        self.watch_dirty = true;
        self.refresh_find();
    }

    fn note_place(&self, id: u64, forward: bool, tx: &mut Tx) {
        let Some(doc) = self.pane(id).and_then(|p| p.doc.as_ref()) else { return };
        let (path, rows) = (doc.path.clone(), doc.rows.clone());
        tx.read_anchors(reader::rows_key(id), 1, move |s: &mut App, place, _| {
            let Some(anchor) = place.first() else { return };
            let name = reader::row_name(&anchor.key);
            let row = rows.iter().position(|row| Some(*row) == name);
            let left = s
                .pane_mut(id)
                .and_then(|p| if forward { p.forward.last_mut() } else { p.back.last_mut() });
            if let (Some(row), Some(left)) = (row, left.filter(|l| l.path == path)) {
                (left.row, left.offset) = (row, anchor.local_offset);
            }
        });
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
                // A page's link to itself is to what only Notion shows of it.
                if notion::status() == notion::Status::On
                    && let Some(link) = notion::Link::parse(&url)
                    && notion::page_id(&path).as_ref() != Some(&link.id)
                {
                    let new_tab = tx.mods().cmd;
                    self.open_document(pane, &notion::page_path(&link.id), None, new_tab, tx);
                    tx.focus(reader::scroll_key(self.tab().pane().id), false);
                    return;
                }
                self.open_url(&url, tx);
            }
            LinkTarget::Document(target, anchor) => {
                if !target.exists() {
                    self.show_missing(&target);
                    return;
                }
                let new_tab = tx.mods().cmd;
                if anchor.is_none() && !new_tab {
                    tx.scroll_to_instant(reader::scroll_key(pane), 0.0, 0.0);
                }
                self.open_document(pane, &target, anchor, new_tab, tx);
                tx.focus(reader::scroll_key(self.tab().pane().id), false);
            }
            LinkTarget::File(target) => {
                if target.exists() {
                    crate::platform::open_with_default_app(&target, tx, &self.key);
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

    pub fn row_key(&self, pane: u64, row: usize) -> Option<String> {
        let doc = self.pane(pane)?.doc.as_ref()?;
        Some(reader::row_key(pane, *doc.rows.get(row)?))
    }

    pub fn scroll_to_row(&mut self, pane: u64, row: usize, tx: &mut Tx) {
        if let Some(key) = self.row_key(pane, row) {
            if let Some(pane) = self.pane_mut(pane) {
                pane.place.clear();
            }
            tx.scroll_into_view(key.clone());
            tx.scroll_key_to(key, 0.0);
        }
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
        self.toast_for(text, TOAST);
    }

    pub fn open_url(&mut self, url: &str, tx: &mut Tx) {
        const FAILED: &str = "Couldn’t open the link.";
        let asked = tx.open_url_then(url, |s: &mut App, opened, _| {
            if opened.is_err() {
                s.show_toast(FAILED.into());
            }
        });
        if asked.is_err() {
            self.show_toast(FAILED.into());
        }
    }

    pub fn show_missing(&mut self, path: &Path) {
        self.toast_for(format!("Couldn’t find {}.", files::display_name(path)), TOAST_PROBLEM);
    }

    fn toast_for(&mut self, text: String, secs: f64) {
        let (key, now) = ("toast".into(), self.clock);
        self.toasts.step(ToastEvent::Shown { key, options: text, secs: Some(secs), now });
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
            let st = self.read_style();
            let panes = self.tabs[i].panes.iter();
            let docs: Vec<_> = panes.filter_map(|p| Some(p.doc.as_ref()?.doc.clone())).collect();
            self.media.shown_again(|| pictures_in(&docs, &st));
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

    fn sync_web_views(&mut self) -> bool {
        let html = |p: &&Pane| p.doc.as_ref().is_some_and(|d| d.html);
        let alive: Vec<u64> =
            self.tabs.iter().flat_map(|t| &t.panes).filter(html).map(|p| p.id).collect();
        self.web_slots.retain(|id, _| alive.contains(id));
        crate::webview::retain_panes(&self.key, &alive);
        let front: Vec<(u64, PathBuf)> = self
            .tab()
            .panes
            .iter()
            .filter(html)
            .filter_map(|p| {
                p.doc.as_ref().filter(|d| d.error.is_none()).map(|d| (p.id, d.path.clone()))
            })
            .collect();
        let dark = self.palette().dark;
        let slots = self.web_slots.len();
        for (id, path) in front {
            let slot = self.web_slots.entry(id).or_default();
            let (darken, zoom) = (self.prefs.darken_html, self.prefs.zoom);
            crate::webview::show(&self.key, id, slot, &path, dark, darken, zoom);
        }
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
        self.web_slots.len() != slots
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
        tx.select_all_text(reader::rows_key(pane.id));
        true
    }

    pub fn close_find(&mut self) {
        let Some(f) = self.find.take() else { return };
        let version = self.pane(f.pane).and_then(|p| p.doc.as_ref()).map(|d| d.version);
        self.last_match = version
            .zip(f.current)
            .filter(|_| !self.find_unvisited)
            .map(|(version, current)| (f.pane, version, current));
        self.last_find = f.query.text.clone();
    }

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

    fn first_match_from_origin(&self) -> Option<usize> {
        let f = self.find.as_ref().filter(|f| !f.matches.is_empty())?;
        Some(f.matches.iter().position(|m| m.row >= self.find_origin).unwrap_or(0))
    }

    pub fn refresh_find(&mut self) {
        let Some(f) = self.find.as_ref() else { return };
        let query = f.query.text.clone();
        let Some(pane) = self.pane(f.pane) else { return };
        let matches = pane.doc.as_ref().map(|d| reader::find(d, &query)).unwrap_or_default();
        let Some(find) = self.find.as_mut() else { return };
        find.current = if matches.is_empty() {
            None
        } else {
            Some(find.current.unwrap_or(0).min(matches.len() - 1))
        };
        find.matches = matches;
    }

    /// The pane in front shows an HTML page.
    fn reload_pane(&mut self, id: u64, tx: &mut Tx) {
        let Some(path) = self.pane(id).and_then(|p| p.path().map(Path::to_path_buf)) else {
            return;
        };
        if let Some(page) = notion::page_id(&path) {
            self.notion_told = None;
            notion::read(&page, true);
        }
        if self.pane(id).is_some_and(Pane::opening) {
            // What's on its way may be from before now.
            self.files_changed = true;
            return;
        }
        self.hold_place(id, tx);
        let version = self.id();
        let Some(pane) = self.pane_mut(id) else { return };
        let doc = LoadedDoc::load(&path, version).keeping(pane.doc.take());
        let html = doc.html && doc.error.is_none();
        pane.doc = Some(doc);
        if html {
            crate::webview::reload(&self.key, id);
        }
        self.retry_pictures(id);
        self.let_pictures_go(true);
        self.refresh_find();
    }

    pub fn front_is_html(&self) -> bool {
        self.tab().pane().doc.as_ref().is_some_and(|d| d.html && d.error.is_none())
    }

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
        let Some(row) = self.row_key(pane, m.row) else { return };
        if let Some(pane) = self.pane_mut(pane) {
            pane.place.clear();
        }
        tx.scroll_center_highlight_in(reader::scroll_key(pane), row, "find-current");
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
        self.note_place(self.tab().pane().id, !forward, tx);
        let pane = self.tab_mut().pane_mut();
        let id = pane.id;
        let Some(loc) = (if forward { pane.forward.pop() } else { pane.back.pop() }) else {
            return;
        };
        let loaded = self.load(&loc.path);
        let pane = self.tab_mut().pane_mut();
        if let Some(d) = &pane.doc {
            let here = Location { path: d.path.clone(), row: pane.visible.start, offset: 0.0 };
            if forward { pane.back.push(here) } else { pane.forward.push(here) }
        }
        pane.doc = Some(loaded);
        pane.visible = 0..0;
        pane.place = vec![rune::ScrollAnchor::new(reader::row_key(id, loc.row as u32), loc.offset)];
        self.find_origin = loc.row;
        self.retry_pictures(id);
        self.watch_dirty = true;
        self.refresh_find();
        tx.instant();
        tx.set_title(self.window_title());
        tx.focus(reader::scroll_key(id), false);
    }

    pub fn can_go(&self, forward: bool) -> bool {
        let p = self.tab().pane();
        if forward { !p.forward.is_empty() } else { !p.back.is_empty() }
    }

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

    pub fn covered(&self) -> bool {
        self.quick_open.is_some() || self.sheet.is_some() || self.zoomed.is_some()
    }

    /// The Notion page in front.
    pub fn notion_page(&self) -> Option<String> {
        notion::page_id(self.tab().pane().path()?)
    }

    /// Asks Notion for `query`, as Quick Open offers to.
    pub fn search_notion(&mut self, query: &str) {
        let mut q = QuickOpen::new(query, true);
        q.query_changed();
        self.quick_open = Some(q);
    }

    fn toggle_quick_open(&mut self, notion_only: bool) {
        self.quick_open = match self.quick_open.take() {
            Some(q) if q.notion_only == notion_only => None,
            // What's typed stays when the other one's keys are pressed.
            q => {
                let query = q.map(|q| q.query.text.clone()).unwrap_or_default();
                let mut q = QuickOpen::new(&query, notion_only);
                q.query_changed();
                Some(q)
            }
        };
        self.zoomed = None;
    }

    fn focus_folder_search(&mut self) {
        let q = &mut self.folder_search.query;
        q.focused = true;
        let n = q.text.len();
        q.set_selection(0, n);
    }

    pub fn run(&mut self, cmd: Cmd, tx: &mut Tx) {
        let cmd = match cmd {
            Cmd::Toast(text) => {
                self.show_toast(text);
                return;
            }
            cmd => cmd,
        };
        if self.panel.is_some() {
            match cmd {
                Cmd::CloseTab | Cmd::CloseWindow => tx.close_window(),
                Cmd::Settings | Cmd::Shortcuts => crate::open_panel(if cmd == Cmd::Settings {
                    Sheet::Settings
                } else {
                    Sheet::Shortcuts
                }),
                Cmd::Themes => {
                    crate::open_from_outside(Vec::new());
                    windows::send(&windows::document_target(), cmd);
                }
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
        // These need the keyboard, or the room the theme picker has.
        if matches!(
            cmd,
            Cmd::QuickOpen
                | Cmd::OpenFromNotion
                | Cmd::Settings
                | Cmd::Shortcuts
                | Cmd::FindInFolder
                | Cmd::ToggleSidebar
                | Cmd::Sidebar(_)
                | Cmd::ToggleCompanion
        ) {
            crate::themes::close(self, tx);
        }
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
                } else if self.themes.is_some() {
                    crate::themes::close(self, tx);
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
                self.reload_pane(self.tab().pane().id, tx);
            }
            Cmd::ReloadPane(id) => self.reload_pane(id, tx),
            Cmd::ShowInFinder | Cmd::OpenInEditor if self.notion_page().is_some() => {
                let url = notion::page_url(&self.notion_page().unwrap_or_default());
                self.open_url(&url, tx);
            }
            Cmd::CopyPath if self.notion_page().is_some() => {
                tx.copy(notion::page_url(&self.notion_page().unwrap_or_default()));
                self.show_toast("Link copied".into());
            }
            Cmd::ShowInFinder => {
                if let Some(p) = self.tab().pane().path()
                    && tx.reveal_path(p).is_err()
                {
                    self.show_toast("Couldn’t open the folder.".into());
                }
            }
            Cmd::OpenInEditor => {
                if let Some(p) = self.tab().pane().path() {
                    crate::platform::open_in_editor(p, &self.key);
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
                }
                if from_keys {
                    tx.instant();
                }
            }
            Cmd::ToggleCompanion => {
                let doc = self.tab().pane().path().map(Path::to_path_buf);
                let folder = self.tab().folder.clone();
                self.companion.toggle(doc.as_deref(), folder.as_deref());
                if from_keys {
                    tx.instant();
                } else if !self.companion.open {
                    tx.motion(rune::Spring::new(0.24, 0.0));
                }
            }
            Cmd::ToggleSplit => {
                let rows = reader::rows_key(self.tab().panes[0].id);
                tx.read_anchors(rows, 1, |_: &mut App, place, tx| {
                    place.into_iter().for_each(|anchor| tx.scroll_to_anchor(anchor));
                });
                if self.tab().panes.len() > 1 {
                    let tab = self.tab_mut();
                    tab.panes.truncate(1);
                    tab.focus = 0;
                } else {
                    let mut pane = Pane::new(self.id());
                    let path = self.tab().pane().path().map(Path::to_path_buf);
                    pane.doc = path.map(|path| self.load(&path));
                    let tab = self.tab_mut();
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
            Cmd::Themes => {
                if self.themes.is_some() {
                    crate::themes::close(self, tx);
                } else {
                    self.sheet = None;
                    self.quick_open = None;
                    self.zoomed = None;
                    let (system_dark, dark) = (self.system_dark(), self.dark());
                    let picker = crate::themes::ThemePicker::new(&self.prefs, system_dark, dark);
                    self.themes = Some(picker);
                    tx.scroll_into_view(self.themes.as_ref().unwrap().shown_key());
                }
            }
            Cmd::ToggleAppearance => {
                let dark = self.dark();
                self.themes = None;
                self.prefs = prefs::update(|p| {
                    p.appearance = if dark { Appearance::Light } else { Appearance::Dark }
                });
                windows::set_appearance(self.prefs.appearance);
                tx.color_motion(rune::Spring::NONE);
            }
            Cmd::FullScreen => rune_mac::toggle_full_screen(),
            Cmd::Back => self.history(false, tx),
            Cmd::Forward => self.history(true, tx),
            Cmd::PreviousHeading => self.heading_step(false, tx),
            Cmd::NextHeading => self.heading_step(true, tx),
            Cmd::QuickOpen => {
                self.toggle_quick_open(false);
            }
            Cmd::OpenFromNotion => self.toggle_quick_open(true),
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
                let page = notion::title(&d.path).map(|t| t.replace(['/', '\\', ':'], "-"));
                let stem = page
                    .clone()
                    .or_else(|| Some(d.path.file_stem()?.to_string_lossy().into_owned()))
                    .unwrap_or("Document".into());
                let options = rune::FileDialogOptions {
                    title: "Export as PDF".into(),
                    directory: d.path.parent().filter(|_| page.is_none()).map(Path::to_path_buf),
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
                    let share = match self.notion_page() {
                        Some(id) => rune::Share::new().url(notion::page_url(&id)),
                        None => rune::Share::new().file(p),
                    };
                    tx.share(share, "more", |_: &mut App, _, _| {});
                }
            }
            Cmd::StartSpeaking => {
                // The selection, else the whole document, read by the system voice.
                let selected = tx
                    .text_selection()
                    .map(|s| s.text().to_string())
                    .filter(|t| !t.trim().is_empty());
                let text = selected
                    .or_else(|| self.tab().pane().doc.as_ref().map(|d| reader::plain_text(&d.doc)));
                if let Some(text) = text {
                    self.speech
                        .get_or_insert_default()
                        .speak(text, &rune_speech::SpeechOptions::default());
                }
            }
            Cmd::StopSpeaking => {
                if let Some(speech) = &self.speech {
                    speech.stop();
                }
            }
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
            Cmd::ConnectNotion => {
                notion::settings::want();
                self.quick_open = None;
                if self.sheet != Some(Sheet::Settings) {
                    self.run(Cmd::Settings, tx);
                }
            }
            Cmd::Settings | Cmd::Shortcuts => {
                let kind = if cmd == Cmd::Settings { Sheet::Settings } else { Sheet::Shortcuts };
                if rune::is_headless() {
                    self.sheet = if self.sheet == Some(kind) { None } else { Some(kind) };
                } else {
                    crate::open_panel(kind);
                }
            }
            Cmd::Toast(_) => {}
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
            menu = menu.separator().item(if self.speech.as_ref().is_some_and(|s| s.is_active()) {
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
                        tx.look_up(t, press);
                    }
                }
                Some("google") => {
                    if let Some(t) = &selected {
                        let url = format!("https://www.google.com/search?q={}", encode(t));
                        s.open_url(&url, tx);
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
        let page = notion::page_id(&path).map(|id| notion::page_url(&id));
        if !path.is_dir() {
            menu = menu
                .item(rune::PopupItem::new("open", "Open"))
                .item(rune::PopupItem::new("tab", "Open in New Tab"))
                .separator();
        } else if recent {
            menu = menu.item(rune::PopupItem::new("open", "Open")).separator();
        }
        menu = menu
            .item(rune::PopupItem::new(
                "finder",
                if page.is_some() { "Open in Notion" } else { crate::platform::SHOW_IN_FILES },
            ))
            .item(rune::PopupItem::new(
                "path",
                if page.is_some() { "Copy Link" } else { "Copy Path" },
            ));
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
                Some("finder") => match &page {
                    Some(url) => {
                        let url = url.clone();
                        s.open_url(&url, tx);
                    }
                    None => {
                        if tx.reveal_path(&path).is_err() {
                            s.show_toast("Couldn’t open the folder.".into());
                        }
                    }
                },
                Some("path") => tx.copy(page.clone().unwrap_or(path.display().to_string())),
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

    /// A link clicked in an HTML page: other documents open in Mdow, the rest in their apps.
    fn open_url_from_page(&mut self, pane: u64, url: &str, new_tab: bool, tx: &mut Tx) {
        let Some(path) = url.strip_prefix("file://") else {
            self.open_url(url, tx);
            return;
        };
        let (path, anchor) = match path.split_once('#') {
            Some((p, a)) => (p, Some(doc::percent_decode(a))),
            None => (path, None),
        };
        let path = PathBuf::from(doc::percent_decode(files::file_url_path(path)));
        if !files::is_document(&path) {
            if path.exists() {
                crate::platform::open_with_default_app(&path, tx, &self.key);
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
        self.themes = None;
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

const PLACE_ROWS: usize = 8;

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
