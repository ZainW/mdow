//! Search in the folder (⇧⌘F): every document of the tab's folder searched as find searches the
//! one in front, through the text the reader draws, off the main thread. Each edit cancels the
//! search running and starts another after a short pause. Results list in the sidebar by file.

use crate::app::{App, Cmd, FindState};
use crate::files::{self, ErrorKind};
use crate::icons;
use crate::reader::blocks;
use crate::sidebar;
use crate::theme::{self, Palette};
use rune::{El, GrowthSpec, ScrollSpec, TextEdit, TextHighlight, Tx, col, el, icon, row, text};
use rune_kit::ScrollBar;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// Results stop here: past it, a query is too common to read through.
pub const MAX_MATCHES: usize = 2000;
/// Larger documents aren't searched, and the results say how many: parsing one stalls every
/// search for seconds. Find in the document still reaches it.
const MAX_BYTES: u64 = 4 << 20;
const PAUSE: Duration = Duration::from_millis(100);
/// Characters of the text kept before a match in its snippet.
const LEAD: usize = 24;
/// And after it: the sidebar truncates what doesn't fit.
const TRAIL: usize = 120;

/// One match: which of its document's it is (in find's order) and the line to show for it.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub ordinal: usize,
    pub snippet: String,
    /// The match, in `snippet`.
    pub range: Range<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FileHits {
    pub path: PathBuf,
    pub hits: Vec<Hit>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Results {
    pub files: Vec<FileHits>,
    pub total: usize,
    /// Stopped at `MAX_MATCHES`.
    pub capped: bool,
    /// Documents past `MAX_BYTES`, and ones that couldn't be read.
    pub too_large: usize,
    pub unread: usize,
    /// How many documents there were to search.
    pub searched: usize,
}

/// Each document's texts as find reads them, by path, with the modification time and size they
/// were read at: parsing is most of a search, and the next keystroke's needn't repeat it.
pub type Cache = Arc<Mutex<HashMap<PathBuf, (Stamp, Arc<[String]>)>>>;
type Stamp = (Option<SystemTime>, u64);

/// Every match of `query` in `paths`, in order, up to `MAX_MATCHES`; None once `cancelled`.
pub fn search(
    paths: &[PathBuf],
    query: &str,
    cache: &Cache,
    cancelled: &dyn Fn() -> bool,
) -> Option<Results> {
    let mut out = Results { searched: paths.len(), ..Results::default() };
    if query.is_empty() {
        return Some(out);
    }
    let started = std::time::Instant::now();
    let fold = rune_kit::search::Fold::default();
    let needle = query.to_ascii_lowercase();
    let finder = query.is_ascii().then(|| memchr::memmem::Finder::new(needle.as_bytes()));
    for path in paths {
        if cancelled() {
            return None;
        }
        let texts = match texts(path, cache) {
            Ok(texts) => texts,
            // Gone since the folder was scanned.
            Err(ErrorKind::NotFound) => continue,
            Err(ErrorKind::TooLarge) => {
                out.too_large += 1;
                continue;
            }
            Err(_) => {
                out.unread += 1;
                continue;
            }
        };
        let mut hits = Vec::new();
        'texts: for t in texts.iter() {
            let mut hit = |range| {
                if out.total == MAX_MATCHES {
                    out.capped = true;
                    return false;
                }
                let (snippet, range) = snippet(t, range);
                hits.push(Hit { ordinal: hits.len(), snippet, range });
                out.total += 1;
                true
            };
            // Inline code's thin spaces keep their byte offsets and never match ASCII.
            let more = match &finder {
                Some(finder) if t.is_ascii() || t.split('\u{2009}').all(str::is_ascii) => finder
                    .find_iter(t.to_ascii_lowercase().as_bytes())
                    .all(|at| hit(at..at + needle.len())),
                _ => fold.find(t, query).into_iter().all(hit),
            };
            if !more {
                break 'texts;
            }
        }
        if !hits.is_empty() {
            out.files.push(FileHits { path: path.clone(), hits });
        }
        if out.capped {
            break;
        }
    }
    crate::perf::note(&format!("search {} documents", paths.len()), started);
    Some(out)
}

