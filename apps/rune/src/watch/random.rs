//! Random changes to random folders, with what an app keeps of them: the listing, the text it
//! searches and the document that's open. After each round all must be as it is on disk, and every
//! folder heard. The same for one of Rune's watchers with every folder in it.
//!
//! `MDOW_WATCH_ROUNDS` and `MDOW_WATCH_SEED` run more, `TMPDIR` on another file system.

use super::{Known, Watcher, Watches, in_order};
use crate::files::{MAX_FILES, Scan, flatten_files, scan_folder};
use rune_fs_watch::RecursiveMode;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Only for a test that has failed.
const DEADLINE: Duration = Duration::from_secs(10);

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % n as u64) as usize
    }
}

/// What the app does with a watcher: a document is open, then the folder around it.
struct Listing {
    each: usize,
    watcher: Watcher,
    root: PathBuf,
    scan: Scan,
    /// The documents as they were last searched.
    searched: HashMap<PathBuf, String>,
    open: PathBuf,
    shown: Option<String>,
    told: HashSet<PathBuf>,
}

impl Listing {
    /// With only the document open.
    fn new(root: &Path, open: &Path, each: usize, gate: &Arc<Mutex<()>>) -> Listing {
        let mut watcher = Watcher::default();
        let gate = gate.clone();
        watcher.start(Arc::new(move || drop(gate.lock())), each);
        watcher.set(HashSet::from([open.into()]), HashSet::new(), HashSet::new());
        Listing {
            each,
            watcher,
            root: root.into(),
            scan: Scan::default(),
            searched: HashMap::new(),
            open: open.into(),
            shown: fs::read_to_string(open).ok(),
            told: HashSet::new(),
        }
    }

    fn look(&mut self) {
        self.scan = scan_folder(&self.root);
        self.searched = texts(&self.scan);
        self.watcher.known.extend(self.scan.known());
        let dirs = self.scan.dirs.iter().cloned().collect();
        self.watcher.set(HashSet::from([self.open.clone()]), HashSet::new(), dirs);
    }

    fn poll(&mut self) {
        let changes = self.watcher.changes();
        let missed = std::mem::take(&mut self.watcher.missed);
        let edited = std::mem::take(&mut self.watcher.edited);
        if missed || changes.iter().any(|p| self.scan.changed_by(&self.root, p)) {
            self.look();
        } else if edited || changes.iter().any(|p| self.scan.lists_document(p)) {
            self.searched = texts(&self.scan);
        }
        if missed || changes.iter().any(|p| self.open.starts_with(p)) {
            self.shown = fs::read_to_string(&self.open).ok();
        }
        self.told.extend(changes);
    }

    /// What isn't as it is now.
    fn wrong(&self) -> Option<String> {
        let truth = scan_folder(&self.root);
        if self.scan.tree != truth.tree || self.scan.dirs != truth.dirs {
            return Some(format!(
                "lists {:?} in {:?}, not {:?} in {:?}",
                self.scan.tree, self.scan.dirs, truth.tree, truth.dirs
            ));
        }
        let texts = texts(&truth);
        if self.searched != texts {
            return Some(format!("searches {:?}, not {texts:?}", self.searched));
        }
        let text = fs::read_to_string(&self.open).ok();
        (self.shown != text).then(|| format!("shows {:?}, not {text:?}", self.shown))
    }
}

/// The text of each document in `scan`.
fn texts(scan: &Scan) -> HashMap<PathBuf, String> {
    let mut files = Vec::new();
    flatten_files(&scan.tree, &mut files);
    files.into_iter().map(|p| (p.clone(), fs::read_to_string(&p).unwrap_or_default())).collect()
}

struct Folders {
    random: Random,
    dir: PathBuf,
    root: PathBuf,
    made: usize,
}

impl Folders {
    fn folder(&mut self) -> PathBuf {
        let depth = if self.random.below(20) == 0 { 10 } else { 1 + self.random.below(4) };
        (0..depth).fold(self.root.clone(), |p, _| p.join(["a", "b", "c"][self.random.below(3)]))
    }

    fn document(&mut self) -> PathBuf {
        let folder = if self.random.below(4) == 0 { self.root.clone() } else { self.folder() };
        folder.join(["d.md", "e.md"][self.random.below(2)])
    }

    fn text(&mut self) -> String {
        self.made += 1;
        format!("# {}\n", self.made)
    }

