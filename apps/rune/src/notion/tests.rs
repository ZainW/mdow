//! A stand-in for Notion, and what Mdow makes of its answers.

use super::*;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

pub const TOKEN: &str = "ntn_secret";
pub const PROPOSAL: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const HIDDEN: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const TEAM: &str = "cccccccccccccccccccccccccccccccc";

/// What the server answers with, for a test to change, and what it was asked.
pub struct Server {
    pub text: Mutex<String>,
    pub down: std::sync::atomic::AtomicBool,
    pub asked: Mutex<Vec<String>>,
    /// What it was asked to search for.
    pub queries: Mutex<Vec<String>>,
    /// The member whose token it is.
    pub owner: Mutex<&'static str>,
}

fn page(id: &str, title: &str, parent: Value, edited: &str) -> Value {
    json!({
        "object": "page", "id": id, "parent": parent, "last_edited_time": edited,
        "properties": {"title": {"type": "title", "title": [{"plain_text": title}]}},
    })
}

impl Server {
    fn answer(&self, request: &str, body: &str) -> (u16, Value) {
        if self.down.load(std::sync::atomic::Ordering::SeqCst) {
            return (404, json!({}));
        }
        if !request.contains(&format!("Bearer {TOKEN}")) {
            return (401, json!({"message": "API token is invalid."}));
        }
        let proposal = page(
            PROPOSAL,
            "Move ingest to queues",
            json!({"page_id": TEAM}),
            "2026-12-20T10:00:00.000Z",
        );
        let path = request.split(' ').nth(1).unwrap_or("");
        match path {
            "/v1/users/me" => {
                let owner = json!({"type": "user", "user": {"id": *self.owner.lock().unwrap()}});
                let bot = json!({"workspace_name": "Acme", "workspace_id": "w1", "owner": owner});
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
                (200, json!({"markdown": *self.text.lock().unwrap()}))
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
        let (status, answer) = self.answer(&request, &String::from_utf8_lossy(&bytes[head..]));
        let answer = answer.to_string();
        let _ = write!(
            stream,
            "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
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
        asked: Mutex::default(),
        queries: Mutex::default(),
        owner: Mutex::new("u1"),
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
    shared().start();
    wait("taken up", || status() == Status::On);
    assert_eq!(library().get(PROPOSAL).unwrap().title, "Move ingest to queues");

    reopen("http://127.0.0.1:1", &dir, Credentials::memory());
    shared().start();
    wait("without its token", || status() == Status::Expired);
    assert_eq!(reading(PROPOSAL), Reading::Disconnected);

    disconnect();
    assert_eq!((status(), account().pages), (Status::Off, 0));
    assert!(!dir.join("notion").exists(), "the saved pages go too");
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

    #[test]
    fn without_a_connection_quick_open_leads_to_one() {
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
