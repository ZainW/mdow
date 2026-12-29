//! What the recents are on the disk now: a document, a folder, or gone. One on a network share may
//! take seconds to answer, or never, so a thread asks, and what's drawn goes by the last answers.

use crate::files;
use std::collections::HashMap;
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
#[derive(Clone, Default)]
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

#[derive(Default)]
struct State {
    known: Arc<Known>,
    /// Bumped when an answer isn't what `known` had.
    revision: u64,
    /// Asked for while the thread was busy with the ones before.
    wanted: Option<Vec<PathBuf>>,
    asking: bool,
}

type Disk = Box<dyn Fn(&Path) -> Kind + Send + Sync>;

struct Recents {
    state: Mutex<State>,
    done: Condvar,
    disk: Disk,
    wait: Duration,
}

impl Recents {
    fn new(disk: Disk, wait: Duration) -> Arc<Recents> {
        Arc::new(Recents { state: Default::default(), done: Condvar::new(), disk, wait })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn look(self: &Arc<Self>, paths: &[PathBuf]) {
        let mut st = self.lock();
        st.wanted = Some(paths.to_vec());
        // One thread at a time: it goes on to these, and one that's stuck isn't waited for again.
        if std::mem::replace(&mut st.asking, true) {
            return;
        }
        let me = self.clone();
        std::thread::spawn(move || me.ask());
        let _ = self.done.wait_timeout_while(st, self.wait, |st| st.asking);
    }

    fn ask(&self) {
        let mut st = self.lock();
        while let Some(paths) = st.wanted.take() {
            drop(st);
            // Each answer counts as it comes: the next may never.
            for path in &paths {
                let kind = (self.disk)(path);
                let mut st = self.lock();
                let news = st.known.kind(path) != kind;
                Arc::make_mut(&mut st.known).0.insert(path.clone(), kind);
                st.revision += u64::from(news);
                drop(st);
                if news {
                    crate::windows::wake_all();
                }
            }
            st = self.lock();
            Arc::make_mut(&mut st.known).0.retain(|path, _| paths.contains(path));
        }
        st.asking = false;
        self.done.notify_all();
    }
}

#[cfg(not(test))]
static SHARED: std::sync::LazyLock<Arc<Recents>> =
    std::sync::LazyLock::new(|| Recents::new(Box::new(on_disk), WAIT));
// Tests run in parallel, each on its own thread, so each has its own.
#[cfg(test)]
thread_local! {
    static SHARED: std::cell::RefCell<Arc<Recents>> = std::cell::RefCell::new(Recents::new(Box::new(on_disk), WAIT));
}

fn shared() -> Arc<Recents> {
    #[cfg(not(test))]
    return SHARED.clone();
    #[cfg(test)]
    SHARED.with_borrow(Arc::clone)
}

/// Asks again what each of `paths` is, and waits a moment for the answers.
pub fn look(paths: &[PathBuf]) {
    if !paths.is_empty() {
        shared().look(paths);
    }
}

pub fn known() -> Arc<Known> {
    shared().lock().known.clone()
}

pub fn revision() -> u64 {
    shared().lock().revision
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{App, Cmd};
    use crate::prefs::{self, SidebarMode};
    use rune::{Env, Key, KeyEvent, Mods, Runtime};
    use std::thread::ThreadId;

    /// A share that answers only while it isn't held, and notes who asks.
    #[derive(Default)]
    struct Share {
        held: Mutex<bool>,
        let_go: Condvar,
        gone: Mutex<Vec<PathBuf>>,
        asked: Mutex<Vec<(ThreadId, PathBuf)>>,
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

        fn asked(&self) -> usize {
            self.asked.lock().unwrap().len()
        }
    }

    fn serve(disk: impl Fn(&Path) -> Kind + Send + Sync + 'static, wait: Duration) {
        SHARED.set(Recents::new(Box::new(disk), wait));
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
            assert_eq!(
                (&names[..3], &*selected),
                (&["a.md", "b.md", "c.md"].map(String::from)[..], "c.md")
            );
            key(&mut rt, Key::Text(".md".into()));
            assert_eq!(rows(&rt).0, ["a.md", "c.md"], "gone once something's typed");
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
