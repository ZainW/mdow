//! Reading documents, scanning folders, and resolving links.

#![allow(dead_code)]

use crate::watch::Known;
use std::cmp::Ordering;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub const MD_EXTENSIONS: [&str; 3] = ["md", "markdown", "mdx"];
pub const HTML_EXTENSIONS: [&str; 2] = ["html", "htm"];

fn extension(path: &Path) -> Option<String> {
    path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase())
}

pub fn is_markdown(path: &Path) -> bool {
    extension(path).is_some_and(|e| MD_EXTENSIONS.contains(&e.as_str()))
}

pub fn is_html(path: &Path) -> bool {
    extension(path).is_some_and(|e| HTML_EXTENSIONS.contains(&e.as_str()))
}

pub fn is_document(path: &Path) -> bool {
    is_markdown(path) || is_html(path)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// It's still being read.
    Opening,
    NotFound,
    PermissionDenied,
    Deleted,
    ReadError,
    TooLarge,
}

impl ErrorKind {
    pub fn title(self) -> &'static str {
        match self {
            ErrorKind::Opening => "Opening…",
            ErrorKind::NotFound => "Document not found",
            ErrorKind::Deleted => "Document moved or deleted",
            ErrorKind::PermissionDenied => "No permission to read this document",
            ErrorKind::ReadError => "Couldn’t read this document",
            ErrorKind::TooLarge => "Document too large",
        }
    }
    pub fn body(self) -> &'static str {
        match self {
            ErrorKind::Opening => {
                "The disk it’s on is slow to answer. It shows here as soon as it’s read."
            }
            ErrorKind::NotFound => {
                "There’s no file at this path. It may have been moved, renamed or deleted."
            }
            ErrorKind::Deleted => "This file was here when you opened it, but it’s gone now.",
            ErrorKind::PermissionDenied => "Change the file’s permissions, then reload.",
            ErrorKind::ReadError => {
                "The system returned an error while reading the file. Reload to try again."
            }
            ErrorKind::TooLarge => {
                "Mdow opens documents up to 64 MB. Open this one in an editor instead."
            }
        }
    }
}

/// The largest document Mdow reads; past it parsing and drawing would take gigabytes.
pub const MAX_DOCUMENT_BYTES: u64 = 64 * 1024 * 1024;

pub fn read_document(path: &Path) -> Result<String, ErrorKind> {
    let bytes = read_bounded(path, MAX_DOCUMENT_BYTES)?;
    Ok(match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(err) => String::from_utf8_lossy(err.as_bytes()).into_owned(),
    })
}

