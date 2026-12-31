//! Live reload: watches the open documents and each tab's folder with Rune's file watcher, and
//! reports changed paths to the window's `poll`.

use rune_fs_watch::{Event, RecursiveMode, Result};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

/// How long after a folder couldn't be watched to try again, and for how long in all.
const RETRY: Duration = Duration::from_millis(50);
const RETRY_FOR: Duration = Duration::from_secs(1);

/// How each path is watched.
type Watches = HashMap<PathBuf, RecursiveMode>;

enum Update {
    Stop,
    /// What to watch, what's known of it, and the documents that are open.
    Set(Watches, HashMap<PathBuf, Known>, HashSet<PathBuf>),
    /// Something happened at a path, and whether it was moved.
    Seen(PathBuf, bool),
    /// The system dropped some changes.
    Missed,
    /// A watch ended with an error, which doesn't say whose.
    Failed,
}

/// Rune's Linux watcher compares all its folders with each other for each one it adds or lets go,
/// so its time grows with their cube: they're shared out, about this many to each.
const EACH: usize = 100;

/// How many of the system's watchers to use at most: an eighth of what Linux allows a user, who has
/// other apps and windows. One elsewhere, where one watches whole trees.
fn most() -> usize {
    let allowed = std::fs::read_to_string("/proc/sys/fs/inotify/max_user_instances");
    let allowed = allowed.ok().and_then(|n| n.trim().parse::<usize>().ok()).unwrap_or(0);
    (allowed / 8).clamp(1, 64)
}

/// Which folder is at `path`, on Linux: another has another number.
#[cfg(target_os = "linux")]
fn place(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).ok().map(|at| (at.dev(), at.ino()))
}

#[cfg(not(target_os = "linux"))]
fn place(_: &Path) -> Option<(u64, u64)> {
    None
}

type Make = Box<dyn Fn() -> Result<rune_fs_watch::Watcher> + Send>;

/// Rune's watchers, each with the folders it watches.
struct Shared {
    make: Make,
    each: usize,
    most: usize,
    all: Vec<(rune_fs_watch::Watcher, HashSet<PathBuf>)>,
}

impl Shared {
    fn new(make: Make, each: usize) -> Result<Shared> {
        let all = vec![(make()?, HashSet::new())];
        Ok(Shared { make, each, most: most(), all })
    }

    fn watch(&mut self, path: &Path, mode: RecursiveMode) -> Result<()> {
        let free = self.all.iter().map(|(_, paths)| paths.len()).min() < Some(self.each);
        if !free
            && self.all.len() < self.most
            && let Ok(w) = (self.make)()
        {
            self.all.push((w, HashSet::new()));
        }
        let (w, paths) = self.all.iter_mut().min_by_key(|(_, paths)| paths.len()).unwrap();
        let mut before = place(path);
        w.watch(path, mode)?;
        // The system looks a folder up and then watches it. One that another takes the place of in
        // between is watched where it went, and nothing says so.
        for _ in 0..3 {
            let now = place(path);
            if now == before {
                break;
            }
            before = now;
            let _ = w.unwatch(path);
            w.watch(path, mode)?;
        }
        paths.insert(path.to_path_buf());
        Ok(())
    }

    fn unwatch(&mut self, path: &Path) {
        let Some(i) = self.all.iter_mut().position(|(_, paths)| paths.remove(path)) else { return };
        let _ = self.all[i].0.unwatch(path);
        if self.all[i].1.is_empty() && self.all.len() > 1 {
            self.all.swap_remove(i);
        }
    }
}

/// The folders to watch for `desired`: each one that exists, or its nearest existing ancestor
/// while it is missing.
fn targets_for(desired: &Watches) -> Watches {
    let mut out = Watches::new();
    for (path, mode) in desired {
        let (target, mode) = if path.is_dir() {
            (path.clone(), *mode)
        } else {
            (nearest_existing(path), RecursiveMode::NonRecursive)
        };
        if !matches!(out.get(&target), Some(RecursiveMode::Recursive)) {
            out.insert(target, mode);
        }
    }
    out
}

fn nearest_existing(path: &Path) -> PathBuf {
    let mut at = path.to_path_buf();
    loop {
        if at.is_dir() {
            return at;
        }
        match at.parent() {
            Some(up) if up != at && !up.as_os_str().is_empty() => at = up.to_path_buf(),
            _ => return at,
        }
    }
}

