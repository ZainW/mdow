//! A stand-in for Notion, and what Mdow makes of its answers.

use super::*;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

pub const TOKEN: &str = "ntn_secret";
const ALT: &str = "ntn_old";
pub const PROPOSAL: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const HIDDEN: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const TEAM: &str = "cccccccccccccccccccccccccccccccc";

/// What the server answers with, for a test to change, and what it was asked.
pub struct Server {
    pub text: Mutex<String>,
    pub down: std::sync::atomic::AtomicBool,
    /// Drops connections without answering, as when the network is down.
    pub offline: std::sync::atomic::AtomicBool,
    pub asked: Mutex<Vec<String>>,
    /// What it was asked to search for.
    pub queries: Mutex<Vec<String>>,
    /// The member whose token it is.
    pub owner: Mutex<&'static str>,
    pub name: Mutex<&'static str>,
    /// The other token's member.
    pub alt_owner: Mutex<&'static str>,
    pub alt_name: Mutex<&'static str>,
    /// The parts it left out of the text, by id.
    left_out: Mutex<Vec<String>>,
    part: Mutex<Arc<Part>>,
    /// How many parts it's being asked for, and the most there were at once.
    asking: Mutex<(usize, usize)>,
}

/// What it answers to the `n`th request for a part: `None` drops the connection, and a string is
/// sent as it is, which isn't JSON.
type Part = dyn Fn(&str, usize) -> Option<(u16, Value)> + Send + Sync;

fn page(id: &str, title: &str, parent: Value, edited: &str) -> Value {
    json!({
        "object": "page", "id": id, "parent": parent, "last_edited_time": edited,
        "properties": {"title": {"type": "title", "title": [{"plain_text": title}]}},
    })
}

impl Server {
    /// Makes the page a long one: `text` with `n` parts left out before it.
    fn leave_out(&self, n: usize, text: &str) {
        let ids: Vec<_> = (1..=n).map(part_id).collect();
        let tags: String = ids.iter().map(|id| tag(id) + "\n").collect();
        *self.text.lock().unwrap() = format!("{tags}\n{text}");
        *self.left_out.lock().unwrap() = ids;
    }

    /// Answers each request for a part with `part`.
    fn parts(&self, part: impl Fn(&str, usize) -> Option<(u16, Value)> + Send + Sync + 'static) {
        *self.part.lock().unwrap() = Arc::new(part);
    }

    fn times_asked(&self, id: &str) -> usize {
        let path = format!("/v1/pages/{id}/markdown");
        self.asked.lock().unwrap().iter().filter(|line| line.contains(&path)).count()
    }

    fn part(&self, id: &str) -> Option<(u16, Value)> {
        let part = self.part.lock().unwrap().clone();
        {
            let mut asking = self.asking.lock().unwrap();
            asking.0 += 1;
            asking.1 = asking.1.max(asking.0);
        }
        let answer = part(id, self.times_asked(id));
        self.asking.lock().unwrap().0 -= 1;
        answer
    }

    fn answer(&self, request: &str, body: &str) -> (u16, Value) {
        if self.down.load(std::sync::atomic::Ordering::SeqCst) {
            return (404, json!({}));
        }
        let (owner, name) = if request.contains(&format!("Bearer {TOKEN}")) {
            (*self.owner.lock().unwrap(), *self.name.lock().unwrap())
        } else if request.contains(&format!("Bearer {ALT}")) {
            (*self.alt_owner.lock().unwrap(), *self.alt_name.lock().unwrap())
        } else {
            return (401, json!({"message": "API token is invalid."}));
        };
        let proposal = page(
            PROPOSAL,
            "Move ingest to queues",
            json!({"page_id": TEAM}),
            "2026-12-20T10:00:00.000Z",
        );
        let path = request.split(' ').nth(1).unwrap_or("");
        match path {
            "/v1/users/me" => {
                let owner = json!({"type": "user", "user": {"id": owner}});
                let bot = json!({"workspace_name": name, "workspace_id": "w1", "owner": owner});
                (200, json!({"bot": bot}))
            }
            "/v1/search" => {
                let body: Value = serde_json::from_str(body).unwrap();
                let results = match body.get("query").and_then(Value::as_str) {
                    None => vec![
                        proposal,
                        page(TEAM, "Engineering", json!({}), "2026-12-01T10:00:00.000Z"),
                    ],
                    Some(query) => {
                        self.queries.lock().unwrap().push(query.into());
                        vec![page(HIDDEN, "Quarterly plan", json!({}), "2026-01-01T10:00:00.000Z")]
                    }
                };
                (200, json!({"results": results, "has_more": false}))
            }
            _ if path.starts_with(&format!("/v1/pages/{PROPOSAL}/markdown")) => {
                let left_out = self.left_out.lock().unwrap().clone();
                let text = self.text.lock().unwrap().clone();
                (200, json!({"markdown": text, "unknown_block_ids": left_out}))
            }
            _ if path == format!("/v1/pages/{PROPOSAL}") => (200, proposal),
            _ => (404, json!({"message": "Could not find page"})),
        }
    }

    fn serve(&self, mut stream: TcpStream) {
        let mut bytes = Vec::new();
        let mut chunk = [0; 4096];
        let head = loop {
            let n = stream.read(&mut chunk).unwrap_or(0);
            if n == 0 {
                return;
            }
            bytes.extend_from_slice(&chunk[..n]);
            if let Some(at) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                break at + 4;
            }
        };
        let request = String::from_utf8_lossy(&bytes[..head]).into_owned();
        let lower = request.to_ascii_lowercase();
        let length = lower
            .lines()
            .find_map(|l| l.strip_prefix("content-length:")?.trim().parse::<usize>().ok())
            .unwrap_or(0);
        while bytes.len() < head + length {
            let n = stream.read(&mut chunk).unwrap_or(0);
            bytes.extend_from_slice(&chunk[..n]);
        }
        self.asked.lock().unwrap().push(request.lines().next().unwrap_or("").to_string());
        if self.offline.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let part = self.left_out.lock().unwrap().iter().find(|id| request.contains(*id)).cloned();
        let answer = match part {
            Some(id) => self.part(&id),
            None => Some(self.answer(&request, &String::from_utf8_lossy(&bytes[head..]))),
        };
        let Some((status, answer)) = answer else { return };
        let answer = match answer {
            Value::String(raw) => raw,
            json => json.to_string(),
        };
        let _ = write!(
            stream,
            "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nRetry-After: 0\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
            answer.len()
        );
    }
}

/// Gives this test's thread a connection of its own, to a server of its own, saving in `root`.
pub fn serve(root: &Path) -> Arc<Server> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = Arc::new(Server {
        text: Mutex::new("## Why\n\nPolling is **slow**.\n".into()),
        down: Default::default(),
        offline: Default::default(),
        asked: Mutex::default(),
        queries: Mutex::default(),
        owner: Mutex::new("u1"),
        name: Mutex::new("Acme"),
        alt_owner: Mutex::new("u1"),
        alt_name: Mutex::new("Other"),
        left_out: Mutex::default(),
        part: Mutex::new(Arc::new(|id, _| found_part(id))),
        asking: Mutex::default(),
    });
    let serving = server.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let serving = serving.clone();
            std::thread::spawn(move || serving.serve(stream));
        }
    });
    reopen(&base, root, Credentials::memory());
    server
}

/// Starts over with what's saved in `root`, as the next launch does.
fn reopen(base: &str, root: &Path, credentials: Credentials) {
    let notion = Notion { credentials, ..Notion::new(base, root.join("notion")) };
    SHARED.with(|s| *s.borrow_mut() = Arc::new(notion));
    turn_on();
}

#[track_caller]
pub fn wait(what: &str, done: impl Fn() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < Duration::from_secs(20), "never happened: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub fn connect_and_list() {
    connect(TOKEN.into());
    wait("listed", || account().listed);
}

fn read_now(id: &str) {
    read(id, true);
    wait("read", || !matches!(reading(id), Reading::Loading));
}

fn part_id(n: usize) -> String {
    format!("{n:032x}")
}

fn tag(id: &str) -> String {
    format!("<unknown url=\"https://www.notion.so/{PROPOSAL}#{id}\" alt=\"paragraph\"/>")
}

/// What stands for a part that isn't there.
fn see(id: &str) -> String {
    format!("[See paragraph in Notion](https://www.notion.so/{PROPOSAL}#{id})")
}

/// A part's text: "Part 7."
fn found_part(id: &str) -> Option<(u16, Value)> {
    let n = usize::from_str_radix(id, 16).unwrap();
    Some((200, json!({"markdown": format!("Part {n}.\n")})))
}

/// Keeps whoever calls the function waiting until the flag is set.
fn gate() -> (Arc<std::sync::atomic::AtomicBool>, impl Fn() + Send + Sync + 'static) {
    let open = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen = open.clone();
    (open, move || wait("let through", || seen.load(std::sync::atomic::Ordering::SeqCst)))
}

fn open(gate: &std::sync::atomic::AtomicBool) {
    gate.store(true, std::sync::atomic::Ordering::SeqCst);
}

fn saved_text() -> String {
    std::fs::read_to_string(page_path(PROPOSAL)).unwrap_or_default()
}

/// The saved page: what `line` gives for each of its `n` parts, then `end`.
fn with_parts(n: usize, line: impl Fn(usize) -> String, end: &str) -> String {
    let parts: String = (1..=n).map(|n| line(n) + "\n\n").collect();
    format!("# Move ingest to queues\n\n{parts}{end}\n")
}

#[test]
fn page_addresses_are_known_and_others_left_alone() {
    let id = |url: &str| Link::parse(url).map(|l| l.id);
    let page = Some(PROPOSAL.to_string());
    let dashed = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
    for url in [
        format!("https://www.notion.so/acme/Move-ingest-{PROPOSAL}?pvs=4#{TEAM}"),
        format!("https://notion.so/{dashed}"),
        format!(" https://app.notion.com/p/acme/Move-{PROPOSAL}/ "),
        format!("https://www.notion.so/acme/{TEAM}?v={HIDDEN}&p={PROPOSAL}&pm=s"),
        format!("notion://www.notion.so/{PROPOSAL}"),
    ] {
        assert_eq!(id(&url), page, "{url}");
    }
    for url in [
        format!("https://www.notion.so/acme/{TEAM}?v={HIDDEN}"),
        format!("https://notion.so.evil.com/{PROPOSAL}"),
        "https://www.notion.so/pricing".into(),
        "https://www.notion.so/é€aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa€".into(),
        "proposal".into(),
    ] {
        assert_eq!(id(&url), None, "{url}");
    }
}