/// The bytes of the file at `path`, no more than `max` of them. Only regular files: a pipe never
/// answers and a device never ends.
pub fn read_bounded(path: &Path, max: u64) -> Result<Vec<u8>, ErrorKind> {
    use std::io::Read;
    let kind = |err: std::io::Error| match err.kind() {
        std::io::ErrorKind::NotFound => ErrorKind::NotFound,
        std::io::ErrorKind::PermissionDenied => ErrorKind::PermissionDenied,
        _ => ErrorKind::ReadError,
    };
    let meta = std::fs::metadata(path).map_err(kind)?;
    if !meta.is_file() {
        return Err(ErrorKind::ReadError);
    }
    if meta.len() > max {
        return Err(ErrorKind::TooLarge);
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    std::fs::File::open(path)
        .and_then(|f| f.take(max + 1).read_to_end(&mut bytes))
        .map_err(kind)?;
    if bytes.len() as u64 > max {
        return Err(ErrorKind::TooLarge);
    }
    Ok(bytes)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeNode {
    pub name: String,
    pub path: PathBuf,
    pub children: Option<Vec<TreeNode>>,
}

impl TreeNode {
    pub fn is_dir(&self) -> bool {
        self.children.is_some()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scan {
    pub tree: Vec<TreeNode>,
    pub truncated: bool,
    /// Every directory visited, for change monitoring.
    pub dirs: Vec<PathBuf>,
    /// Those directories and the documents listed, each with whether it's a directory.
    listed: std::collections::HashMap<PathBuf, bool>,
    /// Folders not read, being too deep or read already, each with whether it's a link.
    passed: Vec<(PathBuf, bool)>,
    began: Option<std::time::Instant>,
}

impl Scan {
    /// Whether a change at `path`, in the scanned folder `root`, adds or removes something the
    /// scan would list. An edit to a listed document doesn't, so a file being written to over and
    /// over doesn't rescan its folder each time.
    pub fn changed_by(&self, root: &Path, path: &Path) -> bool {
        if skipped(root, path) {
            return false;
        }
        // A folder's name can have a dot in it, so it's told from a document by what it is.
        let now = if path.is_dir() {
            Some(true)
        } else {
            (is_document(path) && path.is_file()).then_some(false)
        };
        now != self.listed.get(path).copied()
    }

    /// Whether `path` is a listed folder that's gone. Another may take its place before a thread
    /// looks, which would find a folder where one is listed.
    pub fn lost_folder(&self, path: &Path) -> bool {
        self.lists_folder(path) && !path.is_dir()
    }

    pub fn lists_folder(&self, path: &Path) -> bool {
        self.listed.get(path) == Some(&true)
    }

    pub fn lists_document(&self, path: &Path) -> bool {
        self.listed.get(path) == Some(&false)
    }

    /// What it found, for the watcher.
    pub fn known(&self) -> impl Iterator<Item = (PathBuf, Known)> {
        let read = Known::Read { began: self.began, cut: self.truncated };
        let listed = self.listed.iter();
        listed
            .map(move |(p, dir)| (p.clone(), if *dir { read } else { Known::Document }))
            .chain(self.passed.iter().map(|(p, link)| (p.clone(), Known::Passed { link: *link })))
    }
}

const IGNORED_DIRS: [&str; 8] =
    ["node_modules", "dist", "out", "build", "target", ".next", ".turbo", "coverage"];
pub const MAX_FILES: usize = 5000;
const MAX_DEPTH: usize = 8;
/// Folders with no documents don't count towards `MAX_FILES`, so these are capped too.
const MAX_DIRS: usize = 20_000;

fn skip(name: &str) -> bool {
    name.starts_with('.') || IGNORED_DIRS.contains(&name)
}

/// Whether a scan of `root` leaves `path` out, by the names on the way to it.
fn skipped(root: &Path, path: &Path) -> bool {
    path.strip_prefix(root)
        .map_or(true, |rel| rel.components().any(|c| skip(&c.as_os_str().to_string_lossy())))
}

struct Walk {
    count: usize,
    truncated: bool,
    dirs: Vec<PathBuf>,
    passed: Vec<(PathBuf, bool)>,
    began: std::time::Instant,
    /// The real path of every folder scanned, so a symlink back into the tree isn't followed.
    seen: HashSet<PathBuf>,
    root: PathBuf,
}

/// Names in the order a person reads them: the system's collator, digit runs by value
/// (`file2` before `file10`), as Finder and Rune's own `FileTree` sort.
pub fn compare_names(a: &str, b: &str) -> Ordering {
    rune::text::compare_names(a, b)
}

#[cfg(test)]
static SCANS: std::sync::Mutex<std::collections::BTreeMap<PathBuf, usize>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// How many times `dir` or a folder in it was scanned, on any thread.
#[cfg(test)]
pub fn scans_in(dir: &Path) -> usize {
    SCANS.lock().unwrap().iter().filter(|(p, _)| p.starts_with(dir)).map(|(_, n)| n).sum()
}

/// Documents under `root`, folders first, empty folders dropped, capped at `MAX_FILES`.
pub fn scan_folder(root: &Path) -> Scan {
    #[cfg(test)]
    {
        *SCANS.lock().unwrap().entry(root.to_path_buf()).or_default() += 1;
        let on_thread = std::thread::current().name() == Some("scan");
        assert!(!on_thread || !root.join(".panic").exists(), "a test asked for this");
    }
    let mut walk = Walk {
        count: 0,
        truncated: false,
        dirs: Vec::new(),
        passed: Vec::new(),
        began: std::time::Instant::now(),
        seen: Default::default(),
        root: std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf()),
    };
    let real = walk.root.clone();
    let tree = scan_into(root, real, 0, &mut walk);
    let mut listed = Vec::new();
    flatten_files(&tree, &mut listed);
    let listed = listed
        .into_iter()
        .map(|p| (p, false))
        .chain(walk.dirs.iter().map(|d| (d.clone(), true)))
        .collect();
    Scan {
        tree,
        truncated: walk.truncated,
        dirs: walk.dirs,
        listed,
        passed: walk.passed,
        began: Some(walk.began),
    }
}

/// Scans `folder` again if any of `changed` came or went since `scan`, or if some were `missed`.
pub fn scan_changed(
    folder: &Path,
    scan: &Scan,
    (changed, missed): &(HashSet<PathBuf>, bool),
) -> Option<Scan> {
    let scans = *missed || changed.iter().any(|p| scan.changed_by(folder, p));
    scans.then(|| scan_folder(folder))
}

/// Scans `dir`, whose path with every symlink resolved is `real`.
fn scan_into(dir: &Path, real: PathBuf, depth: usize, walk: &mut Walk) -> Vec<TreeNode> {
    if walk.truncated {
        return Vec::new();
    }
    // A folder seen already, or one the root is inside, is a symlink loop.
    if !walk.seen.insert(real.clone()) || (depth > 0 && walk.root.starts_with(&real)) {
        walk.passed.push((dir.to_path_buf(), dir.is_symlink()));
        return Vec::new();
    }
    if walk.dirs.len() >= MAX_DIRS {
        walk.truncated = true;
        return Vec::new();
    }
    walk.dirs.push(dir.to_path_buf());
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut entries: Vec<(String, PathBuf, bool, bool)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if skip(&name) {
                return None;
            }
            let path = entry.path();
            // The kind comes with the listing; only a symlink needs a stat to follow it.
            let kind = entry.file_type().ok();
            let link = kind.is_none_or(|k| k.is_symlink());
            let is_dir = match kind {
                Some(k) if !link => k.is_dir(),
                _ => std::fs::metadata(&path).is_ok_and(|m| m.is_dir()),
            };
            // Other files never show, so they aren't sorted.
            (is_dir || is_document(&path)).then_some((name, path, is_dir, link))
        })
        .collect();
    entries.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| compare_names(&a.0, &b.0)));
    let mut nodes = Vec::new();
    for (name, path, is_dir, link) in entries {
        if walk.truncated {
            break;
        }
        if is_dir {
            if depth >= MAX_DEPTH {
                walk.passed.push((path, link));
                continue;
            }
            // Only a symlink can lead somewhere else: any other folder is where its name says.
            let real = if link {
                std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone())
            } else {
                real.join(&name)
            };
            let children = scan_into(&path, real, depth + 1, walk);
            if !children.is_empty() {
                nodes.push(TreeNode { name, path, children: Some(children) });
            }
        } else if is_document(&path) {
            if walk.count >= MAX_FILES {
                walk.truncated = true;
                break;
            }
            walk.count += 1;
            nodes.push(TreeNode { name, path, children: None });
        }
    }
    nodes
}

