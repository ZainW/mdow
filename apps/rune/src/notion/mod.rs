//! Notion pages, read in Mdow. Notion's CLI, `ntn`, connects a workspace, or a personal access
//! token does. The titles of its pages are kept on this computer, so Quick Open searches them as
//! fast as files, and a page that's opened is saved as Markdown in a folder of its own, so tabs,
//! find and the companion treat it as any other document. Nothing is ever written to Notion.
//!
//! One connection serves every window. The network and the keychain are only touched on other
//! threads; each change they make bumps [`revision`] and wakes the windows, as `prefs` does.

pub mod api;
pub mod library;
pub mod markdown;
pub mod ntn;
pub mod settings;
#[cfg(test)]
pub mod tests;

use api::{Api, Error, Identity, Way};
use library::{Entry, Library, now, plain_id};
use ntn::{Login, Ntn};
use rune::SecretString;
use rune::credentials::Credentials;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::{Duration, Instant};

#[cfg_attr(test, allow(dead_code))]
const BASE: &str = "https://api.notion.com";
/// Where Notion makes personal access tokens.
pub const TOKENS_URL: &str = "https://www.notion.so/developers/tokens";
/// What a login of `ntn`'s that Notion doesn't take means.
const TURNED_DOWN: &str = "Notion didn’t accept ntn’s login. If connecting again doesn’t help, your workspace may not let it read pages: ask its admin.";
/// The keychain's name for the token.
const SERVICE: &str = "com.zain.mdow.notion";
/// How long a page read, or the list of titles, counts as current.
const FRESH: Duration = Duration::from_secs(30);
/// How long before every title is listed again, which drops the pages that are gone.
const RELIST: i64 = 24 * 60 * 60;
/// Requests for one listing, of 100 titles each.
const MAX_LISTED: usize = 100;
/// How long before `ntn` is looked for again.
const LOOKED: Duration = Duration::from_secs(10);
/// How long parts of a page that came wait for the others, to be shown together.
const TOGETHER: Duration = Duration::from_secs(2);
const PAGE_FILE: &str = "page.md";

/// A link to a page, from its address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub id: String,
}

impl Link {
    /// The page `url` is of. `None` for a database's address, which Mdow can't show.
    pub fn parse(url: &str) -> Option<Link> {
        let rest = url.trim();
        let rest =
            ["https://", "http://", "notion://"].iter().find_map(|s| rest.strip_prefix(s))?;
        let (host, rest) = rest.split_once('/')?;
        if !matches!(host, "notion.so" | "www.notion.so" | "app.notion.com" | "notion.com") {
            return None;
        }
        let rest = rest.split('#').next()?;
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        let id = |s: &str| {
            let s = plain_id(s);
            let from = s.len().checked_sub(32)?;
            let id = s.get(from..)?;
            id.bytes().all(|b| b.is_ascii_hexdigit()).then(|| id.to_string())
        };
        // A page peeked at over another one, or over a database.
        let param = |k: &str| query.split('&').find_map(|kv| kv.strip_prefix(k)?.strip_prefix('='));
        if let Some(id) = param("p").and_then(id) {
            return Some(Link { id });
        }
        if param("v").is_some() {
            return None;
        }
        id(path.trim_end_matches('/').rsplit('/').next()?).map(|id| Link { id })
    }
}

/// The address of page `id` in Notion.
pub fn page_url(id: &str) -> String {
    format!("https://www.notion.so/{id}")
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Off,
    Connecting,
    On,
    /// A workspace was connected, and its token is gone or stopped working.
    Expired,
}

/// What Settings shows of the connection.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Account {
    pub status: Status,
    pub workspace: String,
    pub pages: usize,
    /// The titles are being listed.
    pub listing: bool,
    /// Every title has been listed once.
    pub listed: bool,
    pub problem: Option<String>,
    /// Whether the token is in the keychain, and so outlives this run.
    pub kept: bool,
    /// Whether `ntn` is installed.
    pub has_ntn: bool,
    /// Whether the pages are read through `ntn`.
    pub by_ntn: bool,
    /// Whether `ntn`, and not a token, is what's connecting or has the `problem`.
    pub trying_ntn: bool,
    /// The code of the login to approve in the browser.
    pub code: Option<String>,
}

/// How reading a page is going, for one that isn't saved yet or couldn't be brought up to date.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reading {
    Loading,
    Failed(Error),
    Disconnected,
    Done,
}

impl Reading {
    pub fn is_under_way(&self) -> bool {
        matches!(self, Reading::Loading | Reading::Done)
    }
}

#[derive(Default)]
struct Page {
    busy: bool,
    done: Option<Instant>,
    error: Option<Error>,
}

#[derive(Default)]
struct Waiting {
    list: bool,
    search: Option<String>,
    reads: Vec<(String, bool)>,
}

#[derive(Default)]
struct State {
    revision: u64,
    /// Bumped as a connection starts or ends, so work begun for the last one is dropped.
    epoch: u64,
    /// Whether Settings has Notion on. Off, nothing is asked of Notion, and nothing offers to.
    on: bool,
    status: Status,
    /// What the status was before connecting.
    before: Status,
    way: Option<Arc<Way>>,
    /// A token read back from the keychain hasn't been checked against the library yet.
    unverified: bool,
    /// The check is under way.
    checking: bool,
    /// What was asked for while the token was being checked.
    waiting: Waiting,
    /// The token to take up when Notion is turned on again, if the keychain doesn't have it.
    resting: Option<Arc<Way>>,
    has_ntn: bool,
    looked: Option<Instant>,
    /// The login to approve, and whether the browser was sent to it.
    login: Option<(Login, bool)>,
    kept: bool,
    problem: Option<String>,
    trying_ntn: bool,
    library: Arc<Library>,
    listing: bool,
    listed: Option<Instant>,
    pages: HashMap<String, Page>,
    /// The search under way, and the last one's query and results.
    searching: Option<String>,
    found: Option<(String, Vec<String>)>,
    /// The last search got no answer, so it's worth asking again.
    search_failed: bool,
}