#[test]
fn a_page_is_saved_as_a_document_and_kept_current() {
    let dir = crate::tests::TempDir::new("notion-read");
    let server = serve(&dir);
    connect_and_list();
    assert_eq!((account().status, account().workspace.as_str()), (Status::On, "Acme"));
    assert_eq!(account().pages, 2);

    read_now(PROPOSAL);
    let path = page_path(PROPOSAL);
    let text = || std::fs::read_to_string(&path).unwrap();
    assert_eq!(text(), "# Move ingest to queues\n\n## Why\n\nPolling is **slow**.\n");
    assert_eq!(page_id(&path).as_deref(), Some(PROPOSAL));
    assert_eq!(title(&path).as_deref(), Some("Move ingest to queues"));
    assert_eq!(place(&path).as_deref(), Some("Notion / Engineering"));

    *server.text.lock().unwrap() = "Decided.\n".into();
    read(PROPOSAL, false);
    assert_eq!(reading(PROPOSAL), Reading::Done, "it was read just now");
    read_now(PROPOSAL);
    assert_eq!(text(), "# Move ingest to queues\n\nDecided.\n");

    server.down.store(true, std::sync::atomic::Ordering::SeqCst);
    read_now(PROPOSAL);
    assert_eq!(reading(PROPOSAL), Reading::Failed(Error::Missing));
    assert!(text().contains("Decided"), "the saved copy stays");
}

#[test]
fn a_wrong_token_says_so_and_saves_nothing() {
    let dir = crate::tests::TempDir::new("notion-token");
    let _server = serve(&dir);
    connect("ntn_wrong".into());
    wait("refused", || account().problem.is_some());
    assert_eq!(status(), Status::Off);
    assert!(!dir.join("notion").exists());
    connect(format!("  {TOKEN}\n").as_str().into());
    wait("connected", || status() == Status::On);
    assert_eq!(account().problem, None);
}

#[test]
fn connecting_again_starts_over_what_was_under_way() {
    let dir = crate::tests::TempDir::new("notion-again");
    let _server = serve(&dir);
    {
        // The token stopped working while the titles were listed and a search was out.
        let n = shared();
        let mut st = n.lock();
        (st.status, st.epoch) = (Status::Expired, 1);
        (st.listing, st.searching) = (true, Some("plan".into()));
    }
    connect_and_list();
    search("plan");
    wait("found", || found("plan").is_some());
}

/// The token stops working.
pub fn expire() {
    let epoch = shared().lock().epoch;
    shared().failed(epoch, &Error::Token);
    assert_eq!(status(), Status::Expired);
}

/// The token stops working, and another is pasted: by `owner`.
fn connect_again(server: &Server, owner: &'static str) {
    expire();
    *server.owner.lock().unwrap() = owner;
    connect(TOKEN.into());
    wait("connected", || status() == Status::On);
}

#[test]
fn saved_pages_are_only_for_the_member_who_saved_them() {
    let dir = crate::tests::TempDir::new("notion-member");
    let server = serve(&dir);
    connect_and_list();
    opened(PROPOSAL);
    read_now(PROPOSAL);
    let path = page_path(PROPOSAL);

    connect_again(&server, "u1");
    assert!(path.is_file(), "the same member keeps theirs");
    assert!(library().get(PROPOSAL).is_some_and(|e| e.opened > 0));

    connect_again(&server, "u2");
    assert!(!path.exists());
    assert!(library().get(PROPOSAL).is_none_or(|e| e.opened == 0));

    wait("listed", || account().listed);
    read_now(PROPOSAL);
    connect_again(&server, "");
    assert!(!path.exists(), "someone Notion doesn't name isn't taken for the last one");
    wait("listed", || account().listed);
    read_now(PROPOSAL);
    connect_again(&server, "");
    assert!(!path.exists(), "nor for each other");
}

#[test]
fn another_member_connecting_waits_for_a_save_under_way() {
    let dir = crate::tests::TempDir::new("notion-saving");
    let server = serve(&dir);
    connect_and_list();
    read_now(PROPOSAL);
    let path = page_path(PROPOSAL);

    let n = shared();
    let saving = n.saving.lock().unwrap();
    expire();
    *server.owner.lock().unwrap() = "u2";
    connect(TOKEN.into());
    std::thread::sleep(Duration::from_millis(200));
    assert!(path.is_file(), "the folder isn't deleted while it's written to");
    drop(saving);
    wait("connected", || status() == Status::On);
    assert!(!path.exists());
}

#[test]
fn a_connection_outlives_the_app_until_it_is_ended() {
    let dir = crate::tests::TempDir::new("notion-restart");
    let _server = serve(&dir);
    connect_and_list();
    wait("saved", || dir.join("notion/library.json").is_file());
    opened(PROPOSAL);
    read_now(PROPOSAL);
    let before = shared();
    wait("the opening saved", || {
        let saved = std::fs::read(before.library_file()).unwrap();
        let mut saved: Library = serde_json::from_slice(&saved).unwrap();
        saved.settle();
        saved.get(PROPOSAL).is_some_and(|e| e.opened > 0)
    });

    reopen("http://127.0.0.1:1", &dir, before.credentials.clone());
    assert_eq!(status(), Status::Off);
    shared().start(true);
    wait("taken up", || status() == Status::On);
    assert_eq!(library().get(PROPOSAL).unwrap().title, "Move ingest to queues");

    reopen("http://127.0.0.1:1", &dir, Credentials::memory());
    shared().start(true);
    wait("without its token", || status() == Status::Expired);
    assert_eq!(reading(PROPOSAL), Reading::Disconnected);

    disconnect();
    assert_eq!((status(), account().pages), (Status::Off, 0));
    assert!(!dir.join("notion").exists(), "the saved pages go too");
}

/// Connected, with a page saved, and its titles and token too.
fn with_a_saved_page(dir: &Path) -> Arc<Server> {
    let server = serve(dir);
    connect_and_list();
    read_now(PROPOSAL);
    wait("saved", || dir.join("notion/library.json").is_file());
    server
}

#[test]
fn disconnecting_takes_the_pages_away_at_once_and_deletes_them_after() {
    let dir = crate::tests::TempDir::new("notion-leaving");
    let server = with_a_saved_page(&dir);
    let (n, path) = (shared(), page_path(PROPOSAL));
    let old = n.leaving().join(PROPOSAL).join(PAGE_FILE);

    // Nothing is deleted while this is held, as when that takes long.
    let saving = n.saving.lock().unwrap();
    disconnect();
    assert!(!n.root.exists(), "the pages and the titles are gone from where they're read");
    assert!(old.is_file(), "the window didn't wait for them to be deleted");
    disconnect();
    assert!(!n.root.exists() && old.is_file(), "a second time changes nothing");

    // Connected again at once, by the same member.
    *server.text.lock().unwrap() = "New.\n".into();
    connect(TOKEN.into());
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(status(), Status::Connecting, "it waits until the old pages are deleted");
    assert_eq!((account().pages, path.exists()), (0, false), "and shows none of them");
    drop(saving);
    wait("connected", || status() == Status::On);
    assert!(!n.leaving().exists());
    read_now(PROPOSAL);
    drop(n.saving.lock().unwrap());
    assert!(std::fs::read_to_string(&path).unwrap().contains("New."), "the new page stays");

    disconnect();
    wait("deleted", || !n.leaving().exists());
    assert!(!n.root.exists());
    wait("the token deleted", || n.credentials.read(SERVICE).unwrap().is_none());
}

#[test]
fn the_pages_are_deleted_though_connecting_again_was_given_up() {
    let dir = crate::tests::TempDir::new("notion-given-up");
    let _server = with_a_saved_page(&dir);
    let n = shared();
    let saving = n.saving.lock().unwrap();
    disconnect();
    connect(TOKEN.into());
    cancel();
    drop(saving);
    wait("deleted", || !n.leaving().exists());
    assert!(!n.root.exists());
    assert_eq!(status(), Status::Off);
}

#[test]
fn pages_that_cannot_be_moved_are_deleted_on_the_spot() {
    let dir = crate::tests::TempDir::new("notion-unmoved");
    let _server = with_a_saved_page(&dir);
    let n = shared();
    // Something is there already.
    std::fs::create_dir_all(n.leaving().join("page")).unwrap();
    let saving = n.saving.lock().unwrap();
    disconnect();
    assert!(!n.root.exists());
    assert!(!n.leaving().join(PROPOSAL).exists(), "it wasn't moved there");
    drop(saving);
    wait("deleted", || !n.leaving().exists());
}

#[test]
fn quitting_waits_until_the_pages_are_deleted() {
    let dir = crate::tests::TempDir::new("notion-quitting");
    let _server = with_a_saved_page(&dir);
    let n = shared();
    // With nothing to delete it waits for nothing.
    let saving = n.saving.lock().unwrap();
    finish_deleting();
    disconnect();
    assert!(n.leaving().exists());
    // The titles were being saved, which makes the folder again.
    make_private(&n.root).unwrap();
    replace(&n.library_file(), b"{}").unwrap();
    drop(saving);
    finish_deleting();
    assert!(!n.leaving().exists() && !n.root.exists());
    assert_eq!(n.credentials.read(SERVICE).unwrap(), None);
}

#[test]
fn quitting_deletes_the_pages_though_the_keychain_never_answers() {
    let dir = crate::tests::TempDir::new("notion-keychain");
    let _server = with_a_saved_page(&dir);
    let n = shared();
    // Held as by a thread that waits for the keychain.
    let _saving = n.saving.lock().unwrap();
    disconnect();
    assert!(n.leaving().exists());
    finish_deleting();
    assert!(!n.leaving().exists() && !n.root.exists());
}

