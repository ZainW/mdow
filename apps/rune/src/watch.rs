//! Live reload: watches the open documents and each tab's folder with FSEvents (notify), and
//! reports changed paths to the window's `poll`.

use notify::{RecursiveMode, Watcher as _};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

/// How each path is watched.
type Watches = HashMap<PathBuf, RecursiveMode>;

#[derive(Default)]
pub struct Watcher {
    /// To the thread that owns the system's watcher. A big folder means thousands of watches
    /// to add, each a round trip to notify's own thread: they aren't made on the main thread.
    wanted: Option<Sender<Watches>>,
    rx: Option<Receiver<PathBuf>>,
}

impl Watcher {
    pub fn setup(&mut self, waker: rune::Waker) {
        let (tx, rx) = channel();
        let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            let Ok(event) = res else { return };
            if matches!(event.kind, notify::EventKind::Access(_)) {
                return;
            }
            for path in event.paths {
                let _ = tx.send(path);
            }
            waker();
        });
        let Ok(mut w) = watcher else { return };
        let (wanted_tx, wanted_rx) = channel::<Watches>();
        std::thread::spawn(move || {
            let mut watched = Watches::new();
            while let Ok(mut after) = wanted_rx.recv() {
                // Only the latest matters.
                while let Ok(later) = wanted_rx.try_recv() {
                    after = later;
                }
                for (path, mode) in &watched {
                    if after.get(path) != Some(mode) {
                        let _ = w.unwatch(path);
                    }
                }
                for (path, mode) in &after {
                    if watched.get(path) != Some(mode) {
                        let _ = w.watch(path, *mode);
                    }
                }
                watched = after;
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
        let _ = wanted.send(after);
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
        let dir = std::env::temp_dir().join(format!("mdow-watch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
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
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(seen);
    }
}
