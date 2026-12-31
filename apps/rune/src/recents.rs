//! What the recents are on the disk now: a document, a folder, or gone. One on a network share may
//! take seconds to answer, or never, so a thread asks, and what's drawn goes by the last answers.

use crate::files;
use std::collections::HashMap;
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Folder,
    Gone,
}

/// The last answers.
#[derive(Clone, Default, PartialEq)]
pub struct Known(HashMap<PathBuf, Kind>);

impl Known {
    /// What `path` was when last asked about. Until then it's taken to be there, and to be what
    /// its name says.
    pub fn kind(&self, path: &Path) -> Kind {
        let named = if files::is_document(path) { Kind::File } else { Kind::Folder };
        self.0.get(path).copied().unwrap_or(named)
    }
}

fn on_disk(path: &Path) -> Kind {
    match std::fs::metadata(path) {
        Ok(m) if m.is_file() => Kind::File,
        Ok(m) if m.is_dir() => Kind::Folder,
        _ => Kind::Gone,
    }
}

/// How long the window waits for the answers. This computer's own disk takes far less, so what's
/// drawn next is right; a share gets no more of anyone's time than this.
const WAIT: Duration = Duration::from_millis(4);

pub const ALL: usize = usize::MAX;

#[derive(Default)]
struct State {
    known: Arc<Known>,
    /// Bumped when an answer isn't what `known` had.
    revision: u64,
    /// What to ask about next. Left here while nothing's `asking` if the thread died.
    wanted: Option<Wanted>,
    asking: bool,
}

/// These, until `enough` of them are there.
struct Wanted {
    paths: Vec<PathBuf>,
    enough: usize,
}

type Disk = Box<dyn Fn(&Path) -> Kind + Send + Sync>;
type Start = fn(Box<dyn FnOnce() + Send>) -> std::io::Result<()>;

fn on_a_thread(work: Box<dyn FnOnce() + Send>) -> std::io::Result<()> {
    std::thread::Builder::new().name("mdow-recents".into()).spawn(work).map(drop)
}

struct Recents {
    state: Mutex<State>,
    done: Condvar,
    disk: Disk,
    wait: Duration,
    start: Start,
}

