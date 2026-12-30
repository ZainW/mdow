//! Linux's own watching: one inotify descriptor, and a watch for each folder. Rune's watcher looks
//! at every folder again for each one it adds, which takes minutes in a folder of thousands.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::{CString, OsStr};
use std::fs::File;
use std::io::{self, ErrorKind, PipeReader, PipeWriter, Read, Write};
use std::ops::Bound;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

/// What Rune's watcher asks for, so the same changes are seen.
const MASK: u32 = libc::IN_CREATE
    | libc::IN_DELETE
    | libc::IN_DELETE_SELF
    | libc::IN_MODIFY
    | libc::IN_CLOSE_WRITE
    | libc::IN_ATTRIB
    | libc::IN_MOVED_FROM
    | libc::IN_MOVED_TO
    | libc::IN_MOVE_SELF
    | libc::IN_EXCL_UNLINK
    | libc::IN_ONLYDIR;

/// These leave every folder where it was.
const WRITES: u32 = libc::IN_MODIFY | libc::IN_CLOSE_WRITE | libc::IN_ATTRIB;

/// How many watches are added or let go between two looks at what changed. Each one let go is an
/// event too, and the system holds 16,384 of them.
const STEP: usize = 256;

/// Tells the thread which folders to watch. It ends when this is dropped.
pub struct Wanted {
    folders: Sender<Vec<PathBuf>>,
    wake: PipeWriter,
}

impl Wanted {
    /// Watch exactly `dirs`, each on its own and the first ones first. No `trees`: inotify can't
    /// watch one, so the scan's folders are all in `dirs`.
    pub fn send(&mut self, dirs: Vec<PathBuf>, _trees: HashSet<PathBuf>) {
        let _ = self.folders.send(dirs);
        let _ = self.wake.write(&[0]);
    }
}

/// Sends each path that changed, and `None` when some changes were missed, once every folder is
/// watched again.
pub fn start(changed: Sender<Option<PathBuf>>, waker: rune::Waker) -> io::Result<Wanted> {
    let watches = Watches::new(changed)?;
    let (woken, wake) = io::pipe()?;
    let (folders, wanted) = channel();
    std::thread::Builder::new()
        .name("watch".into())
        .spawn(move || watches.run(&wanted, woken, &waker))?;
    Ok(Wanted { folders, wake })
}

/// A folder that's wanted, or the nearest one above a wanted one that's missing.
#[derive(Default)]
struct Folder {
    id: Option<i32>,
    wanted: bool,
    /// The last pass that found it.
    pass: usize,
    /// Just made, and may have been filled since it was scanned.
    made: bool,
    /// A pass has looked at it, so a new watch means another folder is there, or it's back.
    looked: bool,
}

/// Every wanted folder is looked at, in passes: when others are asked for, and when anything says
/// that one of them, or one above it, has come, gone or been replaced.
struct Watches {
    events: File,
    folders: BTreeMap<Arc<Path>, Folder>,
    /// The folders of each watch. Two paths to one folder, through a link, share a watch.
    paths: HashMap<i32, Vec<Arc<Path>>>,
    /// To let go of.
    extra: Vec<Arc<Path>>,
    wanted: Vec<Arc<Path>>,
    /// Where in `wanted` this pass is.
    at: usize,
    pass: usize,
    /// Another pass is due after this one.
    again: bool,
    /// Changes were missed. Told once no pass is due: what's gone after that is an event again.
    missed: bool,
    changed: Sender<Option<PathBuf>>,
}

