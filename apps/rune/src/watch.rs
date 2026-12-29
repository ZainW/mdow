//! Live reload: watches the open documents and each tab's folder with Rune's file watcher, and
//! reports changed paths to the window's `poll`.

use rune_fs_watch::{Event, EventKind, RecursiveMode};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

/// How each path is watched.
type Watches = HashMap<PathBuf, RecursiveMode>;

enum Update {
    Stop,
    Set(Watches),
    Seen(PathBuf, EventKind),
    /// A watch ended with an error or needs a rescan, which doesn't say whose.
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
        // A Windows watch can end without a notification when its own folder is deleted.
        // Watch the folders above it too, so their children going away or coming back are seen.
        if cfg!(windows) {
            for up in target.ancestors().skip(1).filter(|p| !p.as_os_str().is_empty()) {
                out.entry(up.to_path_buf()).or_insert(RecursiveMode::NonRecursive);
            }
        }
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
            if cfg!(windows) && event.rescan {
                let _ = seen.send(Update::Failed);
            }
            for path in event.paths {
                let _ = seen.send(Update::Seen(path.clone(), event.kind));
                let _ = tx.send(path);
            }
            waker();
        });
        let Ok(mut w) = watcher else { return };
        std::thread::spawn(move || {
            let mut desired = Watches::new();
            let mut watched = Watches::new();
            // A wanted folder is missing (or its Windows watch failed to start): anything that
            // happens may be it coming back.
            let mut missing = false;
            while let Ok(first) = wanted_rx.recv() {
                let mut from_event = false;
                let mut look = false;
                let mut forced = HashSet::new();
                for update in std::iter::once(first).chain(wanted_rx.try_iter()) {
                    match update {
                        Update::Stop => return,
                        Update::Set(map) => (desired, look) = (map, true),
                        Update::Failed => {
                            (from_event, look) = (true, true);
                            forced.extend(watched.keys().cloned());
                        }
                        Update::Seen(path, kind) => {
                            from_event = true;
                            look |= missing;
                            // It was deleted, moved or replaced, and its watch may be gone.
                            if cfg!(windows) {
                                // A change to a folder's contents can also change its attributes.
                                // Only replacing the folder can invalidate the watches inside it.
                                if kind != EventKind::Modify {
                                    forced.extend(
                                        watched.keys().filter(|p| p.starts_with(&path)).cloned(),
                                    );
                                }
                            } else if watched.contains_key(&path) {
                                forced.insert(path);
                            }
                            look |= !forced.is_empty();
                        }
                    }
                }
                if !look {
                    continue;
                }
                for path in &forced {
                    if watched.remove(path).is_some() {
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
                    let mut order: Vec<_> = targets.iter().collect();
                    if cfg!(windows) {
                        // Start the watches above a folder before watching the folder itself.
                        order.sort_unstable_by_key(|(path, _)| path.components().count());
                    }
                    for (path, mode) in order {
                        let had = old.get(path) == Some(mode);
                        if had || w.watch(path, *mode).is_ok() {
                            watched.insert(path.clone(), *mode);
                            if !had && desired.contains_key(path) {
                                came.push(path);
                            }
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
                        let present = if cfg!(windows) { &watched } else { &targets };
                        missing = desired.keys().any(|path| !present.contains_key(path));
                        break;
                    }
                    from_event = true;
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

    #[cfg(windows)]
    #[test]
    fn a_folder_is_watched_from_above_too() {
        let dir = crate::tests::TempDir::new("watch-parents");
        let folder = dir.join("a/b");
        std::fs::create_dir_all(&folder).unwrap();
        let desired = [(folder.clone(), RecursiveMode::Recursive)].into_iter().collect();
        let targets = targets_for(&desired);
        assert_eq!(targets.get(&folder), Some(&RecursiveMode::Recursive));
        assert_eq!(targets.get(&dir.join("a")), Some(&RecursiveMode::NonRecursive));
        assert_eq!(targets.get(&*dir), Some(&RecursiveMode::NonRecursive));
    }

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