#[test]
fn pages_still_there_when_mdow_was_killed_are_deleted_at_the_next_start() {
    let dir = crate::tests::TempDir::new("notion-quit");
    let kept = ["notion/page.md", "notion.deleting2/page.md", "other/page.md"].map(|f| dir.join(f));
    for file in &kept {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "kept").unwrap();
    }
    for on in [false, true] {
        reopen("http://127.0.0.1:1", &dir, Credentials::memory());
        let n = shared();
        let page = n.leaving().join(PROPOSAL);
        std::fs::create_dir_all(&page).unwrap();
        std::fs::write(page.join(PAGE_FILE), "private").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.join("other"), page.join("link")).unwrap();
        n.start(on);
        wait("deleted", || !n.leaving().exists());
    }
    // The folder being a link itself, only the link goes.
    #[cfg(unix)]
    {
        reopen("http://127.0.0.1:1", &dir, Credentials::memory());
        std::os::unix::fs::symlink(dir.join("other"), shared().leaving()).unwrap();
        shared().start(false);
        wait("the link deleted", || shared().leaving().symlink_metadata().is_err());
    }
    for file in &kept {
        assert_eq!(std::fs::read_to_string(file).unwrap(), "kept", "{}", file.display());
    }
}

#[test]
fn nothing_under_way_is_written_after_disconnecting() {
    let dir = crate::tests::TempDir::new("notion-late");
    let _server = with_a_saved_page(&dir);
    let n = shared();
    let (epoch, way) = {
        let st = n.lock();
        (st.epoch, st.way.clone().unwrap())
    };
    let saving = n.saving.lock().unwrap();
    disconnect();
    // A page read before that has its answer only now.
    assert_eq!(n.download(epoch, &way, PROPOSAL), Ok(()));
    assert!(!n.root.exists());
    // The titles were being saved, which makes the folder again.
    make_private(&n.root).unwrap();
    replace(&n.library_file(), b"{}").unwrap();
    drop(saving);
    wait("deleted", || !n.root.exists() && !n.leaving().exists());
    n.save_library(epoch);
    assert!(!n.root.exists());
}