impl Watches {
    fn new(changed: Sender<Option<PathBuf>>) -> io::Result<Watches> {
        let events = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        if events < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Watches {
            events: unsafe { File::from_raw_fd(events) },
            folders: BTreeMap::new(),
            paths: HashMap::new(),
            extra: Vec::new(),
            wanted: Vec::new(),
            at: 0,
            pass: 0,
            again: false,
            missed: false,
            changed,
        })
    }

    fn busy(&self) -> bool {
        self.again || self.at < self.wanted.len() || !self.extra.is_empty()
    }

    fn run(mut self, wanted: &Receiver<Vec<PathBuf>>, mut woken: PipeReader, waker: &rune::Waker) {
        let mut buf = vec![0; 64 * 1024];
        loop {
            let poll = |fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
            let mut fds = [poll(woken.as_raw_fd()), poll(self.events.as_raw_fd())];
            let wait = if self.busy() { 0 } else { -1 };
            if unsafe { libc::poll(fds.as_mut_ptr(), 2, wait) } < 0 {
                if io::Error::last_os_error().kind() == ErrorKind::Interrupted {
                    continue;
                }
                return;
            }
            if fds[0].revents & libc::POLLHUP != 0 {
                return;
            }
            if fds[0].revents != 0 {
                let _ = woken.read(&mut buf);
                // Only the latest matters.
                if let Some(folders) = wanted.try_iter().last() {
                    self.want(&folders);
                }
            }
            let mut sent = false;
            if fds[1].revents != 0 {
                match self.events.read(&mut buf) {
                    Ok(n) => sent = self.take_events(&buf[..n]),
                    Err(e)
                        if matches!(e.kind(), ErrorKind::Interrupted | ErrorKind::WouldBlock) => {}
                    Err(_) => return,
                }
            }
            if self.step() || sent {
                waker();
            }
        }
    }

    fn want(&mut self, wanted: &[PathBuf]) {
        // One that's new somewhere under a folder watched already was just made there.
        let watched = |p: &Path| self.folders.get(p).is_some_and(|f| f.id.is_some());
        let made = |p: &PathBuf| {
            !self.folders.contains_key(p.as_path()) && p.ancestors().skip(1).any(watched)
        };
        let made: Vec<bool> = wanted.iter().map(made).collect();
        for folder in self.folders.values_mut() {
            folder.wanted = false;
        }
        self.wanted.clear();
        for (path, made) in wanted.iter().zip(made) {
            let path: Arc<Path> = path.as_path().into();
            let folder = self.folders.entry(path.clone()).or_default();
            folder.wanted = true;
            folder.made |= made;
            self.wanted.push(path);
        }
        // Let go of first, to make room under the system's limit.
        self.extra = self.unwanted(|_| true);
        self.at = self.wanted.len();
        self.again = true;
    }

    fn unwanted(&self, which: impl Fn(&Folder) -> bool) -> Vec<Arc<Path>> {
        let folders = self.folders.iter().filter(|(_, f)| !f.wanted && which(f));
        folders.map(|(p, _)| p.clone()).collect()
    }

    /// Lets go of a few more folders, or looks at a few more. Whether anything was reported.
    fn step(&mut self) -> bool {
        if self.extra.is_empty() && self.at == self.wanted.len() && self.again {
            (self.again, self.at) = (false, 0);
            self.pass += 1;
        }
        let mut sent = false;
        for _ in 0..STEP {
            if let Some(path) = self.extra.pop() {
                self.let_go(&path);
                self.folders.remove(&path);
            } else if let Some(path) = self.wanted.get(self.at).cloned() {
                self.at += 1;
                // One that can't be watched, as over the system's limit, waits for the next pass.
                sent |= self.look(&path).unwrap_or(false);
                if self.at == self.wanted.len() {
                    self.extra = self.unwanted(|f| f.pass != self.pass);
                }
            } else {
                break;
            }
        }
        if self.missed && !self.busy() {
            self.missed = false;
            sent |= self.changed.send(None).is_ok();
        }
        sent
    }

    /// Watches the folder that's at `path` now, which may not be the one that was, or the nearest
    /// one above it while there's none. Whether what's in it was reported.
    fn look(&mut self, path: &Path) -> io::Result<bool> {
        let Some(folder) = self.folders.get_mut(path) else { return Ok(false) };
        let made = std::mem::take(&mut folder.made);
        let mut looked = std::mem::replace(&mut folder.looked, true);
        loop {
            let mut above = path.ancestors();
            let (at, new) = loop {
                let Some(at) = above.next() else { return Ok(false) };
                match self.watch(at) {
                    Ok(new) => break (at, new),
                    Err(e)
                        if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) =>
                    {
                        self.gone(at);
                    }
                    Err(e) => return Err(e),
                }
            };
            if at == path {
                // What's in it says nothing of what was in the one before.
                self.missed |= new && looked;
                return Ok(new && (made || looked) && self.list(path));
            }
            if !new {
                return Ok(false);
            }
            // It may have come back before the one above it was watched.
            looked = true;
        }
    }

    /// Whether the watch is a new one.
    fn watch(&mut self, path: &Path) -> io::Result<bool> {
        let name = CString::new(path.as_os_str().as_bytes())?;
        let id = unsafe { libc::inotify_add_watch(self.events.as_raw_fd(), name.as_ptr(), MASK) };
        if id < 0 {
            return Err(io::Error::last_os_error());
        }
        if let Some(folder) = self.folders.get_mut(path).filter(|f| f.id == Some(id)) {
            folder.pass = self.pass;
            return Ok(false);
        }
        self.gone(path);
        let path: Arc<Path> = path.into();
        let folder = self.folders.entry(path.clone()).or_default();
        (folder.id, folder.pass) = (Some(id), self.pass);
        self.paths.entry(id).or_default().push(path);
        Ok(true)
    }

    /// The folder watched at `path` isn't there now. Ones looked at before it in this pass may have
    /// gone with it, so there's another.
    fn gone(&mut self, path: &Path) {
        if self.folders.get(path).is_some_and(|f| f.id.is_some()) {
            self.let_go(path);
            self.again = true;
        }
    }

    fn let_go(&mut self, path: &Path) {
        let Some(id) = self.folders.get_mut(path).and_then(|f| f.id.take()) else { return };
        let Some(paths) = self.paths.get_mut(&id) else { return };
        paths.retain(|p| **p != *path);
        if paths.is_empty() {
            self.paths.remove(&id);
            unsafe { libc::inotify_rm_watch(self.events.as_raw_fd(), id) };
        }
    }

    fn list(&self, path: &Path) -> bool {
        let Ok(entries) = std::fs::read_dir(path) else { return false };
        let mut sent = false;
        for entry in entries.flatten() {
            sent |= self.changed.send(Some(entry.path())).is_ok();
        }
        sent
    }

    /// Whether `path` is one of the folders, or above one.
    fn leads_to_any(&self, path: &Path) -> bool {
        let from = (Bound::Included(path), Bound::Unbounded);
        self.folders.range::<Path, _>(from).next().is_some_and(|(p, _)| p.starts_with(path))
    }

    /// Whether anything in `buf` was sent on.
    fn take_events(&mut self, buf: &[u8]) -> bool {
        const HEADER: usize = size_of::<libc::inotify_event>();
        let mut sent = false;
        let mut rest = buf;
        while let Some((header, after)) = rest.split_first_chunk::<HEADER>() {
            // The watch, what happened, a cookie that pairs moves, and the length of the name.
            let [id, mask, _, len] =
                [0, 4, 8, 12].map(|i| u32::from_ne_bytes(header[i..i + 4].try_into().unwrap()));
            let (name, after) = after.split_at(len as usize);
            rest = after;
            let id = id as i32;
            if mask & libc::IN_Q_OVERFLOW != 0 {
                (self.missed, self.again) = (true, true);
            } else if mask & libc::IN_IGNORED != 0 {
                // The system let it go: the folder was deleted.
                for path in self.paths.remove(&id).unwrap_or_default() {
                    if let Some(folder) = self.folders.get_mut(&path) {
                        folder.id = None;
                    }
                    self.again = true;
                }
            } else if mask & libc::IN_UNMOUNT == 0
                && let Some(folders) = self.paths.get(&id)
            {
                let name = name.split(|b| *b == 0).next().unwrap_or_default();
                let at = |folder: &Arc<Path>| match name {
                    [] => folder.to_path_buf(),
                    name => folder.join(OsStr::from_bytes(name)),
                };
                for path in folders.iter().map(at).collect::<Vec<_>>() {
                    self.again |= mask & WRITES == 0 && self.leads_to_any(&path);
                    sent |= self.changed.send(Some(path)).is_ok();
                }
            }
        }
        sent
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn watches() -> (Watches, Receiver<Option<PathBuf>>) {
        let (changed, rx) = channel();
        (Watches::new(changed).unwrap(), rx)
    }

    /// A folder made with others in it is scanned before it's watched, and filled meanwhile.
    #[test]
    fn a_new_folder_is_reported_with_what_is_in_it() {
        let dir = crate::tests::TempDir::new("watch");
        let (a, b) = (dir.join("a"), dir.join("a/b"));
        let (mut w, rx) = watches();
        w.want(&[dir.to_path_buf()]);
        assert!(!w.step(), "nothing is new in one that's opened");
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(b.join("doc.md"), "").unwrap();
        w.want(&[dir.to_path_buf(), b.clone(), a.clone()]);
        assert!(w.step());
        let mut told: Vec<_> = rx.try_iter().flatten().collect();
        told.sort();
        assert_eq!(told, [b.clone(), b.join("doc.md")]);
    }

    fn read(w: &mut Watches) {
        let mut buf = vec![0; 64 * 1024];
        while let Ok(n) = w.events.read(&mut buf) {
            w.take_events(&buf[..n]);
        }
    }

    /// The work for each folder doesn't grow with how many there are.
    #[test]
    fn each_folder_takes_one_turn_and_the_first_come_first() {
        let dir = crate::tests::TempDir::new("watch");
        let dirs: Vec<PathBuf> = (0..STEP * 4).map(|i| dir.join(i.to_string())).collect();
        for d in &dirs {
            std::fs::create_dir(d).unwrap();
        }
        let (mut w, _rx) = watches();
        w.want(&dirs);
        for done in 1..=4 {
            w.step();
            let (now, later) = dirs.split_at(STEP * done);
            assert!(now.iter().all(|d| w.folders[d.as_path()].id.is_some()));
            assert!(later.iter().all(|d| w.folders[d.as_path()].id.is_none()));
        }
        assert!(!w.busy());
        w.want(&dirs[..1]);
        while w.busy() {
            w.step();
        }
        assert_eq!((w.folders.len(), w.paths.len()), (1, 1));
    }

    #[test]
    fn only_a_wanted_folder_that_comes_or_goes_starts_a_pass() {
        let dir = crate::tests::TempDir::new("watch");
        let sub = dir.join("sub");
        std::fs::create_dir(&sub).unwrap();
        let (mut w, _rx) = watches();
        w.want(&[dir.to_path_buf(), sub.clone()]);
        w.step();
        let (doc, target) = (sub.join("doc.md"), sub.join("target"));
        std::fs::write(&doc, "").unwrap();
        std::fs::write(&doc, "more").unwrap();
        std::fs::rename(&doc, sub.join("other.md")).unwrap();
        std::fs::remove_file(sub.join("other.md")).unwrap();
        for _ in 0..100 {
            std::fs::create_dir_all(target.join("debug")).unwrap();
            std::fs::remove_dir_all(&target).unwrap();
        }
        read(&mut w);
        assert!(!w.busy());

        std::fs::rename(&sub, dir.join("moved")).unwrap();
        read(&mut w);
        assert!(w.busy());
        while w.busy() {
            w.step();
        }
        assert_eq!(w.pass, 3, "one that finds it gone, and one after it");
        std::fs::rename(dir.join("moved"), &sub).unwrap();
        read(&mut w);
        assert!(w.busy());
    }

    #[test]
    fn missed_changes_are_told_once_the_folders_are_watched_again() {
        let dir = crate::tests::TempDir::new("watch");
        let (sub, doc) = (dir.join("sub"), dir.join("sub/doc.md"));
        std::fs::create_dir(&sub).unwrap();
        let (mut w, rx) = watches();
        w.want(std::slice::from_ref(&sub));
        w.step();
        let before = w.folders[sub.as_path()].id;
        std::fs::remove_dir(&sub).unwrap();
        std::fs::create_dir(&sub).unwrap();
        std::fs::write(&doc, "").unwrap();
        let mut lost = [0; size_of::<libc::inotify_event>()];
        lost[..4].copy_from_slice(&(-1i32).to_ne_bytes());
        lost[4..8].copy_from_slice(&libc::IN_Q_OVERFLOW.to_ne_bytes());
        w.take_events(&lost);
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [], "it isn't watched yet");
        while w.busy() {
            w.step();
        }
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [Some(doc.clone()), None]);
        assert_ne!(w.folders[sub.as_path()].id, before);
        assert_eq!(w.paths.len(), 1);
        // The app scans now, and this comes after.
        std::fs::remove_file(&doc).unwrap();
        read(&mut w);
        assert!(rx.try_iter().any(|p| p == Some(doc.clone())));
    }

    /// The folder above an open document's is replaced, which nothing says, and then opened itself.
    #[test]
    fn a_folder_opened_around_one_that_was_watched_is_looked_at_again() {
        let dir = crate::tests::TempDir::new("watch");
        let (b, a, fresh) = (dir.join("b"), dir.join("b/a"), dir.join("fresh"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(fresh.join("a")).unwrap();
        let (mut w, rx) = watches();
        w.want(std::slice::from_ref(&a));
        w.step();
        std::fs::rename(&b, dir.join("old")).unwrap();
        std::fs::rename(&fresh, &b).unwrap();
        w.want(&[b, a.clone()]);
        w.step();
        std::fs::write(a.join("doc.md"), "").unwrap();
        read(&mut w);
        assert!(rx.try_iter().any(|p| p == Some(a.join("doc.md"))));
    }

    /// Folders made, deleted, moved and asked for in any order: in the end each one wanted is
    /// watched, or the nearest above it while it's missing, and nothing else is. A tab wants all the
    /// folders down to one, and a document only its own, which is put right when folders are next
    /// asked for if one above it was moved. A tab's top one is never deleted here: the system says
    /// that only once nothing has it open, and another test's new process may for a moment.
    #[test]
    fn whatever_happens_the_right_folders_are_watched() {
        let dir = crate::tests::TempDir::new("watch");
        let all: Vec<PathBuf> = ["a", "b"]
            .iter()
            .flat_map(|x| {
                ["", "/a", "/b", "/a/a", "/a/b", "/b/a"].map(|y| dir.join(format!("{x}{y}")))
            })
            .collect();
        let mut seed = 7u32;
        let mut pick = |n: usize| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) as usize % n
        };
        let (mut w, _rx) = watches();
        let mut wanted: Vec<PathBuf> = all.clone();
        wanted.push(dir.to_path_buf());
        let mut tabs = true;
        w.want(&wanted);
        for round in 0..2_000 {
            for _ in 0..=pick(4) {
                let (one, other) = (&all[pick(all.len())], &all[pick(all.len())]);
                // Some can't be done, which is as good.
                let _ = match pick(5) {
                    0 | 1 => std::fs::create_dir_all(one),
                    2 => std::fs::remove_dir_all(one),
                    3 => std::fs::rename(one, other),
                    _ => {
                        wanted = all.iter().filter(|_| pick(2) == 0).cloned().collect();
                        tabs = pick(2) == 0;
                        if tabs {
                            let some = wanted.clone();
                            let above = |p: &PathBuf| some.iter().any(|q| q.starts_with(p));
                            wanted = all.iter().filter(|p| above(p)).cloned().collect();
                            wanted.push(dir.to_path_buf());
                        }
                        w.want(&wanted);
                        Ok(())
                    }
                };
                if pick(2) == 0 {
                    w.step();
                }
            }
            if !tabs {
                w.want(&wanted);
            }
            read(&mut w);
            while w.busy() {
                w.step();
                read(&mut w);
            }
            let there = |p: &&Path| p.is_dir();
            let mut right: Vec<&Path> =
                wanted.iter().map(|p| p.ancestors().find(there).unwrap()).collect();
            right.sort();
            right.dedup();
            let has = |f: &Folder| f.id.is_some();
            let watched: Vec<Arc<Path>> =
                w.folders.iter().filter(|(_, f)| has(f)).map(|(p, _)| p.clone()).collect();
            assert_eq!(watched.iter().map(|p| &**p).collect::<Vec<_>>(), right, "round {round}");
            for p in &watched {
                assert!(!w.watch(p).unwrap(), "round {round}: another folder's watch at {p:?}");
            }
            assert_eq!(w.paths.len(), right.len(), "round {round}");
        }
    }
}