    /// Somewhere outside the folder that's open: a new place, or one that something is in.
    fn outside(&mut self, new: bool) -> PathBuf {
        self.made += usize::from(new);
        let n = if new { self.made } else { self.random.below(self.made + 1) };
        self.dir.join("outside").join(n.to_string())
    }

    fn fill(&mut self, folder: &Path) {
        let _ = fs::create_dir_all(folder);
        for sub in ["", "a", "b", "a/b"] {
            if self.random.below(3) > 0 {
                let _ = fs::create_dir_all(folder.join(sub));
                let _ = fs::write(folder.join(sub).join("d.md"), self.text());
            }
        }
    }

    /// Another folder in its place, with some of the same names in it.
    fn swap(&mut self, folder: &Path) -> std::io::Result<()> {
        let (away, fresh) = (self.outside(true), self.outside(true));
        self.fill(&fresh);
        fs::rename(folder, away).and_then(|()| fs::rename(fresh, folder))
    }

    /// A folder where a document was, of the same name.
    fn folder_for_document(&mut self) -> std::io::Result<()> {
        let path = self.document();
        let _ = fs::remove_file(&path);
        fs::create_dir_all(path.join("a"))
    }

    /// One change. Some can't be made, which is as good.
    fn change(&mut self) {
        let (one, other) = (self.folder(), self.folder());
        let _ = match self.random.below(21) {
            0..=2 => fs::create_dir_all(one),
            3..=6 => {
                let (path, text) = (self.document(), self.text());
                fs::write(path, text)
            }
            7 => {
                let (path, text) = (self.document(), self.text());
                let temporary = path.with_extension("tmp");
                fs::write(&temporary, text).and_then(|()| fs::rename(temporary, path))
            }
            8 => {
                let path = self.document();
                fs::remove_file(&path).or_else(|_| fs::remove_dir_all(path))
            }
            9 => fs::rename(self.document(), self.document()),
            10 => fs::remove_dir_all(one),
            11 | 12 => fs::rename(one, other),
            13 => fs::rename(one, self.outside(true)),
            14 => fs::rename(self.outside(false), one),
            15 | 16 => {
                let one = if self.random.below(8) == 0 { self.root.clone() } else { one };
                self.swap(&one)
            }
            // Under a name no folder gets: a link that's swapped for a folder just as the one it's
            // in is swapped goes unheard, by one of Rune's watchers too.
            17 => std::os::unix::fs::symlink(self.dir.join("linked"), one.join("link")),
            18 => fs::write(self.dir.join("linked/d.md"), self.text()),
            19 => self.folder_for_document(),
            _ => {
                let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
                fs::set_permissions(one, mode)
            }
        };
    }

    /// A change to a document or folder in the one that's open.
    fn change_inside(&mut self) {
        let (path, text) = (self.document(), self.text());
        let folder = self.folder();
        let _ = match self.random.below(6) {
            0 => fs::create_dir_all(folder),
            3 => self.folder_for_document(),
            // Where a link may have been, which led to one that's read already.
            4 => {
                let _ = fs::remove_file(folder.join("link"));
                fs::create_dir_all(folder.join("link"))
            }
            1 => fs::write(path, text),
            2 => fs::remove_file(path),
            _ => fs::remove_dir_all(folder),
        };
    }

    /// More changes than the system holds for a watcher that's busy.
    fn flood(&mut self) {
        for i in 0..12_000 {
            let _ = fs::write(self.root.join(format!(".flood-{i}")), "");
        }
    }

    fn end_flood(&mut self) {
        for i in 0..12_000 {
            let _ = fs::remove_file(self.root.join(format!(".flood-{i}")));
        }
    }
}