/// What the app's scan knows of a path.
#[derive(Clone, Copy)]
pub enum Known {
    /// It's a folder, and what it lists of what's in there is known too, as of when it began. If
    /// it was cut off, there may be more.
    Read {
        began: Option<Instant>,
        cut: bool,
    },
    /// It's a folder that wasn't read.
    Passed {
        link: bool,
    },
    Document,
}

/// For the window: what the system tells, and what this finds itself.
enum News {
    At(PathBuf),
    /// Documents may have been edited before their folder was watched.
    Edited,
    /// Some changes were missed: anything may have changed.
    Missed,
}

/// When a folder was watched, and the scan it was held against since.
type Placed = HashMap<PathBuf, (Instant, Option<Option<Instant>>)>;

/// Tells what came and went in folders before they were watched. Where a scan has read them, that's
/// what isn't as it found it, for each scan that began before the watch. Elsewhere it's all there
/// is, in the folders of `came` that were seen to change, or are right in one of `old`. Open
/// documents are told as their folders are watched.
fn tell_new(
    came: &HashSet<&PathBuf>,
    known: &HashMap<PathBuf, Known>,
    placed: &mut Placed,
    from_event: bool,
    old: &Watches,
    news: &Sender<News>,
) -> bool {
    let mut read = HashMap::new();
    for (path, k) in known {
        if let Known::Read { began, cut } = k
            && let Some((at, held)) = placed.get_mut(path)
            && *began < Some(*at)
            && held.replace(*began) != Some(*began)
        {
            read.insert(path.as_path(), *cut);
        }
    }
    let mut there = HashSet::new();
    let mut out = Vec::new();
    for (path, cut) in &read {
        let seen = from_event || path.ancestors().any(|up| old.contains_key(up));
        // What a scan that was cut off doesn't list may be old: one of those has it scan again,
        // which is all that telling each would do.
        let mut unlisted = !cut || seen;
        for entry in std::fs::read_dir(path).into_iter().flatten().flatten() {
            let at = entry.path();
            let is_link = entry.file_type().is_ok_and(|kind| kind.is_symlink());
            let is_dir =
                entry.file_type().is_ok_and(|kind| kind.is_dir()) || is_link && at.is_dir();
            let tell = match known.get(&at) {
                None => unlisted && crate::files::may_list(&entry),
                Some(Known::Document) => is_dir,
                Some(Known::Read { .. }) => !is_dir,
                Some(Known::Passed { link }) => !is_dir || is_link != *link,
            };
            if tell && *cut && !known.contains_key(&at) {
                unlisted = false;
            }
            if tell {
                out.push(News::At(at.clone()));
            }
            there.insert(at);
        }
    }
    if !read.is_empty() {
        out.push(News::Edited);
    }
    let gone =
        |p: &&PathBuf| p.parent().is_some_and(|up| read.contains_key(up)) && !there.contains(*p);
    out.extend(known.keys().filter(gone).cloned().map(News::At));
    for path in came.iter().filter(|p| !matches!(known.get(**p), Some(Known::Read { .. }))) {
        if from_event || path.parent().is_some_and(|up| old.contains_key(up)) {
            let entries = std::fs::read_dir(path).into_iter().flatten().flatten();
            out.extend(entries.map(|e| News::At(e.path())));
        }
    }
    let any = !out.is_empty();
    out.into_iter().for_each(|n| drop(news.send(n)));
    any
}

/// Those above first, as the swap of one is told once it's watched. The other way round, one inside
/// could be watched where it was before the swap. Before the rest come those in `near`: the
/// folders of open documents, and all above them.
fn in_order<'a>(
    targets: &'a Watches,
    near: &HashSet<&Path>,
) -> Vec<(&'a PathBuf, &'a RecursiveMode)> {
    let mut all: Vec<_> = targets.iter().collect();
    all.sort_unstable_by_key(|(path, _)| (!near.contains(path.as_path()), *path));
    all
}

#[derive(Default)]
pub struct Watcher {
    /// To the thread that owns the system's watcher. A big folder means thousands of watches
    /// to add, each a call into the system: they aren't made on the main thread.
    wanted: Option<Sender<Update>>,
    rx: Option<Receiver<News>>,
    /// Some changes were missed: anything may have changed.
    pub missed: bool,
    /// Documents may have been edited, and none is named.
    pub edited: bool,
    /// What the app knows of the folders it's about to `set`: only what's not so is news.
    pub known: HashMap<PathBuf, Known>,
}

