//! Live reload: watches the open documents and each tab's folder with FSEvents (notify), and
//! reports changed paths to the window's `poll`.

use notify::{RecommendedWatcher, RecursiveMode, Watcher as _};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

#[derive(Default)]
pub struct Watcher {
    inner: Option<RecommendedWatcher>,
    rx: Option<Receiver<PathBuf>>,
    watched: HashMap<PathBuf, RecursiveMode>,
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
        if let Ok(w) = watcher {
            self.inner = Some(w);
            self.rx = Some(rx);
        }
    }

    /// Watch exactly these files (by their folders), folders (recursively) and dirs (on their
    /// own).
    pub fn set(
        &mut self,
        files: HashSet<PathBuf>,
        folders: HashSet<PathBuf>,
        dirs: HashSet<PathBuf>,
    ) {
        let Some(w) = self.inner.as_mut() else { return };
        // What each path should be watched as. A folder that is also an open file's folder is
        // watched recursively, which covers the file.
        let mut after: HashMap<PathBuf, RecursiveMode> = files
            .iter()
            .filter_map(|f| f.parent().map(Path::to_path_buf))
            .chain(dirs)
            .map(|d| (d, RecursiveMode::NonRecursive))
            .collect();
        for f in folders {
            after.insert(f, RecursiveMode::Recursive);
        }
        for (path, mode) in &self.watched {
            if after.get(path) != Some(mode) {
                let _ = w.unwatch(path);
            }
        }
        for (path, mode) in &after {
            if self.watched.get(path) != Some(mode) {
                let _ = w.watch(path, *mode);
            }
        }
        self.watched = after;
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
