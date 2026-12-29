//! Live reload: watches the open documents and each tab's folder with Rune's file watcher, and
//! reports changed paths to the window's `poll`.

use rune_fs_watch::{Event, RecursiveMode};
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
    Set(Watches),
    Seen(PathBuf),
    /// A watch ended with an error, which doesn't say whose.
    Failed,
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

fn list_dir(dir: &Path, events: &Sender<PathBuf>) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else { return false };
    let mut sent = false;
    for entry in entries.flatten() {
        let _ = events.send(entry.path());
        sent = true;
    }
    sent
}

#[derive(Default)]
pub struct Watcher {
    /// To the thread that owns the system's watcher. A big folder means thousands of watches
    /// to add, each a call into the system: they aren't made on the main thread.
    wanted: Option<Sender<Update>>,
    rx: Option<Receiver<PathBuf>>,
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
        let (tx, rx) = channel();
        let (wanted_tx, wanted_rx) = channel::<Update>();
        let seen = wanted_tx.clone();
        let events = tx.clone();
        let wake = waker.clone();
        let watcher = rune_fs_watch::Watcher::new(move |res: rune_fs_watch::Result<Event>| {
            let Ok(event) = res else {
                // On Windows a deleted folder's watch can end like this instead of with an event,
                // and a new one there costs a handle. Elsewhere the watches outlive an error.
                if cfg!(windows) {
                    let _ = seen.send(Update::Failed);
                }
                return;
            };
            for path in event.paths {
                let _ = seen.send(Update::Seen(path.clone()));
                let _ = tx.send(path);
            }
            waker();
        });
        let Ok(mut w) = watcher else { return };
        std::thread::spawn(move || {
            let mut desired = Watches::new();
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
                for update in first.into_iter().chain(wanted_rx.try_iter()) {
                    match update {
                        Update::Stop => return,
                        Update::Set(map) => (desired, look, refused_at) = (map, true, None),
                        Update::Failed => {
                            (from_event, look, refused_at) = (true, true, None);
                            forced.extend(watched.keys().cloned());
                        }
                        Update::Seen(path) => {
                            from_event = true;
                            look |= missing;
                            // It was deleted, moved or replaced, and its watch may be gone.
                            if watched.contains_key(&path) {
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
                        let _ = w.unwatch(path);
                    }
                }
                loop {
                    let targets = targets_for(&desired);
                    let old = std::mem::take(&mut watched);
                    for (path, mode) in &old {
                        if targets.get(path) != Some(mode) {
                            let _ = w.unwatch(path);
                        }
                    }
                    let mut came = Vec::new();
                    for (path, mode) in &targets {
                        let had = old.get(path) == Some(mode);
                        if had || w.watch(path, *mode).is_ok() {
                            watched.insert(path.clone(), *mode);
                            if !had && desired.contains_key(path) {
                                came.push(path);
                            }
                        } else {
                            // The one it was to replace, if any.
                            let _ = w.unwatch(path);
                        }
                    }
                    for path in came {
                        // It may have been filled before it was watched.
                        let up = path.parent();
                        if (from_event || up.is_some_and(|up| old.contains_key(up)))
                            && list_dir(path, &events)
                        {
                            wake();
                        }
                    }
                    // Nothing said so if a folder turned up before the one above it was watched.
                    if targets_for(&desired) == targets {
                        missing = desired.keys().any(|path| !targets.contains_key(path));
                        break;
                    }
                    from_event = true;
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
        let _ = wanted.send(Update::Set(after));
    }

    /// Paths that changed since the last call.
    pub fn changes(&mut self) -> Vec<PathBuf> {
        let Some(rx) = self.rx.as_ref() else { return Vec::new() };
        let mut seen = HashSet::new();
        let mut out: Vec<PathBuf> = Vec::new();
        while let Ok(p) = rx.try_recv() {
            if seen.insert(p.clone()) {
                out.push(p);
            }
        }
        out
    }
}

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