/// Whether a scan may list `entry`: a document, or a folder that isn't skipped.
pub fn may_list(entry: &std::fs::DirEntry) -> bool {
    let is_dir =
        |kind: std::fs::FileType| kind.is_dir() || kind.is_symlink() && entry.path().is_dir();
    !skip(&entry.file_name().to_string_lossy())
        && (is_document(&entry.path()) || entry.file_type().is_ok_and(is_dir))
}

pub fn flatten_files(nodes: &[TreeNode], out: &mut Vec<PathBuf>) {
    for node in nodes {
        match &node.children {
            Some(children) => flatten_files(children, out),
            None => out.push(node.path.clone()),
        }
    }
}

/// A row of the Files tree, keyed by its path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileEntry {
    pub name: String,
    pub path: PathBuf,
    pub dir: bool,
}

impl FileEntry {
    pub fn label(&self) -> &str {
        &self.name
    }
}

/// The id of `path`'s row in the Files tree.
pub fn tree_id(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// The scan as a tree model, every folder closed.
pub fn tree_model(nodes: &[TreeNode]) -> rune_kit::TreeModel<FileEntry> {
    fn add(m: &mut rune_kit::TreeModel<FileEntry>, parent: Option<&str>, nodes: &[TreeNode]) {
        for n in nodes {
            let id = tree_id(&n.path);
            let entry = FileEntry { name: n.name.clone(), path: n.path.clone(), dir: n.is_dir() };
            match &n.children {
                Some(children) => {
                    if m.insert_branch(parent, id.clone(), entry) {
                        add(m, Some(&id), children);
                    }
                }
                None => {
                    m.insert(parent, id, entry);
                }
            }
        }
    }
    let mut m = rune_kit::TreeModel::new().key("files");
    add(&mut m, None, nodes);
    m
}

/// `path` with forward slashes, for searches: people type `docs/a` on Windows too.
pub fn slashed(path: &Path) -> std::borrow::Cow<'_, str> {
    let path = path.to_string_lossy();
    if cfg!(windows) { path.replace('\\', "/").into() } else { path }
}