/// The texts of the document at `path`, from `cache` while it's unchanged; an empty list for one
/// that isn't text.
fn texts(path: &Path, cache: &Cache) -> Result<Arc<[String]>, ErrorKind> {
    let meta = std::fs::metadata(path).map_err(|_| ErrorKind::NotFound)?;
    let stamp = (meta.modified().ok(), meta.len());
    if let Some((at, texts)) = cache.lock().unwrap().get(path)
        && *at == stamp
    {
        return Ok(texts.clone());
    }
    let bytes = files::read_bounded(path, MAX_BYTES)?;
    let mut out = Vec::new();
    if !bytes[..bytes.len().min(8192)].contains(&0) {
        let text = String::from_utf8_lossy(&bytes);
        let doc = crate::doc::parse(&text, path);
        for b in &doc.blocks {
            blocks::texts(b, &mut out);
        }
    }
    let texts: Arc<[String]> = out.into();
    cache.lock().unwrap().insert(path.to_path_buf(), (stamp, texts.clone()));
    Ok(texts)
}

/// One line around `range` of `text`: from a word start shortly before it, whitespace runs as
/// single spaces, with an ellipsis where it was cut. Returns the line and the match in it.
fn snippet(text: &str, range: Range<usize>) -> (String, Range<usize>) {
    let before = &text[..range.start];
    let mut start = before.char_indices().rev().nth(LEAD - 1).map_or(0, |(i, _)| i);
    if start > 0 {
        // Begin at the next word, so the line doesn't open on half of one.
        if let Some((i, c)) = before[start..].char_indices().find(|(_, c)| c.is_whitespace()) {
            start += i + c.len_utf8();
        }
    }
    let after = &text[range.end..];
    let end = range.end + after.char_indices().nth(TRAIL).map_or(after.len(), |(i, _)| i);
    let mut out = String::new();
    if start > 0 {
        out.push('…');
    }
    let squash = |s: &str, out: &mut String| {
        for c in s.chars() {
            let c = if c.is_whitespace() { ' ' } else { c };
            if !(c == ' ' && (out.ends_with(' ') || out.is_empty())) {
                out.push(c);
            }
        }
    };
    squash(&text[start..range.start], &mut out);
    let hit_start = out.len();
    squash(&text[range.clone()], &mut out);
    let hit_end = out.len();
    squash(&text[range.end..end], &mut out);
    if end < text.len() {
        out.push('…');
    }
    (out, hit_start..hit_end)
}

/// The sidebar's search: its field, the search running and the last results.
#[derive(Default)]
pub struct FolderSearch {
    pub query: TextEdit,
    /// Bumped by each search; a worker whose number is behind stops.
    generation: Arc<AtomicU64>,
    /// When the search running has waited out its pause.
    starts: Option<Instant>,
    /// A finished search's results, by generation, waiting for `poll`.
    done: Arc<Mutex<Option<(u64, Results)>>>,
    cache: Cache,
    /// The folder and query searched last.
    asked: Option<(PathBuf, String)>,
    pub results: Option<Results>,
    /// The folder and query `results` are for. Until they're the field's, their matches don't
    /// open: a match of the last query would open with find on this one.
    results_for: Option<(PathBuf, String)>,
    pub running: bool,
    /// Files whose matches are folded away.
    pub collapsed: HashSet<PathBuf>,
    /// The match the field's Up and Down keys moved to, by file and ordinal.
    pub selected: Option<(PathBuf, usize)>,
    /// Bumped when the results change, so their rows rebuild.
    pub revision: u64,
}