#[cfg(unix)]
#[test]
fn another_member_is_told_when_the_last_ones_pages_cannot_be_deleted() {
    use std::os::unix::fs::PermissionsExt;
    let dir = crate::tests::TempDir::new("notion-undeleted");
    let server = with_a_saved_page(&dir);
    let n = shared();
    let set = |page: &Path, mode| {
        std::fs::set_permissions(page, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    set(&n.root.join(PROPOSAL), 0o500);
    *server.owner.lock().unwrap() = "u2";
    for _ in 0..2 {
        connect(TOKEN.into());
        wait("told", || account().problem.is_some());
        assert!(account().problem.unwrap().contains("couldn’t delete the pages"));
        assert_ne!(library().owner, "u2");
    }
    for root in [n.leaving(), n.root.clone()] {
        if root.join(PROPOSAL).exists() {
            set(&root.join(PROPOSAL), 0o700);
        }
    }
    connect(TOKEN.into());
    wait("connected", || library().owner == "u2");
    assert!(!page_path(PROPOSAL).exists() && !n.leaving().exists());
}

#[test]
fn a_failed_keychain_write_deletes_the_old_token() {
    let dir = crate::tests::TempDir::new("notion-failed-write");
    let server = serve(&dir);
    let credentials = shared().credentials.clone();
    connect_and_list();
    wait("saved", || dir.join("notion/library.json").is_file());
    assert!(credentials.read(SERVICE).unwrap().is_some());

    *server.alt_owner.lock().unwrap() = "u2";
    *server.alt_name.lock().unwrap() = "Bad\0";
    connect(ALT.into());
    wait("new account", || status() == Status::On && library().owner == "u2");
    assert!(!account().kept);
    assert!(credentials.read(SERVICE).unwrap().is_none(), "the old token is deleted");

    // It's saved after it's connected.
    let saved = shared().library_file();
    wait("the new account saved", || {
        let saved = std::fs::read(&saved).unwrap_or_default();
        serde_json::from_slice::<Library>(&saved).is_ok_and(|saved| saved.owner == "u2")
    });

    let base = shared().api.base.clone();
    reopen(&base, &dir, credentials);
    shared().start(true);
    wait("without a token", || status() == Status::Expired);
    assert_eq!(reading(PROPOSAL), Reading::Disconnected);
}

#[test]
fn a_resumed_token_is_checked_against_the_saved_workspace_and_owner() {
    let dir = crate::tests::TempDir::new("notion-resume-mismatch");
    let server = serve(&dir);
    let credentials = shared().credentials.clone();
    connect_and_list();
    opened(PROPOSAL);
    read_now(PROPOSAL);
    wait("saved", || {
        let Ok(bytes) = std::fs::read(shared().library_file()) else { return false };
        let Ok(mut saved) = serde_json::from_slice::<Library>(&bytes) else { return false };
        saved.settle();
        saved.get(PROPOSAL).is_some_and(|e| e.opened > 0)
    });
    let saved = std::fs::read(shared().library_file()).unwrap();
    let page = page_path(PROPOSAL);

    *server.alt_owner.lock().unwrap() = "u2";
    credentials.write(SERVICE, "Other", ALT.as_bytes()).unwrap();
    server.asked.lock().unwrap().clear();
    let base = shared().api.base.clone();
    reopen(&base, &dir, credentials);
    shared().start(true);
    wait("checked", || {
        status() == Status::Expired
            || server.asked.lock().unwrap().iter().any(|r| r.contains("/v1/search"))
    });
    assert_eq!(status(), Status::Expired);
    let asked = server.asked.lock().unwrap().clone();
    assert!(asked.iter().any(|r| r.contains("/v1/users/me")));
    assert!(!asked.iter().any(|r| r.contains("/v1/search") || r.contains("/v1/pages")));
    let library = library();
    assert_eq!(library.owner, "u1");
    assert!(library.get(PROPOSAL).is_some());
    assert!(page.is_file());
    assert_eq!(std::fs::read(shared().library_file()).unwrap(), saved);
    assert_eq!(reading(PROPOSAL), Reading::Disconnected);
}

#[test]
fn an_offline_resume_checks_the_token_once_when_online() {
    let dir = crate::tests::TempDir::new("notion-resume-offline");
    let server = serve(&dir);
    let credentials = shared().credentials.clone();
    connect_and_list();
    read_now(PROPOSAL);
    wait("saved", || dir.join("notion/library.json").is_file());
    let page = page_path(PROPOSAL);
    let before = std::fs::read(&page).unwrap();
    let base = shared().api.base.clone();
    server.asked.lock().unwrap().clear();
    server.offline.store(true, std::sync::atomic::Ordering::SeqCst);
    reopen(&base, &dir, credentials);
    shared().start(true);
    wait("offline attempt", || {
        server.asked.lock().unwrap().iter().any(|r| {
            r.contains("/v1/users/me") || r.contains("/v1/search") || r.contains("/v1/pages")
        })
    });
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(status(), Status::On);
    let asked = server.asked.lock().unwrap().clone();
    assert!(asked.iter().any(|r| r.contains("/v1/users/me")));
    assert!(!asked.iter().any(|r| r.contains("/v1/search") || r.contains("/v1/pages")));
    assert_eq!(std::fs::read(&page).unwrap(), before);
    // The page in front asks on every change here. It's let try, and then not again at once.
    read(PROPOSAL, false);
    wait("failed", || matches!(reading(PROPOSAL), Reading::Failed(_)));
    server.asked.lock().unwrap().clear();
    (0..5).for_each(|_| read(PROPOSAL, false));
    std::thread::sleep(Duration::from_millis(100));
    assert!(server.asked.lock().unwrap().is_empty());
    read(PROPOSAL, true);
    wait("asked again", || !server.asked.lock().unwrap().is_empty());
    wait("failed again", || !shared().lock().checking);

    server.asked.lock().unwrap().clear();
    server.offline.store(false, std::sync::atomic::Ordering::SeqCst);
    list();
    wait("listed", || server.asked.lock().unwrap().iter().any(|r| r.contains("/v1/search")));
    let asked = server.asked.lock().unwrap().clone();
    let check = asked.iter().position(|r| r.contains("/v1/users/me")).expect("checked");
    let search_at = asked.iter().position(|r| r.contains("/v1/search")).unwrap();
    assert!(check < search_at, "checked before listing: {asked:?}");
    assert_eq!(asked.iter().filter(|r| r.contains("/v1/users/me")).count(), 1);
    read_now(PROPOSAL);
    search("plan");
    wait("found", || found("plan").is_some());
    let asked = server.asked.lock().unwrap().clone();
    assert_eq!(
        asked.iter().filter(|r| r.contains("/v1/users/me")).count(),
        1,
        "not checked for every request"
    );
}

#[test]
fn a_library_without_an_owner_resumes_in_its_workspace() {
    let dir = crate::tests::TempDir::new("notion-resume-legacy");
    let server = serve(&dir);
    let credentials = shared().credentials.clone();
    connect_and_list();
    // Workers hold their own Arc until their last save. Wait until only SHARED and
    // this temporary clone remain before rewriting the library on disk.
    wait("saved", || Arc::strong_count(&shared()) == 2);
    let library_file = shared().library_file();
    let mut legacy: Value = serde_json::from_slice(&std::fs::read(&library_file).unwrap()).unwrap();
    legacy.as_object_mut().unwrap().remove("owner");
    std::fs::write(&library_file, serde_json::to_vec(&legacy).unwrap()).unwrap();

    server.asked.lock().unwrap().clear();
    let base = shared().api.base.clone();
    reopen(&base, &dir, credentials.clone());
    shared().start(true);
    wait("listed", || server.asked.lock().unwrap().iter().any(|r| r.contains("/v1/search")));
    wait("saved after resume", || Arc::strong_count(&shared()) == 2);
    assert_eq!(status(), Status::On);
    assert_eq!(library().owner, "u1");
    assert!(library().get(PROPOSAL).is_some());

    legacy["workspace"] = json!("other");
    std::fs::write(&library_file, serde_json::to_vec(&legacy).unwrap()).unwrap();
    server.asked.lock().unwrap().clear();
    reopen(&base, &dir, credentials);
    shared().start(true);
    wait("expired", || status() == Status::Expired);
    let asked = server.asked.lock().unwrap().clone();
    assert!(!asked.iter().any(|r| r.contains("/v1/search") || r.contains("/v1/pages")));
}

#[test]
fn notion_is_asked_for_what_the_list_lacks() {
    let dir = crate::tests::TempDir::new("notion-search");
    let _server = serve(&dir);
    connect_and_list();
    assert!(library().get(HIDDEN).is_none());
    assert_eq!(found("plan"), None);
    search("plan");
    wait("found", || found("plan").is_some());
    let titles: Vec<_> = found("plan").unwrap().into_iter().map(|e| e.title).collect();
    assert_eq!(titles, ["Quarterly plan"]);
    assert!(library().get(HIDDEN).is_some(), "and it's known from then on");
}

#[test]
fn a_search_that_failed_is_no_answer_the_next_time() {
    let dir = crate::tests::TempDir::new("notion-search-again");
    let server = serve(&dir);
    connect_and_list();
    let ask = || {
        search_again();
        search("plan");
        wait("answered", || found("plan").is_some());
        found("plan").unwrap().len()
    };
    server.down.store(true, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(ask(), 0);
    server.down.store(false, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(ask(), 1);
    assert_eq!(ask(), 1);
    assert_eq!(server.queries.lock().unwrap().len(), 1, "an answer is kept");
    connect_again(&server, "u1");
    assert_eq!(found("plan"), None, "though not for the next connection");
}

/// Converts `MDOW_NOTION_IN` to `MDOW_NOTION_OUT`, to look at a real page's text by hand.
#[test]
#[ignore]
fn convert_a_file() {
    let var = |k: &str| std::env::var_os(k).map(PathBuf::from).unwrap();
    let text = std::fs::read_to_string(var("MDOW_NOTION_IN")).unwrap();
    let cx = markdown::Context { page_url: "https://www.notion.so/page", title_of: &|_| None };
    std::fs::write(var("MDOW_NOTION_OUT"), markdown::convert(&text, &cx).text).unwrap();
}

#[test]
fn a_read_under_way_when_notion_is_turned_off_leaves_the_saved_page_alone() {
    let dir = crate::tests::TempDir::new("notion-off-reading");
    let server = serve(&dir);
    connect_and_list();
    read_now(PROPOSAL);
    let n = shared();
    let picture = page_path(PROPOSAL).with_file_name("image-old.png");
    std::fs::write(&picture, "saved").unwrap();
    let before = std::fs::read_to_string(page_path(PROPOSAL)).unwrap();
    // Whoever asks it for a picture gets nowhere, but is noticed.
    let host = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("https://{}/chart.png?X-Amz-Signature=1", host.local_addr().unwrap());
    *server.text.lock().unwrap() = format!("New.\n\n![A chart]({url})\n");
    let tried = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen = tried.clone();
    std::thread::spawn(move || {
        for _ in host.incoming() {
            seen.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    });
    let pictures = || tried.load(std::sync::atomic::Ordering::SeqCst);
    let (epoch, way) = {
        let st = n.lock();
        (st.epoch, st.way.clone().unwrap())
    };

    // It has its answer only once Notion is off.
    follow(false);
    assert_eq!(n.download(epoch, &way, PROPOSAL), Ok(()));
    assert_eq!(std::fs::read_to_string(page_path(PROPOSAL)).unwrap(), before);
    assert!(picture.is_file());
    assert!(!pictures());

    follow(true);
    wait("on", || status() == Status::On);
    read(PROPOSAL, true);
    wait("read", || reading(PROPOSAL) == Reading::Done);
    assert!(!picture.is_file(), "one the page no longer has goes");
    assert!(pictures(), "and the new one is asked for");
}

#[test]
fn a_token_the_keychain_could_not_keep_lasts_while_notion_is_off() {
    let dir = crate::tests::TempDir::new("notion-off-token");
    let _server = serve(&dir);
    connect_and_list();
    shared().credentials.delete(SERVICE).unwrap();
    shared().lock().kept = false;
    for _ in 0..2 {
        follow(false);
        assert!(shared().lock().way.is_none(), "nothing asks with it");
        // Turned on and off again before it was taken up, it's still there.
        follow(true);
        follow(false);
        follow(true);
        wait("on", || status() == Status::On);
        assert!(!account().kept, "Settings still says it won't last");
        read(PROPOSAL, true);
        wait("read", || reading(PROPOSAL) == Reading::Done);
    }
    disconnect();
    follow(false);
    follow(true);
    assert!(shared().lock().resting.is_none(), "disconnecting lets go of it");
}

#[test]
fn a_long_pages_text_is_there_before_the_parts_left_out_of_it() {
    let dir = crate::tests::TempDir::new("notion-parts");
    let server = serve(&dir);
    connect_and_list();
    // More than are asked for, some of which the token's owner may not see.
    server.leave_out(25, "The end.\n");
    let (go, held) = gate();
    let hidden = |n: usize| n % 3 == 1;
    server.parts(move |id, _| {
        held();
        if hidden(usize::from_str_radix(id, 16).unwrap()) {
            return Some((404, json!({"code": "object_not_found"})));
        }
        found_part(id)
    });
    read(PROPOSAL, true);
    wait("asked for", || server.asking.lock().unwrap().0 == 1);
    assert_eq!(saved_text(), with_parts(25, |n| see(&part_id(n)), "The end."));
    assert_eq!(reading(PROPOSAL), Reading::Loading);
    open(&go);
    wait("read", || reading(PROPOSAL) == Reading::Done);
    let line = |n| if hidden(n) || n > 20 { see(&part_id(n)) } else { format!("Part {n}.") };
    assert_eq!(saved_text(), with_parts(25, line, "The end."));
    let asked = (1..=25).map(|n| server.times_asked(&part_id(n))).collect::<Vec<_>>();
    assert_eq!((asked.iter().sum::<usize>(), asked[19]), (20, 1), "each once");
    assert_eq!(server.asking.lock().unwrap().1, 1, "one at a time");
}

#[test]
fn a_saved_copy_stays_until_the_parts_of_the_new_one_are_here() {
    let dir = crate::tests::TempDir::new("notion-parts-saved");
    let server = serve(&dir);
    connect_and_list();
    server.leave_out(4, "Before.\n");
    read_now(PROPOSAL);
    let before = with_parts(4, |n| format!("Part {n}."), "Before.");
    assert_eq!(saved_text(), before);

    server.leave_out(4, "After.\n");
    let (go, held) = gate();
    server.parts(move |id, _| {
        held();
        found_part(id)
    });
    read(PROPOSAL, true);
    wait("asked for", || server.asking.lock().unwrap().0 == 1);
    assert_eq!(saved_text(), before);
    open(&go);
    wait("read", || reading(PROPOSAL) == Reading::Done);
    assert_eq!(saved_text(), before.replace("Before", "After"));
}

#[test]
fn quitting_with_parts_on_their_way_leaves_a_page_that_is_completed_later() {
    let dir = crate::tests::TempDir::new("notion-parts-quit");
    let server = serve(&dir);
    let (base, credentials) = (shared().api.base.clone(), shared().credentials.clone());
    connect_and_list();
    wait("the titles saved", || Arc::strong_count(&shared()) == 2);
    server.leave_out(4, "The end.\n");
    let (go, held) = gate();
    server.parts(move |id, _| {
        held();
        found_part(id)
    });
    read(PROPOSAL, true);
    wait("asked for", || server.asking.lock().unwrap().0 == 1);
    // What's on the disk now is what the next launch finds.
    let page = format!("notion/{PROPOSAL}/page.md");
    let next = crate::tests::TempDir::new("notion-parts-next");
    std::fs::create_dir_all(next.join(&page).parent().unwrap()).unwrap();
    for file in ["notion/library.json", &page] {
        std::fs::copy(dir.join(file), next.join(file)).unwrap();
    }
    let files = std::fs::read_dir(dir.join(&page).parent().unwrap()).unwrap().count();
    assert_eq!(files, 1, "and nothing else");

    let text = with_parts(4, |n| see(&part_id(n)), "The end.");
    reopen("http://127.0.0.1:1", &next, credentials.clone());
    shared().start(true);
    wait("taken up", || status() == Status::On);
    read_now(PROPOSAL);
    assert_eq!(reading(PROPOSAL), Reading::Failed(Error::Offline));
    assert_eq!(saved_text(), text, "each part leads to Notion until it's here");

    open(&go);
    reopen(&base, &next, credentials);
    shared().start(true);
    wait("taken up", || status() == Status::On);
    read_now(PROPOSAL);
    assert_eq!(reading(PROPOSAL), Reading::Done);
    assert_eq!(saved_text(), with_parts(4, |n| format!("Part {n}."), "The end."));
}

#[test]
fn turning_notion_off_with_parts_on_their_way_saves_no_more() {
    let dir = crate::tests::TempDir::new("notion-parts-off");
    let server = serve(&dir);
    connect_and_list();
    server.leave_out(4, "The end.\n");
    let (go, held) = gate();
    server.parts(move |id, _| {
        held();
        found_part(id)
    });
    read(PROPOSAL, true);
    wait("asked for", || server.asking.lock().unwrap().0 == 1);
    follow(false);
    open(&go);
    // Its thread has a hold on it until it's done.
    let n = shared();
    wait("over", || Arc::strong_count(&n) == 2);
    assert_eq!(saved_text(), with_parts(4, |n| see(&part_id(n)), "The end."));
}

#[test]
fn a_picture_whose_link_expired_is_asked_for_with_the_next_one() {
    let dir = crate::tests::TempDir::new("notion-expired");
    let server = serve(&dir);
    connect_and_list();
    // The first link has expired, as Notion's do an hour after they were signed.
    let host = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = host.local_addr().unwrap();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = asked.clone();
    std::thread::spawn(move || {
        for mut stream in host.incoming().flatten() {
            let mut request = Vec::new();
            let mut byte = [0];
            while !request.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
                request.push(byte[0]);
            }
            let request = String::from_utf8_lossy(&request).into_owned();
            let link = request.split(' ').nth(1).unwrap_or_default().to_string();
            let (status, body) = if link.ends_with("=1") { (403, "Expired") } else { (200, "PNG") };
            seen.lock().unwrap().push(link);
            let length = body.len();
            let _ = write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
            );
        }
    });
    let link = |n| format!("/a.png?X-Amz-Signature={n}");
    let picture = |n| format!("![A chart](https://{at}{})\n", link(n));
    server.leave_out(2, &picture(1));
    read_now(PROPOSAL);
    assert_eq!(reading(PROPOSAL), Reading::Done);
    let text = saved_text();
    let name = text.split_once("![A chart](").unwrap().1.split(')').next().unwrap();
    assert!(text.contains("Part 2.") && name.starts_with("image-"), "{text}");
    let file = page_path(PROPOSAL).with_file_name(name);
    assert!(!file.exists());
    assert_eq!(*asked.lock().unwrap(), [link(1)]);

    server.leave_out(2, &picture(2));
    read_now(PROPOSAL);
    assert_eq!(*asked.lock().unwrap(), [link(1), link(2)]);
    assert_eq!(std::fs::read(&file).unwrap(), b"PNG");
    assert_eq!(saved_text(), text, "it's under the same name");
}

/// Numbers that are the same each time, from a seed.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % sides as u64) as usize
    }
}

/// What asking for a part comes to, by its id and the page it's for.
fn random_part(seed: u64, id: &str, host: &str) -> (usize, String) {
    let n = u64::from_str_radix(&id[id.len() - 4..], 16).unwrap();
    let mut dice = Dice(seed ^ (n << 32));
    let kind = dice.roll(12);
    let text = match dice.roll(5) {
        0 => format!("Part {n}, with {} in it.\n", tag(&part_id(dice.roll(30) + 1))),
        1 => format!("![P{n}](https://{host}/{n}.png?X-Amz-Signature={seed})\n"),
        2 => format!("<toggle>\nPart {n}\n\nInside.\n</toggle>\n"),
        3 => String::new(),
        _ => format!("Part {n}.\n\n- one\n- two\n"),
    };
    (kind, text)
}

/// Random pages with random parts, delays and failures end up as they did when nothing was saved
/// before all the parts were in: the text, and what's on the disk. `MDOW_NOTION_CASES` runs more.
#[test]
fn random_pages_end_up_as_if_their_parts_had_been_waited_for() {
    let var = |k: &str, or| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(or);
    let (cases, first) = (var("MDOW_NOTION_CASES", 40), var("MDOW_NOTION_SEED", 1));
    let dir = crate::tests::TempDir::new("notion-random");
    let server = serve(&dir);
    connect_and_list();
    // No picture is to be had: it hangs up on whoever asks.
    let hangs_up = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = hangs_up.local_addr().unwrap().to_string();
    std::thread::spawn(move || hangs_up.incoming().for_each(drop));
    let folder = page_path(PROPOSAL).parent().unwrap().to_path_buf();
    let offline = |on| server.offline.store(on, std::sync::atomic::Ordering::SeqCst);
    let page = |text: &str| {
        let library = library();
        let title_of = |id: &str| library.get(id).map(|e| e.title.clone());
        let cx = markdown::Context { page_url: &page_url(PROPOSAL), title_of: &title_of };
        let done = markdown::convert(text, &cx);
        (format!("# Move ingest to queues\n\n{}", done.text), done.images)
    };
    let mut early_seen = 0;
    for seed in first..first + cases {
        let mut dice = Dice(seed);
        // Notion's ids come with dashes and without, and so do the addresses in its tags.
        let dashed =
            |id: &str| [&id[..8], &id[8..12], &id[12..16], &id[16..20], &id[20..]].join("-");
        let (mut text, mut listed) = (String::new(), Vec::new());
        for n in 1..=dice.roll(26) {
            let id = part_id(n);
            let tag = match dice.roll(4) {
                0 => format!("<unknown url=\"https://notion.com/{TEAM}#{id}\" />"),
                1 => format!(
                    "<unknown url=\"https://www.notion.so/{}\" alt=\"toggle\"/>",
                    dashed(&id)
                ),
                _ => tag(&id),
            };
            text += &match dice.roll(8) {
                0 => format!("<callout icon=\"!\">\n{tag}\n</callout>\n"),
                1 => format!("Before {tag} after.\n\n"),
                2 => format!("- one\n- {tag}\n\n"),
                3 => format!("{tag}\n{tag}\n"),
                // Listed, but nowhere in the text.
                4 => "Nothing here.\n\n".into(),
                5 => {
                    format!("![A](https://{host}/a{n}.png?X-Amz-Signature={seed})\n\n{tag}\n")
                }
                _ => format!("{tag}\n"),
            };
            if dice.roll(8) > 0 {
                let at = dice.roll(listed.len() + 1);
                listed.insert(at, if dice.roll(2) == 0 { dashed(&id) } else { id });
            }
        }
        text += &format!("The end of {seed}.\n");

        // Each listed part in turn, for the first tag that has its id.
        let mut whole = text.clone();
        for id in listed.iter().take(20) {
            let id = id.replace('-', "");
            let tags = whole.match_indices("<unknown ").map(|(at, _)| at);
            let ends = |at: usize| at + whole[at..].find("/>").unwrap() + 2;
            let mut tags = tags.map(|at| at..ends(at));
            let Some(at) = tags.find(|at| whole[at.clone()].replace('-', "").contains(&id)) else {
                continue;
            };
            let (kind, part) = random_part(seed, &id, &host);
            if kind > 4 {
                whole.replace_range(at, &part);
            }
        }
        *server.text.lock().unwrap() = text.clone();
        *server.left_out.lock().unwrap() = listed;
        let (asked_before, pictures) = (Mutex::new(HashMap::new()), host.clone());
        server.parts(move |id, _| {
            let (kind, text) = random_part(seed, id, &pictures);
            std::thread::sleep(Duration::from_micros(kind as u64 * 150));
            let mut asked = asked_before.lock().unwrap();
            let times = asked.entry(id.to_string()).or_insert(0);
            *times += 1;
            match kind {
                0 => None,
                1 => Some((404, json!({"code": "object_not_found"}))),
                2 => Some((500, json!({"code": "internal_server_error"}))),
                3 => Some((200, json!("<html>Sign in</html>"))),
                4 => Some((200, json!({"object": "page_markdown"}))),
                5 if *times < 3 => Some((429, json!({"code": "rate_limited"}))),
                _ => Some((200, json!({"markdown": text}))),
            }
        });

        let (early, (whole, images)) = (page(&text).0, page(&whole));
        let kept = if dice.roll(2) == 0 {
            let _ = std::fs::remove_dir_all(&folder);
            None
        } else {
            std::fs::read_to_string(page_path(PROPOSAL)).ok()
        };
        // Pictures that are there already: one of this page's, and one it no longer has.
        if kept.is_some() {
            let one = images.first().map(|(_, name)| name.as_str());
            for name in one.into_iter().chain(["image-old.png"]) {
                std::fs::write(folder.join(name), "saved").unwrap();
            }
        }
        let files = || -> HashSet<String> {
            let files = std::fs::read_dir(&folder).into_iter().flatten().flatten();
            files.map(|e| e.file_name().to_string_lossy().into_owned()).collect()
        };
        let mut expected = files();
        expected.retain(|file| images.iter().any(|(_, name)| name == file));
        expected.insert("page.md".into());
        let down = dice.roll(10) == 0;
        offline(down);
        read(PROPOSAL, true);
        wait("read", || {
            let state = reading(PROPOSAL);
            // The window may look at any moment.
            if let Ok(now) = std::fs::read_to_string(page_path(PROPOSAL)) {
                let known = Some(&now) == kept.as_ref()
                    || !down && (now == whole || kept.is_none() && now == early);
                assert!(known, "seed {seed}: {now}");
            }
            state != Reading::Loading
        });
        let now = std::fs::read_to_string(page_path(PROPOSAL)).ok();
        if down {
            assert_eq!((reading(PROPOSAL), now), (Reading::Failed(Error::Offline), kept));
            continue;
        }
        early_seen += usize::from(kept.is_none() && early != whole);
        assert_eq!((reading(PROPOSAL), now), (Reading::Done, Some(whole)), "seed {seed}");
        assert_eq!(files(), expected, "seed {seed}");
    }
    // Other seeds may have fewer, and are as right.
    if (cases, first) == (40, 1) {
        assert!(early_seen > 8, "{early_seen} had something to wait for");
    }
}

/// Reads through a stand-in for `ntn`, a shell script answering from files in a folder.
#[cfg(unix)]
mod by_ntn {
    use super::*;
    use crate::app::App;
    use rune::{Env, Runtime};

    /// `me`: what it answers of its login, or not logged in. `approve`: the browser said yes.
    /// `asked`: each request, with the workspace it was for.
    const SCRIPT: &str = r#"
cd "$DIR"
case "$1 $2" in
  "login --no-browser")
    echo "Open this URL in your browser to log in:"
    echo
    echo "  https://app.notion.com/workers/cli-login?verificationCode=PE7-XCD"
    exit 0;;
  "login poll")
    while [ ! -f approve ]; do sleep 0.02; done
    mv approve me; exit 0;;
