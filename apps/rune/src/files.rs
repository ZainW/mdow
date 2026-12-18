//! Reading documents, scanning folders, and resolving links.

#![allow(dead_code)]

use std::cmp::Ordering;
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
    NotFound,
    PermissionDenied,
    Deleted,
    ReadError,
    TooLarge,
}

impl ErrorKind {
    pub fn title(self) -> &'static str {
        match self {
            ErrorKind::NotFound => "File not found",
            ErrorKind::Deleted => "File moved or deleted",
            ErrorKind::PermissionDenied => "Access denied",
            ErrorKind::ReadError => "Couldn't read file",
            ErrorKind::TooLarge => "File too large",
        }
    }
    pub fn body(self) -> &'static str {
        match self {
            ErrorKind::NotFound => {
                "This file seems to have wandered off. It may have been moved or renamed."
            }
            ErrorKind::Deleted => {
                "This file was here a moment ago. Someone (or something) must have moved it."
            }
            ErrorKind::PermissionDenied => {
                "You don't have permission to read this file. Check the file permissions and try again."
            }
            ErrorKind::ReadError => {
                "Something went wrong trying to read this file. It might be corrupted or locked by another process."
            }
            ErrorKind::TooLarge => "Mdow reads documents up to 64 MB. Open this one in an editor.",
        }
    }
    pub fn icon(self) -> &'static str {
        match self {
            ErrorKind::NotFound => "action-unavailable-symbolic",
            ErrorKind::Deleted => "user-trash-symbolic",
            ErrorKind::PermissionDenied => "dialog-password-symbolic",
            ErrorKind::ReadError | ErrorKind::TooLarge => "dialog-error-symbolic",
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
    /// Those directories and the documents listed.
    listed: std::collections::HashSet<PathBuf>,
}