impl FolderSearch {
    /// Takes a finished search, and starts one when the folder or query changed. True when
    /// there's something new to draw.
    pub fn poll(
        &mut self,
        folder: Option<&Path>,
        paths: impl FnOnce() -> Vec<PathBuf>,
        waker: Option<rune::Waker>,
    ) -> bool {
        let mut changed = false;
        let current = self.generation.load(Ordering::Relaxed);
        if let Some((generation, results)) = self.done.lock().unwrap().take()
            && generation == current
        {
            self.results = Some(results);
            self.results_for = self.asked.clone();
            self.selected = None;
            self.running = false;
            self.revision += 1;
            changed = true;
        }
        let query = self.query.text.trim();
        let same = match (&self.asked, folder) {
            (Some((asked, q)), Some(folder)) => asked == folder && q == query,
            (asked, folder) => asked.is_none() && folder.is_none(),
        };
        if same {
            return changed;
        }
        let query = query.to_string();
        let ask = folder.map(|f| (f.to_path_buf(), query.clone()));
        if ask.as_ref().map(|a| &a.0) != self.asked.as_ref().map(|a| &a.0) {
            self.cache.lock().unwrap().clear();
        }
        self.asked = ask;
        let generation = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        if folder.is_none() || query.is_empty() {
            self.results = None;
            self.selected = None;
            self.running = false;
            self.revision += 1;
            return true;
        }
        let paths = paths();
        // Snapshots run on a clock of their own, which a worker's pause doesn't follow.
        if rune::is_headless() {
            self.results = search(&paths, &query, &self.cache, &|| false);
            self.results_for = self.asked.clone();
            self.selected = None;
            self.revision += 1;
            return true;
        }
        self.starts = Some(Instant::now() + PAUSE);
        self.running = true;
        let (counter, done, cache) =
            (self.generation.clone(), self.done.clone(), self.cache.clone());
        std::thread::spawn(move || {
            let cancelled = || counter.load(Ordering::Relaxed) != generation;
            std::thread::sleep(PAUSE);
            if let Some(results) = search(&paths, &query, &cache, &cancelled)
                && publish(&done, &counter, generation, results)
                && let Some(w) = waker
            {
                w();
            }
        });
        true
    }

    /// Selects the next match shown, or the previous, stopping at the ends; the first when none
    /// is.
    pub fn step(&mut self, forward: bool) {
        let Some(results) = &self.results else { return };
        let hits: Vec<(&Path, usize)> = results
            .files
            .iter()
            .filter(|f| !self.collapsed.contains(&f.path))
            .flat_map(|f| f.hits.iter().map(|h| (f.path.as_path(), h.ordinal)))
            .collect();
        let at = self
            .selected
            .as_ref()
            .and_then(|(path, n)| hits.iter().position(|(p, o)| p == path && o == n));
        let next = match at {
            None => 0,
            Some(i) if forward => (i + 1).min(hits.len() - 1),
            Some(i) => i.saturating_sub(1),
        };
        self.selected = hits.get(next).map(|(p, o)| (p.to_path_buf(), *o));
    }

    /// The folder's documents changed: search again, dropping a search of them as they were.
    pub fn rescan(&mut self) {
        self.asked = None;
        self.generation.fetch_add(1, Ordering::Relaxed);
    }

    /// In place of `poll` while the panel is hidden. A search under way ends as it would. One that
    /// waits, and what changes, is searched once the panel is shown.
    pub fn poll_hidden(&mut self, folder: Option<&Path>) {
        // Another folder's edits aren't heard of from here on, so coming back to it searches it
        // again.
        let left = self.asked.as_ref().is_some_and(|(asked, _)| Some(asked.as_path()) != folder);
        let waits = self.running && self.starts.is_some_and(|at| Instant::now() < at);
        if left || waits {
            self.rescan();
        }
        if self.asked.is_none() {
            self.cache.lock().unwrap().clear();
            self.running = false;
        }
    }

    /// The query in the field, when the results shown are its matches in `folder`.
    fn live_query(&self, folder: Option<&Path>) -> Option<&str> {
        let (searched, query) = self.results_for.as_ref()?;
        let query = query.as_str();
        (Some(searched.as_path()) == folder && query == self.query.text.trim()).then_some(query)
    }
}

/// Leaves search `generation`'s results for `poll`, unless a newer search has started: the newer
/// one's may be waiting already. Checked under the lock, so a late finish can't overwrite them.
fn publish(
    done: &Mutex<Option<(u64, Results)>>,
    current: &AtomicU64,
    generation: u64,
    results: Results,
) -> bool {
    let mut done = done.lock().unwrap();
    if current.load(Ordering::Relaxed) != generation {
        return false;
    }
    *done = Some((generation, results));
    true
}

/// Shows match `ordinal` of `path`, with find filled in to step through the others; nothing while
/// the results shown are for another query or folder.
pub fn open_hit(s: &mut App, path: &Path, ordinal: usize, new_tab: bool, tx: &mut Tx) {
    let Some(query) = s.folder_search.live_query(s.tab().folder.as_deref()).map(str::to_string)
    else {
        return;
    };
    s.open_in_front(path, new_tab, tx);
    let pane = s.tab().pane().id;
    s.find_unvisited = false;
    s.find = Some(FindState {
        query: TextEdit::new(&query),
        pane,
        matches: Vec::new(),
        current: None,
        web_found: None,
    });
    if s.front_is_html() {
        // The page loads in its web view later; `poll` hands the match over once that exists.
        let path = s.tab().pane().doc.as_ref().map(|d| d.path.clone()).unwrap_or_default();
        s.web_reveal = Some(crate::webview::Reveal { pane, path, query, ordinal });
        return;
    }
    s.refresh_find();
    if let Some(f) = s.find.as_mut()
        && !f.matches.is_empty()
    {
        f.current = Some(ordinal.min(f.matches.len() - 1));
    }
    // The document's rows are laid out next frame; `poll` scrolls then.
    s.reveal_find = true;
}

