//! Live reload: watches the open documents and each tab's folder, with inotify on Linux and Rune's
//! file watcher elsewhere, and reports changed paths to the window's `poll`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

#[cfg(target_os = "linux")]
#[path = "watch/linux.rs"]
mod system;
#[cfg(not(target_os = "linux"))]
#[path = "watch/rune.rs"]
mod system;

#[derive(Default)]
pub struct Watcher {
    /// To the thread that owns the system's watcher. A big folder means thousands of watches
    /// to add, each a call into the system: they aren't made on the main thread.
    wanted: Option<system::Wanted>,
    /// `None` when the system dropped some changes.
    rx: Option<Receiver<Option<PathBuf>>>,
    /// Some changes were missed: anything may have changed.
    pub missed: bool,
}

impl Watcher {
    pub fn setup(&mut self, waker: rune::Waker) {
        let (tx, rx) = channel();
        let Ok(wanted) = system::start(tx, waker) else { return };
        self.wanted = Some(wanted);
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
        let Some(wanted) = &mut self.wanted else { return };
        // The documents' own folders first: they reload from the start, however big the rest is.
        let own = files.iter().filter_map(|f| f.parent().map(Path::to_path_buf));
        wanted.send(own.chain(dirs).collect(), folders);
    }

    /// Paths that changed since the last call.
    pub fn changes(&mut self) -> Vec<PathBuf> {
        let Some(rx) = self.rx.as_ref() else { return Vec::new() };
        let mut seen = HashSet::new();
        let mut out: Vec<PathBuf> = Vec::new();
        while let Ok(p) = rx.try_recv() {
            let Some(p) = p else {
                self.missed = true;
                continue;
            };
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

    #[cfg(target_os = "linux")]
    mod folders {
        use super::*;
        use std::os::unix::fs::MetadataExt;
        use std::time::{Duration, Instant};

        fn watcher() -> Watcher {
            let mut w = Watcher::default();
            w.setup(std::sync::Arc::new(|| {}));
            w
        }

        /// Runs `step` until it's true. The deadline is only for a test that has failed.
        fn wait_for(what: &str, mut step: impl FnMut() -> bool) {
            let began = Instant::now();
            while !step() {
                assert!(began.elapsed() < Duration::from_secs(60), "never came: {what}");
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        fn set(w: &mut Watcher, dirs: &[&Path]) {
            let dirs = dirs.iter().map(|d| d.to_path_buf()).collect();
            w.set(HashSet::new(), HashSet::new(), dirs);
        }

        /// Waits for `dir` to be watched, writing markers in it until one is seen.
        fn settle(w: &mut Watcher, dir: &Path) {
            wait_for("a watch", || {
                std::fs::write(dir.join("marker"), "").unwrap();
                w.changes().contains(&dir.join("marker"))
            });
        }

        /// All that `change` has reported. Changes come in the order they were made, so that's
        /// all there is before a marker written after it in `dir`, which is watched.
        fn after(w: &mut Watcher, dir: &Path, change: impl FnOnce()) -> Vec<PathBuf> {
            static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let last = dir.join(format!("marker-{n}"));
            change();
            std::fs::write(&last, "").unwrap();
            let mut seen: Vec<PathBuf> = Vec::new();
            wait_for("the marker", || {
                for p in w.changes() {
                    if !seen.contains(&p) {
                        seen.push(p);
                    }
                }
                seen.contains(&last)
            });
            let marker = |p: &PathBuf| {
                p.file_name().is_some_and(|n| n.as_encoded_bytes().starts_with(b"marker"))
            };
            seen.retain(|p| !marker(p));
            seen
        }

        #[test]
        fn reports_what_happens_in_the_folders_asked_for_only() {
            use std::os::unix::ffi::OsStrExt;
            let dir = crate::tests::TempDir::new("watch");
            let (sub, ignored) = (dir.join("sub"), dir.join("node_modules"));
            std::fs::create_dir(&sub).unwrap();
            std::fs::create_dir(&ignored).unwrap();
            let mut w = watcher();
            set(&mut w, &[&dir, &sub]);
            settle(&mut w, &dir);
            settle(&mut w, &sub);
            let (a, b, out) = (sub.join("a.md"), sub.join("b.md"), ignored.join("a.md"));
            let odd = sub.join(std::ffi::OsStr::from_bytes(b"\xff.md"));
            let made = dir.join("made");
            let mut gives = |change: &dyn Fn() -> std::io::Result<()>, paths: &[&Path]| {
                assert_eq!(after(&mut w, &dir, || change().unwrap()), paths);
            };
            let mode = || std::os::unix::fs::PermissionsExt::from_mode(0o600);
            gives(&|| std::fs::write(&a, ""), &[&a]);
            gives(&|| std::fs::write(&a, "more"), &[&a]);
            gives(&|| std::fs::set_permissions(&a, mode()), &[&a]);
            gives(&|| std::fs::rename(&a, &b), &[&a, &b]);
            gives(&|| std::fs::write(&odd, ""), &[&odd]);
            gives(&|| std::fs::write(&out, ""), &[]);
            gives(&|| std::fs::rename(&b, &out), &[&b]);
            gives(&|| std::fs::rename(&out, &b), &[&b]);
            gives(&|| std::fs::remove_file(&b), &[&b]);
            gives(&|| std::fs::create_dir(&made), &[&made]);

            // Folders are let go of before new ones are watched.
            set(&mut w, &[&dir, &made]);
            settle(&mut w, &made);
            let seen = after(&mut w, &dir, || std::fs::write(&a, "").unwrap());
            assert!(seen.is_empty(), "{seen:?}");
        }

        #[test]
        fn a_folder_made_again_or_replaced_is_watched_again() {
            let dir = crate::tests::TempDir::new("watch");
            let (sub, deep) = (dir.join("sub"), dir.join("sub/deep"));
            std::fs::create_dir_all(&deep).unwrap();
            let mut w = watcher();
            set(&mut w, &[&dir, &sub, &deep]);
            for d in [&*dir, &sub, &deep] {
                settle(&mut w, d);
            }
            std::fs::remove_dir_all(&sub).unwrap();
            std::fs::create_dir_all(&deep).unwrap();
            settle(&mut w, &sub);
            settle(&mut w, &deep);

            // Moved away, and another put in its place.
            std::fs::create_dir_all(dir.join("new/deep")).unwrap();
            std::fs::rename(&sub, dir.join("old")).unwrap();
            std::fs::rename(dir.join("new"), &sub).unwrap();
            settle(&mut w, &sub);
            settle(&mut w, &deep);
            let old = dir.join("old/deep/doc.md");
            let seen = after(&mut w, &deep, || std::fs::write(old, "").unwrap());
            assert!(seen.is_empty(), "{seen:?}");
        }

        #[test]
        fn two_paths_to_one_folder_are_both_reported() {
            let dir = crate::tests::TempDir::new("watch");
            let (sub, link, other) = (dir.join("sub"), dir.join("link"), dir.join("other"));
            std::fs::create_dir(&sub).unwrap();
            std::fs::create_dir(&other).unwrap();
            std::os::unix::fs::symlink(&sub, &link).unwrap();
            let mut w = watcher();
            set(&mut w, &[&dir, &sub, &link]);
            for d in [&*dir, &sub, &link] {
                settle(&mut w, d);
            }
            let write = || std::fs::write(sub.join("a.md"), "").unwrap();
            let mut both = after(&mut w, &dir, write);
            both.sort();
            assert_eq!(both, [link.join("a.md"), sub.join("a.md")]);
            // One let go leaves the other.
            set(&mut w, &[&link, &other]);
            settle(&mut w, &other);
            assert_eq!(after(&mut w, &other, write), [link.join("a.md")]);
        }

        #[test]
        fn an_open_documents_folder_is_watched_first() {
            let dir = crate::tests::TempDir::new("watch");
            let dirs: Vec<PathBuf> = (0..100).map(|i| dir.join(i.to_string())).collect();
            for d in &dirs {
                std::fs::create_dir(d).unwrap();
            }
            let mut w = watcher();
            let doc = dirs[70].join("doc.md");
            w.set([doc].into(), HashSet::new(), dirs.iter().cloned().collect());
            for d in &dirs {
                settle(&mut w, d);
            }
            // The system numbers the watches in the order they were added.
            let inode = format!(" ino:{:x} ", std::fs::metadata(&dirs[70]).unwrap().ino());
            let watches: Vec<String> = std::fs::read_dir("/proc/self/fdinfo")
                .unwrap()
                .filter_map(|f| std::fs::read_to_string(f.ok()?.path()).ok())
                .flat_map(|text| text.lines().map(String::from).collect::<Vec<_>>())
                .filter(|line| line.contains(&inode))
                .collect();
            assert!(watches.iter().any(|l| l.starts_with("inotify wd:1 ")), "{watches:?}");
        }
    }
}