#[test]
fn whatever_happens_the_listing_is_right_and_all_is_told() {
    let number =
        |name: &str, or: usize| std::env::var(name).ok().and_then(|n| n.parse().ok()).unwrap_or(or);
    let (rounds, seed) = (number("MDOW_WATCH_ROUNDS", 300), number("MDOW_WATCH_SEED", 1));
    let mut floods = 0;
    for tree in 0..rounds.div_ceil(10) {
        let seed = seed * 1_000_000 + tree;
        let dir = crate::tests::TempDir::new("watch-random");
        let root = dir.join("open");
        let mut on = Folders {
            random: Random(seed as u64),
            dir: dir.to_path_buf(),
            root: root.clone(),
            made: 0,
        };
        for d in ["open", "outside", "linked/a"] {
            fs::create_dir_all(dir.join(d)).unwrap();
        }
        (0..30).for_each(|_| on.change());
        let gate = Arc::new(Mutex::new(()));
        let open = root.join(["d.md", "a/d.md"][on.random.below(2)]);
        // Few enough in each watcher that every tree has several.
        let mut ours = Listing::new(&root, &open, 6, &gate);
        let mut one = Listing::new(&root, &open, usize::MAX, &gate);
        // With only the document open, and as the folders are first watched.
        std::thread::sleep(Duration::from_micros(on.random.below(2_000) as u64));
        if on.random.below(3) == 0 {
            let _ = on.swap(&root);
        }
        (0..on.random.below(3)).for_each(|_| on.change());
        for listing in [&mut ours, &mut one] {
            listing.look();
            std::thread::sleep(Duration::from_micros(on.random.below(200) as u64));
            (0..on.random.below(4)).for_each(|_| on.change());
        }
        for listing in [&mut ours, &mut one] {
            if let Err(wrong) = settle(listing, ".mark") {
                panic!("seed {seed}, as it opens, {}: {wrong}", listing.each);
            }
        }
        for round in 0..10 {
            let flood = tree % 10 == 3 && round == 5;
            let held = flood.then(|| gate.lock().unwrap());
            if flood {
                on.flood();
            }
            for _ in 0..=on.random.below(12) {
                on.change();
                match on.random.below(8) {
                    0 => ours.poll(),
                    1 => one.poll(),
                    2 => std::thread::sleep(Duration::from_millis(1)),
                    _ => {}
                }
            }
            drop(held);
            for listing in [&mut ours, &mut one] {
                if let Err(wrong) = settle(listing, &format!(".mark-{round}")) {
                    panic!("seed {seed}, round {round}, {}: {wrong}", listing.each);
                }
            }
            if flood {
                floods += 1;
                on.end_flood();
            }
        }
    }
    eprintln!("{rounds} rounds, {floods} with more changes than the system holds");
}

/// Waits until all is right and every folder is heard, or says what never is.
fn settle(listing: &mut Listing, mark: &str) -> Result<(), String> {
    let began = Instant::now();
    let wait = |what: String| {
        std::thread::sleep(Duration::from_millis(2));
        if began.elapsed() > DEADLINE { Err(what) } else { Ok(()) }
    };
    loop {
        listing.poll();
        let Some(wrong) = listing.wrong() else { break };
        wait(wrong)?;
    }
    let mut marks: Vec<PathBuf> = listing.scan.dirs.iter().map(|dir| dir.join(mark)).collect();
    while !marks.is_empty() {
        wait(format!("never hears of {marks:?}"))?;
        // Again, as a folder may only be watched by now.
        marks.iter().for_each(|mark| drop(fs::write(mark, "")));
        listing.poll();
        marks.retain(|mark| !listing.told.contains(mark));
    }
    // The marks changed nothing.
    listing.wrong().map_or(Ok(()), Err)
}

/// Sets the document and what `scan` read, and gives what's told by the time it's done, but for what's
/// right in `dir`.
fn told_by_setting(watcher: &mut Watcher, dir: &Path, open: &Path, scan: &Scan) -> Vec<PathBuf> {
    let mut told = Vec::new();
    for turn in ["one", "two"] {
        let done = dir.join(turn);
        let _ = fs::remove_dir_all(&done);
        fs::create_dir_all(&done).unwrap();
        fs::write(done.join("d.md"), "").unwrap();
        let unread = Known::Read { began: None, cut: false };
        watcher.known.extend(scan.known().chain([(done.clone(), unread)]));
        let dirs = scan.dirs.iter().cloned().chain([done.clone()]).collect();
        watcher.set(HashSet::from([open.into()]), HashSet::new(), dirs);
        let began = Instant::now();
        while !told.contains(&done.join("d.md")) {
            assert!(began.elapsed() < DEADLINE, "nothing is told");
            std::thread::sleep(Duration::from_millis(1));
            told.extend(watcher.changes());
        }
    }
    told.retain(|p| !["one", "two"].iter().any(|turn| p.starts_with(dir.join(turn))));
    told
}