pub fn view(s: &App, p: &Palette, k: &rune_kit::Kit) -> El {
    let fs = &s.folder_search;
    let mut field = rune_kit::TextInput::new(&fs.query)
        .placeholder("Search this folder")
        .label("Search this folder")
        .leading_icon(&icons::SEARCH)
        .on_edit(|s: &mut App| &mut s.folder_search.query)
        .active_descendant(fs.selected.as_ref().map(|(path, n)| hit_key(path, *n)))
        .on_key(|s: &mut App, ev: &rune::KeyEvent, tx: &mut Tx| match &ev.key {
            rune::Key::Down | rune::Key::Up => {
                s.folder_search.step(ev.key == rune::Key::Down);
                true
            }
            // The selected match, else the first; in a new tab with ⌘.
            rune::Key::Enter => {
                let fs = &s.folder_search;
                let first = fs.results.as_ref().and_then(|r| r.files.first());
                let Some((path, n)) =
                    fs.selected.clone().or_else(|| first.map(|f| (f.path.clone(), 0)))
                else {
                    return false;
                };
                open_hit(s, &path, n, ev.mods.cmd, tx);
                true
            }
            rune::Key::Escape if !s.folder_search.query.text.is_empty() => {
                s.folder_search.query.replace_text("");
                true
            }
            _ => false,
        });
    if !fs.query.text.is_empty() {
        field = field.clear_button().clear_button_label("Clear Search").on_action(
            |s: &mut App, _tx: &mut Tx| {
                s.folder_search.query.replace_text("");
                s.folder_search.query.focused = true;
            },
        );
    }
    let field = field
        .build(k)
        .key("search-field")
        .on_unmount(crate::sidebar::keys_to_document(|s: &mut App| &mut s.folder_search.query));
    let mut c = col()
        .key("search-panel")
        // A window made wider brings it back after the poll, and no other need follow.
        .on_mount(|_: &mut App, tx: &mut Tx| tx.request_poll())
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(row().px(8.0).pb(6.0).child(field.grow(1.0)));
    if s.tab().folder.is_none() {
        return c.child(
            sidebar::empty("Open a folder to search its documents.", p).gap(10.0).child(
                rune_kit::Button::new("Open Folder…")
                    .on_press(|s: &mut App| crate::windows::send(&s.key, Cmd::OpenFolderDialog))
                    .build(k)
                    .key("search-open-folder"),
            ),
        );
    }
    let Some(results) = fs.results.as_ref() else {
        return c.child(if fs.running {
            status(None, true, p, k)
        } else {
            sidebar::empty("Search the text of every document in this folder.", p)
        });
    };
    let summary = match (results.total, results.files.len()) {
        (0, _) => "No matches".to_string(),
        (1, _) => "1 match".to_string(),
        (n, 1) => format!("{} matches in 1 document", count(n)),
        (n, f) => format!("{} matches in {} documents", count(n), count(f)),
    };
    c = c.child(status(Some(summary), fs.running, p, k));
    if results.total > 0 {
        c = c.child(list(s, results, p, k));
    }
    // What wasn't searched, so "No matches" means none in the folder.
    let truncated = s.tab().scan.as_ref().is_some_and(|scan| scan.truncated);
    let notes = [
        results.capped.then(|| format!("Showing the first {} matches.", count(MAX_MATCHES))),
        (results.too_large > 0).then(|| too_large(results.too_large)),
        (results.unread > 0).then(|| format!("{} couldn’t be read.", documents(results.unread))),
        truncated.then(|| {
            format!("Only the first {} documents were searched.", count(results.searched))
        }),
    ];
    for note in notes.into_iter().flatten() {
        c = c.child(
            text(note)
                .font(theme::ui(11.0, 400.0).lh(16.0))
                .color(p.tertiary)
                .px(18.0)
                .py(4.0)
                .wrap(),
        );
    }
    c
}

