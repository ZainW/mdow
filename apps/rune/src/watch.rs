//! Live reload: watches the open documents and each tab's folder with Rune's file watcher, and
//! reports changed paths to the window's `poll`.

use rune_fs_watch::{Event, RecursiveMode};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

/// How each path is watched.
type Watches = HashMap<PathBuf, RecursiveMode>;

enum Update {
    Set(Watches),
    Seen(PathBuf),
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

impl Watcher {
    pub fn setup(&mut self, waker: rune::Waker) {
        let (tx, rx) = channel();
        let (wanted_tx, wanted_rx) = channel::<Update>();
        let seen = wanted_tx.clone();
        let events = tx.clone();
        let wake = waker.clone();
        let watcher = rune_fs_watch::Watcher::new(move |res: rune_fs_watch::Result<Event>| {
            let Ok(event) = res else { return };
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
            let mut needs_repair = false;
            while let Ok(first) = wanted_rx.recv() {
                let mut changed_desired = false;
                let mut from_event = false;
                let mut forced = HashSet::new();
                let mut should_reconcile = false;
                let handle = |update: Update,
                              desired: &mut Watches,
                              watched: &Watches,
                              needs_repair: bool,
                              forced: &mut HashSet<PathBuf>,
                              changed_desired: &mut bool,
                              from_event: &mut bool,
                              should_reconcile: &mut bool| {
                    match update {
                        Update::Set(map) => {
                            *desired = map;
                            *changed_desired = true;
                            *should_reconcile = true;
                        }
                        Update::Seen(path) => {
                            *from_event = true;
                            if watched.contains_key(&path) {
                                forced.insert(path);
                                *should_reconcile = true;
                            } else if needs_repair {
                                *should_reconcile = true;
                            }
                        }
                    }
                };
                handle(
                    first,
                    &mut desired,
                    &watched,
                    needs_repair,
                    &mut forced,
                    &mut changed_desired,
                    &mut from_event,
                    &mut should_reconcile,
                );
                while let Ok(later) = wanted_rx.try_recv() {
                    handle(
                        later,
                        &mut desired,
                        &watched,
                        needs_repair,
                        &mut forced,
                        &mut changed_desired,
                        &mut from_event,
                        &mut should_reconcile,
                    );
                }
                if !should_reconcile && !changed_desired {
                    continue;
                }
                for path in &forced {
                    if watched.remove(path).is_some() {
                        let _ = w.unwatch(path);
                    }
                }
                let targets = targets_for(&desired);
                let old = std::mem::take(&mut watched);
                for (path, mode) in &old {
                    if targets.get(path) != Some(mode) {
                        let _ = w.unwatch(path);
                    }
                }
                let mut newly_desired = Vec::new();
                for (path, mode) in &targets {
                    if old.get(path) != Some(mode) {
                        if w.watch(path, *mode).is_ok() {
                            watched.insert(path.clone(), *mode);
                            if desired.get(path) == Some(mode) {
                                newly_desired.push(path.clone());
                            }
                        }
                    } else {
                        watched.insert(path.clone(), *mode);
                    }
                }
                let mut listed = false;
                for path in newly_desired {
                    let parent_watched = path.parent().is_some_and(|parent| {
                        old.contains_key(parent) && targets.contains_key(parent)
                    });
                    if from_event || parent_watched {
                        listed |= list_dir(&path, &events);
                    }
                }
                if listed {
                    wake();
                }
                needs_repair = desired.iter().any(|(path, mode)| watched.get(path) != Some(mode));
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

    #[cfg(target_os = "linux")]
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
            !w.changes().is_empty()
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
}