/// Whether the Files filter keeps `entry`: a file whose path relative to the root, or name,
/// contains `query` (lowercase).
pub fn filter_keeps(entry: &FileEntry, root: &Path, query: &str) -> bool {
    let rel = entry.path.strip_prefix(root).unwrap_or(&entry.path);
    !entry.dir
        && (slashed(rel).to_lowercase().contains(query)
            || cfg!(windows) && rel.to_string_lossy().to_lowercase().contains(query)
            || entry.name.to_lowercase().contains(query))
}

pub fn count_files(nodes: &[TreeNode]) -> usize {
    nodes
        .iter()
        .map(|n| match &n.children {
            Some(c) => count_files(c),
            None => 1,
        })
        .sum()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkTarget {
    /// `#heading` in the same document.
    Anchor(String),
    /// A web (or other scheme) URL for the system handler.
    External(String),
    /// Another markdown or HTML document, opened in a tab; with an optional `#anchor`.
    Document(PathBuf, Option<String>),
    /// Any other local file, opened with its default application.
    File(PathBuf),
}

fn has_scheme(href: &str) -> bool {
    let mut chars = href.chars();
    let Some(first) = chars.next() else { return false };
    if !first.is_ascii_alphabetic() {
        return false;
    }
    for c in chars {
        if c == ':' {
            return true;
        }
        if !(c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.') {
            return false;
        }
    }
    false
}

/// The path in a `file:` URL, given what follows `file://`: `/tmp/a.md`, or on Windows
/// `/C:/docs/a.md`, whose drive the URL puts after a slash.
pub fn file_url_path(rest: &str) -> &str {
    match rest.strip_prefix('/') {
        Some(path) if cfg!(windows) && starts_with_drive(path) => path,
        _ => rest,
    }
}

/// Whether `path` begins with a drive, like `C:`.
fn starts_with_drive(path: &str) -> bool {
    let b = path.as_bytes();
    b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

/// The server and share a Windows path names (`\\server\share\…`), in lowercase; `?` for a device or
/// anything else that isn't a file on a drive.
fn share(path: &str) -> Option<String> {
    let path = path.replace('/', r"\").to_lowercase();
    if path.starts_with(r"\??\") {
        return Some("?".into());
    }
    let rest = path.strip_prefix(r"\\")?;
    let rest = match rest.strip_prefix(r"?\") {
        Some(local) if starts_with_drive(local) => return None,
        Some(long) => long.strip_prefix(r"unc\").unwrap_or("?"),
        None => rest,
    };
    if rest.starts_with(['?', '.']) {
        return Some("?".into());
    }
    Some(rest.split('\\').take(2).collect::<Vec<_>>().join(r"\"))
}

/// Whether reading `path` would reach a server that `from` isn't on already. Windows signs in to a
/// server just to see whether a file is there, which tells the server who is reading.
pub fn reaches_out(path: &Path, from: &Path) -> bool {
    cfg!(windows) && leaves_share(&path.to_string_lossy(), &from.to_string_lossy())
}

fn leaves_share(path: &str, from: &str) -> bool {
    share(path).is_some_and(|to| to == "?" || share(from) != Some(to))
}

/// A path with `..` and `.` gone and links followed as far as it exists, so one that isn't there
/// (not made yet, or just deleted) still compares with a folder that is.
pub fn real(path: &Path) -> PathBuf {
    let plain = normalize(path);
    let mut existing = plain.as_path();
    let mut rest = Vec::new();
    while !existing.exists()
        && let (Some(name), Some(parent)) = (existing.file_name(), existing.parent())
    {
        rest.push(name);
        existing = parent;
    }
    let mut real = existing.canonicalize().unwrap_or_else(|_| existing.to_path_buf());
    real.extend(rest.iter().rev());
    real
}

/// What clicking `href` inside the document at `doc_path` should do.
pub fn resolve_link(href: &str, doc_path: &Path) -> LinkTarget {
    let href = href.trim();
    if let Some(anchor) = href.strip_prefix('#') {
        return LinkTarget::Anchor(crate::doc::percent_decode(anchor));
    }
    let local = if let Some(rest) = href.strip_prefix("file://") {
        file_url_path(rest).to_string()
    } else if has_scheme(href) && !(cfg!(windows) && starts_with_drive(href)) {
        return LinkTarget::External(href.to_string());
    } else {
        href.to_string()
    };
    let (path_part, anchor) = match local.split_once('#') {
        Some((p, a)) => (p.to_string(), Some(crate::doc::percent_decode(a))),
        None => (local.clone(), None),
    };
    let path_part = path_part.split('?').next().unwrap_or("").to_string();
    let decoded = crate::doc::percent_decode(&path_part);
    let base = doc_path.parent().unwrap_or(Path::new("/"));
    let joined = if Path::new(&decoded).is_absolute() {
        PathBuf::from(&decoded)
    } else {
        base.join(&decoded)
    };
    let path = normalize(&joined);
    if is_document(&path) {
        LinkTarget::Document(path, anchor.filter(|a| !a.is_empty()))
    } else {
        LinkTarget::File(path)
    }
}

/// Lexically resolve `.` and `..`.
pub fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

pub fn display_name(path: &Path) -> String {
    if let Some(title) = crate::notion::title(path) {
        return title;
    }
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// The icon a recent folder or document is listed with.
pub fn glyph(path: &Path, kind: crate::recents::Kind) -> &'static rune::Icon {
    if crate::notion::page_id(path).is_some() {
        &crate::icons::NOTION
    } else if kind == crate::recents::Kind::Folder {
        &crate::icons::FOLDER
    } else {
        &crate::icons::DOC
    }
}

/// The parent folder for display, with the home directory as `~`; for a Notion page, where it is
/// in Notion.
pub fn display_dir(path: &Path) -> String {
    if let Some(place) = crate::notion::place(path) {
        return place;
    }
    let Some(parent) = path.parent() else { return String::new() };
    let sep = std::path::MAIN_SEPARATOR;
    match parent.strip_prefix(crate::platform::home()) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Ok(rest) => format!("~{sep}{}", rest.display()),
        Err(_) => parent.display().to_string(),
    }
}

/// Breadcrumb segments: the folders above a file, from the open folder if it contains the file,
/// otherwise the last three.
pub fn breadcrumb_segments(file: &Path, root: Option<&Path>) -> Vec<(String, PathBuf)> {
    let Some(parent) = file.parent() else { return Vec::new() };
    let dirs: Vec<PathBuf> =
        parent.ancestors().map(Path::to_path_buf).collect::<Vec<_>>().into_iter().rev().collect();
    // `dirs` runs from `/` down to the parent; drop the bare root.
    let dirs: Vec<PathBuf> = dirs.into_iter().filter(|d| d.file_name().is_some()).collect();
    let mut start = dirs.len().saturating_sub(3);
    if let Some(root_name) = root.and_then(|r| r.file_name())
        && let Some(idx) = dirs.iter().rposition(|d| d.file_name() == Some(root_name))
    {
        start = idx;
    }
    dirs[start..].iter().map(|d| (display_name(d), d.clone())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::TempDir;

    #[test]
    fn document_types() {
        assert!(is_document(Path::new("/a/B.MD")));
        assert!(is_document(Path::new("x.mdx")));
        assert!(is_html(Path::new("index.htm")));
        assert!(!is_document(Path::new("notes.txt")));
    }

    #[test]
    fn resolves_links_like_the_desktop() {
        let doc = Path::new("/docs/guide/intro.md");
        assert_eq!(resolve_link("#set-up", doc), LinkTarget::Anchor("set-up".into()));
        assert_eq!(
            resolve_link("https://example.com", doc),
            LinkTarget::External("https://example.com".into())
        );
        assert_eq!(resolve_link("mailto:a@b.c", doc), LinkTarget::External("mailto:a@b.c".into()));
        assert_eq!(
            resolve_link("../api/My%20Doc.md#usage", doc),
            LinkTarget::Document(PathBuf::from("/docs/api/My Doc.md"), Some("usage".into()))
        );
        assert_eq!(
            resolve_link("./img.png", doc),
            LinkTarget::File(PathBuf::from("/docs/guide/img.png"))
        );
        assert_eq!(
            resolve_link("file:///tmp/x.markdown", doc),
            LinkTarget::Document(PathBuf::from("/tmp/x.markdown"), None)
        );
    }

    #[cfg(windows)]
    #[test]
    fn links_name_drives_and_servers_as_windows_does() {
        let doc = Path::new(r"C:\docs\guide\intro.md");
        let api = LinkTarget::Document(PathBuf::from(r"C:\docs\api.md"), None);
        for href in ["../api.md", r"..\api.md", r"C:\docs\api.md", "file:///C:/docs/api.md"] {
            assert_eq!(resolve_link(href, doc), api, "{href}");
        }
    }

    #[test]
    fn only_the_share_a_document_is_on_is_near() {
        for there in [
            r"\\server\share\a.png",
            "//server/share/a.png",
            r"/\server\share\a.png",
            r"\\server",
            r"\\?\UNC\server\share\a",
            r"\\.\pipe\a",
            r"\\?\GLOBALROOT\a",
            r"\??\UNC\server\share\a",
        ] {
            assert!(leaves_share(there, r"C:\docs"), "{there}");
            assert!(leaves_share(there, r"\\other\share\docs"), "{there}");
        }
        for here in [r"C:\a.png", r"\\?\C:\a.png", "a.png", "/a.png"] {
            assert!(!leaves_share(here, r"C:\docs"), "{here}");
        }
        assert!(!leaves_share(r"\\Server\Share\a.png", r"\\server\share\docs"));
        assert!(!leaves_share(r"\\?\UNC\server\share\a.png", r"\\server\share\docs"));
        assert!(leaves_share(r"\\server\private\a.png", r"\\server\share\docs"));
        assert!(leaves_share(r"\\.\pipe\a", r"\\.\pipe\b"));
    }

    #[test]
    fn scans_documents_only() {
        let root = TempDir::new("scan");
        std::fs::create_dir_all(root.join("b/deep")).unwrap();
        std::fs::create_dir_all(root.join("empty")).unwrap();
        std::fs::create_dir_all(root.join("node_modules/x")).unwrap();
        std::fs::write(root.join("Zed.md"), "").unwrap();
        std::fs::write(root.join("alpha.md"), "").unwrap();
        std::fs::write(root.join("skip.txt"), "").unwrap();
        std::fs::write(root.join("b/deep/page.html"), "").unwrap();
        std::fs::write(root.join("node_modules/x/readme.md"), "").unwrap();
        let scan = scan_folder(&root);
        let names: Vec<_> = scan.tree.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(names, ["b", "alpha.md", "Zed.md"]);
        assert_eq!(count_files(&scan.tree), 3);
        let mut tree = tree_model(&scan.tree);
        assert_eq!(tree.visible_len(), 3, "folders start closed");
        for query in ["deep/p", &format!("deep{}p", std::path::MAIN_SEPARATOR)] {
            tree.filter(|e| filter_keeps(e, &root, query));
            let rows: Vec<_> =
                (0..tree.visible_len()).map(|i| tree.row(i).unwrap().0.name.clone()).collect();
            assert_eq!(rows, ["b", "deep", "page.html"], "the folders above a match open");
        }
    }

    #[cfg(unix)]
    #[test]
    fn symlink_loops_are_scanned_once() {
        let root = TempDir::new("loops");
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::write(root.join("docs/a.md"), "").unwrap();
        std::fs::write(root.join("top.md"), "").unwrap();
        // Ten links to itself would be 10⁸ folders deep down to MAX_DEPTH.
        for i in 0..10 {
            std::os::unix::fs::symlink(".", root.join(format!("self{i}"))).unwrap();
        }
        std::os::unix::fs::symlink("..", root.join("docs/up")).unwrap();
        let scan = scan_folder(&root);
        let mut files = Vec::new();
        flatten_files(&scan.tree, &mut files);
        assert_eq!(files, [root.join("docs/a.md"), root.join("top.md")]);
        assert!(!scan.truncated);
    }

    #[test]
    fn only_added_or_removed_paths_change_a_scan() {
        let root = TempDir::new("changes");
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::write(root.join("docs/a.md"), "").unwrap();
        std::fs::write(root.join("gone.md"), "").unwrap();
        let scan = scan_folder(&root);
        std::fs::remove_file(root.join("gone.md")).unwrap();
        std::fs::write(root.join("new.md"), "").unwrap();
        std::fs::create_dir(root.join("fresh")).unwrap();
        std::fs::create_dir(root.join("v1.2")).unwrap();
        std::fs::create_dir(root.join(".git")).unwrap();
        std::fs::write(root.join(".git/index"), "").unwrap();
        std::fs::write(root.join("docs/a.md"), "edited").unwrap();
        let changed = |rel: &str| scan.changed_by(&root, &root.join(rel));
        assert!(!changed("docs/a.md"), "an edit");
        assert!(changed("gone.md") && changed("new.md") && changed("fresh"));
        assert!(changed("v1.2"), "a folder with a dot in its name");
        assert!(!changed(".git/index") && !changed("notes.txt"));
    }

    #[cfg(unix)]
    #[test]
    fn only_regular_files_of_a_sane_size_are_read() {
        let dir = TempDir::new("read");
        // A device never ends; a pipe blocks the reader forever.
        std::os::unix::fs::symlink("/dev/zero", dir.join("zero.md")).unwrap();
        assert_eq!(read_document(&dir.join("zero.md")), Err(ErrorKind::ReadError));
        assert!(
            std::process::Command::new("mkfifo")
                .arg(dir.join("pipe.md"))
                .status()
                .unwrap()
                .success()
        );
        assert_eq!(read_document(&dir.join("pipe.md")), Err(ErrorKind::ReadError));
        std::fs::create_dir(dir.join("folder.md")).unwrap();
        assert_eq!(read_document(&dir.join("folder.md")), Err(ErrorKind::ReadError));
        let big = std::fs::File::create(dir.join("big.md")).unwrap();
        big.set_len(MAX_DOCUMENT_BYTES + 1).unwrap();
        assert_eq!(read_document(&dir.join("big.md")), Err(ErrorKind::TooLarge));
        std::fs::write(dir.join("ok.md"), b"# hi \xff").unwrap();
        assert_eq!(read_document(&dir.join("ok.md")).unwrap(), "# hi \u{fffd}");
    }

    #[test]
    fn names_sort_digit_runs_by_value() {
        assert_eq!(compare_names("file2.md", "file10.md"), Ordering::Less);
        assert_eq!(compare_names("alpha.md", "Zed.md"), Ordering::Less);
    }

    #[test]
    fn breadcrumbs_anchor_at_the_open_folder() {
        let file = Path::new("/home/me/notes/proj/docs/a.md");
        let names = |root: Option<&Path>| -> Vec<String> {
            breadcrumb_segments(file, root).into_iter().map(|s| s.0).collect()
        };
        assert_eq!(names(None), ["notes", "proj", "docs"]);
        assert_eq!(names(Some(Path::new("/home/me/notes/proj"))), ["proj", "docs"]);
        assert_eq!(names(Some(Path::new("/home/me"))), ["me", "notes", "proj", "docs"]);
    }
}