impl Scan {
    /// Whether a change at `path`, in the scanned folder `root`, adds or removes something the
    /// scan would list. An edit to a listed document doesn't, so a file being written to over and
    /// over doesn't rescan its folder each time.
    pub fn changed_by(&self, root: &Path, path: &Path) -> bool {
        let Ok(rel) = path.strip_prefix(root) else { return false };
        let hidden = rel.components().any(|c| skip(&c.as_os_str().to_string_lossy()));
        if hidden || !(is_document(path) || path.extension().is_none()) {
            return false;
        }
        let exists = if is_document(path) { path.is_file() } else { path.is_dir() };
        exists != self.listed.contains(path)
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

struct Walk {
    count: usize,
    truncated: bool,
    dirs: Vec<PathBuf>,
    /// The real path of every folder scanned, so a symlink back into the tree isn't followed.
    seen: std::collections::HashSet<PathBuf>,
    root: PathBuf,
}

/// Names in the order a person reads them: the system's collator, digit runs by value
/// (`file2` before `file10`), as Finder and Rune's own `FileTree` sort.
pub fn compare_names(a: &str, b: &str) -> Ordering {
    rune::text::compare_names(a, b)
}

/// Documents under `root`, folders first, empty folders dropped, capped at `MAX_FILES`.
pub fn scan_folder(root: &Path) -> Scan {
    let mut walk = Walk {
        count: 0,
        truncated: false,
        dirs: Vec::new(),
        seen: Default::default(),
        root: std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf()),
    };
    let real = walk.root.clone();
    let tree = scan_into(root, real, 0, &mut walk);
    let mut listed = Vec::new();
    flatten_files(&tree, &mut listed);
    let listed = listed.into_iter().chain(walk.dirs.iter().cloned()).collect();
    Scan { tree, truncated: walk.truncated, dirs: walk.dirs, listed }
}

/// Scans `dir`, whose path with every symlink resolved is `real`.
fn scan_into(dir: &Path, real: PathBuf, depth: usize, walk: &mut Walk) -> Vec<TreeNode> {
    if walk.truncated {
        return Vec::new();
    }
    // A folder seen already, or one the root is inside, is a symlink loop.
    if !walk.seen.insert(real.clone()) || (depth > 0 && walk.root.starts_with(&real)) {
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

/// Whether the Files filter keeps `entry`: a file whose path relative to the root, or name,
/// contains `query` (lowercase).
pub fn filter_keeps(entry: &FileEntry, root: &Path, query: &str) -> bool {
    let rel = entry.path.strip_prefix(root).unwrap_or(&entry.path);
    !entry.dir
        && (rel.to_string_lossy().to_lowercase().contains(query)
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

/// What clicking `href` inside the document at `doc_path` should do.
pub fn resolve_link(href: &str, doc_path: &Path) -> LinkTarget {
    let href = href.trim();
    if let Some(anchor) = href.strip_prefix('#') {
        return LinkTarget::Anchor(crate::doc::percent_decode(anchor));
    }
    let local = if let Some(rest) = href.strip_prefix("file://") {
        rest.to_string()
    } else if has_scheme(href) {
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
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// The parent folder for display, with the home directory as `~`.
pub fn display_dir(path: &Path) -> String {
    let Some(parent) = path.parent() else { return String::new() };
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    match parent.strip_prefix(&home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => parent.display().to_string(),
    }
}

/// Shorten the middle of a long path, as the desktop's `truncatePathMiddle`.
pub fn truncate_middle(text: &str, max: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max {
        return text.to_string();
    }
    let keep = max.saturating_sub(1);
    let head = keep / 2;
    let tail = keep - head;
    let mut out: String = chars[..head].iter().collect();
    out.push('…');
    out.extend(&chars[chars.len() - tail..]);
    out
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

/// The palette's file search: subsequence score with bonuses for runs, word starts and a
/// matching first character.
pub fn fuzzy_score(query: &str, target: &str) -> f64 {
    let q: Vec<char> = query.to_lowercase().chars().collect();
    // Quick Open scores every file in the folder on each keystroke: ASCII names are lowercased
    // as they're read rather than copied.
    if target.is_ascii() {
        subsequence_score(&q, target.bytes().map(|b| b.to_ascii_lowercase() as char))
    } else {
        subsequence_score(&q, target.to_lowercase().chars())
    }
}

fn subsequence_score(q: &[char], target: impl Iterator<Item = char>) -> f64 {
    let mut score = 0.0;
    let mut qi = 0;
    let mut consecutive = 0.0;
    let mut prev = None;
    for (i, c) in target.enumerate() {
        if qi >= q.len() {
            break;
        }
        if c == q[qi] {
            score += 1.0;
            if consecutive > 0.0 {
                score += consecutive * 2.0;
            }
            consecutive += 1.0;
            if i == 0 || matches!(prev, Some('/' | '-' | '_' | '.')) {
                score += 5.0;
            }
            if qi == 0 && i == 0 {
                score += 3.0;
            }
            qi += 1;
        } else {
            consecutive = 0.0;
        }
        prev = Some(c);
    }
    if qi < q.len() { 0.0 } else { score }
}

/// Rank `(path, name)` items for a query; an empty query keeps the original order.
pub fn fuzzy_search<'a>(
    query: &str,
    items: &'a [(String, String)],
    max: usize,
) -> Vec<&'a (String, String)> {
    if query.trim().is_empty() {
        return items.iter().take(max).collect();
    }
    let mut scored: Vec<(f64, &(String, String))> = items
        .iter()
        .filter_map(|item| {
            let score = (fuzzy_score(query, &item.1) * 1.5).max(fuzzy_score(query, &item.0));
            (score > 0.0).then_some((score, item))
        })
        .collect();
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(Ordering::Equal));
    scored.into_iter().take(max).map(|(_, item)| item).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn scans_documents_only() {
        let root = std::env::temp_dir().join(format!("mdow-scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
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
        tree.filter(|e| filter_keeps(e, &root, "deep/p"));
        let rows: Vec<_> =
            (0..tree.visible_len()).map(|i| tree.row(i).unwrap().0.name.clone()).collect();
        assert_eq!(rows, ["b", "deep", "page.html"], "the folders above a match open");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn symlink_loops_are_scanned_once() {
        let root = std::env::temp_dir().join(format!("mdow-loops-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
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
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_added_or_removed_paths_change_a_scan() {
        let root = std::env::temp_dir().join(format!("mdow-changes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::write(root.join("docs/a.md"), "").unwrap();
        std::fs::write(root.join("gone.md"), "").unwrap();
        let scan = scan_folder(&root);
        std::fs::remove_file(root.join("gone.md")).unwrap();
        std::fs::write(root.join("new.md"), "").unwrap();
        std::fs::create_dir(root.join("fresh")).unwrap();
        std::fs::create_dir(root.join(".git")).unwrap();
        std::fs::write(root.join(".git/index"), "").unwrap();
        std::fs::write(root.join("docs/a.md"), "edited").unwrap();
        let changed = |rel: &str| scan.changed_by(&root, &root.join(rel));
        assert!(!changed("docs/a.md"), "an edit");
        assert!(changed("gone.md") && changed("new.md") && changed("fresh"));
        assert!(!changed(".git/index") && !changed("notes.txt"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn only_regular_files_of_a_sane_size_are_read() {
        let dir = std::env::temp_dir().join(format!("mdow-read-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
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
        std::fs::remove_dir_all(dir).unwrap();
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

    #[test]
    fn fuzzy_prefers_names_and_runs() {
        let items = vec![
            ("/x/readme.md".to_string(), "readme.md".to_string()),
            ("/x/road/map.md".to_string(), "map.md".to_string()),
            ("/x/other.md".to_string(), "other.md".to_string()),
        ];
        let hits = fuzzy_search("rdm", &items, 10);
        assert_eq!(hits[0].1, "readme.md");
        assert!(hits.iter().all(|h| h.1 != "other.md"));
        assert_eq!(fuzzy_search("", &items, 2).len(), 2);
    }

    #[test]
    fn fuzzy_scores_as_it_did_over_char_vectors() {
        fn reference(query: &str, target: &str) -> f64 {
            let q: Vec<char> = query.to_lowercase().chars().collect();
            let t: Vec<char> = target.to_lowercase().chars().collect();
            let (mut score, mut qi, mut consecutive) = (0.0, 0, 0.0);
            for i in 0..t.len() {
                if qi >= q.len() {
                    break;
                }
                if t[i] == q[qi] {
                    score += 1.0 + if consecutive > 0.0 { consecutive * 2.0 } else { 0.0 };
                    consecutive += 1.0;
                    if i == 0 || matches!(t[i - 1], '/' | '-' | '_' | '.') {
                        score += 5.0;
                    }
                    if qi == 0 && i == 0 {
                        score += 3.0;
                    }
                    qi += 1;
                } else {
                    consecutive = 0.0;
                }
            }
            if qi < q.len() { 0.0 } else { score }
        }
        let targets = ["README.md", "/x/docs/Getting-Started.md", "/x/Été/Ünïcode_ΣΑΣ.md", "a.b"];
        for q in ["", "rdm", "READ", "gs", "/x", "été", "ÜNI", "σας", "zz", "a.b"] {
            for t in targets {
                assert_eq!(fuzzy_score(q, t), reference(q, t), "{q:?} in {t:?}");
            }
        }
    }

    #[test]
    fn truncates_the_middle() {
        assert_eq!(truncate_middle("abcdefghij", 7), "abc…hij");
        assert_eq!(truncate_middle("short", 10), "short");
    }
}