esac
[ -n "$NOTION_API_TOKEN" ] && echo "a stray token" >> asked
echo "$NOTION_WORKSPACE_ID $2 $(cat)" >> asked
[ -f offline ] && { echo "error: Failed to execute public API request" >&2; exit 5; }
[ -f unpinnable ] && [ -n "$NOTION_WORKSPACE_ID" ] && {
  cat unpinnable >&2; [ -s unpinnable ] && exit 5; exit 4; }
[ -f refused ] && [ "$2" = /v1/users/me ] && {
  echo "error: Public API request failed (403 Forbidden restricted_resource): No" >&2; exit 5; }
[ -f me ] || { echo "error: No workspace selected." >&2; exit 4; }
case "$2" in
  /v1/users/me) cat me;;
  /v1/search) cat search;;
  /v1/pages/cccc*/markdown*) [ -f next ] && mv next me; cat part;;
  */markdown*) cat markdown;;
  /v1/pages/aaaa*) [ -f page ] && cat page && exit 0
    echo "error: Public API request failed (404 Not Found object_not_found): No" >&2; exit 5;;
  *) echo "error: Public API request failed (404 Not Found object_not_found): No" >&2; exit 5;;
esac
"#;

    struct Fake {
        dir: crate::tests::TempDir,
    }

    impl Fake {
        fn new(name: &str) -> Fake {
            let dir = crate::tests::TempDir::new(name);
            let fake = Fake { dir };
            fake.put("ntn.sh", SCRIPT);
            let proposal = page(PROPOSAL, "Move ingest", json!({}), "2026-12-20T10:00:00.000Z");
            fake.put("page", &proposal.to_string());
            fake.put("search", &json!({"results": [proposal], "has_more": false}).to_string());
            fake.put("markdown", &json!({"markdown": "By **ntn**.\n"}).to_string());
            fake.reopen(Credentials::memory());
            fake
        }

        /// The next launch, with what's saved.
        fn reopen(&self, credentials: Credentials) {
            // Run by `sh` rather than by itself: a file just written may be busy for a moment.
            let script = self.dir.join("ntn.sh").to_string_lossy().into_owned();
            let dir = self.dir.to_string_lossy().into_owned();
            let mut ntn = Ntn::new(vec!["/bin/sh".into(), script], None);
            ntn.env = vec![("DIR".into(), dir)];
            let ntn = Some(ntn);
            // Nothing else is there to answer.
            let new = Notion::new("http://127.0.0.1:1", self.dir.join("notion"));
            let notion = Arc::new(Notion { credentials, ntn, ..new });
            SHARED.with(|s| *s.borrow_mut() = notion);
            turn_on();
        }

        fn put(&self, name: &str, text: &str) {
            std::fs::write(self.dir.join(name), text).unwrap();
        }

        fn me(owner: &str) -> String {
            let owner = json!({"type": "user", "user": {"id": owner}});
            let bot = json!({"workspace_id": "w-1", "workspace_name": "Acme", "owner": owner});
            json!({"object": "user", "id": "b1", "bot": bot}).to_string()
        }

        fn asked(&self) -> String {
            std::fs::read_to_string(self.dir.join("asked")).unwrap_or_default()
        }
    }

    #[test]
    fn its_login_reads_everything_and_mdow_keeps_no_token() {
        let fake = Fake::new("ntn-login");
        fake.put("me", &Fake::me("u1"));
        connect_ntn();
        wait("listed", || account().listed);
        let a = account();
        assert_eq!((a.status, a.workspace.as_str(), a.by_ntn), (Status::On, "Acme", true));
        read_now(PROPOSAL);
        let text = std::fs::read_to_string(page_path(PROPOSAL)).unwrap();
        assert_eq!(text, "# Move ingest\n\nBy **ntn**.\n");
        search("a \"b\" --spec");
        wait("found", || found("a \"b\" --spec").is_some());
        let asked = fake.asked();
        assert!(asked.contains(r#""query":"a \"b\" --spec""#), "{asked}");
        assert!(asked.contains(&format!("w-1 /v1/pages/{PROPOSAL}/markdown")), "{asked}");
        assert!(!asked.contains("a stray token"));
        assert!(shared().credentials.read(SERVICE).unwrap().is_none());
        read_now(HIDDEN);
        assert_eq!(reading(HIDDEN), Reading::Failed(Error::Missing));

        wait("saved", || {
            let saved = std::fs::read_to_string(shared().library_file()).unwrap_or_default();
            saved.contains("\"ntn\":true") && saved.contains("\"pinned\":true")
        });
        fake.reopen(Credentials::memory());
        shared().start(true);
        wait("taken up", || status() == Status::On && account().listed);
        read_now(PROPOSAL);
        assert_eq!(reading(PROPOSAL), Reading::Done);
    }

    #[test]
    fn logging_in_waits_for_the_browser_and_can_be_given_up() {
        let fake = Fake::new("ntn-browser");
        connect_ntn();
        wait("asked for", || account().code.is_some());
        assert_eq!(account().code.as_deref(), Some("PE7-XCD"));
        let url = "https://app.notion.com/workers/cli-login?verificationCode=PE7-XCD";
        assert_eq!(login_to_open(false).as_deref(), Some(url));
        assert_eq!(login_to_open(false), None, "one window opens it, once");
        assert_eq!(login_to_open(true).as_deref(), Some(url));
        cancel();
        assert_eq!((status(), account().code), (Status::Off, None));

        connect_ntn();
        wait("asked for again", || account().code.is_some());
        fake.put("approve.new", &Fake::me("u1"));
        std::fs::rename(fake.dir.join("approve.new"), fake.dir.join("approve")).unwrap();
        wait("listed", || account().listed);
        assert_eq!((status(), account().code), (Status::On, None));
    }

    #[test]
    fn someone_else_logged_in_does_not_read_into_these_pages() {
        let fake = Fake::new("ntn-other");
        fake.put("me", &Fake::me("u1"));
        connect_ntn();
        wait("listed", || account().listed);
        read_now(PROPOSAL);

        fake.put("offline", "");
        read_now(PROPOSAL);
        assert_eq!(reading(PROPOSAL), Reading::Failed(Error::Offline));
        assert_eq!(status(), Status::On, "being offline says nothing of who it is");
        std::fs::remove_file(fake.dir.join("offline")).unwrap();

        fake.put("me", &Fake::me("u2"));
        fake.put("markdown", &json!({"markdown": "Theirs.\n"}).to_string());
        read(PROPOSAL, true);
        wait("noticed", || status() == Status::Expired);
        assert_eq!(account().problem, Some(Error::Changed.to_string()));
        let text = || std::fs::read_to_string(page_path(PROPOSAL)).unwrap_or_default();
        assert!(text().contains("By **ntn**"));
        assert_eq!(account().pages, 1);
        connect_ntn();
        wait("connected", || status() == Status::On);
        assert!(!text().contains("By **ntn**"), "the last member's pages go");

        std::fs::remove_file(fake.dir.join("me")).unwrap();
        read(PROPOSAL, true);
        wait("logged out", || status() == Status::Expired);
        assert_eq!(account().problem.as_deref(), Some(TURNED_DOWN));
    }

    #[test]
    fn settings_connect_with_it_and_say_which_way_failed() {
        let fake = Fake::new("ntn-settings");
        let env = Env { system_dark: false, scale: 2.0 };
        let app = App::new("test".into(), Vec::new());
        let mut rt = Runtime::new(app, crate::ui::view, (1100.0, 1600.0), env);
        rt.update(|s, _| s.sheet = Some(crate::app::Sheet::Settings));
        let look = |rt: &mut Runtime<App>| {
            rt.update(|s, tx| {
                s.poll(1.0, tx);
                tx.scroll_into_view("notion-settings");
            });
            rt.frame(1.0);
            rt.frame(1.0);
        };
        look(&mut rt);
        wait("found", || account().has_ntn);
        look(&mut rt);
        let below = |rt: &Runtime<App>| {
            rt.find("notion-problem").unwrap().1 > rt.find("notion-connect").unwrap().1
        };

        rt.click("notion-token");
        rt.update(|s, _| s.notion_token.insert("nonsense"));
        look(&mut rt);
        rt.click("notion-connect");
        wait("refused", || account().problem.is_some());
        look(&mut rt);
        assert!(below(&rt), "it's the token's");

        fake.put("offline", "");
        rt.click("notion-ntn");
        wait("offline", || account().problem == Some(Error::Offline.to_string()));
        look(&mut rt);
        assert!(!below(&rt), "it's ntn's");
        std::fs::remove_file(fake.dir.join("offline")).unwrap();

        rt.click("notion-ntn");
        wait("asked for", || account().code.is_some());
        look(&mut rt);
        assert!(rt.accessibility_json().to_string().contains("PE7-XCD"));
        assert!(rt.find("notion-token").is_none());
        assert_eq!(login_to_open(false), None, "the browser was sent there");
        rt.click("notion-cancel");
        look(&mut rt);
        fake.put("me", &Fake::me("u1"));
        rt.click("notion-ntn");
        wait("listed", || account().listed);
        look(&mut rt);
        assert!(rt.accessibility_json().to_string().contains("Connected to Acme"));
    }

    /// `ntn` is logged in as someone else, who sees a page of their own but not this one.
    fn switch(fake: &Fake) {
        fake.put("me", &Fake::me("u2"));
        let theirs = page(HIDDEN, "Theirs", json!({}), "2026-12-21T10:00:00.000Z");
        fake.put("search", &json!({"results": [theirs], "has_more": false}).to_string());
        std::fs::remove_file(fake.dir.join("page")).unwrap();
    }

    #[test]
    fn nothing_someone_else_is_shown_is_kept() {
        let look: [(&str, fn()); 3] = [
            ("search", || search("theirs")),
            ("list", || {
                shared().lock().listed = None;
                shared().list();
            }),
            // Not there for them, which doesn't mean it's gone.
            ("read", || read(PROPOSAL, true)),
        ];
        for (name, look) in look {
            let fake = Fake::new(&format!("ntn-switch-{name}"));
            fake.put("me", &Fake::me("u1"));
            connect_ntn();
            wait("listed", || account().listed);
            switch(&fake);
            look();
            wait("noticed", || status() == Status::Expired);
            let library = shared().lock().library.clone();
            let ids: Vec<_> = library.entries().iter().map(|e| e.id.as_str()).collect();
            assert_eq!(ids, [PROPOSAL], "{name}");
        }
    }

    #[test]
    fn parts_someone_else_is_shown_are_not_kept() {
        let fake = Fake::new("ntn-parts");
        fake.put("me", &Fake::me("u1"));
        let text = format!("Mine.\n\n{}\n", tag(TEAM));
        let page = json!({"markdown": text, "unknown_block_ids": [TEAM]});
        fake.put("markdown", &page.to_string());
        fake.put("part", &json!({"markdown": "The part.\n"}).to_string());
        connect_ntn();
        wait("listed", || account().listed);
        read_now(PROPOSAL);
        assert!(saved_text().contains("The part."));

        std::fs::remove_file(page_path(PROPOSAL)).unwrap();
        fake.put("next", &Fake::me("u2"));
        read(PROPOSAL, true);
        wait("noticed", || status() == Status::Expired);
        assert!(saved_text().contains("Mine.") && !saved_text().contains("The part."));
    }

    #[test]
    fn a_page_is_not_missing_because_its_reader_is_unknown() {
        let fake = Fake::new("ntn-refused");
        fake.put("me", &Fake::me("u1"));
        fake.put("refused", "");
        connect_ntn();
        wait("refused", || account().problem.is_some());
        assert!(account().problem.unwrap().contains("ask its admin"));
        std::fs::remove_file(fake.dir.join("refused")).unwrap();

        connect_ntn();
        wait("listed", || account().listed);
        fake.put("refused", "");
        read_now(PROPOSAL);
        assert!(matches!(reading(PROPOSAL), Reading::Failed(Error::Other(_))));
        assert_eq!(account().pages, 1, "it's still listed");
    }

    #[test]
    fn the_workspace_is_asked_for_by_name_unless_ntn_does_not_know_it() {
        let fake = Fake::new("ntn-pin");
        fake.put("me", &Fake::me("u1"));
        fake.put("unpinnable", "error: Failed to execute public API request");
        connect_ntn();
        wait("failed", || account().problem == Some(Error::Offline.to_string()));
        assert_eq!(status(), Status::Off, "not connected to whichever workspace comes");

        fake.put("unpinnable", "");
        connect_ntn();
        wait("listed", || account().listed);
        assert!(!shared().lock().library.pinned);

        std::fs::remove_file(fake.dir.join("unpinnable")).unwrap();
        connect_ntn();
        wait("pinned", || status() == Status::On && shared().lock().library.pinned);
    }

    #[test]
    fn it_is_offered_where_it_is_installed() {
        let fake = Fake::new("ntn-found");
        assert!(!account().has_ntn);
        look_for_ntn();
        wait("found", || account().has_ntn);
        disconnect();
        assert!(account().has_ntn, "disconnecting doesn't take it away");
        drop(fake);
    }

    /// The real `ntn` at `MDOW_NTN`, asking the fake Notion with a made-up login.
    #[test]
    #[ignore]
    fn live_ntn() {
        let dir = crate::tests::TempDir::new("ntn-live");
        let server = serve(&dir);
        let base = shared().api.base.clone();
        std::fs::write(dir.join("auth.json"), json!({"w1": TOKEN}).to_string()).unwrap();
        let mut ntn = Ntn::new(vec![std::env::var("MDOW_NTN").unwrap()], None);
        let env = |k: &str, v: &str| (k.to_string(), v.to_string());
        ntn.env = vec![
            env("NOTION_HOME", &dir.to_string_lossy()),
            env("NOTION_KEYRING", "0"),
            env("NOTION_API_BASE_URL", &base),
            env("NOTION_WORKSPACE_ID", "w1"),
        ];
        // Nothing but `ntn` knows the way to the server.
        let new = Notion::new("http://127.0.0.1:1", dir.join("notion"));
        let notion = Arc::new(Notion { credentials: Credentials::memory(), ntn: Some(ntn), ..new });
        SHARED.with(|s| *s.borrow_mut() = notion);
        turn_on();
        connect_ntn();
        wait("listed", || account().listed);
        assert_eq!((account().workspace.as_str(), account().pages), ("Acme", 2));
        read_now(PROPOSAL);
        assert_eq!(reading(PROPOSAL), Reading::Done);
        search("plan");
        wait("found", || found("plan").is_some());
        assert_eq!(*server.queries.lock().unwrap(), ["plan"]);
        read_now(HIDDEN);
        assert_eq!(reading(HIDDEN), Reading::Failed(Error::Missing));
    }
}

mod in_a_window {
    use super::*;
    use crate::app::{App, Cmd};
    use rune::{Env, Key, KeyEvent, Mods, Runtime};

    fn runtime() -> Runtime<App> {
        let env = Env { system_dark: false, scale: 2.0 };
        let app = App::new("test".into(), Vec::new());
        let mut rt = Runtime::new(app, crate::ui::view, (1100.0, 800.0), env);
        rt.frame(0.0);
        rt
    }

    /// Runs the window until `done`.
    #[track_caller]
    fn run(rt: &mut Runtime<App>, what: &str, done: impl Fn(&App) -> bool) {
        let started = Instant::now();
        let mut now = rt.state.clock;
        while !done(&rt.state) {
            assert!(started.elapsed() < Duration::from_secs(20), "never happened: {what}");
            now += 0.05;
            rt.update(|s, tx| {
                s.poll(now, tx);
            });
            rt.frame(0.05);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn text(rt: &Runtime<App>) -> String {
        rt.accessibility_json().to_string()
    }

    fn search_for(rt: &mut Runtime<App>, query: &str) {
        rt.update(|s, tx| s.run(Cmd::QuickOpen, tx));
        rt.frame(0.05);
        type_in(rt, query);
    }

    fn type_in(rt: &mut Runtime<App>, query: &str) {
        for c in query.chars() {
            rt.key(KeyEvent { key: Key::Text(c.to_string()), mods: Mods::default() });
        }
        rt.frame(0.05);
    }

    fn enter(rt: &mut Runtime<App>) {
        rt.key(KeyEvent { key: Key::Enter, mods: Mods::default() });
        rt.frame(0.05);
    }

    fn shown(s: &App) -> bool {
        s.tab().pane().doc.as_ref().is_some_and(|d| d.error.is_none())
    }

    #[test]
    fn a_page_is_found_by_title_read_and_brought_up_to_date() {
        let dir = crate::tests::TempDir::new("notion-window");
        let server = serve(&dir);
        connect_and_list();
        let mut rt = runtime();
        search_for(&mut rt, "queues ingest");
        enter(&mut rt);
        assert_eq!(rt.state.tab().title(), "Move ingest to queues", "at once");
        run(&mut rt, "it arrives", shown);
        assert!(text(&rt).contains("Polling is"));
        assert_eq!(rt.state.prefs.recents, [page_path(PROPOSAL)]);
        assert_eq!(rt.state.window_title(), "Move ingest to queues");

        *server.text.lock().unwrap() = "Decided on queues.\n".into();
        rt.update(|s, tx| s.run(Cmd::Reload, tx));
        run(&mut rt, "it's read again", |s| {
            let doc = s.tab().pane().doc.as_ref().unwrap();
            crate::reader::plain_text(&doc.doc).contains("Decided")
        });
        rt.update(|s, tx| s.run(Cmd::CopyPath, tx));
        assert!(rt.state.toasts.entries().iter().any(|t| t.options == "Link copied"));

        // A token that stops working leaves the saved copy, and says so.
        expire();
        run(&mut rt, "told", |s| {
            s.toasts.entries().iter().any(|t| t.options.contains("Connect again in Settings"))
        });
        assert!(shown(&rt.state));

        disconnect();
        run(&mut rt, "its text goes", |s| !shown(s));
        rt.frame(0.05);
        assert!(text(&rt).contains("Connect Notion"));
        assert!(rt.state.prefs.recents.is_empty());
    }

    #[test]
    fn parts_that_come_above_leave_the_place_being_read_alone() {
        use crate::tests::{read_into, reading as place, tall};
        let dir = crate::tests::TempDir::new("notion-parts-window");
        let server = serve(&dir);
        connect_and_list();
        server.leave_out(20, &tall(0, 40));
        let (go, held) = gate();
        server.parts(move |_, _| {
            held();
            let text = "Came later. ".repeat(80);
            Some((200, json!({"markdown": format!("## Later\n\n{text}\n")})))
        });
        let mut rt = runtime();
        rt.update(|s, tx| s.open_in_front(&page_path(PROPOSAL), false, tx));
        run(&mut rt, "the text", shown);
        rt.frame(0.05);
        assert!(text(&rt).contains("See paragraph in Notion"));
        let before = read_into(&mut rt, 2400.0);
        open(&go);
        let headings = |s: &App| s.tab().pane().doc.as_ref().unwrap().doc.headings.len();
        run(&mut rt, "the parts", |s| headings(s) == 21);
        rt.frame(0.05);
        assert_eq!(place(&rt), before);
        assert!(!text(&rt).contains("See paragraph in Notion"));
    }

    #[test]
    fn a_page_that_cannot_be_read_says_why() {
        let dir = crate::tests::TempDir::new("notion-missing");
        let _server = serve(&dir);
        connect_and_list();
        let mut rt = runtime();
        search_for(&mut rt, &format!("https://www.notion.so/{HIDDEN}"));
        assert!(text(&rt).contains("Open this Notion page"));
        enter(&mut rt);
        run(&mut rt, "refused", |_| matches!(reading(HIDDEN), Reading::Failed(_)));
        rt.update(|s, tx| {
            s.poll(1.0, tx);
        });
        rt.frame(0.05);
        assert!(text(&rt).contains("couldn’t find that page"));
        assert!(rt.find("error-retry").is_some() && rt.find("open-in-notion").is_some());
        assert!(rt.state.prefs.recents.is_empty());
    }

    #[test]
    fn a_link_to_a_page_opens_here_once_connected() {
        let dir = crate::tests::TempDir::new("notion-link");
        let _server = serve(&dir);
        let file = dir.join("notes.md");
        std::fs::write(&file, "See the proposal.\n").unwrap();
        let mut rt = runtime();
        rt.update(|s, tx| s.open_paths(std::slice::from_ref(&file), tx));
        let url = format!("https://www.notion.so/acme/Move-ingest-{PROPOSAL}");
        let pane = rt.state.tab().pane().id;
        connect_and_list();
        rt.update(|s, tx| s.open_link(pane, &url, tx));
        run(&mut rt, "it arrives", shown);
        assert_eq!(rt.state.notion_page().as_deref(), Some(PROPOSAL));
        rt.update(|s, tx| s.run(Cmd::Back, tx));
        assert_eq!(rt.state.tab().pane().path(), Some(file.as_path()));
    }

    #[test]
    fn a_page_in_a_tab_goes_before_it_is_deleted_and_comes_back_new() {
        let dir = crate::tests::TempDir::new("notion-tab-leaving");
        let server = serve(&dir);
        connect_and_list();
        let mut rt = runtime();
        search_for(&mut rt, "queues ingest");
        enter(&mut rt);
        run(&mut rt, "it arrives", shown);

        let n = shared();
        let saving = n.saving.lock().unwrap();
        disconnect();
        run(&mut rt, "its text goes", |s| !shown(s));
        rt.frame(0.05);
        assert!(text(&rt).contains("Connect Notion") && !text(&rt).contains("Polling is"));
        assert!(n.leaving().exists(), "though it isn't deleted yet");
        drop(saving);

        *server.text.lock().unwrap() = "Decided on queues.\n".into();
        connect(TOKEN.into());
        run(&mut rt, "it's read again", shown);
        rt.frame(0.05);
        assert!(text(&rt).contains("Decided on queues"));
    }

    #[test]
    fn what_notion_finds_comes_last_and_moves_nothing() {
        let dir = crate::tests::TempDir::new("notion-later");
        let _server = serve(&dir);
        connect_and_list();
        let mut rt = runtime();
        rt.update(|s, tx| s.run(Cmd::OpenFromNotion, tx));
        rt.frame(0.05);
        type_in(&mut rt, "engineering");
        let titles = |s: &App| -> Vec<String> {
            let query = &s.quick_open.as_ref().unwrap().query.text;
            crate::quick_open::items(s, query).into_iter().map(|i| i.title).collect()
        };
        let before = titles(&rt.state);
        assert_eq!(before[0], "Engineering");
        assert!(rt.state.quick_open.as_ref().unwrap().waiting());
        run(&mut rt, "Notion answers", |s| !s.quick_open.as_ref().unwrap().waiting());
        let after = titles(&rt.state);
        assert_eq!(after[..before.len()], before);
        assert_eq!(after[before.len()..], ["Quarterly plan"]);
    }

    #[test]
    fn quick_open_tells_notion_nothing_until_it_is_asked_to() {
        let dir = crate::tests::TempDir::new("notion-private");
        let server = serve(&dir);
        connect_and_list();
        let mut rt = runtime();
        search_for(&mut rt, "e");
        let offered = |s: &App, query: &str| {
            let items = crate::quick_open::items(s, query);
            items.iter().any(|i| i.title.starts_with("Search Notion"))
        };
        assert!(!offered(&rt.state, "e"), "one letter isn't searched for");
        type_in(&mut rt, "ngin");
        assert!(offered(&rt.state, "engin"));
        let until = rt.state.clock + 2.0;
        run(&mut rt, "typing has long paused", |s| s.clock > until);
        assert!(!rt.state.quick_open.as_ref().unwrap().waiting());
        assert!(server.queries.lock().unwrap().is_empty());
        let items = crate::quick_open::items(&rt.state, "engin");
        assert_eq!(items[0].title, "Engineering", "titles here are still searched");
        assert_eq!(items.last().unwrap().title, "Search Notion for “engin”");

        rt.key(KeyEvent { key: Key::Up, mods: Mods::default() });
        rt.frame(0.05);
        enter(&mut rt);
        let q = rt.state.quick_open.as_ref().unwrap();
        assert_eq!((q.notion_only, q.query.text.as_str()), (true, "engin"));
        run(&mut rt, "Notion answers", |s| !s.quick_open.as_ref().unwrap().waiting());
        assert_eq!(*server.queries.lock().unwrap(), ["engin"]);
    }

    #[test]
    fn a_page_links_out_to_what_only_notion_shows_of_it() {
        let dir = crate::tests::TempDir::new("notion-out");
        let _server = serve(&dir);
        connect_and_list();
        let mut rt = runtime();
        rt.update(|s, _| s.show(&page_path(PROPOSAL)));
        run(&mut rt, "it arrives", shown);
        let pane = rt.state.tab().pane().id;
        let url = page_url(PROPOSAL);
        rt.update(|s, tx| s.open_link(pane, &url, tx));
        assert_eq!(rt.take_url_requests(), [url]);
        rt.update(|s, tx| s.open_link(pane, &page_url(TEAM), tx));
        assert!(rt.take_url_requests().is_empty(), "another page opens here");
        assert_eq!(rt.state.notion_page().as_deref(), Some(TEAM));
    }

    #[test]
    fn a_picture_that_comes_late_replaces_the_one_that_failed() {
        use crate::media::{Asset, image_key};
        let dir = crate::tests::TempDir::new("notion-picture");
        let _server = serve(&dir);
        connect_and_list();
        let mut rt = runtime();
        let picture = page_path(PROPOSAL).with_file_name("image-1.svg");
        let src = crate::doc::ImageSrc::File(picture.clone());
        rt.state.media.request_image(&src);
        run(&mut rt, "it fails", |s| {
            matches!(s.media.get(&image_key(&src)), Some(Asset::Failed(_)))
        });
        rt.state.media.retry(arrived);
        assert!(rt.state.media.get(&image_key(&src)).is_some(), "it hasn't come yet");
        std::fs::create_dir_all(picture.parent().unwrap()).unwrap();
        std::fs::write(&picture, "<svg xmlns='http://www.w3.org/2000/svg'/>").unwrap();
        read(PROPOSAL, true);
        run(&mut rt, "it's let go", |s| s.media.get(&image_key(&src)).is_none());
    }

    #[test]
    fn attached_documents_stay_out_of_a_pages_chat() {
        let dir = crate::tests::TempDir::new("notion-tags");
        let _server = serve(&dir);
        connect_and_list();
        let mut rt = runtime();
        rt.update(|s, _| {
            s.companion.demo_ready();
            s.companion.attach_for_test("/docs/private.md");
        });
        rt.frame(0.05);
        assert!(text(&rt).contains("private.md"));
        rt.update(|s, _| s.show(&page_path(PROPOSAL)));
        run(&mut rt, "it arrives", shown);
        rt.frame(0.05);
        assert!(!text(&rt).contains("private.md"));
    }

    fn titles_of(rt: &Runtime<App>, query: &str) -> Vec<String> {
        crate::quick_open::items(&rt.state, query).into_iter().map(|i| i.title).collect()
    }

    fn open_from_notion(rt: &mut Runtime<App>) {
        let mods = Mods { cmd: true, shift: true, ..Mods::default() };
        rt.key(KeyEvent { key: Key::Command('k'), mods });
        rt.frame(0.05);
    }

    #[test]
    fn it_is_off_and_out_of_sight_until_turned_on() {
        assert!(!crate::prefs::Prefs::default().experimental_notion);
        let mut rt = runtime();
        rt.on_key = Some(crate::ui::on_key);
        let link = page_url(PROPOSAL);
        run(&mut rt, "polled", |s| s.clock > 0.1);
        open_from_notion(&mut rt);
        assert!(rt.state.quick_open.is_none());
        rt.update(|s, tx| s.run(Cmd::QuickOpen, tx));
        for query in ["", "notion", &link] {
            let titles = titles_of(&rt, query);
            assert!(!titles.iter().any(|t| t.contains("Notion")), "{query}: {titles:?}");
        }
        rt.update(|s, _| {
            s.quick_open = None;
            s.sheet = Some(crate::app::Sheet::Shortcuts);
        });
        rt.frame(0.05);
        assert!(!text(&rt).contains("Notion"));

        // Settings is a window of its own; this one shows it as a sheet.
        rt.update(|s, _| s.sheet = Some(crate::app::Sheet::Settings));
        rt.frame(1.0);
        rt.frame(1.0);
        assert!(rt.find("notion-token").is_none());
        rt.update(|_, tx| tx.scroll_into_view("notion-settings"));
        rt.frame(1.0);
        rt.frame(1.0);
        rt.click("experimental-notion");
        run(&mut rt, "turned on", |_| is_on());
        assert!(rt.find("notion-token").is_some());
        rt.update(|s, _| s.sheet = None);
        rt.frame(1.0);
        open_from_notion(&mut rt);
        assert!(rt.state.quick_open.as_ref().is_some_and(|q| q.notion_only));
    }

    #[test]
    fn turned_off_it_asks_nothing_and_turned_on_again_it_is_still_connected() {
        let dir = crate::tests::TempDir::new("notion-off");
        let server = serve(&dir);
        connect_and_list();
        let mut rt = runtime();
        rt.update(|s, tx| s.open_in_front(&page_path(PROPOSAL), false, tx));
        run(&mut rt, "read", |s| shown(s) && reading(PROPOSAL) == Reading::Done);
        run(&mut rt, "saved", |_| shared().library_file().is_file());

        let set = |on: bool| {
            crate::prefs::update(|p| p.experimental_notion = on);
        };
        set(false);
        run(&mut rt, "off", |_| !is_on());
        assert_eq!(status(), Status::Off);
        assert!(shown(&rt.state), "a page that's open stays");
        assert!(holds(&page_path(PROPOSAL)), "and is still not the companion's to edit");
        let before = server.asked.lock().unwrap().len();
        read(PROPOSAL, true);
        list();
        search("plan");
        look_for_ntn();
        rt.update(|s, tx| s.run(Cmd::QuickOpen, tx));
        assert!(!titles_of(&rt, "ingest").iter().any(|t| t.contains("Search Notion")));
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(server.asked.lock().unwrap().len(), before);

        set(true);
        run(&mut rt, "connected again", |_| status() == Status::On && account().listed);
        read_now(PROPOSAL);
        assert!(server.asked.lock().unwrap().len() > before);
    }

    #[test]
    fn turned_off_in_settings_it_leaves_a_quick_open_that_was_open() {
        let dir = crate::tests::TempDir::new("notion-off-open");
        let _server = serve(&dir);
        connect_and_list();
        let mut rt = runtime();
        let set = |on: bool| {
            crate::prefs::update(|p| p.experimental_notion = on);
        };
        run(&mut rt, "polled", |s| s.clock > 0.1);
        search_for(&mut rt, "ingest");
        assert!(text(&rt).contains("Move ingest"));
        set(false);
        run(&mut rt, "gone", |s| !is_on() && s.clock > 0.2);
        assert!(!text(&rt).contains("Move ingest"));
        // Return takes the row that's highlighted, though a later one was before.
        rt.update(|s, _| {
            let q = s.quick_open.as_mut().unwrap();
            q.query = rune::TextEdit::new("Keyboard Shortcuts");
            q.query.focused = true;
            q.selected = 50;
        });
        rt.frame(0.05);
        enter(&mut rt);
        assert!(rt.state.quick_open.is_none());
        set(true);
        run(&mut rt, "on", |_| status() == Status::On);
        rt.update(|s, tx| s.run(Cmd::OpenFromNotion, tx));
        assert!(rt.state.quick_open.as_ref().is_some_and(|q| q.notion_only));
        set(false);
        run(&mut rt, "closed", |s| s.quick_open.is_none());
    }

    #[test]
    fn without_a_connection_quick_open_leads_to_one() {
        turn_on();
        let mut rt = runtime();
        rt.update(|s, tx| s.run(Cmd::OpenFromNotion, tx));
        rt.frame(0.05);
        assert!(text(&rt).contains("Connect Notion…"));
        let link = format!("https://www.notion.so/{PROPOSAL}");
        let items = crate::quick_open::items(&rt.state, &link);
        assert_eq!(items[0].title, "Connect Notion to read this page…");
    }

    /// `cargo test --release bench_notion_titles -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_notion_titles() {
        let words = ["Ingest", "review", "Weekly", "notes", "plan", "Proposal", "queue", "Q3"];
        let entry = |i: usize| Entry {
            id: format!("{i:032x}"),
            title: format!("{} {} {} {i}", words[i % 8], words[i / 8 % 8], words[i / 64 % 8]),
            parent: Some(format!("{:032x}", i / 50)),
            edited: i as i64 + 1,
            ..Entry::default()
        };
        let mut library = Library::default();
        library.add((0..10_000).map(entry).collect());
        shared().lock().library = Arc::new(library);
        let mut app = App::new("test".into(), Vec::new());
        app.quick_open = Some(crate::app::QuickOpen::new("", false));
        for query in ["q", "plan", "ingest queue", "nothing here"] {
            let started = Instant::now();
            let n = (0..20).map(|_| crate::quick_open::items(&app, query).len()).max();
            println!("{query:14} {:?} for {n:?}", started.elapsed() / 20);
        }
    }
}