impl Drop for Watcher {
    /// The thread has a sender of its own, for what the system reports, so it has to be told.
    fn drop(&mut self) {
        if let Some(wanted) = &self.wanted {
            let _ = wanted.send(Update::Stop);
        }
    }
}

impl Watcher {
    pub fn setup(&mut self, waker: rune::Waker) {
        self.start(waker, EACH);
    }

    fn start(&mut self, waker: rune::Waker, each: usize) {
        let (tx, rx) = channel();
        let (wanted_tx, wanted_rx) = channel::<Update>();
        let seen = wanted_tx.clone();
        let events = tx.clone();
        let wake = waker.clone();
        let make = move || {
            let (seen, tx, waker) = (seen.clone(), tx.clone(), waker.clone());
            rune_fs_watch::Watcher::new(move |res: Result<Event>| {
                let Ok(event) = res else {
                    // On Windows a deleted folder's watch can end like this instead of with an
                    // event, and a new one there costs a handle. Elsewhere the watches outlive an
                    // error.
                    if cfg!(windows) {
                        let _ = seen.send(Update::Failed);
                    }
                    return;
                };
                if cfg!(target_os = "linux") && event.need_rescan() {
                    let _ = seen.send(Update::Missed);
                }
                for path in event.paths {
                    let _ = seen.send(Update::Seen(path.clone(), event.kind.is_rename()));
                    let _ = tx.send(News::At(path));
                }
                waker();
            })
        };
        let Ok(mut w) = Shared::new(Box::new(make), each) else { return };
        std::thread::spawn(move || {
            let mut desired = Watches::new();
            let mut known = HashMap::new();
            let mut open = HashSet::new();
            let mut placed = Placed::new();
            let mut watched = Watches::new();
            // A wanted folder is missing: anything that happens may be it coming back.
            let mut missing = false;
            // Windows refuses to watch a folder it's still deleting, which looks as if it's there
            // until that's done, so one that was refused is tried again for a while.
            let mut refused = false;
            let mut refused_at: Option<Instant> = None;
            loop {
                let first = if refused {
                    match wanted_rx.recv_timeout(RETRY) {
                        Ok(update) => Some(update),
                        Err(RecvTimeoutError::Timeout) => None,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                } else {
                    let Ok(update) = wanted_rx.recv() else { return };
                    Some(update)
                };
                let (mut from_event, mut look) = (refused, refused);
                let mut forced = HashSet::new();
                let mut missed = false;
                for update in first.into_iter().chain(wanted_rx.try_iter()) {
                    match update {
                        Update::Stop => return,
                        Update::Set(map, now, files) => {
                            (desired, known, open) = (map, now, files);
                            (look, refused_at) = (true, None);
                        }
                        Update::Failed => {
                            (from_event, look, refused_at) = (true, true, None);
                            forced.extend(watched.keys().cloned());
                        }
                        Update::Missed => {
                            (missed, look) = (true, true);
                            forced.extend(watched.keys().cloned());
                        }
                        Update::Seen(path, moved) => {
                            from_event = true;
                            look |= missing;
                            // It was deleted, moved or replaced, and its watch may be gone.
                            if watched.contains_key(&path) {
                                // On Linux those under one that was moved went with it.
                                if moved && cfg!(target_os = "linux") {
                                    let under = watched.keys().filter(|p| p.starts_with(&path));
                                    forced.extend(under.cloned());
                                }
                                forced.insert(path);
                                look = true;
                            }
                        }
                    }
                }
                if !look {
                    continue;
                }
                for path in &forced {
                    // On Windows a new watch takes the old one's place once it's running, so a
                    // folder that's still there, and still wanted, is never without one.
                    let replaced = cfg!(windows) && desired.contains_key(path) && path.is_dir();
                    if watched.remove(path).is_some() && !replaced {
                        w.unwatch(path);
                    }
                }
                let near = open.iter().flat_map(|doc| doc.ancestors().skip(1)).collect();
                let mut retried = false;
                loop {
                    let targets = targets_for(&desired);
                    let old = std::mem::take(&mut watched);
                    for (path, mode) in &old {
                        if targets.get(path) != Some(mode) {
                            w.unwatch(path);
                        }
                    }
                    placed.retain(|path, _| targets.contains_key(path));
                    let mut came = HashSet::new();
                    let mut first = HashSet::new();
                    for (path, mode) in in_order(&targets, &near) {
                        let mut had = old.get(path) == Some(mode);
                        // On Linux a watch stays on a folder that went with one above it. Nothing
                        // told of that if the one above wasn't watched.
                        if had
                            && cfg!(target_os = "linux")
                            && path.ancestors().skip(1).any(|up| first.contains(up))
                        {
                            w.unwatch(path);
                            had = false;
                        }
                        if had || w.watch(path, *mode).is_ok() {
                            watched.insert(path.clone(), *mode);
                            if had {
                                continue;
                            }
                            if placed.insert(path.clone(), (Instant::now(), None)).is_none() {
                                first.insert(path.as_path());
                            }
                            if desired.contains_key(path) {
                                came.insert(path);
                            }
                            // Open documents may have been saved since they were read, or be gone
                            // with their folder: then this is the nearest one there is.
                            for doc in open.iter().filter(|_| near.contains(path.as_path())) {
                                let mut above = doc.ancestors().skip(1);
                                if above.find(|up| targets.contains_key(*up)) == Some(path) {
                                    let _ = events.send(News::At(doc.clone()));
                                    wake();
                                }
                            }
                        } else {
                            // The one it was to replace, if any.
                            w.unwatch(path);
                        }
                    }
                    if tell_new(&came, &known, &mut placed, from_event, &old, &events) {
                        wake();
                    }
                    // Nothing said so if a folder turned up before the one above it was watched.
                    // On Linux one may also have gone as it was to be watched, and be back.
                    let failed = cfg!(target_os = "linux") && watched.len() < targets.len();
                    let same = targets_for(&desired) == targets;
                    if same && (!failed || retried) {
                        missing = desired.keys().any(|path| !targets.contains_key(path));
                        break;
                    }
                    from_event = true;
                    retried = same;
                }
                if missed {
                    let _ = events.send(News::Missed);
                    wake();
                }
                refused = cfg!(windows) && watched.len() < targets_for(&desired).len();
                if refused {
                    refused = refused_at.get_or_insert_with(Instant::now).elapsed() < RETRY_FOR;
                } else {
                    refused_at = None;
                }
            }
        });
        self.wanted = Some(wanted_tx);
        self.rx = Some(rx);
    }

    /// Watch exactly these files (by their folders), folders (recursively) and dirs (on their
    /// own).
    pub fn set(
        &mut self,
        files: HashSet<PathBuf>,
        folders: HashSet<PathBuf>,
        dirs: HashSet<PathBuf>,
    ) {
        let known = std::mem::take(&mut self.known);
        let Some(wanted) = &self.wanted else { return };
        // What each path should be watched as. A folder that is also an open file's folder is
        // watched recursively, which covers the file.
        let mut after: Watches = files
            .iter()
            .filter_map(|f| f.parent().map(Path::to_path_buf))
            .chain(dirs)
            .map(|d| (d, RecursiveMode::NonRecursive))
            .collect();
        for f in folders {
            after.insert(f, RecursiveMode::Recursive);
        }
        let _ = wanted.send(Update::Set(after, known, files));
    }

    /// Paths that changed since the last call.
    pub fn changes(&mut self) -> Vec<PathBuf> {
        let Some(rx) = self.rx.as_ref() else { return Vec::new() };
        let mut seen = HashSet::new();
        let mut out: Vec<PathBuf> = Vec::new();
        while let Ok(p) = rx.try_recv() {
            let p = match p {
                News::At(p) => p,
                News::Edited => {
                    self.edited = true;
                    continue;
                }
                News::Missed => {
                    self.missed = true;
                    continue;
                }
            };
            if seen.insert(p.clone()) {
                out.push(p);
            }
        }
        out
    }
}

#[cfg(all(test, target_os = "linux"))]
mod random;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_a_changed_file() {
        let dir = crate::tests::TempDir::new("watch");
        let file = dir.join("doc.md");
        std::fs::write(&file, "one").unwrap();
        let mut w = Watcher::default();
        w.setup(std::sync::Arc::new(|| {}));
        w.set([file.clone()].into_iter().collect(), HashSet::new(), HashSet::new());
        // The watch starts on the watcher's thread; write until it's seen.
        let seen = (0..100).any(|i| {
            std::fs::write(&file, format!("edit {i}")).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(50));
            w.changes().iter().any(|p| p.ends_with("doc.md"))
        });
        assert!(seen);
    }

    #[cfg(target_os = "linux")]
    fn wait_seen(w: &mut Watcher, paths: &[PathBuf]) -> bool {
        let started = std::time::Instant::now();
        while started.elapsed() < std::time::Duration::from_secs(5) {
            let changed = w.changes();
            if paths.iter().any(|path| changed.contains(path)) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        false
    }

    #[cfg(any(target_os = "linux", windows))]
    #[test]
    fn several_missing_folders_come_back_and_are_watched_again() {
        let dir = crate::tests::TempDir::new("watch-recreate");
        let deep = dir.join("a/b/c");
        let file = deep.join("doc.md");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(&file, "one").unwrap();
        let mut w = Watcher::default();
        w.setup(std::sync::Arc::new(|| {}));
        w.set([file.clone()].into_iter().collect(), HashSet::new(), HashSet::new());
        let installed = (0..100).any(|i| {
            std::fs::write(&file, format!("probe {i}")).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(50));
            w.changes().contains(&file)
        });
        assert!(installed);
        std::fs::remove_dir_all(dir.join("a")).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let _ = w.changes();
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(&file, "two").unwrap();
        let started = std::time::Instant::now();
        let mut seen = false;
        let mut i = 0;
        while started.elapsed() < std::time::Duration::from_secs(5) {
            std::fs::write(&file, format!("edit {i}")).unwrap();
            i += 1;
            std::thread::sleep(std::time::Duration::from_millis(50));
            if w.changes().iter().any(|path| path == &file) {
                seen = true;
                break;
            }
        }
        assert!(seen);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_folder_renamed_into_place_is_watched_again() {
        let dir = crate::tests::TempDir::new("watch-rename");
        let sub = dir.join("sub");
        let file = sub.join("doc.md");
        let fresh = dir.join("fresh");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(&file, "one").unwrap();
        std::fs::create_dir_all(&fresh).unwrap();
        std::fs::write(fresh.join("doc.md"), "two").unwrap();
        let mut w = Watcher::default();
        w.setup(std::sync::Arc::new(|| {}));
        w.set([file.clone()].into_iter().collect(), HashSet::new(), HashSet::new());
        let installed = (0..100).any(|i| {
            std::fs::write(&file, format!("probe {i}")).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(50));
            !w.changes().is_empty()
        });
        assert!(installed);
        std::fs::remove_dir_all(&sub).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let _ = w.changes();
        std::fs::rename(&fresh, &sub).unwrap();
        assert!(wait_seen(&mut w, std::slice::from_ref(&file)));
        std::fs::write(&file, "three").unwrap();
        assert!(wait_seen(&mut w, std::slice::from_ref(&file)));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_folder_swapped_for_another_is_watched_and_the_old_one_isnt() {
        let dir = crate::tests::TempDir::new("watch-swap");
        let (sub, old, fresh) = (dir.join("sub"), dir.join("old"), dir.join("fresh"));
        let file = sub.join("doc.md");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(&fresh).unwrap();
        std::fs::write(fresh.join("doc.md"), "two").unwrap();
        let mut w = Watcher::default();
        w.setup(std::sync::Arc::new(|| {}));
        w.set([file.clone()].into_iter().collect(), HashSet::new(), HashSet::new());
        let installed = (0..100).any(|i| {
            std::fs::write(sub.join("other.md"), format!("probe {i}")).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(50));
            !w.changes().is_empty()
        });
        assert!(installed);
        std::fs::rename(&sub, &old).unwrap();
        std::fs::rename(&fresh, &sub).unwrap();
        assert!(wait_seen(&mut w, std::slice::from_ref(&file)));
        std::fs::write(&file, "three").unwrap();
        assert!(wait_seen(&mut w, std::slice::from_ref(&file)));
        std::thread::sleep(std::time::Duration::from_millis(300));
        let _ = w.changes();
        std::fs::write(old.join("doc.md"), "four").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(w.changes().is_empty());
    }

    #[test]
    fn watching_ends_with_the_watcher() {
        let dir = crate::tests::TempDir::new("watch-end");
        let held = std::sync::Arc::new(());
        let theirs = held.clone();
        let mut w = Watcher::default();
        w.setup(std::sync::Arc::new(move || {
            let _ = &theirs;
        }));
        w.set(HashSet::new(), [dir.to_path_buf()].into_iter().collect(), HashSet::new());
        drop(w);
        let ended = (0..100).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            std::sync::Arc::strong_count(&held) == 1
        });
        assert!(ended);
    }
}