fn documents(n: usize) -> String {
    if n == 1 { "1 document".into() } else { format!("{} documents", count(n)) }
}

fn too_large(n: usize) -> String {
    format!("{} {} too large to search.", documents(n), if n == 1 { "was" } else { "were" })
}

/// The matches, by file, in a scrolling list.
fn list(s: &App, results: &Results, p: &Palette, k: &rune_kit::Kit) -> El {
    let fs = &s.folder_search;
    let folder = s.tab().folder.clone().unwrap_or_default();
    let rows = flatten(results, &fs.collapsed);
    let selected = fs.selected.as_ref().map(|(path, n)| hit_key(path, *n));
    let list = col()
        .key("search-rows")
        .w_full()
        .px(8.0)
        .role("tree")
        .label("Results")
        .focus_group()
        .growth(GrowthSpec::default())
        .virtual_rows(
            rows.len(),
            24.0,
            {
                let rows = rows.clone();
                move |_s: &App, i| rows[i].key().into()
            },
            move |s: &App, i| result_row(s, &rows[i], &folder),
        )
        .virtual_rows_version((fs.revision, fs.collapsed.len(), p.id, &fs.selected))
        .reveal_selected(true)
        .virtual_selected_row(selected.as_deref());
    col()
        .key("search-results")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(list)
        .scroll_bar(k)
}

/// A row of the results: a file with its count, or one of its matches.
#[derive(Clone)]
enum Line {
    File(PathBuf, usize),
    Hit(PathBuf, Hit),
}

impl Line {
    fn key(&self) -> String {
        match self {
            Line::File(path, _) => format!("search-file-{}", path.display()),
            Line::Hit(path, h) => hit_key(path, h.ordinal),
        }
    }
}

fn hit_key(path: &Path, ordinal: usize) -> String {
    format!("search-hit-{}-{ordinal}", path.display())
}

fn flatten(results: &Results, collapsed: &HashSet<PathBuf>) -> Arc<Vec<Line>> {
    let mut rows = Vec::new();
    for f in &results.files {
        rows.push(Line::File(f.path.clone(), f.hits.len()));
        if !collapsed.contains(&f.path) {
            rows.extend(f.hits.iter().map(|h| Line::Hit(f.path.clone(), h.clone())));
        }
    }
    Arc::new(rows)
}

fn result_row(s: &App, line: &Line, folder: &Path) -> El {
    let p = s.palette();
    match line.clone() {
        Line::File(path, n) => {
            let open = !s.folder_search.collapsed.contains(&path);
            let dir = path
                .parent()
                .and_then(|d| d.strip_prefix(folder).ok())
                .map(|d| d.display().to_string())
                .unwrap_or_default();
            row()
                .key(line.key())
                .w_full()
                .h(26.0)
                .center_y()
                .gap(6.0)
                .pl(8.0)
                .pr(8.0)
                .radius(p.r(6.0))
                .role("treeitem")
                .label(files::display_name(&path))
                .level(1)
                .expanded(open)
                .focusable(true)
                .focus_ring(2.0, -2.0, p.accent)
                .hover(p.hover)
                .press(p.selected)
                .help(path.display().to_string())
                .child(
                    icon(if open { &icons::CHEVRON_DOWN } else { &icons::CHEVRON_RIGHT }, 12.0)
                        .color(p.tertiary),
                )
                .child(icon(&icons::DOC, 14.0).color(p.tertiary))
                .child(
                    text(files::display_name(&path))
                        .font(theme::ui(12.5, 600.0))
                        .color(p.text)
                        .truncate()
                        .min_w(0.0)
                        .shrink(),
                )
                .child(
                    text(dir)
                        .font(theme::ui(11.0, 400.0))
                        .color(p.tertiary)
                        .truncate_middle()
                        .min_w(0.0)
                        .grow(1.0),
                )
                .child(text(count(n)).font(digits(11.0, 500.0)).color(p.tertiary))
                .on_press(move |s: &mut App| {
                    let c = &mut s.folder_search.collapsed;
                    if !c.remove(&path) {
                        c.insert(path.clone());
                    }
                })
        }
        Line::Hit(path, hit) => {
            let ordinal = hit.ordinal;
            let selected =
                s.folder_search.selected.as_ref().is_some_and(|(p, n)| *p == path && *n == ordinal);
            row()
                .key(line.key())
                .w_full()
                .h(24.0)
                .center_y()
                .pl(26.0)
                .pr(8.0)
                .radius(p.r(6.0))
                .role("treeitem")
                .label(hit.snippet.clone())
                .level(2)
                .focusable(true)
                .focus_selected(selected)
                .focus_ring(2.0, -2.0, p.accent)
                .fill(if selected { p.selected } else { rune::Color::TRANSPARENT })
                .hover(p.hover)
                .press(p.selected)
                .child(
                    text(hit.snippet.clone())
                        .font(theme::ui(12.0, 400.0))
                        .color(p.secondary)
                        .text_highlights(vec![
                            TextHighlight::new(hit.range.clone(), p.find_match).color(p.text),
                        ])
                        .truncate()
                        .help_when_truncated(hit.snippet.clone())
                        .min_w(0.0)
                        .grow(1.0),
                )
                .on_press(move |s: &mut App, tx: &mut Tx| {
                    let clicked = tx.press_point().is_some();
                    open_hit(s, &path, ordinal, tx.mods().cmd, tx);
                    if clicked {
                        tx.blur();
                    }
                })
        }
    }
}