impl Recents {
    fn new(disk: Disk, wait: Duration, start: Start) -> Arc<Recents> {
        Arc::new(Recents { state: Default::default(), done: Condvar::new(), disk, wait, start })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether a thread began for `paths`. There's one at a time: a busy one goes on to them.
    fn ask(self: &Arc<Self>, paths: &[PathBuf], enough: usize) -> bool {
        let mut st = self.lock();
        let enough = st.wanted.take().map_or(enough, |before| before.enough.max(enough));
        st.wanted = Some(Wanted { paths: paths.to_vec(), enough });
        Arc::make_mut(&mut st.known).0.retain(|path, _| paths.contains(path));
        if std::mem::replace(&mut st.asking, true) {
            return false;
        }
        drop(st);
        let me = self.clone();
        if (self.start)(Box::new(move || me.answer())).is_err() {
            self.answer();
            return false;
        }
        true
    }

    fn look(self: &Arc<Self>, paths: &[PathBuf], enough: usize) {
        // A thread that was busy may be stuck: it isn't waited for again.
        if self.ask(paths, enough) {
            let _ = self.done.wait_timeout_while(self.lock(), self.wait, |st| st.asking);
        }
    }

    fn note(&self, path: &Path, kind: Kind) {
        let mut st = self.lock();
        let news = st.known.kind(path) != kind;
        Arc::make_mut(&mut st.known).0.insert(path.into(), kind);
        st.revision += u64::from(news);
        drop(st);
        if news {
            crate::windows::wake_all();
        }
    }

    fn answer(&self) {
        let mut st = self.lock();
        while let Some(wanted) = st.wanted.take() {
            drop(st);
            let asked = std::panic::catch_unwind(AssertUnwindSafe(|| self.ask_disk(&wanted)));
            st = self.lock();
            if asked.is_err() {
                st.wanted.get_or_insert(wanted);
                crate::windows::wake_all();
                break;
            }
        }
        st.asking = false;
        self.done.notify_all();
    }

    fn ask_disk(&self, wanted: &Wanted) {
        let mut there = 0;
        // Each answer counts as it comes: the next may never.
        for path in &wanted.paths {
            if there == wanted.enough {
                break;
            }
            let kind = (self.disk)(path);
            there += usize::from(kind != Kind::Gone);
            self.note(path, kind);
        }
    }

    fn revision(&self) -> u64 {
        let mut st = self.lock();
        // The thread died: this one asks.
        if !st.asking
            && let Some(wanted) = st.wanted.take()
        {
            drop(st);
            self.ask_disk(&wanted);
            st = self.lock();
        }
        st.revision
    }
}

#[cfg(not(test))]
static SHARED: std::sync::LazyLock<Arc<Recents>> =
    std::sync::LazyLock::new(|| Recents::new(Box::new(on_disk), WAIT, on_a_thread));
// Tests run in parallel, each on its own thread, so each has its own.
#[cfg(test)]
thread_local! {
    static SHARED: std::cell::RefCell<Arc<Recents>> =
        std::cell::RefCell::new(Recents::new(Box::new(on_disk), WAIT, on_a_thread));
}

fn shared() -> Arc<Recents> {
    #[cfg(not(test))]
    return SHARED.clone();
    #[cfg(test)]
    SHARED.with_borrow(Arc::clone)
}

/// Asks again what each of `paths` is, until `enough` of them are there, and waits a moment for
/// the answers.
pub fn look(paths: &[PathBuf], enough: usize) {
    if !paths.is_empty() {
        shared().look(paths, enough);
    }
}

/// Asks about all of `paths` without the wait.
pub fn ask(paths: &[PathBuf]) {
    if !paths.is_empty() {
        shared().ask(paths, ALL);
    }
}

/// Notes that document `path` was opened: it's there, whatever its name, and however long the
/// thread is held up elsewhere.
pub fn opened(path: &Path) {
    shared().note(path, Kind::File);
}

pub fn known() -> Arc<Known> {
    shared().lock().known.clone()
}

pub fn revision() -> u64 {
    shared().revision()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{App, Cmd};
    use crate::prefs::{self, SidebarMode};
    use crate::quick_open::Action;
    use rune::{Env, Key, KeyEvent, Mods, Runtime};
    use std::thread::ThreadId;

    /// A share that answers only while it isn't held, and notes who asks.
    #[derive(Default)]
    struct Share {
        held: Mutex<bool>,
        let_go: Condvar,
        gone: Mutex<Vec<PathBuf>>,
        asked: Mutex<Vec<(ThreadId, PathBuf)>>,
        question: Condvar,
    }

    impl Share {
        fn held() -> Arc<Share> {
            let share = Arc::new(Share { held: Mutex::new(true), ..Share::default() });
            let disk = share.clone();
            serve(move |path| disk.answer(path), Duration::ZERO);
            share
        }

        fn answer(&self, path: &Path) -> Kind {
            self.asked.lock().unwrap().push((std::thread::current().id(), path.into()));
            self.question.notify_all();
            drop(self.let_go.wait_while(self.held.lock().unwrap(), |held| *held).unwrap());
            match path {
                _ if self.gone.lock().unwrap().iter().any(|p| p == path) => Kind::Gone,
                _ if path.extension().is_none() => Kind::Folder,
                _ => Kind::File,
            }
        }

        fn hold(&self, held: bool) {
            *self.held.lock().unwrap() = held;
            self.let_go.notify_all();
        }

        /// Waits for the first question: the thread may take a while to start.
        fn reached(&self) {
            drop(self.question.wait_while(self.asked.lock().unwrap(), |a| a.is_empty()).unwrap());
        }

        fn asked(&self) -> usize {
            self.asked.lock().unwrap().len()
        }
    }

    fn serve(disk: impl Fn(&Path) -> Kind + Send + Sync + 'static, wait: Duration) {
        SHARED.set(Recents::new(Box::new(disk), wait, on_a_thread));
    }

    fn all_answered() {
        let shared = shared();
        drop(shared.done.wait_while(shared.lock(), |st| st.asking).unwrap());
    }

    fn window(paths: Vec<PathBuf>, recents: &[PathBuf], sidebar: SidebarMode) -> Runtime<App> {
        prefs::update(|p| (p.sidebar_open, p.sidebar_mode) = (true, sidebar));
        let app = App::new("recents".into(), paths);
        prefs::update(|p| p.recents = recents.to_vec());
        let env = Env { system_dark: false, scale: 2.0 };
        let mut rt = Runtime::new(app, crate::ui::view, (1100.0, 800.0), env);
        rt.poll = Some(|s, now, tx| s.poll(now, tx));
        rt.frame(0.0);
        rt
    }

    fn quick_open(rt: &mut Runtime<App>) {
        rt.update(|s, tx| {
            s.quick_open = None;
            s.run(Cmd::QuickOpen, tx);
        });
        rt.frame(1.0 / 60.0);
    }

    fn key(rt: &mut Runtime<App>, key: Key) {
        rt.key(KeyEvent { key, mods: Mods::default() });
        rt.frame(1.0 / 60.0);
    }

    /// The labels of what's drawn under `key` and a number.
    fn labels(rt: &Runtime<App>, key: &str) -> Vec<String> {
        let numbered = |k: &str| k.strip_prefix(key).is_some_and(|n| n.parse::<usize>().is_ok());
        let drawn = rt.elements().into_iter().filter(|e| e.key.as_deref().is_some_and(numbered));
        drawn.filter_map(|e| e.label).collect()
    }

    /// The names of the rows Quick Open shows, and the highlighted one's.
    fn rows(rt: &Runtime<App>) -> (Vec<String>, String) {
        let names = labels(rt, "qo-");
        let selected = rt.state.quick_open.as_ref().unwrap().selected;
        (names.clone(), names[selected].clone())
    }

    fn share(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(|name| Path::new("/share").join(name)).collect()
    }

    #[test]
    fn quick_open_answers_while_a_share_does_not() {
        let dir = crate::tests::TempDir::new("recents");
        let doc = dir.join("here.txt");
        std::fs::write(&doc, "Here").unwrap();
        // Behind Quick Open: a document beside the Recents list, then the empty tab's cards.
        for (paths, mode) in [(vec![doc], SidebarMode::Recents), (vec![], SidebarMode::Outline)] {
            let disk = Share::held();
            *disk.gone.lock().unwrap() = share(&["b.md"]);
            let mut rt = window(paths, &share(&["a.md", "b.md", "docs", "c.md"]), mode);
            disk.reached();
            quick_open(&mut rt);
            assert_eq!(rows(&rt).0[..3], ["a.md", "b.md", "c.md"], "taken to be there");
            key(&mut rt, Key::Down);
            key(&mut rt, Key::Down);
            assert_eq!(rows(&rt).1, "c.md");
            assert_eq!(disk.asked(), 1, "still waiting for the first");

            disk.hold(false);
            all_answered();
            rt.frame(1.0 / 60.0);
            let (names, selected) = rows(&rt);
            assert_eq!(names[..2], ["a.md", "c.md"], "gone, with no key pressed");
            assert_eq!(selected, "c.md", "still highlighted, a row higher");
            key(&mut rt, Key::Text(".md".into()));
            assert_eq!(rows(&rt).0, ["a.md", "c.md"]);
            key(&mut rt, Key::Backspace);
            key(&mut rt, Key::Down);
            assert_eq!(rows(&rt).1, "c.md");
            key(&mut rt, Key::Enter);
            assert_eq!(rt.state.tab().pane().path(), Some(Path::new("/share/c.md")));
            let me = std::thread::current().id();
            assert!(disk.asked.lock().unwrap().iter().all(|(thread, _)| *thread != me));
        }
    }

    #[test]
    fn a_share_that_never_answers_keeps_one_thread() {
        let disk = Share::held();
        let recents = share(&["a.md", "b.md"]);
        let mut rt = window(vec![], &recents, SidebarMode::Outline);
        disk.reached();
        for _ in 0..20 {
            quick_open(&mut rt);
        }
        assert_eq!(disk.asked(), 1);
        // It's back: the thread finishes what it was asked first, and what it was asked last.
        disk.hold(false);
        all_answered();
        let asked = disk.asked.lock().unwrap();
        assert_eq!(asked.len(), 2 * recents.len());
        assert!(asked.iter().all(|(thread, _)| *thread == asked[0].0));
    }

    #[test]
    fn quick_open_opens_with_the_recents_that_are_there() {
        serve(on_disk, Duration::from_secs(60));
        let dir = crate::tests::TempDir::new("recents");
        let paths = ["a.md", "b.txt", "folder.md"].map(|name| dir.join(name));
        std::fs::write(&paths[0], "").unwrap();
        std::fs::write(&paths[1], "").unwrap();
        std::fs::create_dir(&paths[2]).unwrap();
        let mut rt = window(vec![], &paths, SidebarMode::Outline);
        let first = |rt: &mut Runtime<App>| {
            quick_open(rt);
            rows(rt).0[..2].to_vec()
        };
        assert_eq!(first(&mut rt), ["a.md", "b.txt"]);
        std::fs::remove_file(&paths[0]).unwrap();
        assert_eq!(first(&mut rt), ["b.txt", "Open…"]);
        std::fs::write(&paths[0], "").unwrap();
        assert_eq!(first(&mut rt), ["a.md", "b.txt"]);
    }

    #[test]
    fn a_recent_deleted_while_quick_open_is_up_leaves_as_its_answer_is_in() {
        let disk = Share::held();
        disk.hold(false);
        let mut rt = window(vec![], &share(&["a.md", "b.md"]), SidebarMode::Outline);
        quick_open(&mut rt);
        all_answered();
        *disk.gone.lock().unwrap() = share(&["a.md"]);
        disk.hold(true);
        key(&mut rt, Key::Text(".m".into()));
        assert_eq!(rows(&rt).0, ["a.md", "b.md"], "no answer yet");
        disk.hold(false);
        all_answered();
        rt.frame(1.0 / 60.0);
        // The row that left fades out.
        rt.frame(1.0);
        assert_eq!(rows(&rt), (vec!["b.md".into()], "b.md".into()));
    }

    #[test]
    fn a_document_opened_while_a_share_hangs_is_in_quick_open() {
        let dir = crate::tests::TempDir::new("recents");
        let notes = dir.join("notes.txt");
        std::fs::write(&notes, "Here").unwrap();
        let disk = Share::held();
        let mut rt = window(vec![], &share(&["a.md"]), SidebarMode::Outline);
        disk.reached();
        rt.update(|s, tx| s.open_in_front(&notes, false, tx));
        rt.frame(1.0 / 60.0);
        let first = |rt: &Runtime<App>| rows(rt).0[..2].to_vec();
        quick_open(&mut rt);
        assert_eq!(first(&rt), ["notes.txt", "a.md"]);
        // The disk has the last word.
        *disk.gone.lock().unwrap() = vec![notes];
        disk.hold(false);
        all_answered();
        quick_open(&mut rt);
        assert_eq!(first(&rt), ["a.md", "Open…"]);
    }

    #[test]
    fn what_a_share_answers_late_leaves_a_document_opened_since() {
        let dir = crate::tests::TempDir::new("recents");
        let notes = dir.join("notes.txt");
        std::fs::write(&notes, "Here").unwrap();
        let disk = Share::held();
        let mut rt = window(vec![], &share(&["a.md"]), SidebarMode::Outline);
        disk.reached();
        rt.update(|s, tx| s.open_in_front(&notes, false, tx));
        rt.frame(1.0 / 60.0);
        disk.hold(false);
        all_answered();
        disk.hold(true);
        quick_open(&mut rt);
        assert_eq!(rows(&rt).0[..2], ["notes.txt", "a.md"]);
        disk.hold(false);
    }

    #[test]
    fn when_the_last_row_leaves_the_highlight_is_on_the_one_before() {
        let after = [true, false].map(|up| {
            let disk = Share::held();
            disk.hold(false);
            let mut rt = window(vec![], &share(&["a.md", "b.md", "c.md"]), SidebarMode::Outline);
            quick_open(&mut rt);
            key(&mut rt, Key::Text(".md".into()));
            key(&mut rt, Key::Up);
            assert_eq!(rows(&rt).1, "c.md");
            // The empty tab behind asks as the window comes forward or goes back.
            let mut asked_again = |gone: &[&str]| {
                *disk.gone.lock().unwrap() = share(gone);
                rt.update(|s, _| s.focused = !s.focused);
                rt.frame(1.0 / 60.0);
                all_answered();
                rt.frame(1.0 / 60.0);
                if up && !gone.is_empty() {
                    key(&mut rt, Key::Up);
                }
            };
            asked_again(&["c.md"]);
            asked_again(&[]);
            assert_eq!(rows(&rt).0, ["a.md", "b.md", "c.md"]);
            rows(&rt).1
        });
        assert_eq!(after, ["a.md", "b.md"], "with Up pressed in between, and without");
    }

    #[test]
    fn the_empty_tab_asks_only_until_it_has_its_cards() {
        let names: Vec<String> = (0..30).map(|i| format!("{i}.md")).collect();
        let recents = share(&names.iter().map(String::as_str).collect::<Vec<_>>());
        let disk = Share::held();
        *disk.gone.lock().unwrap() = share(&["1.md", "4.md"]);
        disk.hold(false);
        let mut rt = window(vec![], &recents, SidebarMode::Outline);
        all_answered();
        rt.frame(1.0 / 60.0);
        rt.frame(1.0);
        let cards = ["0.md", "2.md", "3.md", "5.md", "6.md", "7.md"];
        assert_eq!(labels(&rt, "welcome-recent-"), cards);
        assert_eq!(disk.asked(), 8, "two were gone");
        // The Recents list shows every one.
        rt.update(|s, _| s.prefs.sidebar_mode = SidebarMode::Recents);
        rt.frame(1.0 / 60.0);
        all_answered();
        assert_eq!(disk.asked(), 8 + 30);
    }

    #[test]
    fn the_empty_tab_does_not_cut_quick_opens_question_short() {
        let names: Vec<String> = (0..30).map(|i| format!("{i}.md")).collect();
        let recents = share(&names.iter().map(String::as_str).collect::<Vec<_>>());
        let disk = Share::held();
        *disk.gone.lock().unwrap() = share(&["29.md"]);
        let mut rt = window(vec![], &recents, SidebarMode::Outline);
        disk.reached();
        // Both wait for the thread: Quick Open's question, then the empty tab's behind it.
        quick_open(&mut rt);
        rt.update(|s, _| s.focused = !s.focused);
        rt.frame(1.0 / 60.0);
        disk.hold(false);
        all_answered();
        rt.frame(1.0 / 60.0);
        assert_eq!(rows(&rt).0[28..30], ["28.md", "Open…"]);
    }

    #[test]
    fn a_recent_gone_since_the_last_answer_opens_as_not_found() {
        let dir = crate::tests::TempDir::new("recents");
        let paths = ["a.md", "b.md"].map(|name| dir.join(name));
        paths.iter().for_each(|path| std::fs::write(path, "").unwrap());
        serve(on_disk, Duration::from_secs(60));
        let mut rt = window(vec![], &paths, SidebarMode::Outline);
        quick_open(&mut rt);
        std::fs::remove_file(&paths[0]).unwrap();
        assert_eq!(rows(&rt).1, "a.md");
        key(&mut rt, Key::Enter);
        let doc = rt.state.tab().pane().doc.as_ref().unwrap();
        assert_eq!((&doc.path, doc.error), (&paths[0], Some(files::ErrorKind::NotFound)));
        quick_open(&mut rt);
        assert_eq!(rows(&rt).0[..2], ["b.md", "Open…"]);
    }

    #[test]
    fn without_a_thread_the_window_asks() {
        let me = std::thread::current().id();
        let starts: [Start; 2] = [|_| Err(std::io::ErrorKind::WouldBlock.into()), on_a_thread];
        for start in starts {
            // Any other thread dies of its first question.
            let disk = move |path: &Path| {
                assert_eq!(std::thread::current().id(), me);
                if path.ends_with("a.md") { Kind::Gone } else { Kind::File }
            };
            SHARED.set(Recents::new(Box::new(disk), Duration::ZERO, start));
            let mut rt = window(vec![], &share(&["a.md", "b.md"]), SidebarMode::Outline);
            for typed in ["", "m"] {
                if typed.is_empty() {
                    quick_open(&mut rt);
                } else {
                    key(&mut rt, Key::Text(typed.into()));
                }
                all_answered();
                rt.frame(1.0 / 60.0);
                assert_eq!(rows(&rt).0[0], "b.md");
            }
        }
    }

    /// Random recents, with files, folders and nothing coming and going under them. Once the
    /// answers are in, everything shown is what asking the disk while drawing gives.
    #[test]
    fn once_answered_the_lists_are_those_of_the_disk_now() {
        let mut seed = 0x10d0_u64;
        let mut random = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let dir = crate::tests::TempDir::new("recents");
        let ends = ["md", "txt", "html", "d"];
        let paths: Vec<PathBuf> = (0..16)
            .map(|i| dir.join(format!("{}{i}.{}", ["note", "plan"][i % 2], ends[i / 4])))
            .collect();
        let gate = Share::held();
        let share = gate.clone();
        let disk = move |path: &Path| {
            share.answer(path);
            on_disk(path)
        };
        serve(disk, Duration::ZERO);
        let mut rt = window(vec![], &[], SidebarMode::Outline);
        let (mut kept, mut moved, mut last_left) = (0, 0, 0);
        for round in 0..150 {
            let held = random(2) == 0;
            gate.hold(held);
            for _ in 0..random(4) {
                let path = &paths[random(paths.len())];
                let _ = std::fs::remove_file(path);
                let _ = std::fs::remove_dir(path);
                match random(3) {
                    0 => std::fs::write(path, "").unwrap(),
                    1 => std::fs::create_dir(path).unwrap(),
                    _ => {}
                }
            }
            if random(3) == 0 {
                let mut recents = paths.clone();
                (1..recents.len()).for_each(|i| recents.swap(i, random(i + 1)));
                recents.truncate(random(paths.len() + 1));
                rt.update(|s, _| s.prefs = prefs::update(|p| p.recents = recents));
            }
            let mode = [SidebarMode::Outline, SidebarMode::Recents][random(2)];
            rt.update(|s, _| (s.focused, s.prefs.sidebar_mode) = (!s.focused, mode));
            // Each of these asks.
            match random(3) {
                _ if rt.state.quick_open.is_none() => quick_open(&mut rt),
                0 => quick_open(&mut rt),
                1 => key(&mut rt, Key::Backspace),
                _ => key(&mut rt, Key::Text(["n", "p", ".", "1", "t"][random(5)].into())),
            }
            if rt.state.quick_open.as_ref().unwrap().query.text.is_empty() {
                quick_open(&mut rt);
            }
            match random(2) {
                0 => key(&mut rt, Key::Up),
                _ => (0..random(4)).for_each(|_| key(&mut rt, Key::Down)),
            }
            let highlighted = |rt: &Runtime<App>| {
                let q = rt.state.quick_open.as_ref().unwrap();
                let list = crate::quick_open::items(&rt.state, &q.query.text);
                (q.selected, list.get(q.selected).map(|item| item.action.clone()))
            };
            let (row, on) = highlighted(&rt);
            // Nothing's been answered yet, so the highlighted one can still go.
            if held
                && random(2) == 0
                && let Some(Action::File(path)) = &on
            {
                let _ = std::fs::remove_file(path);
            }

            gate.hold(false);
            all_answered();
            rt.frame(1.0 / 60.0);
            rt.frame(1.0);

            let recents = rt.state.prefs.recents.clone();
            let list = |rt: &Runtime<App>| {
                let query = &rt.state.quick_open.as_ref().unwrap().query.text;
                let list = crate::quick_open::items(&rt.state, query);
                list.into_iter().map(|item| (item.title, item.action)).collect::<Vec<_>>()
            };
            let shown = list(&rt);
            let (now, still) = highlighted(&rt);
            assert!(now < shown.len().max(1), "round {round}: row {now} of {}", shown.len());
            if shown.iter().any(|(_, action)| Some(action) == on.as_ref()) {
                assert_eq!(still, on, "round {round}");
                kept += 1;
                moved += usize::from(now != row);
            } else {
                last_left += usize::from(row >= shown.len().max(1));
            }
            let is_file =
                |p: &PathBuf| (p.clone(), if p.is_file() { Kind::File } else { Kind::Gone });
            let asked = Arc::new(Known(recents.iter().map(is_file).collect()));
            rt.update(|s, _| s.quick_open.as_mut().unwrap().recents = asked);
            assert_eq!(shown, list(&rt), "round {round}");
            rt.update(|s, _| s.quick_open.as_mut().unwrap().recents = known());

            let there = recents.iter().filter(|p| p.exists()).take(6);
            let there: Vec<String> = there.map(|p| files::display_name(p)).collect();
            assert_eq!(labels(&rt, "welcome-recent-"), there, "round {round}");
            if mode == SidebarMode::Recents {
                let known = known();
                assert!(recents.iter().all(|p| (known.kind(p) == Kind::Folder) == p.is_dir()));
            }
        }
        let counts = (kept, moved, last_left);
        assert!(kept > 40 && moved > 3 && last_left > 1, "{counts:?}");
    }

    #[test]
    fn a_card_leaves_the_empty_tab_when_its_document_is_gone() {
        let disk = Share::held();
        let mut rt = window(vec![], &share(&["a.md", "b.md"]), SidebarMode::Outline);
        let cards = |rt: &Runtime<App>| labels(rt, "welcome-recent-");
        assert_eq!(cards(&rt), ["a.md", "b.md"]);
        *disk.gone.lock().unwrap() = share(&["a.md"]);
        disk.hold(false);
        all_answered();
        rt.frame(1.0 / 60.0);
        // The card that left fades out.
        rt.frame(1.0);
        assert_eq!(cards(&rt), ["b.md"]);
        // Deleted in another app, and back here.
        *disk.gone.lock().unwrap() = share(&["a.md", "b.md"]);
        rt.update(|s, _| s.focused = true);
        rt.frame(1.0 / 60.0);
        all_answered();
        rt.frame(1.0 / 60.0);
        rt.frame(1.0);
        assert!(cards(&rt).is_empty());
    }
}