/// Opening the folder around a document that's open: what's told is what came or went since the
/// scan, and nothing if nothing did.
#[test]
fn a_folder_that_opens_tells_only_what_changed_since_its_scan() {
    for seed in 0..60 {
        let dir = crate::tests::TempDir::new("watch-opens");
        let root = dir.join("open");
        for d in ["open/a/b/c/a/b/c/a/b/c", "outside", "linked/a"] {
            fs::create_dir_all(dir.join(d)).unwrap();
        }
        let mut on =
            Folders { random: Random(seed), dir: dir.to_path_buf(), root: root.clone(), made: 0 };
        (0..30).for_each(|_| on.change());
        let open = root.join("d.md");
        let _ = fs::create_dir_all(&root);
        let _ = fs::remove_dir_all(&open);
        fs::write(&open, "").unwrap();
        fs::write(root.join("other.txt"), "").unwrap();
        let mut watcher = Watcher::default();
        watcher.start(Arc::new(|| {}), 6);
        let mut set = |scan: &Scan| told_by_setting(&mut watcher, &dir, &open, scan);
        // It may have been saved since it was read.
        assert_eq!(set(&Scan::default()), std::slice::from_ref(&open));
        let scan = scan_folder(&root);
        let changes = on.random.below(3);
        // Not the folder itself, which is watched.
        (0..changes).for_each(|_| on.change_inside());
        let told = set(&scan);
        let truth = scan_folder(&root);
        let changed = truth.tree != scan.tree || truth.dirs != scan.dirs;
        let tells = told.iter().any(|p| scan.changed_by(&root, p));
        assert_eq!(tells, changed, "seed {seed}: {told:?}");
        assert!(changes > 0 || told.is_empty(), "seed {seed}: {told:?}");
    }
}

/// Whichever of Rune's watchers has them.
#[test]
fn folders_that_are_let_go_of_are_heard_no_more() {
    let dir = crate::tests::TempDir::new("watch-let-go");
    let dirs = ["a", "b", "c", "d"].map(|name| dir.join(name));
    dirs.iter().for_each(|d| fs::create_dir(d).unwrap());
    let mut watcher = Watcher::default();
    // Two to a watcher, as one that's left with none goes whole.
    watcher.start(Arc::new(|| {}), 2);
    let mut hears_only = |heard: &[PathBuf]| {
        watcher.set(HashSet::new(), HashSet::new(), heard.iter().cloned().collect());
        let began = Instant::now();
        loop {
            dirs.iter().for_each(|d| fs::write(d.join("d.md"), "").unwrap());
            std::thread::sleep(Duration::from_millis(20));
            let told = watcher.changes();
            if dirs.iter().all(|d| told.contains(&d.join("d.md")) == heard.contains(d)) {
                break;
            }
            assert!(began.elapsed() < DEADLINE, "told {told:?}, not only of {heard:?}");
        }
    };
    hears_only(&dirs);
    hears_only(&[dirs[1].clone(), dirs[3].clone()]);
    hears_only(&dirs[1..]);
}

/// It was read before that, and nothing else says that it was saved in between, or is gone with its
/// folder.
#[test]
fn an_open_document_is_told_once_its_folder_is_watched() {
    let dir = crate::tests::TempDir::new("watch-saved");
    let (root, open) = (dir.join("open"), dir.join("open/z/d.md"));
    for d in ["a", "z"] {
        fs::create_dir_all(root.join(d)).unwrap();
    }
    fs::write(&open, "").unwrap();
    let mut watcher = Watcher::default();
    watcher.start(Arc::new(|| {}), 6);
    let scan = scan_folder(&root);
    assert_eq!(told_by_setting(&mut watcher, &dir, &open, &scan), std::slice::from_ref(&open));
    assert!(watcher.edited, "others may have been saved too, and search has read them");
    let gone = root.join("gone/d.md");
    let mut watcher = Watcher::default();
    watcher.start(Arc::new(|| {}), 6);
    assert_eq!(told_by_setting(&mut watcher, &dir, &gone, &scan), [gone]);
}