enum Checked {
    Passed { waiting: Waiting, recorded_owner: bool },
    Failed(Error),
    Stopped,
}

pub struct Notion {
    state: Mutex<State>,
    api: Api,
    root: PathBuf,
    credentials: Credentials,
    /// Stands in for the `ntn` on this computer: tests and headless runs keep away from that one.
    ntn: Option<Ntn>,
    /// Held while something is saved, so an older list never lands on a newer one, and nothing is
    /// written to a folder that's being deleted.
    saving: Mutex<()>,
}

#[cfg(not(test))]
fn shared() -> Arc<Notion> {
    static SHARED: std::sync::OnceLock<Arc<Notion>> = std::sync::OnceLock::new();
    SHARED
        .get_or_init(|| {
            // Headless runs keep away from the real pages, as `prefs` does from the settings.
            let root = if rune::is_headless() {
                std::env::temp_dir().join(format!("mdow-notion-{}", std::process::id()))
            } else {
                crate::platform::data_dir().join("notion")
            };
            Arc::new(Notion::new(BASE, root))
        })
        .clone()
}

// Tests run in parallel, each on its own thread, so each has its own connection.
#[cfg(test)]
thread_local! {
    static SHARED: std::cell::RefCell<Arc<Notion>> = std::cell::RefCell::new(Arc::new(
        // Nothing listens there.
        Notion::new("http://127.0.0.1:1", PathBuf::from("/nonexistent/mdow-notion")),
    ));
}

#[cfg(test)]
fn shared() -> Arc<Notion> {
    SHARED.with(|s| s.borrow().clone())
}