/// The line under the field: what was found, with a spinner while a search runs.
fn status(summary: Option<String>, running: bool, p: &Palette, k: &rune_kit::Kit) -> El {
    let mut r = row().key("search-status").w_full().h(22.0).gap(6.0).center_y().px(18.0);
    if let Some(t) = summary {
        r = r.child(text(t).font(digits(11.0, 500.0)).color(p.tertiary));
    } else {
        r = r.child(text("Searching…").font(theme::ui(11.0, 500.0)).color(p.tertiary));
    }
    r = r.child(el().grow(1.0));
    if running {
        r = r.child(rune_kit::Spinner::new().size(12.0).color(p.tertiary).build(k));
    }
    r
}

fn digits(size: f32, weight: f32) -> rune::TextStyle {
    rune::TextStyle { features: "'tnum' 1", ..theme::ui(size, weight) }
}

/// `n` with thousands separated, as counts read.
pub fn count(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::TempDir;

    fn folder(files: &[(&str, &str)]) -> (TempDir, Vec<PathBuf>) {
        let dir = TempDir::new("search");
        for (name, body) in files {
            std::fs::write(dir.join(name), body).unwrap();
        }
        let mut paths = Vec::new();
        files::flatten_files(&files::scan_folder(&dir).tree, &mut paths);
        (dir, paths)
    }

    fn never() -> bool {
        false
    }

    #[test]
    fn matches_rendered_text_grouped_by_file() {
        let (_dir, paths) = folder(&[
            ("a.md", "# Café\n\nThe **ca**fe opens. A [cafe](x.md) link.\n"),
            ("b.md", "Nothing here.\n"),
            ("c.html", "<p>One <b>CAFE</b> on the page.</p>"),
        ]);
        let r = search(&paths, "cafe", &Cache::default(), &never).unwrap();
        let names: Vec<_> = r.files.iter().map(|f| files::display_name(&f.path)).collect();
        assert_eq!(names, ["a.md", "c.html"]);
        assert_eq!(r.total, 4, "accents and case fold, and emphasis doesn't split a word");
        let a = &r.files[0].hits;
        assert_eq!(a.iter().map(|h| h.ordinal).collect::<Vec<_>>(), [0, 1, 2]);
        assert_eq!(a[1].snippet, "The cafe opens. A cafe link.", "markup is gone");
        assert_eq!(&a[1].snippet[a[1].range.clone()], "cafe");
        assert!(!r.capped);
    }

    #[test]
    fn matches_inside_and_after_inline_code_keep_their_ranges() {
        let (_dir, paths) = folder(&[("a.md", "See `Gauge` and GAUGE.\n\n`café` gauge\n")]);
        let cache = Cache::default();
        let results = search(&paths, "gAuGe", &cache, &never).unwrap();
        let matched: Vec<_> =
            results.files[0].hits.iter().map(|h| &h.snippet[h.range.clone()]).collect();
        assert_eq!(matched, ["Gauge", "GAUGE", "gauge"]);
        assert_eq!(search(&paths, "CAFE", &cache, &never).unwrap().total, 1);
    }

    #[test]
    fn ordinals_follow_find_in_the_document() {
        let (_dir, paths) = folder(&[(
            "a.md",
            "Alpha beta.\n\n- beta one\n- two beta\n\n| beta |\n|---|\n| x |\n",
        )]);
        let r = search(&paths, "beta", &Cache::default(), &never).unwrap();
        let loaded = crate::app::LoadedDoc::load(&paths[0], 0);
        let found = crate::reader::find(&loaded, "beta");
        assert_eq!(r.files[0].hits.len(), found.len());
    }

    #[test]
    fn snippets_are_one_line_around_the_match() {
        let text = "one two three four five six seven eight nine ten\nneedle and the rest";
        let at = text.find("needle").unwrap();
        let (line, range) = snippet(text, at..at + 6);
        assert_eq!(line, "…seven eight nine ten needle and the rest");
        assert_eq!(&line[range], "needle");
        let (line, range) = snippet("héllo wörld", 7..13);
        assert_eq!((line.as_str(), &line[range.clone()]), ("héllo wörld", "wörld"));
        let text = "aaaaaaaaaaaaaaaaaaaaa\u{2009}bb cc needle";
        let at = text.find("needle").unwrap();
        let (line, _) = snippet(text, at..at + 6);
        assert_eq!(line, "…bb cc needle", "a wide space is one character");
    }

    #[test]
    fn stops_at_the_cap() {
        let body = "word ".repeat(MAX_MATCHES + 10);
        let (_dir, paths) = folder(&[("a.md", &body), ("b.md", "word")]);
        let r = search(&paths, "word", &Cache::default(), &never).unwrap();
        assert_eq!(r.total, MAX_MATCHES);
        assert!(r.capped);
        assert_eq!(r.files.len(), 1);
    }

    #[test]
    fn skips_binary_and_cancels() {
        let (_dir, paths) = folder(&[("a.md", "word\0word"), ("b.md", "word")]);
        let r = search(&paths, "word", &Cache::default(), &never).unwrap();
        assert_eq!(r.files.len(), 1);
        assert_eq!(files::display_name(&r.files[0].path), "b.md");
        assert_eq!(search(&paths, "word", &Cache::default(), &|| true), None);
    }

    #[test]
    fn counts_the_documents_it_couldnt_search() {
        let (dir, mut paths) = folder(&[("a.md", "word"), ("big.md", "")]);
        std::fs::File::create(dir.join("big.md")).unwrap().set_len(MAX_BYTES + 1).unwrap();
        paths.push(dir.join("deleted.md"));
        let r = search(&paths, "word", &Cache::default(), &never).unwrap();
        assert_eq!((r.total, r.too_large, r.unread, r.searched), (1, 1, 0, 3));
    }

    #[cfg(unix)]
    #[test]
    fn skips_pipes_and_devices() {
        let (dir, mut paths) = folder(&[("b.md", "word")]);
        // A pipe would block the search forever; a device would fill memory.
        assert!(
            std::process::Command::new("mkfifo").arg(dir.join("a.md")).status().unwrap().success()
        );
        std::os::unix::fs::symlink("/dev/zero", dir.join("c.md")).unwrap();
        paths.insert(0, dir.join("a.md"));
        paths.push(dir.join("c.md"));
        let r = search(&paths, "word", &Cache::default(), &never).unwrap();
        assert_eq!(r.files.len(), 1);
        assert_eq!(files::display_name(&r.files[0].path), "b.md");
        assert_eq!(r.unread, 2);
    }

    #[test]
    fn edited_documents_are_read_again() {
        let (dir, paths) = folder(&[("a.md", "old words")]);
        let cache = Cache::default();
        assert_eq!(search(&paths, "new", &cache, &never).unwrap().total, 0);
        std::fs::write(dir.join("a.md"), "brand new words").unwrap();
        assert_eq!(search(&paths, "new", &cache, &never).unwrap().total, 1);
    }

    /// Two folders' documents edited, with either in front and the panel shown or hidden: whatever
    /// the panel shows once it has searched is what a first search finds.
    #[test]
    fn a_search_shown_again_finds_what_a_first_one_does() {
        const WORDS: [&str; 3] = ["one needle", "a needle and a needle", "a thread"];
        let run = |seed: u64| {
            let mut state = seed;
            let mut pick = |n: usize| {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                (state >> 33) as usize % n
            };
            let folders = [(); 2].map(|_| folder(&[("a.md", WORDS[0]), ("b.md", WORDS[2])]));
            let (mut fs, mut front, mut shown) = (FolderSearch::default(), 0, true);
            for step in 0..60 {
                match pick(6) {
                    0 => front = 1 - front,
                    1 | 2 => shown = !shown,
                    3 if shown => fs.query.replace_text(["needle", "thread"][pick(2)]),
                    _ => {
                        let edited = pick(2);
                        std::fs::write(&folders[edited].1[pick(2)], WORDS[pick(3)]).unwrap();
                        // Only the folder in front is heard of.
                        if edited == front {
                            fs.rescan();
                        }
                    }
                }
                let (dir, paths) = &folders[front];
                if !shown {
                    fs.poll_hidden(Some(&**dir));
                    assert!(fs.asked.is_some() || fs.cache.lock().unwrap().is_empty());
                    continue;
                }
                if pick(4) == 0 {
                    // The next step finds it waiting.
                    fs.poll(Some(&**dir), || paths.clone(), None);
                    continue;
                }
                while fs.poll(Some(&**dir), || paths.clone(), None) || fs.running {
                    std::thread::sleep(Duration::from_millis(2));
                }
                let query = fs.query.text.clone();
                let first = search(paths, &query, &Cache::default(), &never);
                assert_eq!(fs.results, first.filter(|_| !query.is_empty()), "{seed}, step {step}");
            }
        };
        std::thread::scope(|s| (1..=16).for_each(|seed| _ = s.spawn(move || run(seed))));
    }

    #[test]
    fn a_search_that_waits_as_the_panel_hides_starts_once_its_shown() {
        let (dir, paths) = folder(&[("a.md", "one needle")]);
        let mut fs = FolderSearch::default();
        fs.query.replace_text("needle");
        fs.rescan();
        let at = Instant::now();
        fs.poll(Some(&dir), || paths.clone(), None);
        fs.poll_hidden(Some(&dir));
        // A machine held up for that long had it start.
        if at.elapsed() < PAUSE {
            assert!(!fs.running);
            std::thread::sleep(PAUSE * 3);
            assert!(fs.done.lock().unwrap().is_none(), "it started");
        }
        fs.poll(Some(&dir), || paths.clone(), None);
        while fs.done.lock().unwrap().is_none() {
            std::thread::sleep(Duration::from_millis(5));
        }
        // One that did start is kept.
        fs.poll_hidden(Some(&dir));
        assert!(fs.poll(Some(&dir), || panic!("searched again"), None) && !fs.running);
        assert_eq!(fs.results.unwrap().total, 1);
    }

    #[test]
    fn a_newer_search_replaces_the_one_running() {
        let (dir, paths) = folder(&[("a.md", "apple banana"), ("b.md", "banana")]);
        let mut fs = FolderSearch::default();
        fs.query.replace_text("apple");
        assert!(fs.poll(Some(&*dir), || paths.clone(), None));
        assert!(fs.running);
        fs.query.replace_text("banana");
        fs.poll(Some(&*dir), || paths.clone(), None);
        for _ in 0..200 {
            if fs.poll(Some(&*dir), Vec::new, None) && !fs.running {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let r = fs.results.as_ref().expect("the second search finished");
        assert_eq!(r.files.len(), 2, "banana's results, not apple's");
        fs.query.replace_text("");
        fs.poll(Some(&*dir), Vec::new, None);
        assert_eq!(fs.results, None);
    }

    #[test]
    fn a_search_finishing_late_leaves_the_newer_ones_results() {
        let (done, current) = (Mutex::default(), AtomicU64::new(2));
        let newer = Results { total: 1, ..Results::default() };
        assert!(publish(&done, &current, 2, newer.clone()));
        assert!(!publish(&done, &current, 1, Results::default()));
        assert_eq!(done.lock().unwrap().take(), Some((2, newer)));
    }

    #[test]
    fn what_wasnt_searched_reads_as_a_sentence() {
        assert_eq!(too_large(1), "1 document was too large to search.");
        assert_eq!(too_large(1200), "1,200 documents were too large to search.");
        assert_eq!(documents(1) + " couldn’t be read.", "1 document couldn’t be read.");
    }

    #[test]
    fn counts_read_with_separators() {
        assert_eq!(count(7), "7");
        assert_eq!(count(2000), "2,000");
        assert_eq!(count(1234567), "1,234,567");
    }
}