#[test]
fn folders_of_open_documents_are_watched_first_and_none_before_the_one_above() {
    let paths = ["r", "r/a", "r/a/b", "r/z", "r/z/a", "r/z/a/c", "r/z/b"].map(PathBuf::from);
    let targets: Watches = paths.iter().map(|p| (p.clone(), RecursiveMode::NonRecursive)).collect();
    let near = Path::new("r/z/a/d.md").ancestors().skip(1).collect();
    let order: Vec<_> = in_order(&targets, &near).into_iter().map(|(path, _)| path).collect();
    let right = ["r", "r/z", "r/z/a", "r/a", "r/a/b", "r/z/a/c", "r/z/b"].map(PathBuf::from);
    assert_eq!(order, right.iter().collect::<Vec<_>>());
}

/// The folder above the document's was moved away and another put in its place, which nothing told as
/// it wasn't watched. Then it's opened.
#[test]
fn a_folder_that_opens_is_heard_where_a_document_was_open_in_the_one_before() {
    let dir = crate::tests::TempDir::new("watch-before");
    let (root, away, fresh) = (dir.join("open"), dir.join("away"), dir.join("fresh"));
    let open = root.join("sub/d.md");
    for folder in [&root, &fresh] {
        fs::create_dir_all(folder.join("sub")).unwrap();
        fs::write(folder.join("sub/d.md"), "").unwrap();
    }
    let mut watcher = Watcher::default();
    watcher.start(Arc::new(|| {}), 6);
    told_by_setting(&mut watcher, &dir, &open, &Scan::default());
    fs::rename(&root, &away).unwrap();
    fs::rename(&fresh, &root).unwrap();
    told_by_setting(&mut watcher, &dir, &open, &scan_folder(&root));
    fs::write(away.join("sub/old.md"), "").unwrap();
    fs::write(root.join("sub/new.md"), "").unwrap();
    let mut told = Vec::new();
    let began = Instant::now();
    while !told.contains(&root.join("sub/new.md")) {
        assert!(began.elapsed() < DEADLINE, "never heard, but {told:?}");
        std::thread::sleep(Duration::from_millis(5));
        told.extend(watcher.changes());
    }
    assert!(!told.contains(&root.join("sub/old.md")), "still hears the one before");
}

/// Of the same name, as its folder is about to be watched.
#[test]
fn what_turns_into_something_else_before_its_folder_is_watched_is_told() {
    let dir = crate::tests::TempDir::new("watch-kinds");
    let root = dir.join("open");
    let paths = ["guide/folder.md", "guide/intro.md", "guide/link"].map(|p| root.join(p));
    let [folder, document, link] = &paths;
    fs::create_dir_all(folder).unwrap();
    let open = root.join("d.md");
    [&open, document].into_iter().for_each(|p| fs::write(p, "").unwrap());
    std::os::unix::fs::symlink(&root, link).unwrap();
    let mut watcher = Watcher::default();
    watcher.start(Arc::new(|| {}), 6);
    told_by_setting(&mut watcher, &dir, &open, &Scan::default());
    let scan = scan_folder(&root);
    fs::remove_dir(folder).unwrap();
    fs::write(folder, "").unwrap();
    for path in [document, link] {
        fs::remove_file(path).unwrap();
        fs::create_dir(path).unwrap();
    }
    let mut told = told_by_setting(&mut watcher, &dir, &open, &scan);
    told.sort();
    assert_eq!(told, paths);
}

/// The scan stops at so many documents, and what it doesn't list may be old or new.
#[test]
fn a_folder_with_more_than_a_scan_lists_isnt_told_whole() {
    let dir = crate::tests::TempDir::new("watch-cut");
    let (root, open) = (dir.join("open"), dir.join("open/d.md"));
    let document = |n: usize| root.join(format!("sub/{n}.md"));
    fs::create_dir_all(root.join("sub")).unwrap();
    fs::write(&open, "").unwrap();
    (0..MAX_FILES + 9).for_each(|n| fs::write(document(n), "").unwrap());
    let mut watcher = Watcher::default();
    watcher.start(Arc::new(|| {}), 6);
    told_by_setting(&mut watcher, &dir, &open, &Scan::default());
    let scan = scan_folder(&root);
    assert!(scan.truncated);
    fs::remove_file(document(0)).unwrap();
    let mut told = told_by_setting(&mut watcher, &dir, &open, &scan);
    assert!(told.contains(&document(0)), "listed, and gone since");
    told.retain(|p| *p != document(0));
    // It has it scan again, as any would.
    assert!(told.len() == 1 && scan.changed_by(&root, &told[0]), "{} are told", told.len());
}