impl Notion {
    fn new(base: &str, root: PathBuf) -> Notion {
        Notion {
            state: Mutex::default(),
            api: Api::new(base),
            root,
            credentials: Credentials::system(),
            ntn: None,
            saving: Mutex::new(()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn spawn(self: &Arc<Self>, work: impl FnOnce(&Arc<Notion>) + Send + 'static) {
        let me = self.clone();
        let _ = std::thread::Builder::new().name("mdow-notion".into()).spawn(move || work(&me));
    }

    /// Changes the state, if the connection is still the one `epoch` is of.
    fn commit<R>(&self, epoch: u64, change: impl FnOnce(&mut State) -> R) -> Option<R> {
        let done = {
            let mut st = self.lock();
            (st.epoch == epoch).then(|| {
                st.revision += 1;
                change(&mut st)
            })
        };
        crate::windows::wake_all();
        done
    }

    fn library_file(&self) -> PathBuf {
        self.root.join("library.json")
    }

    fn page_file(&self, id: &str) -> PathBuf {
        self.root.join(id).join(PAGE_FILE)
    }

    fn save_library(&self, epoch: u64) {
        let _saving = self.saving.lock().unwrap_or_else(|e| e.into_inner());
        let library = {
            let st = self.lock();
            if st.epoch != epoch || st.library.workspace.is_empty() {
                return;
            }
            st.library.clone()
        };
        if let Ok(json) = serde_json::to_vec(&*library) {
            let _ = make_private(&self.root).and_then(|_| replace(&self.library_file(), &json));
        }
    }

    /// Reads the last run's titles, and takes up its connection if Notion is `on`.
    fn start(self: &Arc<Self>, on: bool) {
        let epoch = {
            let mut st = self.lock();
            if st.epoch > 0 {
                return;
            }
            (st.epoch, st.on) = (1, on);
            1
        };
        self.take_up(epoch);
    }

    /// Turns Notion on or off, if that changed. What's saved stays, and so does the login: it's
    /// taken up again when Notion is turned on again.
    fn follow(self: &Arc<Self>, on: bool) -> bool {
        let epoch = {
            let mut st = self.lock();
            if st.on == on {
                return false;
            }
            let unkept = if st.kept { None } else { st.way.take() };
            *st = State {
                revision: st.revision + 1,
                epoch: st.epoch + 1,
                on,
                resting: st.resting.take().or(unkept),
                has_ntn: st.has_ntn,
                looked: st.looked,
                library: st.library.clone(),
                ..State::default()
            };
            st.epoch
        };
        self.take_up(epoch);
        true
    }

    fn take_up(self: &Arc<Self>, epoch: u64) {
        self.spawn(move |n| {
            if n.lock().library.workspace.is_empty() {
                let Ok(json) = std::fs::read(n.library_file()) else { return };
                let Ok(mut library) = serde_json::from_slice::<Library>(&json) else { return };
                library.settle();
                n.commit(epoch, |st| st.library = Arc::new(library));
            }
            let to_find = n.commit(epoch, |st| {
                if !st.on {
                    return false;
                }
                let way = st.resting.take();
                st.unverified = matches!(way.as_deref(), Some(Way::Token(_)));
                st.checking = false;
                st.waiting = Waiting::default();
                st.way = way;
                st.status = if st.way.is_some() { Status::On } else { Status::Connecting };
                st.way.is_none()
            });
            if to_find != Some(true) {
                // Nothing, unless there's a token to ask with.
                n.list();
                return;
            }
            let (by_ntn, workspace) = {
                let st = n.lock();
                let pin = st.library.pinned.then(|| st.library.workspace.clone());
                (st.library.ntn, pin)
            };
            let way = if by_ntn {
                n.installed_ntn().map(|ntn| Way::Ntn(Ntn { workspace, ..ntn }))
            } else {
                let saved = n.credentials.read(SERVICE).ok().flatten();
                let token = saved.and_then(|c| String::from_utf8(c.secret().to_vec()).ok());
                token.map(|t| Way::Token(SecretString::from(t)))
            };
            let unverified = matches!(way.as_ref(), Some(Way::Token(_)));
            n.commit(epoch, |st| {
                st.status = if way.is_some() { Status::On } else { Status::Expired };
                if way.is_none() && by_ntn {
                    st.problem = Some("ntn isn’t on this computer any more.".into());
                }
                st.trying_ntn = by_ntn;
                st.kept = way.is_some();
                st.unverified = unverified;
                st.checking = false;
                st.waiting = Waiting::default();
                st.way = way.map(Arc::new);
            });
            n.list();
        });
    }

    /// Starts a connection over, and says which one it is.
    fn begin(&self, ntn: bool) -> u64 {
        let mut st = self.lock();
        if st.status != Status::Connecting {
            st.before = st.status;
        }
        st.epoch += 1;
        st.revision += 1;
        st.status = Status::Connecting;
        st.trying_ntn = ntn;
        (st.problem, st.login) = (None, None);
        st.unverified = false;
        st.checking = false;
        st.waiting = Waiting::default();
        // Work begun for the last connection no longer reports back.
        (st.listing, st.searching, st.found) = (false, None, None);
        st.epoch
    }

    fn connect(self: &Arc<Self>, token: SecretString) {
        let epoch = self.begin(false);
        crate::windows::wake_all();
        self.spawn(move |n| {
            let token = SecretString::from(token.expose_secret(|t| t.trim().to_string()));
            let way = Way::Token(token);
            let done = n.api.identity(&way).and_then(|who| n.adopt(epoch, way, who));
            n.connected(epoch, done);
        });
    }

    /// Connects with the login `ntn` has, or has it log in first.
    fn connect_ntn(self: &Arc<Self>) {
        let epoch = self.begin(true);
        crate::windows::wake_all();
        self.spawn(move |n| {
            let done = n.log_in(epoch).and_then(|(ntn, who)| {
                // Asked for by name, the workspace stays the same when `ntn` is set to another.
                let pinned = Ntn { workspace: Some(who.workspace.clone()), ..ntn.clone() };
                let ntn = match n.api.identity(&Way::Ntn(pinned.clone())) {
                    Ok(same) if same == who => pinned,
                    Ok(_) => return Err(Error::Changed),
                    // It doesn't know the workspace by the name Notion gives it.
                    Err(Error::Token) => ntn,
                    Err(e) => return Err(e),
                };
                n.adopt(epoch, Way::Ntn(ntn), who)
            });
            n.connected(epoch, done);
        });
    }

    /// `ntn`, logged in, and as whom.
    fn log_in(&self, epoch: u64) -> Result<(Ntn, Identity), Error> {
        let ntn = self
            .installed_ntn()
            .ok_or_else(|| Error::Other("ntn isn’t on this computer any more.".into()))?;
        let who = || self.api.identity(&Way::Ntn(ntn.clone()));
        let who = match who() {
            Err(Error::Token) => {
                let wanted = || self.lock().epoch == epoch;
                let login = ntn.login(wanted)?;
                self.commit(epoch, |st| st.login = Some((login, false)));
                ntn.approved(wanted)?;
                self.commit(epoch, |st| st.login = None);
                who()?
            }
            who => who?,
        };
        Ok((ntn, who))
    }

    fn installed_ntn(&self) -> Option<Ntn> {
        if cfg!(test) || rune::is_headless() {
            return self.ntn.clone();
        }
        ntn::find().map(|program| Ntn::new(program, None))
    }

    /// Looks for `ntn` on this computer, unless that was done just now.
    fn look_for_ntn(self: &Arc<Self>) {
        {
            let mut st = self.lock();
            if st.looked.is_some_and(|at| at.elapsed() < LOOKED) {
                return;
            }
            st.looked = Some(Instant::now());
        }
        self.spawn(|n| {
            let has = n.installed_ntn().is_some();
            let changed = {
                let mut st = n.lock();
                let changed = st.has_ntn != has;
                st.has_ntn = has;
                st.revision += u64::from(changed);
                changed
            };
            if changed {
                crate::windows::wake_all();
            }
        });
    }

    /// Makes `who`'s pages, read by `way`, the ones shown.
    fn adopt(&self, epoch: u64, way: Way, who: Identity) -> Result<(), Error> {
        // Another member's pages, or another workspace's, aren't this one's to read.
        if !self.lock().library.belongs_to(&who) {
            // A save under way would keep the folder from being deleted, or make it again.
            let _saving = self.saving.lock().unwrap_or_else(|e| e.into_inner());
            let cleared = self.commit(epoch, |st| {
                st.library = Arc::default();
                st.pages.clear();
                match std::fs::remove_dir_all(&self.root) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(Error::Other(
                        "Mdow couldn’t delete the pages saved for the last account.".into(),
                    )),
                    _ => Ok(()),
                }
            });
            // Nothing, if this connection was given up meanwhile.
            let Some(cleared) = cleared else { return Ok(()) };
            cleared?;
            self.forget_recents();
        }
        if self.lock().epoch != epoch {
            return Ok(());
        }
        let kept = match &way {
            Way::Token(token) => {
                let write = |t: &str| self.credentials.write(SERVICE, &who.name, t.as_bytes());
                let kept = token.expose_secret(write).is_ok();
                if !kept {
                    let _ = self.credentials.delete(SERVICE);
                }
                kept
            }
            Way::Ntn(_) => {
                let _ = self.credentials.delete(SERVICE);
                true
            }
        };
        self.commit(epoch, |st| {
            let library = Arc::make_mut(&mut st.library);
            (library.workspace, library.name) = (who.workspace, who.name);
            library.owner = who.owner;
            library.ntn = matches!(way, Way::Ntn(_));
            library.pinned = matches!(&way, Way::Ntn(ntn) if ntn.workspace.is_some());
            st.status = Status::On;
            st.kept = kept;
            st.unverified = false;
            st.checking = false;
            st.waiting = Waiting::default();
            st.way = Some(Arc::new(way));
            st.listed = None;
            // What failed for want of a connection can be read now.
            st.pages.retain(|_, p| p.busy);
            st.pages.values_mut().for_each(|p| p.busy = false);
        });
        Ok(())
    }

    /// Ends an attempt to connect.
    fn connected(self: &Arc<Self>, epoch: u64, done: Result<(), Error>) {
        match done {
            Ok(()) => {
                self.save_library(epoch);
                self.list();
            }
            Err(e) => {
                self.commit(epoch, |st| {
                    st.status = st.before;
                    st.login = None;
                    st.problem = Some(match (&e, st.trying_ntn) {
                        (Error::Token, true) => TURNED_DOWN.into(),
                        _ => e.to_string(),
                    });
                });
            }
        }
    }

    /// Gives up connecting.
    fn cancel(&self) {
        {
            let mut st = self.lock();
            if st.status != Status::Connecting {
                return;
            }
            st.epoch += 1;
            st.revision += 1;
            st.status = st.before;
            st.login = None;
        }
        crate::windows::wake_all();
    }

    /// `got`, if it's the connected member's. Each run of `ntn` may have another login, so whose it
    /// is is asked after it came, and before any of it is kept. A token is always the same member's.
    fn ours<T>(&self, way: &Way, got: Result<T, Error>) -> Result<T, Error> {
        // That a page is missing counts too: another member may just not see it.
        if matches!(way, Way::Token(_)) || !matches!(got, Ok(_) | Err(Error::Missing)) {
            return got;
        }
        let who = self.api.identity(way)?;
        if self.lock().library.belongs_to(&who) { got } else { Err(Error::Changed) }
    }

    fn forget_recents(&self) {
        crate::prefs::update(|p| p.recents.retain(|r| self.id_of(r).is_none()));
    }

    /// Forgets the token, the titles and the saved pages.
    fn disconnect(self: &Arc<Self>) {
        let epoch = {
            let mut st = self.lock();
            let _ = std::fs::remove_dir_all(&self.root);
            *st = State {
                revision: st.revision + 1,
                epoch: st.epoch + 1,
                on: st.on,
                has_ntn: st.has_ntn,
                looked: st.looked,
                ..State::default()
            };
            st.epoch
        };
        self.forget_recents();
        crate::windows::wake_all();
        self.spawn(move |n| {
            // A save under way when the folder went would have made it again.
            let _saving = n.saving.lock().unwrap_or_else(|e| e.into_inner());
            if n.lock().epoch == epoch {
                let _ = n.credentials.delete(SERVICE);
                let _ = std::fs::remove_dir_all(&n.root);
            }
        });
    }

    /// Notes what a request that failed says about the connection.
    fn failed(&self, epoch: u64, error: &Error) {
        if matches!(error, Error::Token | Error::Changed) {
            self.commit(epoch, |st| {
                st.status = Status::Expired;
                st.way = None;
                st.unverified = false;
                st.checking = false;
                st.waiting = Waiting::default();
                st.problem = match error {
                    Error::Changed => Some(error.to_string()),
                    _ => st.library.ntn.then(|| TURNED_DOWN.into()),
                };
            });
        }
    }

    /// Checks a token read back from the keychain against the library before using it.
    fn check_resume(self: &Arc<Self>) {
        let (epoch, way) = {
            let mut st = self.lock();
            if !st.unverified || st.checking {
                return;
            }
            let Some(way) = st.way.clone() else { return };
            if !matches!(*way, Way::Token(_)) {
                return;
            }
            st.checking = true;
            st.revision += 1;
            (st.epoch, way)
        };
        self.spawn(move |n| {
            let got = n.api.identity(&way);
            let checked = n.commit(epoch, |st| {
                st.checking = false;
                match got {
                    Ok(who) => {
                        if st.library.matches_resume(&who) {
                            let recorded_owner =
                                st.library.owner.is_empty() && !who.owner.is_empty();
                            if recorded_owner {
                                Arc::make_mut(&mut st.library).owner = who.owner;
                            }
                            st.unverified = false;
                            let waiting = std::mem::take(&mut st.waiting);
                            Checked::Passed { waiting, recorded_owner }
                        } else {
                            st.status = Status::Expired;
                            st.way = None;
                            st.problem = None;
                            st.unverified = false;
                            st.waiting = Waiting::default();
                            st.listing = false;
                            Checked::Stopped
                        }
                    }
                    Err(e) => {
                        if matches!(e, Error::Token | Error::Changed) {
                            st.status = Status::Expired;
                            st.way = None;
                            st.problem = None;
                            st.unverified = false;
                            st.waiting = Waiting::default();
                            st.listing = false;
                            Checked::Stopped
                        } else {
                            let waiting = std::mem::take(&mut st.waiting);
                            let now = Instant::now();
                            for (id, _) in &waiting.reads {
                                let page = st.pages.entry(id.clone()).or_default();
                                page.busy = false;
                                page.done = Some(now);
                                page.error = Some(e.clone());
                            }
                            if let Some(query) = waiting.search {
                                st.searching = None;
                                st.found = Some((query, Vec::new()));
                                st.search_failed = true;
                            }
                            Checked::Failed(e)
                        }
                    }
                }
            });
            let Some(checked) = checked else { return };
            match checked {
                Checked::Passed { waiting, recorded_owner } => {
                    if recorded_owner {
                        n.save_library(epoch);
                    }
                    if waiting.list {
                        n.list();
                    }
                    if let Some(query) = waiting.search {
                        n.search(&query);
                    }
                    for (id, force) in waiting.reads {
                        n.read(&id, force);
                    }
                }
                Checked::Failed(error) => {
                    n.failed(epoch, &error);
                    n.save_library(epoch);
                }
                Checked::Stopped => {}
            }
        });
    }

    /// Brings the titles up to date: the ones changed since the last time, or all of them.
    fn list(self: &Arc<Self>) {
        let job = {
            let mut st = self.lock();
            if st.unverified {
                if !st.waiting.list {
                    st.waiting.list = true;
                    st.revision += 1;
                }
                None
            } else {
                let fresh = st.listed.is_some_and(|at| at.elapsed() < FRESH);
                let Some(way) = st.way.clone().filter(|_| !st.listing && !fresh) else { return };
                st.listing = true;
                st.revision += 1;
                let full = st.library.listed == 0 || now() - st.library.listed > RELIST;
                // Notion rounds times to the minute, and indexes an edit a little after it's made.
                Some((st.epoch, way, full, st.library.newest() - 120))
            }
        };
        let Some((epoch, way, full, since)) = job else {
            self.check_resume();
            return;
        };
        self.spawn(move |n| {
            let started = now();
            let mut seen = HashSet::new();
            let mut from: Option<String> = None;
            let mut whole = false;
            let mut error = None;
            for _ in 0..MAX_LISTED {
                let found = match n.ours(&way, n.api.search(&way, "", from.as_deref())) {
                    Ok(found) => found,
                    Err(e) => {
                        error = Some(e);
                        break;
                    }
                };
                let caught_up = !full && found.entries.last().is_some_and(|e| e.edited < since);
                seen.extend(found.entries.iter().map(|e| e.id.clone()));
                let added = n.commit(epoch, |st| Arc::make_mut(&mut st.library).add(found.entries));
                if added.is_none() {
                    return;
                }
                from = found.next;
                whole = from.is_none();
                if whole || caught_up {
                    break;
                }
            }
            n.commit(epoch, |st| {
                st.listing = false;
                st.listed = Some(Instant::now());
                if full && error.is_none() {
                    let library = Arc::make_mut(&mut st.library);
                    library.listed = started;
                    if whole {
                        library.retain(|e| e.opened > 0 || seen.contains(&e.id));
                    }
                }
            });
            if let Some(e) = &error {
                n.failed(epoch, e);
            }
            n.save_library(epoch);
        });
    }

    /// Asks Notion for pages by title: ones the list doesn't have, or that it finds by other
    /// words.
    fn search(self: &Arc<Self>, query: &str) {
        let query = query.to_string();
        let job = {
            let mut st = self.lock();
            let done = st.found.as_ref().is_some_and(|(q, _)| *q == query);
            if done || st.searching.as_ref() == Some(&query) {
                return;
            }
            let Some(way) = st.way.clone() else { return };
            if st.unverified {
                if st.waiting.search.as_deref() != Some(query.as_str()) {
                    st.waiting.search = Some(query.clone());
                    st.revision += 1;
                }
                None
            } else {
                st.searching = Some(query.clone());
                st.revision += 1;
                Some((st.epoch, way))
            }
        };
        let Some((epoch, way)) = job else {
            self.check_resume();
            return;
        };
        self.spawn(move |n| {
            let found = n.ours(&way, n.api.search(&way, &query, None));
            n.commit(epoch, |st| {
                let entries = found.as_ref().map(|f| f.entries.clone()).unwrap_or_default();
                let ids = entries.iter().map(|e| e.id.clone()).collect();
                Arc::make_mut(&mut st.library).add(entries);
                // Unless another search began since.
                if st.searching.as_ref() == Some(&query) {
                    st.searching = None;
                    st.found = Some((query, ids));
                    st.search_failed = found.is_err();
                }
            });
            if let Err(e) = &found {
                n.failed(epoch, e);
            }
        });
    }

    /// Reads page `id` again unless that was done just now, or in any case with `anyway`.
    fn read(self: &Arc<Self>, id: &str, anyway: bool) {
        let id = id.to_string();
        let job = {
            let mut st = self.lock();
            let Some(way) = st.way.clone() else { return };
            let page = st.pages.get(&id);
            let fresh = page.and_then(|p| p.done).is_some_and(|at| at.elapsed() < FRESH);
            if page.is_some_and(|p| p.busy) || (fresh && !anyway) {
                return;
            }
            if st.unverified {
                if let Some(entry) = st.waiting.reads.iter_mut().find(|(read, _)| *read == id) {
                    entry.1 |= anyway;
                } else {
                    st.waiting.reads.push((id.clone(), anyway));
                    st.revision += 1;
                }
                None
            } else {
                let page = st.pages.entry(id.clone()).or_default();
                page.busy = true;
                page.error = None;
                st.revision += 1;
                Some((st.epoch, way))
            }
        };
        let Some((epoch, way)) = job else {
            self.check_resume();
            return;
        };
        crate::windows::wake_all();
        self.spawn(move |n| {
            let result = n.download(epoch, &way, &id);
            n.commit(epoch, |st| {
                if result == Err(Error::Missing) && !n.page_file(&id).is_file() {
                    Arc::make_mut(&mut st.library).retain(|e| e.id != id);
                }
                let error = result.clone().err();
                st.pages
                    .insert(id.clone(), Page { busy: false, done: Some(Instant::now()), error });
            });
            if let Err(e) = &result {
                n.failed(epoch, e);
            }
            n.save_library(epoch);
        });
    }

    /// Saves page `id`: its text first, so it shows at once, then the parts Notion left out of it
    /// and its pictures, as they come.
    fn download(&self, epoch: u64, way: &Way, id: &str) -> Result<(), Error> {
        let (page, text) = std::thread::scope(|s| {
            let page = s.spawn(|| self.api.page(way, id));
            let text = self.api.markdown(&|| self.wants(epoch), way, id);
            (page.join().unwrap_or(Err(Error::Offline)), text)
        });
        let (page, (text, left_out)) = self.ours(way, page.and_then(|page| Ok((page, text?))))?;
        let title = page.title.clone();
        let known = self.commit(epoch, |st| Arc::make_mut(&mut st.library).add(vec![page]));
        // The connection ended, or Notion was turned off meanwhile.
        if known.is_none() {
            return Ok(());
        }
        std::thread::scope(|s| {
            let (ask, asked) = mpsc::channel();
            let mut seen = HashSet::new();
            // Owns `ask`: once it's gone, there are no more pictures to wait for.
            let save = move |text: &str, awaited: &[String]| -> Result<(), Error> {
                for (url, name) in self.save_page(epoch, id, &title, text, awaited)? {
                    if seen.insert(name.clone()) {
                        let _ = ask.send((url, self.root.join(id).join(name)));
                    }
                }
                Ok(())
            };
            let agent = api::pictures();
            at_once(s, asked.into_iter(), move |(url, file): (String, PathBuf)| {
                if self.lock().epoch == epoch
                    && !file.is_file()
                    && let Some(bytes) = api::picture(&agent, &url)
                {
                    // The window looks for it again on the new revision.
                    self.keep(epoch, &file, &bytes);
                }
            });
            self.complete(s, epoch, way, text, left_out, save)
        })
    }

    /// Whether the connection `epoch` is of is still there to ask with.
    fn wants(&self, epoch: u64) -> bool {
        let st = self.lock();
        st.epoch == epoch && st.way.is_some()
    }

    /// Has `save` keep `text` as it is, and again with the parts that were `left_out`. One that
    /// can't be had for now is an error, though what did come is kept.
    fn complete<'s>(
        &'s self,
        s: &'s std::thread::Scope<'s, '_>,
        epoch: u64,
        way: &'s Way,
        mut text: String,
        left_out: Vec<String>,
        mut save: impl FnMut(&str, &[String]) -> Result<(), Error>,
    ) -> Result<(), Error> {
        save(&text, &left_out)?;
        if left_out.is_empty() {
            return Ok(());
        }
        let mut awaited = left_out.clone();
        let (told, parts) = mpsc::channel();
        at_once(s, left_out.into_iter(), move |id| {
            let wanted = || self.wants(epoch);
            if wanted() {
                let part = self.api.part(&wanted, way, &id);
                // One is enough to know that the login stopped working.
                if let Err(e) = &part {
                    self.failed(epoch, e);
                }
                let _ = told.send((id, part));
            }
        });
        let mut failed = None;
        let mut came = Vec::new();
        let mut due = Instant::now() + TOGETHER;
        loop {
            let next = parts.recv_timeout(due.saturating_duration_since(Instant::now()));
            let last = match next {
                Ok((id, Ok(part))) => {
                    came.push((id, Some(part)));
                    continue;
                }
                // Nothing here may see it, and that won't change by asking again.
                Ok((id, Err(Error::Missing | Error::Other(_)))) => {
                    came.push((id, None));
                    continue;
                }
                Ok((_, Err(e))) => {
                    failed = Some(e);
                    continue;
                }
                Err(e) => e == mpsc::RecvTimeoutError::Disconnected,
            };
            due = Instant::now() + TOGETHER;
            if !came.is_empty() {
                self.ours(way, Ok(()))?;
                for (id, part) in came.drain(..) {
                    if let Some(part) = part {
                        api::put_in(&mut text, &id, &part);
                    }
                    awaited.retain(|other| *other != id);
                }
                save(&text, &awaited)?;
            }
            if last {
                return failed.map_or(Ok(()), Err);
            }
        }
    }

    /// Saves `text`, what there is of page `id` without the parts `awaited`, and returns its
    /// pictures. A saved copy that has more of the page is left alone.
    fn save_page(
        &self,
        epoch: u64,
        id: &str,
        title: &str,
        text: &str,
        awaited: &[String],
    ) -> Result<Vec<(String, String)>, Error> {
        let converted = {
            let library = self.lock().library.clone();
            let title_of = |id: &str| {
                library.get(id).map(|e| e.title.clone()).filter(|title| !title.is_empty())
            };
            let cx = markdown::Context { page_url: &page_url(id), title_of: &title_of, awaited };
            markdown::convert(text, &cx)
        };
        let text = format!("# {}\n\n{}", markdown::escape(title), converted.text);
        let file = self.page_file(id);
        let gaps = |text: &str| text.matches(markdown::AWAITED).count();
        let kept = std::fs::read(&file).ok();
        let kept = kept.as_deref().map(String::from_utf8_lossy);
        if kept.as_ref().is_some_and(|kept| gaps(kept) < gaps(&text)) {
            return Ok(converted.images);
        }
        // Saved again only if it changed, so nothing reloads for no reason.
        if kept.is_none_or(|kept| kept != text)
            && let Some(Err(_)) = self.keep(epoch, &file, text.as_bytes())
        {
            return Err(Error::Other("Mdow couldn’t save the page on this computer.".into()));
        }
        if gaps(&text) == 0 {
            self.drop_pictures(epoch, id, &converted.images);
        }
        Ok(converted.images)
    }

    /// Deletes the pictures page `id` no longer has.
    fn drop_pictures(&self, epoch: u64, id: &str, images: &[(String, String)]) {
        let _saving = self.saving.lock().unwrap_or_else(|e| e.into_inner());
        if self.lock().epoch != epoch {
            return;
        }
        let names: HashSet<&str> = images.iter().map(|(_, name)| name.as_str()).collect();
        for old in std::fs::read_dir(self.root.join(id)).into_iter().flatten().flatten() {
            let name = old.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("image-") && !names.contains(&*name) {
                let _ = std::fs::remove_file(old.path());
            }
        }
    }

    /// Writes one of a page's files, or nothing if the connection ended meanwhile. The window waits
    /// for the state, and the disk may be slow, so that's held only for the last step.
    fn keep(&self, epoch: u64, file: &Path, bytes: &[u8]) -> Option<std::io::Result<()>> {
        let _saving = self.saving.lock().unwrap_or_else(|e| e.into_inner());
        if self.lock().epoch != epoch {
            return None;
        }
        let written = make_private(&self.root)
            .and_then(|_| std::fs::create_dir_all(file.parent().unwrap_or(&self.root)))
            .and_then(|_| stage(file, bytes));
        match written {
            Ok(staged) => self.commit(epoch, |_| std::fs::rename(staged, file)),
            Err(e) => Some(Err(e)),
        }
    }

    /// The page saved at `path`.
    fn id_of(&self, path: &Path) -> Option<String> {
        let mut parts = path.strip_prefix(&self.root).ok()?.iter();
        let id = parts.next()?.to_str()?;
        (parts.next()? == PAGE_FILE && parts.next().is_none()).then(|| id.to_string())
    }
}

/// Makes folder `dir`, for the user's eyes only.
fn make_private(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Writes `file` whole or not at all: it may be read, or the app quit, at any moment.
fn replace(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::rename(stage(file, bytes)?, file)
}

/// Writes what's to become `file` beside it.
fn stage(file: &Path, bytes: &[u8]) -> std::io::Result<PathBuf> {
    let mut staged = file.as_os_str().to_owned();
    staged.push(".new");
    std::fs::write(&staged, bytes)?;
    Ok(staged.into())
}

/// Has a few threads do `work` on `jobs`, each taking the next one as soon as it's free.
fn at_once<'s, T: 's>(
    s: &'s std::thread::Scope<'s, '_>,
    jobs: impl Iterator<Item = T> + Send + 's,
    work: impl Fn(T) + Send + Sync + 's,
) {
    let shared = Arc::new((Mutex::new(jobs), work));
    for _ in 0..api::AT_ONCE {
        let shared = shared.clone();
        s.spawn(move || {
            let (jobs, work) = &*shared;
            let next = || jobs.lock().unwrap_or_else(|e| e.into_inner()).next();
            while let Some(job) = next() {
                work(job);
            }
        });
    }
}

/// Stands in for a workspace, for headless pictures of the app.
pub fn demo() {
    turn_on();
    let n = shared();
    let mut st = n.lock();
    let library = Arc::make_mut(&mut st.library);
    (library.workspace, library.name) = ("demo".into(), "Acme".into());
    let page = |id: &str, title: &str, parent: Option<&str>, hours: i64| Entry {
        id: id.repeat(32),
        title: title.into(),
        parent: parent.map(|p| p.repeat(32)),
        edited: now() - hours * 3600,
        ..Entry::default()
    };
    library.add(vec![
        page("1", "Move ingest from polling to queues", Some("8"), 2),
        page("2", "Ingest on-call runbook", Some("9"), 26),
        page("3", "Weekly notes", None, 5),
        page("4", "Q1 planning: data platform", Some("9"), 90),
        page("5", "How we write proposals", Some("8"), 2200),
        page("8", "Proposals", Some("9"), 3),
        page("9", "Engineering", None, 700),
    ]);
    library.listed = now();
    (st.status, st.kept) = (Status::On, true);
    st.revision += 1;
    let page = n.page_file(&"1".repeat(32));
    let _ = std::fs::create_dir_all(page.parent().unwrap_or(&n.root));
    let _ = std::fs::write(page, include_str!("demo.md"));
}

/// `ntn` is here, and asks for its login to be approved.
pub fn demo_login() {
    turn_on();
    let n = shared();
    let mut st = n.lock();
    (st.has_ntn, st.looked) = (true, Some(Instant::now()));
    (st.status, st.trying_ntn) = (Status::Connecting, true);
    let login = Login { url: "https://app.notion.com".into(), code: "PE7-XCD".into() };
    st.login = Some((login, true));
    st.revision += 1;
}

/// `ntn` is here, and nothing is connected.
pub fn demo_ntn() {
    turn_on();
    let n = shared();
    let mut st = n.lock();
    (st.has_ntn, st.looked) = (true, Some(Instant::now()));
    st.revision += 1;
}

/// The same workspace, once its token has stopped working.
pub fn demo_expired() {
    demo();
    shared().lock().status = Status::Expired;
}

// MARK: For the windows

/// Takes up the last run's connection, once.
pub fn start() {
    if !rune::is_headless() && !cfg!(test) {
        shared().start(crate::prefs::get().experimental_notion);
    }
}

/// Whether Settings has Notion on.
pub fn is_on() -> bool {
    shared().lock().on
}

/// Turns Notion on or off as Settings has it, and says whether that's a change.
pub fn follow(on: bool) -> bool {
    shared().follow(on)
}

/// Has Notion on, for headless pictures and tests.
pub fn turn_on() {
    crate::prefs::update(|p| p.experimental_notion = true);
    shared().lock().on = true;
}

/// Changes with anything the functions here return.
pub fn revision() -> u64 {
    shared().lock().revision
}

pub fn account() -> Account {
    let n = shared();
    let st = n.lock();
    Account {
        status: st.status,
        workspace: st.library.name.clone(),
        pages: st.library.pages().count(),
        listing: st.listing || st.waiting.list,
        listed: st.library.listed > 0,
        problem: st.problem.clone(),
        kept: st.kept,
        has_ntn: st.has_ntn,
        by_ntn: st.library.ntn,
        trying_ntn: st.trying_ntn,
        code: st.login.as_ref().map(|(login, _)| login.code.clone()),
    }
}

/// Looks for `ntn`, for Settings to offer.
pub fn look_for_ntn() {
    if is_on() {
        shared().look_for_ntn();
    }
}

/// Connects through `ntn`, with the login it has or a new one.
pub fn connect_ntn() {
    shared().connect_ntn();
}

/// Gives up connecting.
pub fn cancel() {
    shared().cancel();
}

/// The login's address, for the browser; with `again`, though it was opened before.
pub fn login_to_open(again: bool) -> Option<String> {
    let n = shared();
    let mut st = n.lock();
    let (login, opened) = st.login.as_mut()?;
    (again || !std::mem::replace(opened, true)).then(|| login.url.clone())
}

pub fn status() -> Status {
    shared().lock().status
}

pub fn connect(token: SecretString) {
    shared().connect(token);
}

pub fn disconnect() {
    shared().disconnect();
}

/// The titles as they stand.
pub fn library() -> Arc<Library> {
    shared().lock().library.clone()
}

/// The titles to search: none while Notion is off.
pub fn titles() -> Arc<Library> {
    if is_on() { library() } else { Arc::default() }
}

/// Brings the titles up to date, if that wasn't done just now.
pub fn list() {
    shared().list();
}

/// Whether `query` is enough to ask Notion for: one letter finds too much.
pub fn searchable(query: &str) -> bool {
    status() == Status::On && query.trim().chars().count() > 1 && Link::parse(query).is_none()
}

/// Lets go of a search that failed, as someone types it again.
pub fn search_again() {
    let n = shared();
    let mut st = n.lock();
    if std::mem::take(&mut st.search_failed) {
        st.found = None;
    }
}

/// Asks Notion itself for `query`; [`found`] has the answer.
pub fn search(query: &str) {
    shared().search(query);
}

/// The pages Notion found for `query`, or `None` until it has answered.
pub fn found(query: &str) -> Option<Vec<Entry>> {
    let n = shared();
    let st = n.lock();
    let (_, ids) = st.found.as_ref().filter(|(q, _)| q == query)?;
    let pages = ids.iter().filter_map(|id| st.library.get(id));
    Some(pages.filter(|e| e.kind != library::Kind::Database).cloned().collect())
}

/// Reads page `id` again unless that was done just now, or in any case with `anyway`.
pub fn read(id: &str, anyway: bool) {
    shared().read(id, anyway);
}

/// Notes that page `id` was opened, so it's offered first.
pub fn opened(id: &str) {
    let n = shared();
    let mut st = n.lock();
    if st.status != Status::Off {
        Arc::make_mut(&mut st.library).opened(id, now());
    }
    // One that couldn't be read, or not all of it, is worth asking for again at once.
    if let Some(page) = st.pages.get_mut(id).filter(|p| p.error.is_some()) {
        page.done = None;
    }
}

pub fn reading(id: &str) -> Reading {
    let n = shared();
    let st = n.lock();
    let page = st.pages.get(id);
    match page.and_then(|p| p.error.clone()) {
        _ if matches!(st.status, Status::Off | Status::Expired) => Reading::Disconnected,
        Some(error) => Reading::Failed(error),
        None if page.is_some_and(|p| p.done.is_some() && !p.busy) => Reading::Done,
        None => Reading::Loading,
    }
}

/// The page saved at `path`, if it's one of Notion's.
pub fn page_id(path: &Path) -> Option<String> {
    shared().id_of(path)
}

/// Where page `id` is, or will be, saved.
pub fn page_path(id: &str) -> PathBuf {
    shared().page_file(id)
}

/// Whether `path` is a page's picture that's still being fetched.
pub fn awaits(path: &Path) -> bool {
    let n = shared();
    let Ok(rest) = path.strip_prefix(&n.root) else { return false };
    let id = rest.iter().next().unwrap_or_default().to_string_lossy();
    let st = n.lock();
    let busy = st.pages.get(&*id).is_some_and(|p| p.busy)
        || st.waiting.reads.iter().any(|(read, _)| *read == *id);
    drop(st);
    busy && !path.is_file()
}

/// Whether `path` is a page's picture that has been fetched.
pub fn arrived(path: &Path) -> bool {
    holds(path) && path.is_file()
}

/// Whether `path` is among the saved pages.
pub fn holds(path: &Path) -> bool {
    path.starts_with(&shared().root)
}

/// The title of the page saved at `path`.
pub fn title(path: &Path) -> Option<String> {
    let id = page_id(path)?;
    let known = library().get(&id).map(|e| e.title.clone()).filter(|t| !t.is_empty());
    // The titles may not have been read yet, just after launch.
    let saved = || {
        use std::io::BufRead;
        let mut line = String::new();
        std::io::BufReader::new(std::fs::File::open(path).ok()?).read_line(&mut line).ok()?;
        Some(line.strip_prefix("# ")?.trim().replace('\\', ""))
    };
    Some(known.or_else(saved).unwrap_or_else(|| "Notion page".into()))
}

/// Where the page saved at `path` lives: "Notion / Engineering".
pub fn place(path: &Path) -> Option<String> {
    let id = page_id(path)?;
    let library = library();
    let place = library.get(&id).map(|e| library.place(e)).unwrap_or_default();
    Some(if place.is_empty() { "Notion".into() } else { format!("Notion / {place}") })
}
