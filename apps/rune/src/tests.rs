//! The window driven through Rune's headless runtime: open, navigate, find, tabs, split.

use crate::app::{App, Cmd};
use crate::reader::blocks::Wanted;
use rune::{Env, Runtime};
use std::collections::HashSet;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

/// A folder of its own under the system's temporary one, removed with what's in it when dropped.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(name: &str) -> TempDir {
        // One folder each: tests run in parallel and rewrite their files.
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("mdow-{name}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl std::ops::Deref for TempDir {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A server on this computer for pictures' addresses.
pub struct Server {
    pub url: String,
    /// The requests it got, as far as their headers go.
    pub asked: Arc<Mutex<Vec<String>>>,
    pub connections: Arc<AtomicUsize>,
}

impl Server {
    /// `answer` is given a request and how many came before it, and says whether the connection
    /// stays open.
    pub fn new(
        answer: impl Fn(&str, usize, &mut TcpStream) -> bool + Send + Sync + 'static,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = Server { url, asked: Default::default(), connections: Default::default() };
        let (asked, connections) = (server.asked.clone(), server.connections.clone());
        let answer = Arc::new(answer);
        let spawn = |work: Box<dyn FnOnce() + Send>| {
            std::thread::Builder::new().name("test-server".into()).spawn(work).unwrap();
        };
        spawn(Box::new(move || {
            for stream in listener.incoming() {
                connections.fetch_add(1, Relaxed);
                let (mut stream, asked, answer) = (stream.unwrap(), asked.clone(), answer.clone());
                spawn(Box::new(move || {
                    let mut lines = BufReader::new(stream.try_clone().unwrap());
                    loop {
                        let mut head = String::new();
                        while !head.ends_with("\r\n\r\n") {
                            if lines.read_line(&mut head).unwrap_or(0) == 0 {
                                return;
                            }
                        }
                        let before = {
                            let mut asked = asked.lock().unwrap();
                            asked.push(head.clone());
                            asked.len() - 1
                        };
                        if !answer(&head, before, &mut stream) {
                            return;
                        }
                    }
                }));
            }
        }));
        server
    }

    pub fn picture(&self, name: impl std::fmt::Display) -> crate::doc::ImageSrc {
        crate::doc::ImageSrc::Remote(format!("{}/{name}.svg", self.url))
    }

    pub fn asked(&self) -> usize {
        self.asked.lock().unwrap().len()
    }
}

/// Answers with `status`, `headers`, each with its line's end, and a picture of `width`.
pub fn answer(stream: &mut TcpStream, status: &str, headers: &str, width: u32) -> bool {
    let body = format!("<svg xmlns='http://www.w3.org/2000/svg' width='{width}' height='20'/>");
    let length = body.len();
    write!(stream, "HTTP/1.1 {status}\r\n{headers}Content-Length: {length}\r\n\r\n{body}").is_ok()
}

/// A grey JPEG `w` by `h` pixels before its Exif `orientation` turns it. Each `n` is another file.
pub fn jpeg(w: u16, h: u16, orientation: u8, n: u8) -> Vec<u8> {
    let mut out = vec![0xff, 0xd8];
    let mut segment = |marker: u8, body: &[u8]| {
        out.extend([0xff, marker]);
        out.extend((body.len() as u16 + 2).to_be_bytes());
        out.extend(body);
    };
    let tag = [1, 0, 0x12, 1, 3, 0, 1, 0, 0, 0, orientation, 0, 0, 0, 0, 0, 0, 0];
    segment(0xe1, &[b"Exif\0\0II*\0\x08\0\0\0".as_slice(), &tag].concat());
    segment(0xfe, &[n]);
    segment(0xdb, &[&[0][..], &[1; 64]].concat());
    let ([h0, h1], [w0, w1]) = (h.to_be_bytes(), w.to_be_bytes());
    segment(0xc0, &[8, h0, h1, w0, w1, 1, 1, 0x11, 0]);
    // One code each, a single 0: no change in brightness, and no detail.
    let codes = [&[1][..], &[0; 16]].concat();
    segment(0xc4, &[&[0x00], &codes[..]].concat());
    segment(0xc4, &[&[0x10], &codes[..]].concat());
    segment(0xda, &[1, 1, 0, 0, 63, 0]);
    let blocks = (w as usize).div_ceil(8) * (h as usize).div_ceil(8);
    out.resize(out.len() + blocks.div_ceil(4), 0);
    out.extend([0xff, 0xd9]);
    out
}

fn fixture() -> TempDir {
    let dir = TempDir::new("rune-tests");
    std::fs::create_dir_all(dir.join("guide")).unwrap();
    std::fs::write(dir.join("README.md"), "# Readme\n\nSee [the guide](guide/intro.md#setup) and [below](#usage).\n\n## Usage\n\nUse the thing. The thing works.\n").unwrap();
    std::fs::write(dir.join("guide/intro.md"), "# Intro\n\ntext\n\n## Setup\n\nsteps\n").unwrap();
    dir
}

fn runtime(paths: Vec<PathBuf>) -> Runtime<App> {
    runtime_keyed("test", paths)
}

/// A window of its own key, for a test that sends its window a command: every `"test"` window
/// reads the same queue.
pub fn runtime_keyed(key: &str, paths: Vec<PathBuf>) -> Runtime<App> {
    let env = Env { system_dark: false, scale: 2.0 };
    let init = || App::new("test".into(), Vec::new());
    let spec = rune::AppSpec::new("test", (1100.0, 800.0), init, crate::ui::view);
    let mut rt = crate::ui::draw_menus(rune::App::new(spec)).headless_runtime((1100.0, 800.0), env);
    rt.state = App::new(key.into(), paths);
    rt.poll = Some(|s, now, tx| s.poll(now, tx));
    rt.frame(0.0);
    rt
}

fn current(rt: &Runtime<App>) -> Option<PathBuf> {
    rt.state.tab().pane().path().map(Path::to_path_buf)
}

#[cfg(not(target_os = "macos"))]
#[test]
fn the_header_stays_clear_of_the_windows_own_buttons() {
    let dir = fixture();
    let mut rt = runtime(vec![dir.join("README.md")]);
    let ends = |rt: &Runtime<App>| {
        let rect =
            |key: &str| rt.elements().iter().find(|e| e.key.as_deref() == Some(key)).unwrap().rect;
        (rect("sidebar-toggle")[0], rect("more")[0] + rect("more")[2])
    };
    let (left, right) = ends(&rt);
    // Three caption buttons, 46 points each, as Windows has them.
    rt.set_chrome_insets(rune::ChromeInsets::new(0.0, 138.0, 40.0));
    rt.frame(1.0 / 60.0);
    assert_eq!(ends(&rt), (left, right - 138.0));
    assert!(ends(&rt).1 <= 1100.0 - 138.0);
    rt.set_chrome_insets(rune::ChromeInsets::new(90.0, 0.0, 40.0));
    rt.frame(1.0 / 60.0);
    assert_eq!(ends(&rt), (left + 90.0, right));
}

#[test]
fn links_open_documents_in_place_and_back_returns() {
    let dir = fixture();
    let mut rt = runtime(vec![dir.join("README.md")]);
    let pane = rt.state.tab().pane().id;
    rt.update(|s, tx| s.open_link(pane, "guide/intro.md#setup", tx));
    rt.frame(1.0 / 60.0);
    assert_eq!(current(&rt), Some(crate::files::normalize(&dir.join("guide/intro.md"))));
    assert!(rt.state.can_go(false));
    rt.update(|s, tx| s.run(Cmd::Back, tx));
    rt.frame(1.0 / 60.0);
    assert_eq!(current(&rt), Some(crate::files::normalize(&dir.join("README.md"))));
    assert!(rt.state.can_go(true));

    // With ⌘, in a new tab.
    let cmd = rune::Mods { cmd: true, ..rune::Mods::default() };
    rt.physical_input(rune::PhysicalInput::Modifiers(cmd));
    rt.update(|s, tx| s.open_link(pane, "guide/intro.md", tx));
    assert_eq!((rt.state.tabs.len(), rt.state.active), (2, 1));
    assert_eq!(current(&rt), Some(crate::files::normalize(&dir.join("guide/intro.md"))));
    assert!(!rt.state.can_go(false));
}

#[test]
fn find_counts_and_steps_through_matches() {
    let dir = fixture();
    let mut rt = runtime(vec![dir.join("README.md")]);
    rt.update(|s, tx| {
        s.run(Cmd::Find, tx);
        s.find.as_mut().unwrap().query.replace_text("thing");
        s.find_changed(tx);
    });
    rt.frame(1.0 / 60.0);
    let f = rt.state.find.as_ref().unwrap();
    assert_eq!(f.matches.len(), 2);
    assert_eq!(f.current, Some(0));
    rt.update(|s, tx| s.find_step(true, tx));
    assert_eq!(rt.state.find.as_ref().unwrap().current, Some(1));
    rt.update(|s, tx| s.find_step(true, tx));
    assert_eq!(rt.state.find.as_ref().unwrap().current, Some(0), "wraps around");
}

#[test]
fn find_ignores_case_and_accents() {
    let dir = fixture();
    std::fs::write(dir.join("cafe.md"), "# Café\n\nThe CAFE and the café.\n\n- a `Cafe` item\n")
        .unwrap();
    let mut rt = runtime(vec![dir.join("cafe.md")]);
    let ranges = |rt: &mut Runtime<App>, query: &str| {
        rt.update(|s, tx| {
            s.run(Cmd::Find, tx);
            s.find.as_mut().unwrap().query.replace_text(query);
            s.find_changed(tx);
        });
        let f = rt.state.find.as_ref().unwrap();
        f.matches.iter().map(|m| (m.row, m.text, m.range.clone())).collect::<Vec<_>>()
    };
    let caf = vec![(0, 0, 0..3), (1, 0, 4..7), (1, 0, 17..20), (2, 0, 5..8)];
    assert_eq!(ranges(&mut rt, "CAF"), caf);
    assert_eq!(ranges(&mut rt, "cafe").len(), 4, "an unaccented query finds both spellings");
    assert_eq!(ranges(&mut rt, "café").len(), 2, "an accented one only the accented");
}

#[test]
fn formulas_are_made_as_their_rows_come_near() {
    let dir = fixture();
    let filler: String = (0..300).map(|i| format!("Paragraph {i}.\n\n")).collect();
    std::fs::write(dir.join("math.md"), format!("{filler}```math\nx^2\n```\n")).unwrap();
    let mut rt = runtime(vec![dir.join("math.md")]);
    let key = |s: &App| crate::media::math_key("x^2", s.palette().id, s.prefs.font_size() * 1.1);
    rt.update(|s, tx| {
        s.poll(0.0, tx);
    });
    assert!(rt.state.media.get(&key(&rt.state)).is_none(), "not while it's far off");
    let pane = rt.state.tab().pane().id;
    rt.update(|s, _| {
        s.rows_visible(pane, 270..290);
    });
    assert!(rt.state.media.get(&key(&rt.state)).is_some(), "made once it's near");
}

#[test]
fn tabs_open_close_and_switch() {
    let dir = fixture();
    let mut rt = runtime(vec![dir.join("README.md")]);
    rt.update(|s, tx| s.open_in_front(&dir.join("guide/intro.md"), true, tx));
    assert_eq!(rt.state.tabs.len(), 2);
    assert_eq!(rt.state.active, 1);
    rt.update(|s, tx| s.run(Cmd::SelectTab(0), tx));
    assert_eq!(rt.state.active, 0);
    rt.update(|s, tx| s.run(Cmd::CloseTab, tx));
    assert_eq!(rt.state.tabs.len(), 1);
    assert_eq!(current(&rt), Some(crate::files::normalize(&dir.join("guide/intro.md"))));
    rt.frame(1.0 / 60.0);
}

#[test]
fn the_tab_strip_scrolls_to_the_tab_in_front() {
    let dir = fixture();
    let paths: Vec<PathBuf> = (0..12)
        .map(|i| {
            let p = dir.join(format!("doc{i}.md"));
            std::fs::write(&p, format!("# Doc {i}\n")).unwrap();
            p
        })
        .collect();
    let mut rt = runtime(paths);
    let settle = |rt: &mut Runtime<App>, from: f64| {
        for i in 0..60 {
            rt.frame(from + i as f64 / 60.0);
        }
    };
    settle(&mut rt, 0.0);
    // The strip scrolls between the Forward and New Tab buttons.
    let (left, right) = (rt.find("forward").unwrap().0, rt.find("new-tab").unwrap().0);
    let shown = |rt: &Runtime<App>, i: usize| {
        let (x, _) = rt.find(&format!("t-{}", rt.state.tabs[i].id)).unwrap();
        (left..right).contains(&x)
    };
    assert_eq!(rt.state.active, 11);
    assert!(shown(&rt, 11), "the last one opened shows");
    assert!(!shown(&rt, 0), "the tabs don't all fit");
    rt.update(|s, tx| s.run(Cmd::SelectTab(0), tx));
    settle(&mut rt, 1.0);
    assert!(shown(&rt, 0));
}

#[test]
fn split_view_shows_the_document_twice() {
    let dir = fixture();
    let mut rt = runtime(vec![dir.join("README.md")]);
    rt.update(|s, tx| s.run(Cmd::ToggleSplit, tx));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.tab().panes.len(), 2);
    let ids: Vec<u64> = rt.state.tab().panes.iter().map(|p| p.id).collect();
    for id in ids {
        assert!(rt.find(&crate::reader::scroll_key(id)).is_some(), "pane {id} is drawn");
    }
    rt.update(|s, tx| s.run(Cmd::ToggleSplit, tx));
    assert_eq!(rt.state.tab().panes.len(), 1);
}

#[test]
fn opening_a_folder_lists_it_and_opens_its_readme() {
    let dir = fixture();
    let mut rt = runtime(Vec::new());
    rt.update(|s, _| s.set_folder(&dir));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.tab().scan.as_ref().is_some_and(|s| !s.tree.is_empty()));
    assert_eq!(current(&rt), Some(crate::files::normalize(&dir.join("README.md"))));
    let scan = rt.state.tab().scan.clone();
    rt.update(|s, tx| s.run(Cmd::NewTab, tx));
    assert_eq!(rt.state.active, 1);
    assert_eq!(rt.state.tab().scan, scan, "a new tab lists the same folder");
}

/// Runs frames until the folder search for the query in the field has finished.
fn finish_search(rt: &mut Runtime<App>) {
    for _ in 0..300 {
        rt.frame(1.0 / 60.0);
        if rt.state.folder_search.results.is_some() && !rt.state.folder_search.running {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the search didn't finish");
}

#[test]
fn searching_the_folder_opens_a_match_with_find_on_it() {
    let dir = fixture();
    let long: String = (0..400).map(|i| format!("Paragraph {i}.\n\n")).collect();
    std::fs::write(dir.join("long.md"), long + "The needle.\n\nAnother needle.\n").unwrap();
    let mut rt = runtime(Vec::new());
    // The search starts, and its results land, in `poll`, as in the app.
    rt.poll = Some(|s, now, tx| s.poll(now, tx));
    rt.update(|s, tx| {
        s.set_folder(&dir);
        s.run(Cmd::FindInFolder, tx);
        s.folder_search.query.replace_text("needle");
    });
    finish_search(&mut rt);
    let results = rt.state.folder_search.results.clone().expect("the search finished");
    assert_eq!(results.total, 2);
    let file = &results.files[0];
    assert_eq!(file.path, crate::files::normalize(&dir.join("long.md")));
    let path = file.path.clone();
    rt.update(|s, tx| crate::folder_search::open_hit(s, &path, 1, false, tx));
    rt.frame(10.0);
    rt.frame(10.0 + 1.0 / 60.0);
    assert_eq!(current(&rt), Some(path));
    let f = rt.state.find.as_ref().expect("find is open");
    assert_eq!((f.query.text.as_str(), f.matches.len(), f.current), ("needle", 2, Some(1)));
    let pane = rt.state.tab().pane().id;
    let row = f.matches[1].row;
    assert!(rt.find(&crate::reader::row_key(pane, row as u32)).is_some(), "scrolled to the match");
}

#[test]
fn an_html_hit_waits_for_its_page_and_another_document_cancels_it() {
    let dir = fixture();
    std::fs::write(dir.join("page.html"), "<p>One needle.</p><p>Two needles.</p>").unwrap();
    let page = crate::files::normalize(&dir.join("page.html"));
    let mut rt = runtime(Vec::new());
    rt.update(|s, tx| {
        s.set_folder(&dir);
        s.run(Cmd::FindInFolder, tx);
        s.folder_search.query.replace_text("needle");
    });
    finish_search(&mut rt);
    rt.update(|s, tx| s.open_in_front(&page, false, tx));
    rt.frame(1.0 / 60.0);
    let pane = rt.state.tab().pane().id;
    rt.update(|s, tx| {
        // Stands in for the Mac, which shows the page itself in a web view.
        s.tab_mut().pane_mut().doc.as_mut().unwrap().html = true;
        crate::folder_search::open_hit(s, &page, 1, false, tx);
    });
    rt.frame(1.0 / 60.0);
    let wanted =
        crate::webview::Reveal { pane, path: page.clone(), query: "needle".into(), ordinal: 1 };
    assert_eq!(rt.state.web_reveal, Some(wanted), "kept until the page's web view takes it");
    rt.update(|s, tx| s.open_in_front(&dir.join("README.md"), false, tx));
    rt.frame(2.0 / 60.0);
    assert_eq!(rt.state.web_reveal, None);
}

#[test]
fn a_reloaded_html_page_reloads_every_pane_showing_it() {
    let dir = fixture();
    let page = crate::files::normalize(&dir.join("page.html"));
    std::fs::write(&page, "<p>One</p>").unwrap();
    let mut rt = runtime(vec![page.clone()]);
    rt.update(|s, _| {
        for tab in &mut s.tabs {
            for pane in &mut tab.panes {
                if let Some(doc) = pane.doc.as_mut() {
                    doc.html = true;
                }
            }
        }
    });
    rt.update(|s, tx| s.run(Cmd::ToggleSplit, tx));
    rt.frame(1.0 / 60.0);
    rt.update(|s, tx| s.open_in_front(&page, true, tx));
    rt.frame(1.0 / 60.0);
    rt.update(|s, _| {
        for tab in &mut s.tabs {
            for pane in &mut tab.panes {
                if let Some(doc) = pane.doc.as_mut() {
                    doc.html = true;
                }
            }
        }
    });
    let mut ids: Vec<u64> =
        rt.state.tabs.iter().flat_map(|t| t.panes.iter()).map(|p| p.id).collect();
    ids.sort();
    assert_eq!(ids.len(), 3);
    let _ = crate::webview::take_reloaded();
    std::fs::write(&page, "<p>Two</p>").unwrap();
    rt.update(|s, tx| {
        s.handle_changes(std::slice::from_ref(&page), tx);
    });
    for dt in [0.12, 0.05, 0.05, 0.02] {
        rt.frame(dt);
    }
    let mut reloaded: Vec<u64> = crate::webview::take_reloaded()
        .into_iter()
        .filter(|(window, _)| window == "test")
        .map(|(_, id)| id)
        .collect();
    reloaded.sort();
    assert_eq!(reloaded, ids);

    std::fs::remove_file(&page).unwrap();
    rt.update(|s, tx| {
        s.handle_changes(std::slice::from_ref(&page), tx);
    });
    for dt in [0.12, 0.4, 0.05, 0.05] {
        rt.frame(dt);
    }
    assert!(crate::webview::take_reloaded().is_empty(), "a failed reload isn't shown");
}

#[test]
fn a_folder_deleted_and_made_again_still_reloads_the_document() {
    let dir = TempDir::new("watch-reload");
    let folder = dir.join("sub");
    let doc = folder.join("doc.md");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(&doc, "# One\n").unwrap();
    let env = Env { system_dark: false, scale: 2.0 };
    let init = || App::new("test".into(), Vec::new());
    let spec = rune::AppSpec::new("test", (1100.0, 800.0), init, crate::ui::view);
    let mut rt = crate::ui::draw_menus(rune::App::new(spec)).headless_runtime((1100.0, 800.0), env);
    rt.state = App::new("test".into(), vec![doc.clone()]);
    rt.state.watcher.setup(std::sync::Arc::new(|| {}));
    rt.poll = Some(|s, now, tx| s.poll(now, tx));
    rt.frame(0.0);
    // The watch is installed on another thread. Wait for an edit to reach it before deleting it.
    let real_doc = crate::files::real(&doc);
    let installed = (0..250).any(|_| {
        std::fs::write(&doc, "# One\n").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        rt.state.watcher.changes().iter().any(|path| crate::files::real(path) == real_doc)
    });
    assert!(installed);
    std::fs::remove_dir_all(&folder).unwrap();
    for _ in 0..10 {
        std::thread::sleep(std::time::Duration::from_millis(20));
        rt.update(|s, tx| {
            let now = s.clock + 0.2;
            s.poll(now, tx);
        });
    }
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(&doc, "# Two\n").unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut seen = false;
    while std::time::Instant::now() < deadline {
        rt.update(|s, tx| {
            let now = s.clock + 0.2;
            s.poll(now, tx);
        });
        if let Some(d) = rt.state.tab().pane().doc.as_ref()
            && d.error.is_none()
            && crate::reader::plain_text(&d.doc).contains("Two")
        {
            seen = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(seen, "the recreated folder is watched again");
}

#[cfg(target_os = "linux")]
#[test]
fn a_folder_swapped_for_one_without_the_document_shows_why() {
    let dir = TempDir::new("watch-swap-empty");
    let folder = dir.join("sub");
    let doc = folder.join("doc.md");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::create_dir_all(dir.join("empty")).unwrap();
    std::fs::write(&doc, "# One\n").unwrap();
    let mut rt = runtime(Vec::new());
    rt.state = App::new("test".into(), vec![doc]);
    rt.state.watcher.setup(std::sync::Arc::new(|| {}));
    let mut step = || {
        std::thread::sleep(std::time::Duration::from_millis(20));
        rt.update(|s, tx| {
            let now = s.clock + 0.2;
            s.poll(now, tx);
        });
        rt.state.tab().pane().doc.as_ref().is_some_and(|d| d.error.is_some())
    };
    // The watches are set on another thread.
    (0..10).for_each(|_| assert!(!step()));
    std::fs::rename(&folder, dir.join("old")).unwrap();
    std::fs::rename(dir.join("empty"), &folder).unwrap();
    assert!((0..100).any(|_| step()));
}

#[test]
fn an_html_page_fills_its_pane_below_the_find_bar_and_hides_behind_a_layer() {
    let dir = fixture();
    std::fs::write(dir.join("page.html"), "<p>A page.</p>").unwrap();
    let page = crate::files::normalize(&dir.join("page.html"));
    let mut rt = runtime(vec![page]);
    rt.frame(0.0);
    rt.state.tab_mut().pane_mut().doc.as_mut().unwrap().html = true;
    let step = |rt: &mut Runtime<App>, cmd: Option<Cmd>| {
        rt.update(|s, tx| cmd.into_iter().for_each(|c| s.run(c, tx)));
        (1..60).for_each(|i| {
            rt.frame(i as f64 / 60.0);
        });
        rt.native_views().first().map(|v| v.rect)
    };
    let [x, y, w, h] = step(&mut rt, None).expect("the page is laid out");
    assert_eq!(step(&mut rt, Some(Cmd::Find)), Some([x, y + 112.0, w, h - 112.0]), "in pixels");
    rt.update(|s, _| s.close_find());
    assert_eq!(step(&mut rt, Some(Cmd::QuickOpen)), None, "behind Quick Open");
}

#[test]
fn the_keyboard_moves_through_folder_search_results() {
    let dir = fixture();
    std::fs::write(dir.join("notes.md"), "One needle.\n\nTwo needles.\n\nThree needles.\n")
        .unwrap();
    let mut rt = runtime(Vec::new());
    rt.update(|s, tx| {
        s.set_folder(&dir);
        s.run(Cmd::FindInFolder, tx);
        s.folder_search.query.replace_text("needle");
    });
    finish_search(&mut rt);
    let notes = crate::files::normalize(&dir.join("notes.md"));
    let key = |key, cmd| rune::KeyEvent { key, mods: rune::Mods { cmd, ..rune::Mods::default() } };
    for k in [rune::Key::Down, rune::Key::Down, rune::Key::Down, rune::Key::Down, rune::Key::Up] {
        rt.key(key(k, false));
        rt.frame(10.0);
    }
    assert_eq!(rt.state.folder_search.selected, Some((notes.clone(), 1)), "stops at the last");
    rt.key(key(rune::Key::Enter, false));
    rt.frame(10.0);
    assert_eq!(current(&rt), Some(notes.clone()));
    assert_eq!(rt.state.find.as_ref().unwrap().current, Some(1));

    rt.update(|s, _| s.folder_search.query.focused = true);
    rt.frame(10.0 + 1.0 / 60.0);
    rt.key(key(rune::Key::Up, false));
    rt.key(key(rune::Key::Enter, true));
    rt.frame(10.0 + 2.0 / 60.0);
    assert_eq!(rt.state.tabs.len(), 2, "⌘Return opens a new tab");
    assert_eq!(rt.state.find.as_ref().unwrap().current, Some(0));
}

#[test]
fn editing_a_document_searches_the_folder_again() {
    let dir = fixture();
    let notes = crate::files::normalize(&dir.join("notes.md"));
    std::fs::write(&notes, "One needle.\n").unwrap();
    let mut rt = runtime(Vec::new());
    rt.update(|s, tx| {
        s.set_folder(&dir);
        s.run(Cmd::FindInFolder, tx);
        s.folder_search.query.replace_text("needle");
    });
    finish_search(&mut rt);
    assert_eq!(rt.state.folder_search.results.as_ref().unwrap().total, 1);
    // Saved again: the folder lists the same documents.
    std::fs::write(&notes, "One needle.\n\nTwo needles.\n").unwrap();
    rt.update(|s, tx| {
        s.handle_changes(std::slice::from_ref(&notes), tx);
    });
    finish_search(&mut rt);
    assert_eq!(rt.state.folder_search.results.as_ref().unwrap().total, 2);
}

#[test]
fn everything_is_looked_at_again_when_the_watcher_missed_changes() {
    let dir = fixture();
    let mut rt = runtime(Vec::new());
    rt.update(|s, _| s.set_folder(&dir));
    rt.frame(1.0 / 60.0);
    rt.update(|s, tx| {
        s.run(Cmd::NewTab, tx);
        s.select_tab(0, tx);
    });
    let blocks = |rt: &Runtime<App>| rt.state.tab().pane().doc.as_ref().unwrap().doc.blocks.len();
    let before = blocks(&rt);
    let readme = std::fs::File::create(dir.join("README.md")).unwrap();
    std::io::Write::write_all(&mut &readme, b"# Readme\n").unwrap();
    // Not the time it was first written, however quick this was.
    readme.set_modified(std::time::SystemTime::UNIX_EPOCH).unwrap();
    std::fs::write(dir.join("late.md"), "").unwrap();
    let scans = crate::files::scans_in(&dir);
    rt.state.watcher.missed = true;
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    finish_scan(&mut rt);
    assert_eq!(crate::files::scans_in(&dir) - scans, 1, "once for both tabs");
    let late = crate::files::normalize(&dir.join("late.md"));
    assert!(rt.state.tab().scan.as_ref().unwrap().lists_document(&late));
    assert!(blocks(&rt) < before);
}

/// Watches are asked for after the folder is read, so what goes in between has to be noticed too.
#[cfg(target_os = "linux")]
#[test]
fn what_comes_and_goes_before_a_folder_is_watched_is_seen() {
    let dir = fixture();
    std::fs::write(dir.join("guide/gone.md"), "").unwrap();
    let mut rt = runtime(Vec::new());
    rt.state.watcher.setup(std::sync::Arc::new(|| {}));
    rt.update(|s, _| s.set_folder(&dir));
    std::fs::remove_file(dir.join("guide/gone.md")).unwrap();
    std::fs::write(dir.join("guide/late.md"), "").unwrap();
    let began = std::time::Instant::now();
    loop {
        std::thread::sleep(std::time::Duration::from_millis(5));
        rt.frame(1.0 / 60.0);
        let scan = rt.state.tab().scan.as_ref().unwrap();
        let lists = |name| scan.lists_document(&crate::files::normalize(&dir).join(name));
        if lists("guide/late.md") && !lists("guide/gone.md") {
            break;
        }
        assert!(began.elapsed().as_secs() < 20, "the list never followed");
    }
}

/// Moved away whole, with another put in its place before anything looked: nothing names what the
/// old one had.
#[cfg(target_os = "linux")]
#[test]
fn a_folder_swapped_for_one_with_fewer_documents_loses_them() {
    let dir = TempDir::new("rune-swap");
    let (open, fresh) = (dir.join("open"), dir.join("fresh"));
    std::fs::create_dir_all(open.join("sub")).unwrap();
    std::fs::create_dir_all(fresh.join("sub")).unwrap();
    std::fs::write(open.join("sub/old.md"), "# Old\n").unwrap();
    // In both, so that a late word of the probe below changes nothing.
    std::fs::write(fresh.join("sub/probe.md"), "").unwrap();
    let mut rt = runtime(Vec::new());
    rt.state.watcher.setup(std::sync::Arc::new(|| {}));
    rt.update(|s, _| s.set_folder(&open));
    let mut until = |what: &str, done: &mut dyn FnMut(&crate::files::Scan) -> bool| {
        let began = std::time::Instant::now();
        while !done(rt.state.tab().scan.as_ref().unwrap()) {
            assert!(began.elapsed().as_secs() < 20, "never happened: {what}");
            std::thread::sleep(std::time::Duration::from_millis(5));
            rt.frame(1.0 / 60.0);
        }
    };
    let listed = |scan: &crate::files::Scan, name: &str| {
        scan.lists_document(&crate::files::normalize(&open).join("sub").join(name))
    };
    // Made again until it's listed: by then its folder is watched.
    until("a watch", &mut |scan| {
        let probe = open.join("sub/probe.md");
        let _ = std::fs::remove_file(&probe);
        std::fs::write(&probe, "").unwrap();
        listed(scan, "probe.md")
    });
    std::fs::rename(&open, dir.join("away")).unwrap();
    std::fs::rename(&fresh, &open).unwrap();
    until("gone from the list", &mut |scan| !listed(scan, "old.md"));
}

/// The watcher names a deleted file as the folder was opened, which can't be resolved any more:
/// through a link, or on Windows always.
#[test]
fn a_deleted_file_leaves_the_folder() {
    let dir = fixture();
    let folder = dir.join("guide");
    #[cfg(unix)]
    let folder = {
        std::os::unix::fs::symlink(&folder, dir.join("link")).unwrap();
        dir.join("link")
    };
    let gone = folder.join("gone.md");
    std::fs::write(&gone, "").unwrap();
    let mut rt = runtime(Vec::new());
    rt.update(|s, _| s.set_folder(&folder));
    assert!(rt.state.tab().scan.as_ref().unwrap().lists_document(&gone));
    std::fs::remove_file(&gone).unwrap();
    change(&mut rt, &gone);
    settle(&mut rt);
    assert!(!rt.state.tab().scan.as_ref().unwrap().lists_document(&gone));
}

/// `path` came, went or was written to, as the watcher tells it.
fn change(rt: &mut Runtime<App>, path: &Path) {
    rt.update(|s, tx| {
        s.handle_changes(&[path.to_path_buf()], tx);
    });
}

/// Lets a scan that a thread is at come back.
fn finish_scan(rt: &mut Runtime<App>) {
    let began = std::time::Instant::now();
    while rt.state.rescans.iter().any(|r| r.running.is_some()) {
        assert!(began.elapsed().as_secs() < 60, "the scan never came back");
        std::thread::sleep(std::time::Duration::from_millis(1));
        rt.frame(0.0);
    }
}

/// Lets what changed settle, and be scanned.
fn settle(rt: &mut Runtime<App>) {
    rt.frame(0.12);
    finish_scan(rt);
}

fn add(rt: &mut Runtime<App>, path: &Path) {
    std::fs::write(path, "# New\n").unwrap();
    change(rt, path);
}

#[test]
fn a_change_scans_each_folder_once_however_many_tabs_show_it() {
    let dir = fixture();
    let scans = || crate::files::scans_in(&dir);
    let mut rt = runtime(Vec::new());
    rt.update(|s, tx| {
        s.set_folder(&dir);
        s.run(Cmd::NewTab, tx);
        s.run(Cmd::NewTab, tx);
        s.set_folder(&dir.join("guide"));
        s.run(Cmd::NewTab, tx);
    });
    rt.frame(1.0 / 60.0);
    let lists = |rt: &Runtime<App>, path: &Path| -> Vec<bool> {
        rt.state.tabs.iter().map(|t| t.scan.as_ref().unwrap().lists_document(path)).collect()
    };
    let (top, deep) = (dir.join("new.md"), dir.join("guide/new.md"));
    let before = scans();
    add(&mut rt, &top);
    settle(&mut rt);
    assert_eq!(lists(&rt, &top), [true, true, false, false]);
    assert_eq!(scans() - before, 1);

    // In both folders, one inside the other.
    let before = scans();
    add(&mut rt, &deep);
    settle(&mut rt);
    assert_eq!(lists(&rt, &deep), [true; 4]);
    assert_eq!(scans() - before, 2);

    // Reload reads it at once, for every tab on it.
    std::fs::remove_file(&deep).unwrap();
    let before = scans();
    rt.update(|s, tx| s.run(Cmd::Reload, tx));
    assert_eq!(lists(&rt, &deep), [true, true, false, false]);
    assert_eq!(scans() - before, 1);

    // One waiting in both folders is in that, and in the look after changes the watcher missed.
    for (name, reload) in [("reload.md", true), ("missed.md", false)] {
        let before = scans();
        add(&mut rt, &dir.join("guide").join(name));
        if reload {
            rt.update(|s, tx| s.run(Cmd::Reload, tx));
        } else {
            rt.state.watcher.missed = true;
        }
        settle(&mut rt);
        settle(&mut rt);
        assert_eq!(scans() - before, 2, "each folder once: {name}");
    }
}

#[test]
fn files_that_come_together_are_scanned_together() {
    let dir = fixture();
    let scans = || crate::files::scans_in(&dir);
    let mut rt = runtime(Vec::new());
    rt.update(|s, _| s.set_folder(&dir));
    rt.frame(1.0 / 60.0);
    let listed = |rt: &Runtime<App>| rt.state.tab().scan.as_ref().unwrap().clone();
    let path = |i: usize| dir.join(format!("new-{i}.md"));
    let before = scans();
    for i in 0..20 {
        add(&mut rt, &path(i));
        rt.frame(0.01);
    }
    assert_eq!(scans(), before, "it waits for them to stop");
    assert!(rt.next_wake().unwrap().as_secs_f64() <= 0.1, "and looks without another change");
    settle(&mut rt);
    assert!((0..20).all(|i| listed(&rt).lists_document(&path(i))));
    assert_eq!(scans() - before, 1);

    // Ones that keep coming show as they do, about every second.
    let before = scans();
    for i in 20..80 {
        add(&mut rt, &path(i));
        rt.frame(0.05);
        finish_scan(&mut rt);
        assert!(i < 45 || listed(&rt).lists_document(&path(i - 24)));
    }
    settle(&mut rt);
    assert!(listed(&rt).lists_document(&path(79)));
    assert!((3..=4).contains(&(scans() - before)), "{}", scans() - before);
}

#[test]
fn a_tab_coming_forward_shows_what_changed_behind_it() {
    let dir = fixture();
    let id = |p: &str| crate::files::tree_id(&crate::files::normalize(&dir.join(p)));
    let mut rt = runtime(Vec::new());
    rt.update(|s, _| s.set_folder(&dir));
    rt.frame(1.0 / 60.0);
    rt.click(&id("guide"));
    let first = format!("t-{}", rt.state.tabs[0].id);
    rt.update(|s, tx| s.run(Cmd::NewTab, tx));
    rt.frame(1.0 / 60.0);

    add(&mut rt, &dir.join("guide/new.md"));
    settle(&mut rt);
    assert!(rt.find(&id("guide/new.md")).is_none(), "this tab's folder is closed");
    rt.click(&first);
    let model = &rt.state.tab().files().model;
    assert!(model.is_expanded(&id("guide")) && model.is_selected(&id("README.md")));
    assert!(rt.find(&id("guide/new.md")).is_some());

    // The folder goes while the tab is behind, under a filter.
    rt.update(|s, tx| {
        s.run(Cmd::NewTab, tx);
        s.files_filter.replace_text("new");
    });
    rt.frame(1.0 / 60.0);
    std::fs::remove_dir_all(dir.join("guide")).unwrap();
    change(&mut rt, &dir.join("guide"));
    add(&mut rt, &dir.join("newer.md"));
    settle(&mut rt);
    rt.click(&first);
    let model = &rt.state.tab().files().model;
    assert!(model.is_filtering() && !model.contains(&id("guide")));
    assert!(rt.find(&id("newer.md")).is_some() && rt.find(&id("README.md")).is_none());
}

#[test]
fn a_scan_that_has_no_thread_or_panics_on_it_is_done_here() {
    let dir = fixture();
    let mut rt = runtime(Vec::new());
    let woke = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let waker = woke.clone();
    rt.update(|s, _| {
        s.waker = Some(std::sync::Arc::new(move || {
            waker.store(true, std::sync::atomic::Ordering::SeqCst);
        }));
        s.set_folder(&dir);
    });
    rt.frame(1.0 / 60.0);
    std::fs::write(dir.join(".panic"), "").unwrap();
    for no_thread in [true, false] {
        crate::app::NO_THREAD.set(no_thread);
        let new = dir.join(format!("{no_thread}.md"));
        add(&mut rt, &new);
        rt.frame(0.12);
        let began = std::time::Instant::now();
        // Nothing else has the window look.
        while !(rt.next_wake().is_some_and(|w| w.is_zero())
            || woke.swap(false, std::sync::atomic::Ordering::SeqCst))
        {
            assert!(began.elapsed().as_secs() < 60, "nobody said so; no thread: {no_thread}");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        rt.frame(0.0);
        assert!(rt.state.tab().scan.as_ref().unwrap().lists_document(&new));
        assert!(rt.state.rescans.is_empty());
    }
    crate::app::NO_THREAD.set(true);
    let before = crate::files::scans_in(&dir);
    change(&mut rt, &dir.join("app.log"));
    settle(&mut rt);
    assert_eq!(crate::files::scans_in(&dir), before, "a log is looked at, not scanned for");
}

#[test]
fn a_folder_swapped_before_a_thread_looks_shows_what_is_in_it_now() {
    let dir = fixture();
    let guide = dir.join("guide");
    let open = || {
        let mut rt = runtime(Vec::new());
        rt.update(|s, _| s.set_folder(&dir));
        rt.frame(1.0 / 60.0);
        rt
    };
    // Only the folder is named, as when one's moved away and another in.
    let swap = |rt: &mut Runtime<App>, folder: &Path, name: &str| {
        if folder.exists() {
            std::fs::remove_dir_all(folder).unwrap();
            change(rt, folder);
        }
        std::fs::create_dir(folder).unwrap();
        std::fs::write(folder.join(name), "").unwrap();
        change(rt, folder);
    };
    let lists = |rt: &Runtime<App>, path: PathBuf| {
        rt.state.tab().scan.as_ref().unwrap().lists_document(&path)
    };
    let mut rt = open();
    swap(&mut rt, &guide, "other.md");
    settle(&mut rt);
    assert!(lists(&rt, guide.join("other.md")) && !lists(&rt, guide.join("intro.md")));

    // One that only the scan under way has seen, also with a document's name.
    for name in ["new", "new.md"] {
        let mut rt = open();
        let new = dir.join(name);
        swap(&mut rt, &new, "first.md");
        let (send, found) = hold_scan(&mut rt, &dir);
        swap(&mut rt, &new, "second.md");
        send.send(Some(found)).unwrap();
        rt.frame(0.0);
        assert!(lists(&rt, new.join("first.md")));
        settle(&mut rt);
        assert!(lists(&rt, new.join("second.md")) && !lists(&rt, new.join("first.md")), "{name}");
    }
}

/// Starts the scan that's due, and holds it: what it finds, and where to send that.
fn hold_scan(
    rt: &mut Runtime<App>,
    dir: &Path,
) -> (std::sync::mpsc::Sender<Option<crate::files::Scan>>, crate::files::Scan) {
    let before = crate::files::scans_in(dir);
    let (send, held) = std::sync::mpsc::channel();
    // A frame may look twice, and take what the thread found in between.
    rt.update(|s, tx| {
        s.poll(s.clock + 0.2, tx);
        assert!(s.rescans[0].running.replace(held).is_some());
    });
    let began = std::time::Instant::now();
    while crate::files::scans_in(dir) == before {
        assert!(began.elapsed().as_secs() < 60, "the scan never started");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    (send, crate::files::scan_folder(&crate::files::normalize(dir)))
}

#[test]
fn what_is_written_during_each_scan_doesnt_scan_for_ever() {
    let dir = fixture();
    let (new, log) = (dir.join("new"), dir.join("app.log"));
    let mut rt = runtime(Vec::new());
    rt.update(|s, _| s.set_folder(&dir));
    rt.frame(1.0 / 60.0);
    // Windows also names the folder when a file comes or goes in it.
    let write = |rt: &mut Runtime<App>, folder: &Path| {
        for path in [&log, &folder.join("app.log")] {
            std::fs::write(path, "more").unwrap();
            change(rt, path);
        }
        change(rt, folder);
    };
    add(&mut rt, &dir.join("first.md"));
    let (send, found) = hold_scan(&mut rt, &dir);
    write(&mut rt, &dir.join("guide"));
    let before = crate::files::scans_in(&dir);
    send.send(Some(found)).unwrap();
    rt.frame(0.0);
    settle(&mut rt);
    assert_eq!(crate::files::scans_in(&dir), before, "nothing listed came or went");
    assert!(rt.state.rescans.is_empty());

    // A new folder may have been swapped, so it's scanned for once more, and only once.
    std::fs::create_dir(&new).unwrap();
    add(&mut rt, &new.join("doc.md"));
    for _ in 0..2 {
        let (send, found) = hold_scan(&mut rt, &dir);
        write(&mut rt, &new);
        send.send(Some(found)).unwrap();
        rt.frame(0.0);
    }
    let before = crate::files::scans_in(&dir);
    settle(&mut rt);
    assert_eq!(crate::files::scans_in(&dir), before);
    assert!(rt.state.rescans.is_empty());
}

/// Every row of a Files tree, open or not.
fn rows(m: &rune_kit::TreeModel<crate::files::FileEntry>, at: Option<&str>) -> Vec<String> {
    m.children(at).flat_map(|id| [vec![id.to_owned()], rows(m, Some(id))].concat()).collect()
}

/// Tabs over shared, nested and separate folders come, go and take turns while files change, with
/// the change named or missed. The tree a tab gives is always its scan's, and once it's quiet, the
/// disk's, as when each change was scanned for at once. Some scans are held here: they come back
/// late, twice, or not at all. `MDOW_CASES=5000` for more of them.
#[test]
fn whatever_happens_each_tab_lists_what_is_on_the_disk() {
    let cases = std::env::var("MDOW_CASES").map_or(20, |n| n.parse().unwrap());
    for case in 0..cases {
        let mut seed = case + 1u64;
        let mut any = |n: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963);
            (seed >> 33) as usize % n
        };
        let dir = TempDir::new("random");
        let folders = ["a", "a/x", "b"].map(|f| crate::files::normalize(&dir.join(f)));
        for folder in &folders {
            std::fs::create_dir_all(folder).unwrap();
        }
        let mut rt = runtime(Vec::new());
        // Each thread that scans has it until it's done.
        let waker: rune::Waker = std::sync::Arc::new(|| {});
        rt.state.waker = Some(waker.clone());
        rt.update(|s, _| s.set_folder(&folders[0]));
        let mut held = Vec::new();
        for step in 0..60 {
            let place = folders[any(3)].join(["", "p", "p/q", "r.md"][any(4)]);
            let doc = place.join(["1.md", "2.md", "3.md"][any(3)]);
            let mut changed = Vec::new();
            match any(13) {
                0 => rt.update(|s, tx| s.run(Cmd::NewTab, tx)),
                1 => rt.update(|s, _| s.set_folder(&folders[any(3)])),
                2 if rt.state.tabs.len() > 1 => {
                    rt.update(|s, tx| s.close_tab(any(s.tabs.len()), tx))
                }
                3 => rt.update(|s, tx| s.run(Cmd::Reload, tx)),
                4 | 5 => rt.update(|s, tx| s.select_tab(any(s.tabs.len()), tx)),
                6 | 7 if place.is_dir() => {
                    let _ = std::fs::remove_file(&doc);
                    changed.push(doc);
                }
                8 if !folders.contains(&place) => {
                    let _ = std::fs::remove_dir_all(&place);
                    changed.push(place);
                }
                9 if place.is_dir() => {
                    std::fs::write(place.join("app.log"), "").unwrap();
                    changed.extend([place.join("app.log"), place]);
                }
                _ => {
                    // The watcher names the first folder that's new.
                    let new = place.ancestors().take_while(|p| !p.exists()).last();
                    changed.push(new.unwrap_or(&doc).to_path_buf());
                    std::fs::create_dir_all(&place).unwrap();
                    std::fs::write(&doc, "").unwrap();
                }
            }
            for path in changed {
                if any(5) == 0 {
                    rt.state.watcher.missed = true;
                } else {
                    change(&mut rt, &path);
                }
            }
            let tree = |s: &[crate::files::TreeNode]| rows(&crate::files::tree_model(s), None);
            for tab in &rt.state.tabs {
                let scan = tab.scan.as_ref().unwrap();
                assert_eq!(rows(&tab.files().model, None), tree(&scan.tree), "{case}, {step}");
                assert_eq!(scan.dirs.first(), tab.folder.as_ref(), "{case}, {step}");
            }
            rt.frame([0.0, 0.03, 0.12][any(3)]);
            for r in rt.state.rescans.iter_mut().filter(|r| r.running.is_some()) {
                if any(2) == 0 {
                    let (send, found) = std::sync::mpsc::channel();
                    held.push((send, crate::files::scan_folder(&r.folder)));
                    r.running = Some(found);
                }
            }
            let quiet = any(8) == 0;
            while !held.is_empty() && (quiet || any(3) == 0) {
                let (send, scan) = held.swap_remove(any(held.len()));
                // None of them has it panic.
                for _ in 0..any(3) {
                    let _ = send.send(Some(scan.clone()));
                }
            }
            if quiet {
                for _ in 0..3 {
                    finish_scan(&mut rt);
                    rt.frame(1.1);
                }
                assert!(rt.state.rescans.is_empty(), "{case}, {step}");
                for tab in &rt.state.tabs {
                    let disk = crate::files::scan_folder(tab.folder.as_ref().unwrap());
                    assert_eq!(rows(&tab.files().model, None), tree(&disk.tree), "{case}, {step}");
                }
                // Threads whose place was taken, or whose tab was closed, may still be scanning.
                while std::sync::Arc::strong_count(&waker) > 2 {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                // A log that's written to all the while isn't scanned for.
                let before = crate::files::scans_in(&dir);
                for _ in 0..3 {
                    change(&mut rt, &folders[any(3)].join("app.log"));
                    rt.frame([0.0, 0.12][any(2)]);
                }
                settle(&mut rt);
                settle(&mut rt);
                assert_eq!(crate::files::scans_in(&dir), before, "{case}, {step}");
            }
        }
    }
}

#[test]
fn what_changes_during_a_scan_is_scanned_once_after_it() {
    let dir = fixture();
    let mut rt = runtime(Vec::new());
    rt.update(|s, _| s.set_folder(&dir));
    rt.frame(1.0 / 60.0);
    // The first scan is held here, so it lasts as long as the test likes.
    add(&mut rt, &dir.join("first.md"));
    let (send, first) = hold_scan(&mut rt, &dir);
    let before = crate::files::scans_in(&dir);
    let path = |i: usize| dir.join(format!("new-{i}.md"));
    for i in 0..20 {
        add(&mut rt, &path(i));
        rt.frame(0.2);
    }
    assert_eq!(crate::files::scans_in(&dir), before, "one at a time");
    let listed =
        |rt: &Runtime<App>, p: &Path| rt.state.tab().scan.as_ref().unwrap().lists_document(p);
    send.send(Some(first)).unwrap();
    rt.frame(0.01);
    assert!(listed(&rt, &dir.join("first.md")) && !listed(&rt, &path(0)), "shown as it comes");
    settle(&mut rt);
    assert!((0..20).all(|i| listed(&rt, &path(i))));
    assert_eq!(crate::files::scans_in(&dir) - before, 1);
    assert!(rt.state.rescans.is_empty());
}

/// The watcher says so once every folder is watched again, and a scan under way may have read one
/// before that.
#[test]
fn changes_missed_during_a_scan_are_looked_for_after_it() {
    let dir = fixture();
    let gone = dir.join("gone.md");
    std::fs::write(&gone, "").unwrap();
    let mut rt = runtime(Vec::new());
    rt.update(|s, _| s.set_folder(&dir));
    rt.frame(1.0 / 60.0);
    let listed =
        |rt: &Runtime<App>, p: &Path| rt.state.tab().scan.as_ref().unwrap().lists_document(p);
    for found in [true, false] {
        std::fs::write(&gone, "").unwrap();
        rt.update(|s, tx| s.run(Cmd::Reload, tx));
        add(&mut rt, &dir.join(format!("{found}.md")));
        // Held here, as in the test above, with the document still in it.
        let (send, older) = hold_scan(&mut rt, &dir);
        std::fs::remove_file(&gone).unwrap();
        rt.state.watcher.missed = true;
        rt.frame(1.0 / 60.0);
        send.send(found.then_some(older)).unwrap();
        rt.frame(1.0 / 60.0);
        assert!(listed(&rt, &gone), "nothing named it");
        settle(&mut rt);
        assert!(!listed(&rt, &gone));
        assert!(rt.state.rescans.is_empty());
    }
}

#[test]
fn a_scan_older_than_a_reload_or_of_a_folder_left_is_dropped() {
    let dir = fixture();
    let new = dir.join("new.md");
    let mut rt = runtime(Vec::new());
    // Starts a scan and holds it here, with the new document in it.
    let start = |rt: &mut Runtime<App>| {
        std::fs::write(&new, "").unwrap();
        change(rt, &new);
        let (send, older) = hold_scan(rt, &dir);
        assert!(older.lists_document(&new));
        (send, older)
    };
    rt.update(|s, _| s.set_folder(&dir));
    rt.frame(1.0 / 60.0);
    let (send, older) = start(&mut rt);
    std::fs::remove_file(&new).unwrap();
    rt.update(|s, tx| s.run(Cmd::Reload, tx));
    // Nobody may be waiting for it any more.
    let _ = send.send(Some(older));
    rt.frame(1.0);
    assert!(!rt.state.tab().scan.as_ref().unwrap().lists_document(&new));

    let (send, older) = start(&mut rt);
    let guide = crate::files::normalize(&dir.join("guide"));
    rt.update(|s, _| s.set_folder(&guide));
    let _ = send.send(Some(older));
    rt.frame(1.0);
    assert_eq!(rt.state.tab().scan.as_ref().unwrap().dirs, [guide]);
    assert!(rt.state.rescans.is_empty());
}

#[test]
fn a_folder_opened_again_is_the_same_in_every_tab() {
    let dir = fixture();
    let mut rt = runtime(Vec::new());
    let new = dir.join("new.md");
    rt.update(|s, tx| {
        s.set_folder(&dir);
        s.run(Cmd::NewTab, tx);
        std::fs::write(&new, "").unwrap();
        s.set_folder(&dir);
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.tabs.iter().all(|t| t.scan.as_ref().unwrap().lists_document(&new)));
}

#[test]
fn a_folder_opened_again_is_searched_again() {
    let dir = fixture();
    let total = |rt: &Runtime<App>| rt.state.folder_search.results.as_ref().unwrap().total;
    let mut rt = runtime(Vec::new());
    rt.update(|s, tx| {
        s.set_folder(&dir);
        s.run(Cmd::FindInFolder, tx);
        s.folder_search.query.replace_text("needle");
    });
    finish_search(&mut rt);
    assert_eq!(total(&rt), 0);
    // What's new is still waiting as the folder is opened, then being scanned.
    for (n, scanning) in [(1, false), (2, true)] {
        let new = dir.join(format!("new-{n}.md"));
        std::fs::write(&new, "A needle.\n").unwrap();
        change(&mut rt, &new);
        let _held = scanning.then(|| hold_scan(&mut rt, &dir));
        assert_eq!(rt.state.rescans[0].running.is_some(), scanning);
        rt.update(|s, tx| {
            s.set_folder(&dir);
            s.run(Cmd::FindInFolder, tx);
        });
        finish_search(&mut rt);
        assert_eq!(total(&rt), n);
    }
}

#[test]
fn folder_search_opens_no_match_of_a_query_it_has_replaced() {
    let dir = fixture();
    std::fs::write(dir.join("notes.md"), "A needle.\n").unwrap();
    let mut rt = runtime(Vec::new());
    rt.update(|s, tx| {
        s.set_folder(&dir);
        s.run(Cmd::FindInFolder, tx);
        s.folder_search.query.replace_text("needle");
    });
    finish_search(&mut rt);
    let readme = current(&rt);
    let notes = crate::files::normalize(&dir.join("notes.md"));
    let enter = rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods::default() };

    // Return as the query changes, and a click while the new search runs.
    rt.update(|s, _| s.folder_search.query.replace_text("thing"));
    rt.key(enter.clone());
    rt.frame(1.0 / 60.0);
    assert!(rt.state.folder_search.running);
    rt.click(&format!("search-hit-{}-0", notes.display()));
    assert_eq!(current(&rt), readme, "needle's matches don't open while thing is searched");

    finish_search(&mut rt);
    rt.click("search-field");
    rt.key(enter);
    rt.frame(1.0 / 60.0);
    let f = rt.state.find.as_ref().expect("thing's first match opened");
    assert_eq!((f.query.text.as_str(), f.matches.len()), ("thing", 2));
}

#[test]
fn a_hidden_folder_search_waits_until_its_shown() {
    use crate::prefs::SidebarMode;
    let dir = fixture();
    let notes = crate::files::normalize(&dir.join("notes.md"));
    std::fs::write(&notes, "One needle.\n").unwrap();
    let mut rt = runtime(Vec::new());
    rt.update(|s, tx| {
        s.set_folder(&dir);
        s.run(Cmd::FindInFolder, tx);
        s.folder_search.query.replace_text("needle");
    });
    finish_search(&mut rt);
    for hide in [Cmd::Sidebar(SidebarMode::Outline), Cmd::ToggleSidebar] {
        let before = rt.state.folder_search.results.as_ref().unwrap().total;
        let more = std::fs::read_to_string(&notes).unwrap() + "\nAnother needle.\n";
        rt.update(|s, tx| s.run(hide, tx));
        std::fs::write(&notes, more).unwrap();
        rt.update(|s, tx| {
            s.handle_changes(std::slice::from_ref(&notes), tx);
        });
        rt.frame(1.0 / 60.0);
        assert!(!rt.state.folder_search.running, "nobody would see it");
        rt.update(|s, tx| s.run(Cmd::FindInFolder, tx));
        rt.frame(1.0 / 60.0);
        assert!(rt.state.folder_search.running, "before the first frame that shows it");
        finish_search(&mut rt);
        assert_eq!(rt.state.folder_search.results.as_ref().unwrap().total, before + 1);
    }
    for cmd in [Cmd::ToggleSidebar, Cmd::FindInFolder] {
        rt.update(|s, tx| s.run(cmd, tx));
        rt.frame(1.0 / 60.0);
    }
    assert!(!rt.state.folder_search.running, "nothing changed while it was hidden");
}

/// The companion takes the sidebar's room in a narrow window, and the theme picker its place.
#[test]
fn a_folder_search_waits_while_something_has_the_sidebars_place() {
    let dir = fixture();
    let notes = crate::files::normalize(&dir.join("notes.md"));
    let mut text = "One needle.\n".to_string();
    std::fs::write(&notes, &text).unwrap();
    let mut rt = runtime(Vec::new());
    rt.update(|s, tx| {
        s.set_folder(&dir);
        s.run(Cmd::FindInFolder, tx);
        s.folder_search.query.replace_text("needle");
        s.companion.open = true;
    });
    finish_search(&mut rt);
    type Step = fn(&mut Runtime<App>);
    let narrow: Step = |rt| rt.set_viewport((640.0, 800.0), 2.0);
    let wide: Step = |rt| rt.set_viewport((1100.0, 800.0), 2.0);
    let themes: Step = |rt| rt.update(|s, tx| s.run(Cmd::Themes, tx));
    let ways = [[narrow, wide], [themes, themes]];
    for (i, [hide, show]) in ways.into_iter().enumerate() {
        hide(&mut rt);
        rt.frame(1.0 / 60.0);
        text.push_str("\nAnother needle.\n");
        std::fs::write(&notes, &text).unwrap();
        rt.update(|s, tx| {
            s.handle_changes(std::slice::from_ref(&notes), tx);
        });
        rt.frame(1.0 / 60.0);
        assert!(!rt.state.folder_search.running, "nobody would see it");
        show(&mut rt);
        rt.frame(1.0 / 60.0);
        if !rt.state.folder_search.running {
            // The app draws no other frame unless this one asked for it.
            assert_eq!(rt.next_wake(), Some(std::time::Duration::ZERO), "it's back, and rests");
            rt.frame(1.0 / 60.0);
        }
        assert!(rt.state.folder_search.running, "it's back, and nothing was searched");
        finish_search(&mut rt);
        assert_eq!(rt.state.folder_search.results.as_ref().unwrap().total, i + 2);
    }
}

#[test]
fn the_files_tree_opens_documents_and_keeps_the_current_one_selected() {
    let dir = fixture();
    let mut rt = runtime(Vec::new());
    rt.update(|s, _| s.set_folder(&dir));
    rt.frame(1.0 / 60.0);
    let id = |p: PathBuf| crate::files::tree_id(&crate::files::normalize(&p));
    let (readme, guide, intro) =
        (id(dir.join("README.md")), id(dir.join("guide")), id(dir.join("guide/intro.md")));
    let selected = |rt: &Runtime<App>, id: &str| rt.state.tab().files().model.is_selected(id);
    assert!(selected(&rt, &readme));

    rt.click(&guide);
    assert!(rt.state.tab().files().model.is_expanded(&guide));
    assert!(selected(&rt, &readme), "opening a folder leaves the document selected");
    std::fs::write(dir.join("guide/new.md"), "# New\n").unwrap();
    rt.update(|s, tx| s.run(Cmd::Reload, tx));
    assert!(rt.state.tab().files().model.is_expanded(&guide), "a rescan keeps open folders");
    assert!(rt.state.tab().files().model.contains(&id(dir.join("guide/new.md"))));

    rt.click(&intro);
    assert_eq!(current(&rt), Some(crate::files::normalize(&dir.join("guide/intro.md"))));
    assert!(selected(&rt, &intro));

    // The keyboard moves through the tree, and Return opens.
    rt.click(&guide);
    rt.click(&guide);
    let key = |key| rune::KeyEvent { key, mods: rune::Mods::default() };
    rt.key(key(rune::Key::Down));
    rt.key(key(rune::Key::Down));
    rt.frame(1.0 / 60.0);
    assert!(selected(&rt, &readme));
    assert_eq!(current(&rt), Some(crate::files::normalize(&dir.join("guide/intro.md"))));
    rt.key(key(rune::Key::Enter));
    rt.frame(1.0 / 60.0);
    assert_eq!(current(&rt), Some(crate::files::normalize(&dir.join("README.md"))));

    let (x, y) = rt.find(&intro).unwrap();
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    rt.frame(1.0 / 60.0);
    assert!(rt.popup_menu().is_some());
    rt.resolve_popup(Some("tab")).unwrap();
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.tabs.len(), 2);
    assert_eq!(current(&rt), Some(crate::files::normalize(&dir.join("guide/intro.md"))));
}

#[test]
fn a_tab_coming_forward_shows_the_files_filter() {
    let dir = fixture();
    let mut rt = runtime(Vec::new());
    rt.update(|s, tx| {
        s.set_folder(&dir);
        s.run(Cmd::NewTab, tx);
    });
    rt.frame(1.0 / 60.0);
    let shown = |rt: &Runtime<App>| rt.state.tab().files().model.visible_len();
    assert_eq!(shown(&rt), 2, "guide and README.md");
    rt.update(|s, _| s.files_filter.replace_text("intro"));
    rt.frame(2.0 / 60.0);
    assert_eq!(shown(&rt), 2, "guide and intro.md");
    rt.click(&format!("t-{}", rt.state.tabs[0].id));
    assert_eq!(rt.state.active, 0);
    assert!(rt.state.tab().files().model.is_filtering(), "the first tab's tree is filtered too");
    let readme = crate::files::tree_id(&crate::files::normalize(&dir.join("README.md")));
    assert_eq!(rt.state.tab().files().model.visible_row(&readme), None);
}

#[test]
fn documents_open_in_the_pane_in_front_or_with_cmd_in_a_new_tab() {
    let dir = fixture();
    let mut rt = runtime(Vec::new());
    rt.update(|s, _| s.set_folder(&dir));
    rt.update(|s, tx| s.run(Cmd::ToggleSplit, tx));
    rt.frame(1.0 / 60.0);
    let (readme, intro) = (dir.join("README.md"), dir.join("guide/intro.md"));
    let (readme, intro) = (crate::files::normalize(&readme), crate::files::normalize(&intro));
    let id = |p: &Path| crate::files::tree_id(&crate::files::normalize(p));
    let panes = |rt: &Runtime<App>| -> Vec<Option<PathBuf>> {
        rt.state.tab().panes.iter().map(|p| p.path().map(Path::to_path_buf)).collect()
    };
    let hold_cmd = |rt: &mut Runtime<App>, cmd: bool| {
        let mods = rune::Mods { cmd, ..rune::Mods::default() };
        rt.physical_input(rune::PhysicalInput::Modifiers(mods));
    };

    // A click opens in the pane with the keyboard, the split's second, which can go back.
    rt.click(&id(&dir.join("guide")));
    rt.click(&id(&intro));
    assert_eq!(panes(&rt), [Some(readme.clone()), Some(intro.clone())]);
    assert_eq!(rt.state.tab().pane().back.len(), 1);
    assert_eq!((rt.state.tabs.len(), rt.state.window_title()), (1, "intro.md".into()));

    // With ⌘, a new tab; an empty tab in front is used instead.
    hold_cmd(&mut rt, true);
    rt.click(&id(&readme));
    hold_cmd(&mut rt, false);
    assert_eq!((rt.state.tabs.len(), rt.state.active), (2, 1));
    assert_eq!(panes(&rt), [Some(readme.clone())]);
    assert!(rt.state.tab().pane().back.is_empty());
    rt.update(|s, tx| s.run(Cmd::NewTab, tx));
    rt.frame(1.0 / 60.0);
    hold_cmd(&mut rt, true);
    rt.click(&id(&readme));
    hold_cmd(&mut rt, false);
    assert_eq!((rt.state.tabs.len(), panes(&rt)), (3, vec![Some(readme.clone())]));

    // Quick Open: Return opens here, ⌘Return in a new tab.
    let quick_open = |rt: &mut Runtime<App>, query: &str, cmd: bool| {
        // The modifier keys are down before the key, as a keyboard sends them.
        rt.update(|s, tx| {
            s.run(Cmd::QuickOpen, tx);
            s.quick_open.as_mut().unwrap().query.replace_text(query);
        });
        rt.frame(1.0 / 60.0);
        let mods = rune::Mods { cmd, ..rune::Mods::default() };
        rt.physical_input(rune::PhysicalInput::Modifiers(mods));
        rt.key(rune::KeyEvent { key: rune::Key::Enter, mods });
        rt.physical_input(rune::PhysicalInput::Modifiers(rune::Mods::default()));
        rt.frame(1.0 / 60.0);
    };
    quick_open(&mut rt, "intro", false);
    assert_eq!((rt.state.tabs.len(), panes(&rt)), (3, vec![Some(intro.clone())]));
    assert_eq!(rt.state.tab().pane().back.len(), 1);
    quick_open(&mut rt, "readme", true);
    assert_eq!((rt.state.tabs.len(), panes(&rt)), (4, vec![Some(readme.clone())]));
    assert_eq!(rt.state.window_title(), "README.md");
}

#[test]
fn the_sidebar_tabs_and_outline_take_the_keyboard() {
    use crate::prefs::{self, SidebarMode};
    let dir = fixture();
    let mut rt = runtime(vec![dir.join("README.md")]);
    rt.update(|s, _| {
        s.prefs = prefs::update(|p| {
            p.sidebar_open = true;
            p.sidebar_mode = SidebarMode::Outline;
        })
    });
    rt.frame(1.0 / 60.0);
    let key = |key| rune::KeyEvent { key, mods: rune::Mods::default() };
    let focused = |rt: &mut Runtime<App>| {
        let mut out = None;
        rt.update(|_, tx| out = tx.focused().map(str::to_owned));
        out
    };

    rt.update(|_, tx| tx.focus("outline-0", true));
    rt.key(key(rune::Key::Down));
    rt.frame(1.0 / 60.0);
    assert_eq!(focused(&mut rt).as_deref(), Some("outline-1"));

    rt.update(|_, tx| tx.focus("sidebar-outline", true));
    rt.key(key(rune::Key::Right));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.prefs.sidebar_mode, SidebarMode::Files);
    assert_eq!(focused(&mut rt).as_deref(), Some("sidebar-files"));
}

#[test]
fn launching_with_a_folder_and_its_readme_opens_it_once() {
    let dir = fixture();
    let rt = runtime(vec![dir.to_path_buf(), dir.join("README.md")]);
    assert_eq!(rt.state.tabs.len(), 1);
    assert_eq!(current(&rt), Some(crate::files::normalize(&dir.join("README.md"))));
    let rt =
        runtime(vec![dir.join("README.md"), dir.join("guide/intro.md"), dir.join("README.md")]);
    assert_eq!(rt.state.tabs.len(), 2);
    assert_eq!(rt.state.active, 0, "the document named again is brought forward");
}

#[test]
fn a_document_that_goes_away_shows_why() {
    use crate::files::ErrorKind;
    let dir = fixture();
    let path = dir.join("README.md");
    let mut rt = runtime(vec![path.clone()]);
    let error = |rt: &mut Runtime<App>| {
        rt.update(|s, tx| s.run(Cmd::Reload, tx));
        rt.frame(1.0 / 60.0);
        rt.state.tab().pane().doc.as_ref().and_then(|d| d.error)
    };
    std::fs::remove_file(&path).unwrap();
    assert_eq!(error(&mut rt), Some(ErrorKind::NotFound));
    std::fs::create_dir(&path).unwrap();
    assert_eq!(error(&mut rt), Some(ErrorKind::ReadError), "a folder where the file was");
    std::fs::remove_dir(&path).unwrap();
    std::fs::write(&path, "# Back\n").unwrap();
    assert_eq!(error(&mut rt), None);
    assert_eq!(rt.state.window_title(), "README.md");
}

#[test]
fn opened_details_stay_open_while_the_document_has_as_many() {
    use crate::app::LoadedDoc;
    let dir = fixture();
    let path = dir.join("details.md");
    let two =
        "<details><summary>A</summary>a</details>\n\n<details><summary>B</summary>b</details>\n";
    std::fs::write(&path, two).unwrap();
    let mut doc = LoadedDoc::load(&path, 0);
    doc.toggled.insert(2);
    std::fs::write(&path, two.replace("b<", "bee<")).unwrap();
    let doc = LoadedDoc::load(&path, 1).keeping(Some(doc));
    assert_eq!(doc.toggled, [2].into(), "an edit inside one keeps it open");
    std::fs::write(&path, format!("<details><summary>New</summary>n</details>\n\n{two}")).unwrap();
    let doc = LoadedDoc::load(&path, 2).keeping(Some(doc));
    assert!(doc.toggled.is_empty(), "with one more, the second is a different one");
}

#[test]
fn quick_open_ranks_headings_files_and_commands() {
    let dir = fixture();
    let mut rt = runtime(vec![dir.join("README.md")]);
    rt.update(|s, _| s.set_folder(&dir));
    let titles = |s: &App, q: &str| -> Vec<String> {
        crate::quick_open::items(s, q).into_iter().map(|i| i.title).collect()
    };
    let all = titles(&rt.state, "");
    assert_eq!(all[..4], ["Readme", "Usage", "intro.md", "README.md"], "outline, then files");
    assert_eq!(titles(&rt.state, "intro")[0], "intro.md");
    assert_eq!(titles(&rt.state, "zoom in")[0], "Zoom In");
    let first = crate::quick_open::items(&rt.state, "intro").into_iter().next().unwrap();
    assert!(
        matches!(first.action, crate::quick_open::Action::File(p) if p.ends_with("guide/intro.md"))
    );
}

fn selection(rt: &mut Runtime<App>) -> String {
    let mut text = String::new();
    rt.update(|_, tx| text = tx.text_selection().map(|t| t.text().to_string()).unwrap_or_default());
    text
}

#[test]
fn a_selection_inside_one_block_copies_only_itself() {
    let dir = fixture();
    std::fs::write(dir.join("list.md"), "- Alpha\n- Bravo\n- Delta\n").unwrap();
    let mut rt = runtime(vec![dir.join("list.md")]);
    rt.frame(1.0 / 60.0);
    let all = rt.elements();
    let [x, y, w, h] = all.iter().find(|e| e.text.as_deref() == Some("Delta")).unwrap().rect;
    rt.pointer_down(x - 1.0, y + h / 2.0);
    rt.pointer_move(x + w + 20.0, y + h / 2.0);
    rt.pointer_up(x + w + 20.0, y + h / 2.0);
    rt.frame(2.0 / 60.0);
    assert_eq!(selection(&mut rt), "Delta");
}

#[test]
fn select_all_copies_every_row_when_the_last_block_has_no_text() {
    let dir = fixture();
    let long: String = (0..11_000).map(|i| format!("Paragraph {i}.\n\n")).collect();
    std::fs::write(dir.join("ruled.md"), long + "---\n").unwrap();
    let mut rt = runtime(vec![dir.join("ruled.md")]);
    rt.frame(1.0 / 60.0);
    assert!(rt.update_if(|s, tx| s.select_all(tx)));
    rt.frame(2.0 / 60.0);
    let text = selection(&mut rt);
    assert_eq!(text.matches("Paragraph").count(), 11_000);
}

#[test]
fn try_again_reloads_the_pane_it_is_in() {
    let dir = fixture();
    let (gone, other) = (dir.join("README.md"), dir.join("guide/intro.md"));
    let mut rt = runtime_keyed("try-again", vec![gone.clone()]);
    rt.update(|s, tx| s.run(Cmd::ToggleSplit, tx));
    rt.frame(1.0 / 60.0);
    rt.update(|s, tx| s.open_in_front(&other, false, tx));
    let focused = rt.state.tab().pane().id;
    let left = rt.state.tab().panes.iter().find(|p| p.id != focused).unwrap().id;
    let text = std::fs::read_to_string(&gone).unwrap();
    std::fs::remove_file(&gone).unwrap();
    rt.update(|s, tx| s.run(Cmd::ReloadPane(left), tx));
    rt.frame(2.0 / 60.0);
    let error = |rt: &Runtime<App>| rt.state.pane(left).unwrap().doc.as_ref().unwrap().error;
    assert!(error(&rt).is_some());
    std::fs::write(&gone, text).unwrap();
    rt.click("error-retry");
    rt.frame(3.0 / 60.0);
    rt.frame(4.0 / 60.0);
    assert_eq!(error(&rt), None);
    assert_eq!(rt.state.tab().pane().id, focused, "the keyboard stays where it was");
}

#[test]
fn find_next_after_a_folder_result_goes_to_the_one_after() {
    let dir = fixture();
    std::fs::write(dir.join("two.md"), "The needle.\n\nAnother needle.\n").unwrap();
    let mut rt = runtime(vec![dir.join("README.md")]);
    rt.poll = Some(|s, now, tx| s.poll(now, tx));
    rt.update(|s, tx| {
        s.run(Cmd::Find, tx);
        s.close_find();
        s.set_folder(&dir);
        s.run(Cmd::FindInFolder, tx);
        s.folder_search.query.replace_text("needle");
    });
    finish_search(&mut rt);
    let path = crate::files::normalize(&dir.join("two.md"));
    rt.update(|s, tx| crate::folder_search::open_hit(s, &path, 0, false, tx));
    rt.frame(10.0);
    rt.update(|s, tx| s.run(Cmd::FindNext, tx));
    assert_eq!(rt.state.find.as_ref().unwrap().current, Some(1));
}

#[test]
fn select_all_copies_rows_that_were_never_on_screen() {
    let dir = fixture();
    let long: String = (0..400).map(|i| format!("Paragraph {i}.\n\n")).collect();
    std::fs::write(dir.join("long.md"), long).unwrap();
    let mut rt = runtime(vec![dir.join("long.md")]);
    rt.frame(1.0 / 60.0);
    assert!(rt.update_if(|s, tx| s.select_all(tx)));
    rt.frame(1.0 / 60.0);
    let mut text = String::new();
    rt.update(|_, tx| text = tx.text_selection().unwrap().text().into());
    assert!(text.starts_with("Paragraph 0."));
    assert!(text.ends_with("Paragraph 399."), "the whole document, not only mounted rows");
}

#[test]
fn a_drag_keeps_the_rows_it_scrolls_past() {
    let dir = fixture();
    let long: String = (0..400).map(|i| format!("Paragraph {i}.\n\n")).collect();
    std::fs::write(dir.join("long.md"), long).unwrap();
    let mut rt = runtime(vec![dir.join("long.md")]);
    rt.frame(1.0 / 60.0);
    let (x, y) = rt.find(&crate::reader::row_key(rt.state.tab().pane().id, 1)).unwrap();
    rt.pointer_down(x, y);
    for _ in 0..40 {
        rt.pointer_move(x, y + 200.0);
        rt.wheel(x, y + 200.0, -200.0);
        rt.frame(1.0 / 60.0);
    }
    rt.pointer_move(x, y + 210.0);
    rt.pointer_up(x, y + 210.0);
    let text = rt.selected_text().unwrap();
    assert!(text.contains("Paragraph 5.") && text.contains("Paragraph 100."), "{text}");
}

#[test]
fn diagrams_draw_and_keep_their_labels_out_of_a_selection() {
    let dir = fixture();
    let doc = "Before.\n\n```mermaid\nflowchart LR\n  A[Alpha] --> B[Beta]\n```\n\n```mermaid\nkanban\n  todo[Gamma]\n```\n\nAfter.\n";
    std::fs::write(dir.join("diagram.md"), doc).unwrap();
    let mut rt = runtime(vec![dir.join("diagram.md")]);
    rt.frame(1.0 / 60.0);
    let keys: Vec<String> = rt.elements().into_iter().filter_map(|e| e.key).collect();
    assert_eq!(keys.iter().filter(|k| *k == "diagram").count(), 1, "the flowchart draws");
    let pane = rt.state.tab().pane().id;
    rt.update(|_, tx| tx.select_all_text(crate::reader::rows_key(pane)));
    rt.frame(2.0 / 60.0);
    let selected = rt.selected_text().unwrap_or_default();
    assert!(selected.contains("Before.") && selected.contains("After."), "{selected:?}");
    assert!(!selected.contains("Alpha"), "a drawn diagram's labels aren't text: {selected:?}");
    assert!(selected.contains("todo[Gamma]"), "an unknown type shows its source: {selected:?}");
}

#[test]
fn every_picture_and_formula_drawn_is_requested() {
    let dir = fixture();
    let doc = concat!(
        "# Heading $e^x$ ![icon](h.png)\n\n#### Small $h_4$\n\n",
        "Badges: [![b](b.png)](https://x.dev) and ![c](c.png).\n\n",
        "> ![quoted](q.png)\n>\n> Quoted $q^2$.\n>\n> $$\nq\n$$\n\n",
        "> [!NOTE]\n> ![alert](a.png)\n>\n> $n_1$\n\n",
        "<details open>\n<summary>Open</summary>\n\n$$\n\\int_0^1 x\\,dx\n$$\n\n![in](d.png)\n\n</details>\n\n",
        "| $c$ | b ![t](t.png) |\n|---|---|\n| $e^x$ | [**$l$**](https://x.dev) |\n\n",
        "- ![item](i.png)\n- item $\\sqrt{2}$\n  > ![deep](deep.png)\n\n",
        "Term $t$\n: ![def](def.png)\n\n: $$\nd\n$$\n\n",
        "Footnote[^1].\n\n[^1]: Note $f(x)$ ![fn](f.png).\n\n    ![note](n.png)\n\n    $$\n    \\sum_i i\n    $$\n",
    );
    std::fs::write(dir.join("media.md"), doc).unwrap();
    let env = Env { system_dark: false, scale: 1.0 };
    let app = App::new("test".into(), vec![dir.join("media.md")]);
    let mut rt = Runtime::new(app, crate::ui::view, (1100.0, 4000.0), env);
    rt.poll = Some(|s, now, tx| s.poll(now, tx));
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    let missed = rt.state.media.missed.take();
    assert!(missed.is_empty(), "drawn but never requested: {missed:?}");

    // With nothing loaded, what the reader looks for is exactly what was requested.
    rt.update(|s, _| {
        s.media = crate::media::Media::default();
    });
    rt.frame(2.0 / 60.0);
    let drawn: HashSet<String> = rt.state.media.missed.take().into_iter().collect();
    let p = rt.state.palette().id;
    let doc = rt.state.tab().pane().doc.as_ref().unwrap();
    let mut wanted = Vec::new();
    for b in &doc.doc.blocks {
        crate::reader::blocks::wanted(b, &rt.state.read_style(), &mut wanted);
    }
    let count = |f: fn(&Wanted) -> bool| wanted.iter().filter(|w| f(w)).count();
    let counts = (
        count(|w| matches!(w, Wanted::Image(_))),
        count(|w| matches!(w, Wanted::Math(..))),
        count(|w| matches!(w, Wanted::InlineMath(..))),
    );
    assert_eq!(counts, (12, 4, 10), "{wanted:?}");
    assert_eq!(drawn, wanted.iter().map(|w| w.key(p)).collect());
}

#[test]
fn pictures_and_formulas_in_a_line_stand_in_it_follow_links_and_copy_as_text() {
    let dir = fixture();
    let badge = "<svg xmlns='http://www.w3.org/2000/svg' width='90' height='20'><rect width='90' height='20' fill='teal'/></svg>";
    std::fs::write(dir.join("badge.svg"), badge).unwrap();
    std::fs::write(
        dir.join("line.md"),
        "[![CI](badge.svg)](guide/intro.md) is green and $x^2$ is typeset.\n",
    )
    .unwrap();
    let mut rt = runtime(vec![dir.join("line.md")]);
    rt.update(|s, _| s.media.setup(std::sync::Arc::new(|| {})));
    let began = std::time::Instant::now();
    while rt.state.media.loading() {
        assert!(began.elapsed().as_secs() < 10, "the picture and formula load");
        std::thread::sleep(std::time::Duration::from_millis(10));
        rt.update(|s, _| {
            s.media.poll();
        });
    }
    rt.frame(1.0 / 60.0);

    let pane = rt.state.tab().pane().id;
    rt.update(|_, tx| tx.select_all_text(crate::reader::rows_key(pane)));
    rt.frame(2.0 / 60.0);
    let selected = rt.selected_text().unwrap_or_default();
    assert!(selected.contains("CI is green and x² is typeset."), "{selected:?}");

    // The badge is wider than its alt text: a click past the text but on the badge follows it.
    let line = rt
        .elements()
        .into_iter()
        .find(|e| e.text.as_deref().is_some_and(|t| t.starts_with("CI is green")))
        .expect("the line draws");
    let [x, y, _, h] = line.rect;
    rt.pointer_move(x + 70.0, y + h / 2.0);
    rt.pointer_down(x + 70.0, y + h / 2.0);
    rt.pointer_up(x + 70.0, y + h / 2.0);
    rt.frame(3.0 / 60.0);
    assert_eq!(current(&rt), Some(crate::files::normalize(&dir.join("guide/intro.md"))));
}

/// A runtime showing `doc` from a folder with three pictures, `a.svg` and `b.svg` loaded and
/// `c.svg` not yet, and the folder.
fn with_pictures(doc: &str) -> (TempDir, Runtime<App>) {
    let dir = fixture();
    let svg = |w, h| {
        format!(
            "<svg xmlns='http://www.w3.org/2000/svg' width='{w}' height='{h}'><rect width='{w}' height='{h}' fill='teal'/></svg>"
        )
    };
    std::fs::write(dir.join("a.svg"), svg(400, 200)).unwrap();
    std::fs::write(dir.join("b.svg"), svg(300, 300)).unwrap();
    std::fs::write(dir.join("c.svg"), svg(200, 100)).unwrap();
    std::fs::write(dir.join("pictures.md"), doc).unwrap();
    let mut rt = runtime(vec![dir.join("pictures.md")]);
    let sources = ["a.svg", "b.svg"].map(|n| crate::doc::ImageSrc::File(dir.join(n)));
    rt.update(|s, _| {
        s.media.setup(std::sync::Arc::new(|| {}));
        sources.iter().for_each(|src| s.media.request_image(src));
    });
    let began = std::time::Instant::now();
    while !sources.iter().all(|src| {
        matches!(
            rt.state.media.get(&crate::media::image_key(src)),
            Some(crate::media::Asset::Ready(..))
        )
    }) {
        assert!(began.elapsed().as_secs() < 10, "the pictures load");
        std::thread::sleep(std::time::Duration::from_millis(10));
        rt.update(|s, _| {
            s.media.poll();
        });
    }
    rt.frame(1.0 / 60.0);
    (dir, rt)
}

#[test]
fn pictures_open_large_step_and_close() {
    use crate::zoom::Zoomed;
    use rune::{Key, KeyEvent, Mods};
    let (_dir, mut rt) = with_pictures(
        "# Pictures\n\n![A](a.svg)\n\nBetween.\n\n![B](b.svg)\n\n[![Linked](a.svg)](https://example.com)\n",
    );
    let pane = rt.state.tab().pane().id;
    let a = Zoomed { pane, row: 1, index: 0 };
    let b = Zoomed { pane, row: 3, index: 0 };
    let (x, y) = rt.find(&a.id()).expect("the picture draws");
    rt.pointer_move(x, y);
    assert_eq!(rt.cursor(), rune::Cursor::Pointer);
    let linked = Zoomed { pane, row: 4, index: 0 };
    assert!(rt.find(&linked.id()).is_none(), "a linked picture follows its link instead");

    rt.click(&a.id());
    assert_eq!(rt.state.zoomed, Some(a));
    assert!(
        rt.find(&format!("image-preview-body/{}", a.id())).is_some(),
        "it shows in the preview"
    );
    assert!(rt.find(&format!("{}-open", a.id())).is_some(), "its place in the page is kept");
    let key = |rt: &mut Runtime<App>, key: Key| {
        rt.key(KeyEvent { key, mods: Mods::default() });
        rt.frame(1.0 / 60.0);
    };
    key(&mut rt, Key::Right);
    assert_eq!(rt.state.zoomed, Some(b));
    key(&mut rt, Key::Right);
    assert_eq!(rt.state.zoomed, Some(b), "the linked picture isn't a stop");
    key(&mut rt, Key::Left);
    assert_eq!(rt.state.zoomed, Some(a));
    key(&mut rt, Key::Escape);
    assert_eq!(rt.state.zoomed, None);

    rt.click(&a.id());
    assert_eq!(rt.state.zoomed, Some(a));
    rt.pointer_move(8.0, 400.0);
    rt.pointer_down(8.0, 400.0);
    rt.pointer_up(8.0, 400.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.zoomed, None, "a click outside the picture closes it");
}

/// Draws frames until `done`.
fn until(rt: &mut Runtime<App>, what: &str, done: impl Fn(&App) -> bool) {
    let began = std::time::Instant::now();
    while !done(&rt.state) {
        assert!(began.elapsed().as_secs() < 20, "{what}");
        std::thread::sleep(std::time::Duration::from_millis(5));
        rt.frame(1.0 / 60.0);
    }
}

/// A window `size` large at `scale`, showing `path` with its pictures loading.
fn with_media(path: PathBuf, size: (f32, f32), scale: f32) -> Runtime<App> {
    let mut rt = runtime(Vec::new());
    rt.set_viewport(size, scale);
    rt.frame(1.0 / 60.0);
    rt.update(|s, tx| {
        s.media.setup(std::sync::Arc::new(|| {}));
        s.open_in_front(&path, false, tx);
    });
    rt
}

/// The pixels the page has of `path`, and its size in points, once it has loaded.
fn picture(s: &App, path: &Path) -> Option<([u32; 2], [f32; 2])> {
    let key = crate::media::image_key(&crate::doc::ImageSrc::File(path.into()));
    match s.media.get(&key) {
        Some(crate::media::Asset::Ready(image, size)) => Some((image.size()?, *size)),
        _ => None,
    }
}

#[test]
fn a_photo_has_a_pixel_for_each_one_drawn_and_all_of_them_opened_large() {
    let dir = fixture();
    let photo = dir.join("photo.jpg");
    std::fs::write(&photo, jpeg(3200, 2400, 1, 0)).unwrap();
    std::fs::write(dir.join("photo.md"), "![Photo](photo.jpg)\n").unwrap();
    let mut rt = with_media(dir.join("photo.md"), (1100.0, 800.0), 2.0);
    let points = [3200.0, 2400.0];
    // The column is 720 points wide, and the display has two pixels to a point.
    until(&mut rt, "it loads", |s| picture(s, &photo) == Some(([1600, 1200], points)));
    rt.frame(1.0 / 60.0);
    let pane = rt.state.tab().pane().id;
    let z = crate::zoom::Zoomed { pane, row: 0, index: 0 };
    let drawn = |rt: &Runtime<App>| {
        rt.elements().into_iter().find(|e| e.key.as_deref() == Some(&z.id())).map(|e| e.rect)
    };
    let place = drawn(&rt);
    assert!(place.is_some());

    let key = crate::media::image_key(&crate::doc::ImageSrc::File(photo.clone()));
    let whole = |s: &App| s.media.whole(&key, points).and_then(|i| i.size());
    rt.click(&z.id());
    assert!(crate::zoom::shows(&rt.state, z), "it opens at once");
    until(&mut rt, "the whole one loads", |s| whole(s) == Some([3200, 2400]));
    rt.key(rune::KeyEvent { key: rune::Key::Escape, mods: Default::default() });
    rt.frame(1.0 / 60.0);
    rt.frame(2.0 / 60.0);
    assert_eq!(whole(&rt.state), None, "closed, it's let go");

    // A denser display: the one here shows until there's one with more pixels.
    rt.set_viewport((1100.0, 800.0), 3.0);
    let began = std::time::Instant::now();
    loop {
        rt.frame(1.0 / 60.0);
        let (pixels, size) = picture(&rt.state, &photo).expect("it never goes away");
        assert_eq!(size, points);
        if pixels == [3200, 2400] {
            break;
        }
        assert!(began.elapsed().as_secs() < 20, "it's loaded again");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn a_photo_is_loaded_again_for_a_wider_window() {
    let dir = fixture();
    let photo = dir.join("photo.jpg");
    std::fs::write(&photo, jpeg(1400, 1050, 1, 0)).unwrap();
    std::fs::write(dir.join("photo.md"), "![Photo](photo.jpg)\n").unwrap();
    let mut rt = with_media(dir.join("photo.md"), (640.0, 800.0), 1.0);
    // It's still on its way, at half its size.
    rt.set_viewport((1300.0, 800.0), 1.0);
    let whole = |s: &App| picture(s, &photo).is_some_and(|(pixels, _)| pixels == [1400, 1050]);
    until(&mut rt, "all of it loads", whole);
}

#[test]
fn closing_a_document_lets_its_pictures_go() {
    let dir = fixture();
    let mut doc = String::new();
    // About 10 MB each, decoded.
    for n in 0..12 {
        std::fs::write(dir.join(format!("{n}.jpg")), jpeg(1600, 1200, 1, n)).unwrap();
        doc += &format!("![{n}]({n}.jpg)\n\n");
    }
    std::fs::write(dir.join("photos.md"), &doc).unwrap();
    let mut rt = with_media(dir.join("photos.md"), (1100.0, 800.0), 2.0);
    let held =
        |s: &App| (0..12).filter(|n| picture(s, &dir.join(format!("{n}.jpg"))).is_some()).count();
    until(&mut rt, "they all load, and none is let go", |s| held(s) == 12);
    rt.update(|s, tx| s.close_tab(0, tx));
    rt.frame(1.0 / 60.0);
    assert_eq!(held(&rt.state), 0);
}

#[test]
fn a_document_opened_in_anothers_place_lets_its_pictures_go_as_its_own_come() {
    let dir = fixture();
    // Three of about 10 MB each, decoded: there's room for one document's, not for two.
    for (name, photos) in [("a.md", 0..3), ("b.md", 3..6)] {
        let mut doc = String::new();
        for n in photos {
            std::fs::write(dir.join(format!("{n}.jpg")), jpeg(1600, 1200, 1, n)).unwrap();
            doc += &format!("![{n}]({n}.jpg)\n\n");
        }
        std::fs::write(dir.join(name), doc).unwrap();
    }
    let mut rt = with_media(dir.join("a.md"), (1100.0, 800.0), 2.0);
    let held = |s: &App, photos: std::ops::Range<u8>| {
        photos.filter(|n| picture(s, &dir.join(format!("{n}.jpg"))).is_some()).count()
    };
    until(&mut rt, "the first one's load", |s| held(s, 0..3) == 3);
    rt.update(|s, _| s.show(&dir.join("b.md")));
    until(&mut rt, "the second one's load", |s| held(s, 3..6) == 3);
    assert_eq!(held(&rt.state, 0..3), 0);
}

#[test]
fn opening_or_reloading_a_document_tries_its_failed_pictures_again() {
    use crate::media::{Asset, image_key};
    let up = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let server = Server::new({
        let up = up.clone();
        move |_, _, stream| {
            answer(stream, if up.load(Relaxed) { "200 OK" } else { "503 Busy" }, "", 40)
        }
    });
    let dir = fixture();
    let (a, b) = (server.picture("a"), server.picture("b"));
    let line = |src: &crate::doc::ImageSrc| match src {
        crate::doc::ImageSrc::Remote(url) => format!("![Picture]({url})\n\n"),
        _ => unreachable!(),
    };
    std::fs::write(dir.join("a.md"), line(&a)).unwrap();
    std::fs::write(dir.join("b.md"), line(&b)).unwrap();
    let mut rt = runtime(vec![dir.join("a.md")]);
    rt.update(|s, _| s.media.setup(Arc::new(|| {})));
    let land = |rt: &mut Runtime<App>| {
        // Long enough for one tried again by itself to ask the server again.
        for _ in 0..30 {
            rt.frame(1.0 / 60.0);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let began = std::time::Instant::now();
        while rt.state.media.loading() {
            assert!(began.elapsed().as_secs() < 10, "everything lands");
            std::thread::sleep(std::time::Duration::from_millis(5));
            rt.frame(1.0 / 60.0);
        }
    };
    let shows = |rt: &Runtime<App>, src| {
        matches!(rt.state.media.get(&image_key(src)), Some(Asset::Ready(..)))
    };
    land(&mut rt);
    assert!(!shows(&rt, &a));
    assert_eq!(server.asked(), 1, "it isn't asked for again by itself");
    rt.update(|s, tx| s.run(Cmd::Reload, tx));
    land(&mut rt);
    assert_eq!(server.asked(), 2, "a reload asks once");
    rt.update(|s, tx| s.open_in_front(&dir.join("b.md"), false, tx));
    land(&mut rt);
    assert_eq!(server.asked(), 3, "another document's failed picture isn't tried");

    up.store(true, Relaxed);
    rt.update(|s, tx| s.run(Cmd::Reload, tx));
    land(&mut rt);
    assert!(shows(&rt, &b) && !shows(&rt, &a));
    rt.update(|s, tx| s.run(Cmd::Back, tx));
    land(&mut rt);
    assert!(shows(&rt, &a), "going back opens it again");
    rt.update(|s, tx| s.run(Cmd::Reload, tx));
    land(&mut rt);
    assert_eq!(server.asked(), 5, "one that's here isn't fetched again");
}

#[test]
fn opening_a_document_thats_showing_tries_its_pictures_again_and_leaves_its_place() {
    let server = Server::new(|_, _, stream| answer(stream, "503 Busy", "", 40));
    let dir = fixture();
    let [a, b] = ["a", "b"].map(|name| {
        let path = dir.join(format!("{name}.md"));
        let text = format!("![Picture]({}/{name}.svg)\n\n", server.url) + &"Line\n\n".repeat(200);
        std::fs::write(&path, text).unwrap();
        path
    });
    let mut rt = runtime(vec![a.clone()]);
    rt.update(|s, _| s.media.setup(Arc::new(|| {})));
    let asked = |rt: &mut Runtime<App>| {
        let began = std::time::Instant::now();
        rt.frame(1.0 / 60.0);
        while rt.state.media.loading() {
            assert!(began.elapsed().as_secs() < 10, "they fail");
            std::thread::sleep(std::time::Duration::from_millis(5));
            rt.frame(1.0 / 60.0);
        }
        let asked = std::mem::take(&mut *server.asked.lock().unwrap());
        let path = |head: &String| head.split(' ').nth(1).unwrap().to_string();
        asked.iter().map(path).collect::<Vec<_>>()
    };
    rt.update(|s, tx| s.open_in_front(&b, false, tx));
    asked(&mut rt);

    // From Quick Open or the Files sidebar, scrolled down and with a page to go back to.
    let pane = rt.state.tab().pane().id;
    rt.update(|_, tx| tx.scroll_to_instant(crate::reader::scroll_key(pane), 0.0, 2000.0));
    assert_eq!(asked(&mut rt), [""; 0]);
    let place = |rt: &Runtime<App>| {
        let pane = rt.state.tab().pane();
        (pane.visible.clone(), pane.back.len(), pane.forward.len())
    };
    let before = place(&rt);
    assert!(before.0.start > 10 && before.1 == 1, "{before:?}");
    rt.update(|s, tx| s.open_in_front(&b, false, tx));
    assert_eq!(asked(&mut rt), ["/b.svg"]);
    assert_eq!(place(&rt), before);

    // From the file manager, in the half of a split that doesn't have the keyboard.
    rt.update(|s, _| s.open_split_of(&a));
    asked(&mut rt);
    assert_eq!(current(&rt), Some(a));
    rt.update(|s, tx| s.open_paths(&[b], tx));
    assert_eq!(asked(&mut rt), ["/b.svg"]);
}

#[test]
fn a_page_of_many_remote_pictures_is_looked_through_once_not_for_each() {
    const MANY: usize = 2000;
    let server = Server::new(|_, _, _| {
        std::thread::sleep(std::time::Duration::from_secs(60));
        false
    });
    let dir = fixture();
    let text: String = (0..MANY).map(|i| format!("![]({}/{i}.svg) ", server.url)).collect();
    std::fs::write(dir.join("many.md"), text).unwrap();
    let mut rt = runtime(Vec::new());
    rt.update(|s, tx| {
        s.media.setup(Arc::new(|| {}));
        s.open_in_front(&dir.join("many.md"), false, tx);
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.media.loading());
    // Once as they're started, and once each frame.
    let looked = rt.state.media.looked();
    assert!((MANY..20 * MANY).contains(&looked), "{looked}");
}

#[test]
fn pictures_far_down_the_page_are_stops_too() {
    use crate::zoom::Zoomed;
    use rune::{Key, KeyEvent, Mods};
    let filler: String = (0..200).map(|i| format!("Paragraph {i}.\n\n")).collect();
    let (dir, mut rt) = with_pictures(&format!(
        "![A](a.svg)\n\n![Gone](gone.svg)\n\n{filler}![C](c.svg)\n\n![B](b.svg)\n"
    ));
    let pane = rt.state.tab().pane().id;
    let at = |row| Zoomed { pane, row, index: 0 };
    let key = |rt: &mut Runtime<App>, key: Key| {
        rt.key(KeyEvent { key, mods: Mods::default() });
        rt.frame(1.0 / 60.0);
    };
    let wait = |rt: &mut Runtime<App>, what: &str, done: &dyn Fn(&App) -> bool| {
        let began = std::time::Instant::now();
        while !done(&rt.state) {
            assert!(began.elapsed().as_secs() < 10, "{what}");
            std::thread::sleep(std::time::Duration::from_millis(10));
            rt.frame(1.0 / 60.0);
        }
    };
    let gone = crate::media::image_key(&crate::doc::ImageSrc::File(dir.join("gone.svg")));
    wait(&mut rt, "the missing picture fails", &|s| {
        matches!(s.media.get(&gone), Some(crate::media::Asset::Failed(_)))
    });

    rt.click(&at(0).id());
    key(&mut rt, Key::Right);
    // Loading is on another thread, and can be done within the frame.
    let next = crate::media::image_key(&crate::doc::ImageSrc::File(dir.join("c.svg")));
    if !matches!(rt.state.media.get(&next), Some(crate::media::Asset::Ready(..))) {
        assert_eq!(rt.state.zoomed, Some(at(0)), "it stays until the next one loads");
    }
    wait(&mut rt, "the next picture loads and shows", &|s| s.zoomed == Some(at(202)));
    assert!(rt.find(&format!("image-preview-body/{}", at(202).id())).is_some(), "it shows");
    key(&mut rt, Key::Right);
    assert_eq!(rt.state.zoomed, Some(at(203)), "a picture already loaded shows at once");
    key(&mut rt, Key::Left);
    key(&mut rt, Key::Left);
    assert_eq!(rt.state.zoomed, Some(at(0)), "one that failed to load isn't a stop");
}

#[test]
fn pictures_after_closed_details_open_themselves() {
    use crate::zoom::Zoomed;
    use rune::{Key, KeyEvent, Mods};
    let (_dir, mut rt) = with_pictures(concat!(
        "<details open>\n<summary>Outer</summary>\n\n",
        "<details>\n<summary>Inner</summary>\n\n![X](a.svg)\n\n</details>\n\n",
        "![Y](b.svg)\n\n</details>\n",
    ));
    let pane = rt.state.tab().pane().id;
    let y = Zoomed { pane, row: 0, index: 1 };
    rt.click(&y.id());
    assert_eq!(rt.state.zoomed, Some(y));
    assert_eq!(crate::zoom::image(&rt.state, y).map(|i| i.alt.as_str()), Some("Y"));
    rt.key(KeyEvent { key: Key::Left, mods: Mods::default() });
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.zoomed, Some(y), "the picture in the closed details isn't a stop");
}

#[test]
fn deeply_nested_documents_draw() {
    let dir = fixture();
    // A few hundred nested quotes overflowed the stack laying the row out.
    std::fs::write(dir.join("quotes.md"), format!("{} deep\n", ">".repeat(1_000))).unwrap();
    let list: String = (0..1_000).map(|i| format!("{}- > item {i}\n", "    ".repeat(i))).collect();
    std::fs::write(dir.join("list.md"), list).unwrap();
    let html = format!("{}<p>inside</p>{}", "<div>".repeat(5_000), "</div>".repeat(5_000));
    std::fs::write(dir.join("page.html"), html).unwrap();
    for name in ["quotes.md", "list.md", "page.html"] {
        let mut rt = runtime(vec![dir.join(name)]);
        rt.frame(1.0 / 60.0);
        assert!(rt.state.tab().pane().doc.as_ref().is_some_and(|d| !d.doc.blocks.is_empty()));
    }
}

/// How long the frame that first draws twenty Mermaid diagrams takes, and one that rebuilds their
/// rows after. `cargo test --release bench_diagram_rows -- --ignored --nocapture`
#[test]
#[ignore]
fn bench_diagram_rows() {
    let dir = fixture();
    let diagram = "```mermaid\nflowchart TD\n  A[Open] --> B{Markdown?}\n  B -- yes --> C[Parse]\n  B -- no --> D[HTML]\n  C --> E[Rows]\n```\n\n";
    std::fs::write(dir.join("diagrams.md"), diagram.repeat(20)).unwrap();
    let env = Env { system_dark: false, scale: 2.0 };
    let app = App::new("test".into(), vec![dir.join("diagrams.md")]);
    let began = std::time::Instant::now();
    let mut rt = Runtime::new(app, crate::ui::view, (1100.0, 20000.0), env);
    rt.frame(0.0);
    let drawn = rt.elements().into_iter().filter(|e| e.key.as_deref() == Some("diagram")).count();
    eprintln!("first frame {:?}, {drawn} diagrams", began.elapsed());
    for i in 1..=5 {
        rt.update_if(|_, _| true);
        let began = std::time::Instant::now();
        rt.frame(i as f64 / 60.0);
        eprintln!("rows rebuilt {:?}", began.elapsed());
    }
}

/// Off the Mac every shortcut is spelled out: no ⌘, ⌃, ⌥ or ⇧ in anything the window shows or
/// reads out, in the chrome, the sheets, Quick Open or the empty tab.
#[test]
#[cfg(not(target_os = "macos"))]
fn no_mac_key_symbols_off_the_mac() {
    let dir = fixture();
    let mut rt = runtime(vec![dir.join("README.md")]);
    let scenes: [fn(&mut App, &mut rune::Tx); 7] = [
        |_, _| {},
        |s, _| s.sheet = Some(crate::app::Sheet::Settings),
        |s, _| s.sheet = Some(crate::app::Sheet::Shortcuts),
        |s, tx| s.run(Cmd::QuickOpen, tx),
        |s, tx| s.run(Cmd::Find, tx),
        |s, _| s.prefs.sidebar_mode = crate::prefs::SidebarMode::Files,
        |s, tx| s.run(Cmd::NewTab, tx),
    ];
    for (i, scene) in scenes.into_iter().enumerate() {
        rt.update_if(|s, tx| {
            s.sheet = None;
            s.quick_open = None;
            s.find = None;
            scene(s, tx);
            true
        });
        rt.frame(1.0 / 60.0);
        let tree = rt.accessibility_json().to_string();
        if let Some(at) = tree.find(['⌘', '⌃', '⌥', '⇧']) {
            let line = tree[..at].rsplit('"').next().unwrap_or_default();
            panic!("scene {i} shows a Mac key: {line}{}", tree[at..].split('"').next().unwrap());
        }
    }
}

#[test]
fn the_sidebar_gives_way_to_the_companion_in_a_narrow_window() {
    let dir = fixture();
    let app = App::new("test".into(), vec![dir.join("README.md")]);
    let env = Env { system_dark: false, scale: 2.0 };
    let mut rt = Runtime::new(app, crate::ui::view, (640.0, 420.0), env);
    rt.update(|s, _| s.prefs = crate::prefs::update(|p| p.sidebar_open = true));
    rt.frame(0.0);
    let widths = |rt: &Runtime<App>| {
        let all = rt.elements();
        ["sidebar", "card", "companion"].map(|key| {
            all.iter().rfind(|e| !e.exiting && e.key.as_deref() == Some(key)).map(|e| e.rect[2])
        })
    };
    assert_eq!(widths(&rt)[0], Some(240.0));

    rt.update(|s, tx| s.run(Cmd::ToggleCompanion, tx));
    rt.frame(1.0);
    rt.frame(2.0);
    let [sidebar, card, companion] = widths(&rt);
    assert_eq!((sidebar, companion), (None, Some(300.0)));
    assert!(card.unwrap() > 300.0, "the document keeps its room: {card:?}");
    assert!(rt.state.prefs.sidebar_open, "the setting is left alone");

    rt.update(|s, tx| s.run(Cmd::ToggleSidebar, tx));
    rt.frame(3.0);
    rt.frame(4.0);
    assert!(rt.state.prefs.sidebar_open && !rt.state.companion.open);
    assert_eq!(widths(&rt)[0], Some(240.0));

    rt.update(|s, _| s.prefs.sidebar_width = 420.0);
    rt.frame(5.0);
    assert_eq!(widths(&rt)[0], Some(280.0));
    assert_eq!(rt.state.prefs.sidebar_width, 420.0);
}

#[test]
fn return_presses_the_focused_button() {
    let dir = fixture();
    let mut rt = runtime(vec![dir.join("README.md")]);
    rt.update(|_, tx| tx.focus("quick-open", true));
    rt.frame(1.0 / 60.0);
    rt.key(rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods::default() });
    rt.frame(2.0 / 60.0);
    assert!(rt.state.quick_open.is_some());
}

/// A diagram's height is a fraction of a point with the app's fonts, so it ends a hair below
/// the top of the window after a jump to the heading under it.
#[test]
fn a_heading_jumped_to_is_the_one_the_outline_marks() {
    let dir = fixture();
    let path = dir.join("sections.md");
    let section = |i: usize| {
        format!(
            "## Section {i}\n\n```mermaid\nflowchart LR\n  A[Edit] --> B[(Log)]\n  B --> C[Peer {i}]\n```\n\n"
        )
    };
    let text: String = (0..8).map(section).chain([paragraphs(60)]).collect();
    std::fs::write(&path, text).unwrap();
    let env = Env { system_dark: false, scale: 2.0 };
    let spec = rune::AppSpec {
        fonts: crate::theme::FONTS,
        families: (crate::theme::UI_FAMILY, crate::theme::MONO_FAMILY),
        ..rune::AppSpec::new(
            "test",
            (1100.0, 800.0),
            || App::new("test".into(), Vec::new()),
            crate::ui::view,
        )
    };
    let mut rt = rune::App::new(spec).headless_runtime((1100.0, 800.0), env);
    rt.state = App::new("test".into(), vec![path]);
    rt.frame(0.0);
    let mut marked = Vec::new();
    for heading in [3, 1, 6, 2, 7, 5, 4] {
        let (pane, row) = {
            let p = rt.state.tab().pane();
            (p.id, p.doc.as_ref().unwrap().doc.headings[heading].row)
        };
        rt.update(|s, tx| s.scroll_to_row(pane, row, tx));
        rt.frame(1.0);
        rt.frame(2.0);
        marked.push(rt.state.tab().pane().current_heading().unwrap());
    }
    assert_eq!(marked, [3, 1, 6, 2, 7, 5, 4]);
}

fn long_runtime(dir: &TempDir, lines: usize) -> (PathBuf, Runtime<App>) {
    let path = crate::files::normalize(&dir.join("long.md"));
    std::fs::write(&path, paragraphs(lines)).unwrap();
    let mut rt = runtime(vec![path.clone()]);
    rt.on_key = Some(crate::ui::on_key);
    (path, rt)
}

fn paragraphs(n: usize) -> String {
    (0..n).map(|i| format!("Paragraph {i}.\n\n")).collect()
}

fn press(rt: &mut Runtime<App>, key: rune::Key, cmd: bool) {
    rt.key(rune::KeyEvent { key, mods: rune::Mods { cmd, ..rune::Mods::default() } });
    rt.frame(1.0 / 60.0);
}

fn scrolled(rt: &Runtime<App>) -> f32 {
    let pane = rt.state.tab().pane().id;
    let top = |key: String| {
        let all = rt.elements();
        all.iter().find(|e| !e.exiting && e.key.as_ref() == Some(&key)).map(|e| e.rect[1])
    };
    top(crate::reader::scroll_key(pane)).unwrap() - top(crate::reader::rows_key(pane)).unwrap()
}

fn scroll_to(rt: &mut Runtime<App>, y: f32) {
    let key = crate::reader::scroll_key(rt.state.tab().pane().id);
    rt.update(|_, tx| tx.scroll_to_y(key, y));
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
}

#[test]
fn escape_closes_find_and_leaves_no_link_to_press() {
    let dir = fixture();
    let mut rt = runtime(vec![dir.join("README.md")]);
    rt.on_key = Some(crate::ui::on_key);
    let readme = current(&rt);
    for close_from_field in [true, false] {
        press(&mut rt, rune::Key::Command('f'), true);
        if !close_from_field {
            rt.update(|_, tx| tx.blur());
            rt.frame(1.0 / 60.0);
        }
        press(&mut rt, rune::Key::Escape, false);
        assert!(rt.state.find.is_none());
        press(&mut rt, rune::Key::Enter, false);
        assert_eq!(current(&rt), readme, "Return opens nothing");
    }
}

#[test]
fn find_searches_from_where_it_opened_and_remembers_its_search() {
    let dir = fixture();
    let filler = paragraphs(60);
    std::fs::write(dir.join("find.md"), format!("cat\n\n{filler}cat\n\n{filler}cable\n\ncat\n"))
        .unwrap();
    let mut rt = runtime(vec![dir.join("find.md")]);
    let search = |rt: &mut Runtime<App>, text: &str| {
        rt.update(|s, tx| {
            s.find.as_mut().unwrap().query.replace_text(text);
            s.find_changed(tx);
        });
        for _ in 0..60 {
            rt.frame(1.0 / 60.0);
        }
    };
    let at = |rt: &Runtime<App>| rt.state.find.as_ref().and_then(|f| f.current);
    rt.update(|s, tx| s.run(Cmd::Find, tx));
    search(&mut rt, "ca");
    assert_eq!(at(&rt), Some(0));
    search(&mut rt, "cab");
    assert!(rt.state.tab().pane().visible.start > 60, "the match is in view");
    search(&mut rt, "ca");
    assert_eq!(at(&rt), Some(0), "a longer word's match doesn't move the start");

    rt.update(|s, tx| s.find_step(true, tx));
    assert_eq!(at(&rt), Some(1));
    rt.update(|s, _| s.close_find());
    rt.frame(1.0 / 60.0);
    rt.update(|s, tx| s.run(Cmd::FindNext, tx));
    assert_eq!(rt.state.find.as_ref().unwrap().query.text, "ca");
    assert_eq!(at(&rt), Some(2), "Find Next goes on from the match it left");

    rt.update(|s, tx| {
        s.open_in_front(&dir.join("find.md"), true, tx);
        s.close_find();
        s.run(Cmd::FindNext, tx);
    });
    assert_eq!(at(&rt), Some(0));
}

#[test]
fn find_stays_on_the_pane_it_opened_in() {
    let dir = fixture();
    let mut rt = runtime(vec![dir.join("README.md")]);
    rt.update(|s, tx| {
        s.run(Cmd::ToggleSplit, tx);
        s.tab_mut().focus = 0;
        s.run(Cmd::Find, tx);
    });
    rt.frame(1.0 / 60.0);
    let first = rt.state.tab().panes[0].id;
    rt.update(|s, tx| {
        s.tab_mut().focus = 1;
        s.find.as_mut().unwrap().query.replace_text("thing");
        s.find_changed(tx);
    });
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.find.as_ref().unwrap().pane, first);
    let all = rt.elements();
    let rect = |key: &str| all.iter().find(|e| e.key.as_deref() == Some(key)).unwrap().rect;
    let (bar, pane) = (rect("find-bar"), rect(&format!("pane-{first}")));
    assert!(bar[0] >= pane[0] && bar[0] + bar[2] <= pane[0] + pane[2] + 0.5, "{bar:?} {pane:?}");
    drop(all);
    rt.update(|s, tx| s.run(Cmd::NewTab, tx));
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.find.is_none(), "it doesn't follow to an empty tab");
}

#[test]
fn a_layer_over_the_window_takes_the_shortcuts() {
    let dir = fixture();
    let mut rt = runtime(vec![dir.join("README.md"), dir.join("guide/intro.md")]);
    rt.on_key = Some(crate::ui::on_key);
    let sidebar = rt.state.prefs.sidebar_open;
    let zoom = rt.state.prefs.zoom;
    rt.update(|s, tx| {
        s.run(Cmd::QuickOpen, tx);
        s.sheet = Some(crate::app::Sheet::Settings);
    });
    rt.frame(1.0 / 60.0);
    rt.update(|s, tx| {
        s.run(Cmd::ToggleSidebar, tx);
        s.run(Cmd::ZoomIn, tx);
        s.run(Cmd::ToggleSplit, tx);
    });
    assert_eq!((rt.state.prefs.sidebar_open, rt.state.prefs.zoom), (sidebar, zoom));
    assert_eq!(rt.state.tab().panes.len(), 1);
    rt.update(|s, tx| s.run(Cmd::CloseTab, tx));
    assert!(rt.state.sheet.is_none() && rt.state.quick_open.is_some());
    rt.update(|s, tx| s.run(Cmd::CloseTab, tx));
    assert!(rt.state.quick_open.is_none());
    assert_eq!(rt.state.tabs.len(), 2, "the tabs behind stay open");
    let picture = crate::zoom::Zoomed { pane: rt.state.tab().pane().id, row: 0, index: 0 };
    rt.update(|s, tx| {
        s.zoomed = Some(picture);
        s.run(Cmd::QuickOpen, tx);
    });
    assert!(rt.state.zoomed.is_none() && rt.state.quick_open.is_some());
    rt.update(|s, tx| s.run(Cmd::CloseTab, tx));
    rt.update(|s, tx| s.run(Cmd::CloseTab, tx));
    assert_eq!(rt.state.tabs.len(), 1);
}

#[test]
fn holding_a_shortcut_repeats_only_what_moves() {
    let dir = fixture();
    let paths = ["README.md", "guide/intro.md"].map(|p| dir.join(p));
    let mut rt = runtime(paths.to_vec());
    rt.on_key = Some(crate::ui::on_key);
    let hold = |rt: &mut Runtime<App>, key: rune::Key, mods: rune::Mods| {
        let ev = rune::KeyEvent { key, mods };
        rt.key(ev.clone());
        rt.frame(1.0 / 60.0);
        for _ in 0..2 {
            rt.repeat_key(ev.clone());
            rt.frame(1.0 / 60.0);
        }
    };
    let cmd = rune::Mods { cmd: true, ..rune::Mods::default() };
    hold(&mut rt, rune::Key::Command('t'), cmd);
    assert_eq!(rt.state.tabs.len(), 3, "one new tab");
    hold(&mut rt, rune::Key::Command('w'), cmd);
    assert_eq!(rt.state.tabs.len(), 2, "one closed");
    let from = rt.state.active;
    hold(&mut rt, rune::Key::Tab, rune::Mods { ctrl: true, ..rune::Mods::default() });
    assert_eq!(rt.state.active, (from + 3) % 2, "three tabs along");
}

#[test]
fn the_reader_keeps_its_place_as_the_sidebar_comes_and_goes() {
    let dir = fixture();
    let (_, mut rt) = long_runtime(&dir, 300);
    rt.update(|s, _| s.prefs = crate::prefs::update(|p| p.sidebar_open = true));
    rt.frame(1.0 / 60.0);
    scroll_to(&mut rt, 1440.0);
    assert_eq!(scrolled(&rt), 1440.0);
    for open in [false, true] {
        rt.update(|s, tx| s.run(Cmd::ToggleSidebar, tx));
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.prefs.sidebar_open, open);
        assert_eq!(scrolled(&rt), 1440.0, "sidebar open: {open}");
        let docs = rt.elements().iter().filter(|e| e.key.as_deref() == Some("card")).count();
        assert_eq!(docs, 1, "the document isn't drawn twice on the way");
    }
    rt.click("sidebar-toggle");
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(scrolled(&rt), 1440.0, "from the button too");
}

pub fn reading(rt: &Runtime<App>) -> (String, f32) {
    let view = crate::reader::scroll_key(rt.state.tab().panes[0].id);
    let all = rt.elements();
    let top = all.iter().find(|e| !e.exiting && e.key.as_ref() == Some(&view)).unwrap().rect[1];
    let first = all.iter().find(|e| {
        e.rect[1] + e.rect[3] > top + 1.0
            && e.text.as_ref().is_some_and(|t| t.starts_with("Paragraph"))
    });
    let first = first.expect("a paragraph is on the page");
    let name = first.text.as_deref().unwrap().split('.').next().unwrap();
    (name.into(), first.rect[1] - top)
}

pub fn tall(from: usize, to: usize) -> String {
    (from..to)
        .map(|i| format!("Paragraph {i}. {}\n\n", "The tide came in. ".repeat(12 + i * 7 % 40)))
        .collect()
}

/// Scrolls to about `y`, and on until that's partway into a paragraph: the system's text decides
/// where they start.
pub fn read_into(rt: &mut Runtime<App>, y: f32) -> (String, f32) {
    let places = (0..10).map(|i| y + i as f32 * 15.0);
    for y in places {
        scroll_to(rt, y);
        if reading(rt).1 < -20.0 {
            break;
        }
    }
    reading(rt)
}

#[test]
fn a_reload_keeps_the_line_being_read_wherever_it_moves_to() {
    let dir = fixture();
    let (path, mut rt) = long_runtime(&dir, 1);
    let write = |rt: &mut Runtime<App>, text: String| {
        std::fs::write(&path, text).unwrap();
        rt.update(|s, tx| {
            // However long this machine took over the last one.
            s.tab_mut().panes[0].doc.as_mut().unwrap().rest = 0.0;
            s.handle_changes(std::slice::from_ref(&path), tx);
        });
        for dt in [0.12, 0.05, 0.05, 0.02] {
            rt.frame(dt);
        }
    };
    write(&mut rt, tall(0, 200));
    let before = read_into(&mut rt, 6130.0);
    assert!(before.1 < -20.0, "partway into a paragraph: {before:?}");
    let n: usize = before.0["Paragraph ".len()..].parse().unwrap();
    let edited = tall(n, n + 1).replacen("tide", "slow tide", 1);
    for (what, text) in [
        ("added above", format!("New.\n\n- One\n- Two\n\n{}", tall(0, 200))),
        ("added above, and further down", format!("{}New.\n\n{}", tall(0, 190), tall(190, 200))),
        ("removed above", tall(5, 200)),
        ("edited in two places above", format!("{}Else.\n\n{}", tall(5, 9), tall(12, 200))),
        ("the paragraph itself", format!("{}{edited}{}", tall(3, n), tall(n + 1, 200))),
    ] {
        write(&mut rt, text);
        assert_eq!(reading(&rt), before, "{what}");
    }
    rt.update(|s, tx| s.run(Cmd::Reload, tx));
    for dt in [0.12, 0.05, 0.05, 0.02] {
        rt.frame(dt);
    }
    assert_eq!(reading(&rt), before, "reloaded by hand");
    let top_of = |rt: &Runtime<App>, n: usize| {
        let name = format!("Paragraph {n}.");
        let all = rt.elements();
        all.iter().find(|e| e.text.as_ref().is_some_and(|t| t.starts_with(&name))).unwrap().rect[1]
    };
    let next = top_of(&rt, n + 1);
    write(&mut rt, tall(0, n) + &tall(n + 1, 200));
    assert_eq!(top_of(&rt, n + 1), next, "the next stays, when it's gone");
    scroll_to(&mut rt, 0.0);
    write(&mut rt, format!("Paragraph new. First.\n\n{}", tall(5, 200)));
    assert_eq!(reading(&rt).0, "Paragraph new", "what's added at the top shows there");
}

#[test]
fn tabs_history_and_a_split_come_back_to_the_line_being_read() {
    let dir = fixture();
    let (path, mut rt) = long_runtime(&dir, 1);
    let other = dir.join("other.md");
    std::fs::write(&other, tall(300, 500)).unwrap();
    std::fs::write(&path, tall(0, 200)).unwrap();
    rt.update(|s, tx| s.open_in_front(&other, false, tx));
    rt.frame(0.02);
    rt.update(|s, tx| s.run(Cmd::Back, tx));
    rt.frame(0.02);
    let before = read_into(&mut rt, 6130.0);
    assert!(before.1 < -20.0, "partway into a paragraph: {before:?}");
    let settle = |rt: &mut Runtime<App>| {
        for _ in 0..30 {
            rt.frame(1.0 / 60.0);
        }
    };

    rt.update(|s, tx| s.open_in_front(&other, false, tx));
    settle(&mut rt);
    assert_eq!(scrolled(&rt), 0.0, "another document starts at its top");
    scroll_to(&mut rt, 2130.0);
    let there = reading(&rt);
    rt.update(|s, tx| s.run(Cmd::Back, tx));
    settle(&mut rt);
    assert_eq!(reading(&rt), before, "Back");
    rt.update(|s, tx| s.run(Cmd::Forward, tx));
    settle(&mut rt);
    assert_eq!(reading(&rt), there, "Forward");
    rt.update(|s, tx| s.run(Cmd::Back, tx));
    settle(&mut rt);

    let first = rt.state.tab().id;
    rt.update(|s, tx| s.open_in_front(&other, true, tx));
    settle(&mut rt);
    assert_eq!(scrolled(&rt), 0.0, "a new tab starts at the top");
    rt.click(&format!("t-{first}"));
    settle(&mut rt);
    assert_eq!(reading(&rt), before, "a tab coming forward");

    for panes in [2, 1] {
        rt.update(|s, tx| s.run(Cmd::ToggleSplit, tx));
        settle(&mut rt);
        assert_eq!(rt.state.tab().panes.len(), panes);
        assert_eq!(reading(&rt), before, "{panes} panes");
    }
}

#[test]
fn a_save_in_two_steps_keeps_the_document_and_its_place() {
    let dir = fixture();
    let (path, mut rt) = long_runtime(&dir, 300);
    scroll_to(&mut rt, 900.0);
    let blocks = |rt: &Runtime<App>| {
        rt.state.tab().pane().doc.as_ref().map(|d| (d.doc.blocks.len(), d.error)).unwrap()
    };
    let change = |rt: &mut Runtime<App>| {
        rt.update(|s, tx| {
            // However long this machine took over the last one.
            s.tab_mut().panes[0].doc.as_mut().unwrap().rest = 0.0;
            s.handle_changes(std::slice::from_ref(&path), tx);
        });
    };
    let empty: fn(&Path) = |p| std::fs::write(p, "").unwrap();
    let remove: fn(&Path) = |p| std::fs::remove_file(p).unwrap();
    for (n, step) in [(301, empty), (302, remove)] {
        step(&path);
        change(&mut rt);
        rt.frame(0.12);
        rt.frame(0.02);
        assert_eq!(blocks(&rt).1, None);
        assert!(blocks(&rt).0 >= 300, "the half-saved document isn't shown");
        for part in [100, 200, 290] {
            std::fs::write(&path, paragraphs(part)).unwrap();
            change(&mut rt);
            rt.frame(0.08);
            assert!(blocks(&rt).0 >= 300, "{part} paragraphs aren't shown");
        }
        std::fs::write(&path, paragraphs(n)).unwrap();
        change(&mut rt);
        rt.frame(0.04);
        rt.frame(0.02);
        assert_eq!(blocks(&rt), (n, None));
        assert_eq!(scrolled(&rt), 900.0);
    }
    empty(&path);
    change(&mut rt);
    rt.frame(0.12);
    rt.frame(0.32);
    assert_eq!(blocks(&rt), (0, None));
    remove(&path);
    change(&mut rt);
    rt.frame(0.12);
    rt.frame(0.32);
    assert_eq!(blocks(&rt).1, Some(crate::files::ErrorKind::NotFound));
}

#[test]
fn a_shorter_document_that_cant_be_read_for_a_moment_keeps_what_shows() {
    let dir = fixture();
    let (path, mut rt) = long_runtime(&dir, 300);
    let blocks = |rt: &Runtime<App>| rt.state.tab().pane().doc.as_ref().unwrap().doc.blocks.len();
    std::fs::write(&path, paragraphs(200)).unwrap();
    rt.update(|s, tx| {
        s.handle_changes(std::slice::from_ref(&path), tx);
    });
    rt.frame(0.04);
    // Written once more, and the system hasn't said so yet.
    std::fs::write(&path, "").unwrap();
    rt.frame(0.07);
    rt.frame(0.02);
    assert_eq!(blocks(&rt), 300);
    std::fs::write(&path, paragraphs(200)).unwrap();
    rt.frame(0.3);
    assert_eq!(blocks(&rt), 200);
}

#[test]
fn a_document_written_again_and_again_shows_as_it_comes() {
    let dir = fixture();
    let (path, mut rt) = long_runtime(&dir, 300);
    scroll_to(&mut rt, 900.0);
    let blocks = |rt: &Runtime<App>| rt.state.tab().pane().doc.as_ref().unwrap().doc.blocks.len();
    let write = |rt: &mut Runtime<App>, n: usize| {
        std::fs::write(&path, paragraphs(n)).unwrap();
        rt.update(|s, tx| {
            // However long this machine took over the last one.
            s.tab_mut().panes[0].doc.as_mut().unwrap().rest = 0.0;
            s.handle_changes(std::slice::from_ref(&path), tx);
        });
    };
    for n in 301..340 {
        write(&mut rt, n);
        rt.frame(0.04);
        assert_eq!(blocks(&rt), n, "each write shows before the next");
        rt.frame(0.01);
        assert_eq!(scrolled(&rt), 900.0);
    }
    // Too close together for each to be waited out.
    let mut shown = HashSet::new();
    for n in 340..440 {
        write(&mut rt, n);
        rt.frame(0.01);
        shown.insert(blocks(&rt));
    }
    assert!((8..=12).contains(&shown.len()), "ten times a second: {}", shown.len());
    // Shorter, and left so: it was meant.
    write(&mut rt, 200);
    rt.frame(0.09);
    assert!(blocks(&rt) > 300, "it may be half-written");
    rt.frame(0.02);
    assert_eq!(blocks(&rt), 200);
}

#[test]
fn quick_reloads_leave_what_the_reader_has_open_and_selected() {
    let dir = fixture();
    let (path, mut rt) = long_runtime(&dir, 1);
    let text = |n| {
        let details = "<details><summary>More</summary>\n\nInside.\n\n</details>\n\n";
        format!("{details}{}", paragraphs(n))
    };
    let write = |rt: &mut Runtime<App>, n: usize| {
        std::fs::write(&path, text(n)).unwrap();
        rt.update(|s, tx| {
            s.tab_mut().panes[0].doc.as_mut().unwrap().rest = 0.0;
            s.handle_changes(std::slice::from_ref(&path), tx);
        });
        rt.frame(0.04);
        rt.frame(0.01);
    };
    write(&mut rt, 100);
    let pane = rt.state.tab().pane().id;
    rt.update(|s, tx| {
        s.toggle_details(pane, 1);
        s.run(Cmd::Find, tx);
        s.find.as_mut().unwrap().query.replace_text("Paragraph");
        s.find_changed(tx);
        s.find_step(true, tx);
        s.find_step(true, tx);
    });
    rt.frame(0.02);
    let all = rt.elements();
    let row = all.iter().find(|e| e.text.as_deref() == Some("Paragraph 5.")).unwrap();
    let [x, y, w, h] = row.rect;
    rt.pointer_down(x + 1.0, y + h / 2.0);
    rt.pointer_move(x + w - 5.0, y + h / 2.0);
    rt.pointer_up(x + w - 5.0, y + h / 2.0);
    rt.frame(0.02);
    for n in 101..140 {
        write(&mut rt, n);
        let find = rt.state.find.as_ref().unwrap();
        assert_eq!((find.matches.len(), find.current), (n, Some(2)));
        assert_eq!(rt.state.tab().pane().doc.as_ref().unwrap().toggled, [1].into());
        assert_eq!(selection(&mut rt), "Paragraph 5.");
    }
}

#[test]
fn a_selection_across_paragraphs_lasts_as_long_as_it_did() {
    let dir = fixture();
    let (path, mut rt) = long_runtime(&dir, 100);
    rt.frame(0.02);
    let at = |rt: &Runtime<App>, name: &str| {
        let all = rt.elements();
        all.iter().find(|e| e.text.as_deref() == Some(name)).unwrap().rect
    };
    let (from, to) = (at(&rt, "Paragraph 3."), at(&rt, "Paragraph 5."));
    rt.pointer_down(from[0] + 1.0, from[1] + from[3] / 2.0);
    rt.pointer_move(to[0] + to[2] - 5.0, to[1] + to[3] / 2.0);
    rt.frame(0.02);
    for n in 101..118 {
        std::fs::write(&path, paragraphs(n)).unwrap();
        rt.update(|s, tx| {
            s.handle_changes(std::slice::from_ref(&path), tx);
        });
        rt.frame(0.05);
        let text = selection(&mut rt);
        assert!(text.starts_with("Paragraph 3.") && text.ends_with("Paragraph 5."), "{n}: {text}");
    }
    rt.frame(0.15);
    let shown = rt.state.tab().pane().doc.as_ref().unwrap().doc.blocks.len();
    assert_eq!(shown, 117, "it doesn't keep the document from showing");
}

#[test]
fn a_reload_loads_a_document_once_for_every_tab_showing_it() {
    let dir = fixture();
    let (path, mut rt) = long_runtime(&dir, 100);
    for _ in 0..2 {
        rt.update(|s, tx| s.open_in_front(&path, true, tx));
        rt.frame(0.02);
    }
    std::fs::write(&path, paragraphs(101)).unwrap();
    rt.update(|s, tx| {
        s.handle_changes(std::slice::from_ref(&path), tx);
    });
    rt.frame(0.12);
    let docs: Vec<_> = rt.state.tabs.iter().map(|t| t.pane().doc.as_ref().unwrap()).collect();
    assert_eq!(docs.len(), 3);
    assert!(docs.iter().all(|d| d.doc.blocks.len() == 101));
    assert!(docs.iter().all(|d| std::sync::Arc::ptr_eq(&d.doc, &docs[0].doc)));
    assert_ne!(docs[0].version, docs[1].version);
}

#[test]
fn a_write_in_the_same_tick_of_the_disks_clock_still_shows() {
    let dir = fixture();
    let (path, mut rt) = long_runtime(&dir, 1);
    let mut write = |text: &str, at: std::time::SystemTime| {
        std::fs::write(&path, text).unwrap();
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(at).unwrap();
        rt.update(|s, tx| {
            s.tab_mut().panes[0].doc.as_mut().unwrap().rest = 0.0;
            s.handle_changes(std::slice::from_ref(&path), tx);
        });
        rt.frame(0.04);
        let doc = rt.state.tab().pane().doc.as_ref().unwrap();
        (crate::reader::plain_text(&doc.doc), doc.version)
    };
    let now = std::time::SystemTime::now();
    assert_eq!(write("# One of two texts\n", now).0, "One of two texts");
    assert_eq!(
        write("# Two of two texts\n", now).0,
        "Two of two texts",
        "as long, and written at the same time"
    );
    let old = now - std::time::Duration::from_secs(3600);
    let shown = write("# Two of two texts\n", old);
    assert_eq!(
        write("# Two of two texts\n", old),
        shown,
        "one left alone since isn't loaded again"
    );
}

#[test]
fn a_build_beside_a_document_loads_it_no_more_than_it_did() {
    let dir = fixture();
    let (path, mut rt) = long_runtime(&dir, 100);
    let folder = path.parent().unwrap().to_path_buf();
    let version = |rt: &Runtime<App>| rt.state.tab().pane().doc.as_ref().unwrap().version;
    // The loads in three seconds of changes to the document's folder.
    let build = |rt: &mut Runtime<App>| {
        let (mut loads, mut last) = (0, version(rt));
        for _ in 0..60 {
            rt.update(|s, tx| {
                s.handle_changes(std::slice::from_ref(&folder), tx);
            });
            rt.frame(0.05);
            loads += usize::from(version(rt) != last);
            last = version(rt);
        }
        loads
    };
    std::fs::write(&path, paragraphs(101)).unwrap();
    rt.update(|s, tx| {
        s.handle_changes(std::slice::from_ref(&path), tx);
    });
    rt.frame(0.12);
    assert_eq!(rt.state.tab().pane().doc.as_ref().unwrap().doc.blocks.len(), 101);
    assert_eq!(build(&mut rt), 0, "it was only just saved, and hasn't changed since");
    std::fs::remove_file(&path).unwrap();
    rt.update(|s, tx| {
        s.handle_changes(std::slice::from_ref(&path), tx);
    });
    for dt in [0.12, 0.4, 0.02] {
        rt.frame(dt);
    }
    assert!(rt.state.tab().pane().doc.as_ref().unwrap().error.is_some());
    let loads = build(&mut rt);
    assert!(loads <= 3, "nor is one that's gone looked for more often: {loads}");
}

#[test]
fn an_html_page_written_again_and_again_is_not_started_over_faster() {
    let dir = fixture();
    let page = crate::files::normalize(&dir.join("page.html"));
    std::fs::write(&page, "<p>Row</p>").unwrap();
    let mut rt = runtime(vec![page.clone()]);
    rt.state.tab_mut().panes[0].doc.as_mut().unwrap().html = true;
    let _ = crate::webview::take_reloaded();
    for n in 2..20 {
        std::fs::write(&page, "<p>Row</p>".repeat(n)).unwrap();
        rt.update(|s, tx| {
            s.handle_changes(std::slice::from_ref(&page), tx);
        });
        rt.frame(0.05);
        assert!(crate::webview::take_reloaded().is_empty(), "{n}");
    }
    rt.frame(0.12);
    assert_eq!(crate::webview::take_reloaded().len(), 1);
}

#[test]
fn an_html_page_written_in_the_same_tick_of_the_disks_clock_still_shows() {
    let dir = fixture();
    let page = crate::files::normalize(&dir.join("page.html"));
    let write = |text: &str, at: std::time::SystemTime| {
        std::fs::write(&page, text).unwrap();
        std::fs::File::options().write(true).open(&page).unwrap().set_modified(at).unwrap();
    };
    let now = std::time::SystemTime::now();
    write("<p>One</p>", now);
    let mut rt = runtime(vec![page.clone()]);
    rt.state.tab_mut().panes[0].doc.as_mut().unwrap().html = true;
    let _ = crate::webview::take_reloaded();
    let mut change = |path: &Path| {
        rt.update(|s, tx| {
            s.handle_changes(&[path.to_path_buf()], tx);
        });
        rt.frame(0.05);
        assert!(crate::webview::take_reloaded().is_empty(), "no faster than it was");
        rt.frame(0.06);
        crate::webview::take_reloaded().len()
    };
    write("<p>Two</p>", now);
    assert_eq!(change(&page), 1, "as long, and written at the same time");
    assert_eq!(change(page.parent().unwrap()), 0, "only its folder changed");
}

#[test]
fn find_looks_again_only_when_its_own_document_reloads() {
    let dir = fixture();
    let (path, mut rt) = long_runtime(&dir, 100);
    let other = crate::files::normalize(&dir.join("other.md"));
    std::fs::write(&other, paragraphs(5)).unwrap();
    rt.update(|s, tx| {
        s.open_in_front(&other, true, tx);
        s.run(Cmd::SelectTab(0), tx);
        s.run(Cmd::Find, tx);
        s.find.as_mut().unwrap().query.replace_text("Paragraph");
        s.find_changed(tx);
    });
    // The recents changed, which looks again too.
    rt.frame(0.02);
    let matches = |rt: &Runtime<App>| rt.state.find.as_ref().unwrap().matches.len();
    assert_eq!(matches(&rt), 100);
    let mut write = |path: &PathBuf, n: usize| {
        std::fs::write(path, paragraphs(n)).unwrap();
        // Only looking again finds any.
        let find = rt.state.find.as_mut().unwrap();
        (find.matches, find.current) = (Vec::new(), None);
        rt.update(|s, tx| {
            s.handle_changes(std::slice::from_ref(path), tx);
        });
        rt.frame(0.12);
        let shows = rt.state.tabs.iter().filter_map(|t| t.pane().doc.as_ref());
        assert!(shows.into_iter().any(|d| d.path == *path && d.doc.blocks.len() == n));
        matches(&rt)
    };
    assert_eq!(write(&other, 6), 0);
    assert_eq!(write(&path, 101), 101);
}

#[test]
fn a_document_slow_to_reload_is_reloaded_less_often() {
    let dir = fixture();
    let (path, mut rt) = long_runtime(&dir, 300);
    let blocks = |rt: &Runtime<App>| rt.state.tab().pane().doc.as_ref().unwrap().doc.blocks.len();
    let now = rt.state.clock;
    rt.state.tab_mut().panes[0].doc.as_mut().unwrap().rest = now + 0.5;
    for n in 301..310 {
        std::fs::write(&path, paragraphs(n)).unwrap();
        rt.update(|s, tx| {
            s.handle_changes(std::slice::from_ref(&path), tx);
        });
        rt.frame(0.05);
        assert_eq!(blocks(&rt), 300, "it rests");
    }
    rt.frame(0.06);
    assert_eq!(blocks(&rt), 309);
    let doc = rt.state.tab().pane().doc.as_ref().unwrap();
    assert!(doc.rest > rt.state.clock, "and rests again");
    let share = |took: f64| took / (took + crate::app::reload_rest(took));
    assert!(share(0.0003) < 0.04 && share(0.03) < 0.04);
    assert_eq!(crate::app::reload_rest(3.0), 1.0, "never put off for longer than that");
}

#[test]
fn a_toast_goes_on_its_own_but_waits_for_the_window() {
    let dir = fixture();
    let mut rt = runtime(vec![dir.join("README.md")]);
    rt.window_focus(true);
    rt.update(|s, tx| s.run(Cmd::CopyPath, tx));
    rt.frame(1.0 / 60.0);
    rt.frame(3.0);
    assert!(rt.state.toasts.front().is_some());
    rt.window_focus(false);
    rt.frame(0.01);
    rt.frame(10.0);
    assert!(rt.state.toasts.front().is_some(), "not behind another window");
    rt.window_focus(true);
    rt.frame(0.01);
    rt.frame(0.5);
    assert!(rt.state.toasts.front().is_some(), "it goes on from what was left");
    rt.frame(0.6);
    assert!(rt.state.toasts.front().is_none());

    let pane = rt.state.tab().pane().id;
    rt.update(|s, tx| s.open_link(pane, "gone.md", tx));
    assert_eq!(rt.state.toasts.front().unwrap().options, "Couldn’t find gone.md.");
    rt.frame(0.01);
    rt.frame(5.0);
    assert!(rt.state.toasts.front().is_some(), "a problem stays longer");
    rt.frame(1.1);
    assert!(rt.state.toasts.front().is_none());
}

#[test]
fn a_toast_goes_from_a_focused_window_whatever_covers_it() {
    let dir = fixture();
    let covers: [fn(&mut App, &mut rune::Tx); 3] =
        [|_, _| {}, |s, tx| s.run(Cmd::QuickOpen, tx), |s, tx| s.run(Cmd::Settings, tx)];
    for (i, cover) in covers.into_iter().enumerate() {
        let mut rt = runtime(vec![dir.join("README.md")]);
        rt.window_focus(true);
        rt.frame(1.0 / 60.0);
        assert!(rt.state.focused, "window {i} hears its focus");
        rt.update(|s, tx| {
            s.run(Cmd::CopyPath, tx);
            cover(s, tx);
        });
        rt.frame(1.0 / 60.0);
        rt.frame(8.0);
        assert!(rt.state.toasts.front().is_none(), "window {i}");
    }

    let mut rt = runtime(Vec::new());
    rt.update(|s, _| s.panel = Some(crate::app::Sheet::Settings));
    rt.frame(1.0 / 60.0);
    rt.window_focus(true);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.focused, "the Settings window hears its focus too");
}

#[test]
fn a_picture_lost_in_a_reload_gives_the_window_back() {
    let (dir, mut rt) = with_pictures("# Pictures\n\n![A](a.svg)\n");
    rt.on_key = Some(crate::ui::on_key);
    let path = crate::files::normalize(&dir.join("pictures.md"));
    let picture = crate::zoom::Zoomed { pane: rt.state.tab().pane().id, row: 1, index: 0 };
    rt.click(&picture.id());
    assert_eq!(rt.state.zoomed, Some(picture));
    std::fs::write(&path, "# Pictures\n\n![Gone](gone.svg)\n\nMore.\n").unwrap();
    rt.update(|s, tx| {
        s.handle_changes(std::slice::from_ref(&path), tx);
    });
    rt.frame(0.12);
    rt.frame(0.02);
    assert_eq!(rt.state.tab().pane().doc.as_ref().unwrap().doc.blocks.len(), 3, "it reloaded");
    assert_eq!(rt.state.zoomed, None);
    press(&mut rt, rune::Key::Command('t'), true);
    assert_eq!(rt.state.tabs.len(), 2, "the shortcuts work again");
}

#[test]
fn escape_closes_an_opened_picture_before_what_is_under_it() {
    let (_dir, mut rt) = with_pictures("# Pictures\n\n![A](a.svg)\n");
    let picture = crate::zoom::Zoomed { pane: rt.state.tab().pane().id, row: 1, index: 0 };
    rt.update(|s, tx| {
        s.run(Cmd::Find, tx);
        s.zoomed = Some(picture);
    });
    let escape = rune::KeyEvent { key: rune::Key::Escape, mods: rune::Mods::default() };
    rt.update(|s, tx| {
        crate::ui::on_key(s, &escape, tx);
    });
    assert!(rt.state.zoomed.is_none() && rt.state.find.is_some());
}

#[test]
fn an_unreadable_file_takes_the_focus_as_a_document_does() {
    let dir = fixture();
    let huge = std::fs::File::create(dir.join("huge.md")).unwrap();
    huge.set_len(crate::files::MAX_DOCUMENT_BYTES + 1).unwrap();
    std::fs::write(dir.join("links.md"), "[Too big](huge.md)\n").unwrap();
    let mut rt = runtime(vec![dir.join("links.md")]);
    rt.on_key = Some(crate::ui::on_key);
    rt.update(|s, _| s.prefs = crate::prefs::update(|p| p.sidebar_open = true));
    rt.frame(1.0 / 60.0);
    let width = rt.state.prefs.sidebar_width;
    let pane = rt.state.tab().pane().id;
    let load = |rt: &Runtime<App>| rt.state.tab().pane().doc.as_ref().and_then(|d| d.error);
    rt.update(|s, tx| s.open_link(pane, "huge.md", tx));
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    assert!(load(&rt).is_some(), "it can't be read");
    press(&mut rt, rune::Key::Right, false);
    assert_eq!(rt.state.prefs.sidebar_width, width, "the arrows don't resize the sidebar");
    let key = crate::reader::scroll_key(pane);
    assert!(rt.elements().iter().any(|e| e.focused && e.key.as_ref() == Some(&key)));
}

#[test]
fn find_starts_over_from_the_readers_place_in_another_pane() {
    let dir = fixture();
    let (_, mut rt) = long_runtime(&dir, 60);
    rt.update(|s, tx| {
        s.run(Cmd::ToggleSplit, tx);
        s.tab_mut().focus = 0;
        s.run(Cmd::Find, tx);
        s.find.as_mut().unwrap().query.replace_text("Paragraph");
        s.find_changed(tx);
        s.find_step(true, tx);
        s.find_step(true, tx);
    });
    rt.frame(1.0 / 60.0);
    let at = |rt: &Runtime<App>| rt.state.find.as_ref().and_then(|f| f.current);
    assert_eq!(at(&rt), Some(2));
    rt.update(|s, tx| {
        s.tab_mut().focus = 1;
        s.run(Cmd::Find, tx);
    });
    assert_eq!(rt.state.find.as_ref().unwrap().pane, rt.state.tab().panes[1].id);
    assert_eq!(at(&rt), Some(0));
    rt.update(|s, tx| s.find_step(true, tx));
    assert_eq!(at(&rt), Some(0), "the first step goes to it, not past it");
}

#[test]
fn a_search_field_the_companion_hid_leaves_the_keyboard_alone() {
    let dir = fixture();
    let app = App::new("test".into(), vec![dir.join("README.md")]);
    let env = Env { system_dark: false, scale: 2.0 };
    let mut rt = Runtime::new(app, crate::ui::view, (640.0, 420.0), env);
    rt.frame(0.0);
    rt.update(|s, tx| {
        s.set_folder(&dir);
        s.run(Cmd::Sidebar(crate::prefs::SidebarMode::Search), tx);
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.folder_search.query.focused);
    for _ in 0..2 {
        rt.update(|s, tx| s.run(Cmd::ToggleCompanion, tx));
        rt.frame(1.0 / 60.0);
        assert!(!rt.state.folder_search.query.focused);
    }
}

#[test]
fn a_files_filter_that_isnt_drawn_leaves_the_keyboard_alone() {
    use crate::prefs::SidebarMode;
    let dir = fixture();
    let mut rt = runtime(vec![dir.join("README.md")]);
    let hiders = [
        Cmd::ToggleSidebar,
        Cmd::Sidebar(SidebarMode::Files),
        Cmd::Sidebar(SidebarMode::Outline),
        Cmd::FindInFolder,
    ];
    for hide in hiders {
        rt.update(|s, tx| {
            s.set_folder(&dir);
            s.files_filter.focused = true;
            s.run(Cmd::ZoomIn, tx);
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.files_filter.focused, "still drawn before {hide:?}");
        rt.update(|s, tx| s.run(hide.clone(), tx));
        rt.frame(1.0 / 60.0);
        assert!(!rt.state.files_filter.focused, "after {hide:?}");
        if hide != Cmd::FindInFolder {
            let document = crate::reader::scroll_key(rt.state.tab().pane().id);
            let mut focused = None;
            rt.update(|_, tx| focused = tx.focused().map(str::to_owned));
            assert_eq!(focused, Some(document), "the document has the keys after {hide:?}");
        }
    }
}

#[test]
fn up_and_down_scroll_the_document_when_nothing_else_takes_them() {
    let dir = fixture();
    let (_, mut rt) = long_runtime(&dir, 300);
    press(&mut rt, rune::Key::Down, false);
    press(&mut rt, rune::Key::Down, false);
    rt.frame(1.0 / 60.0);
    assert_eq!(scrolled(&rt), 80.0);
    press(&mut rt, rune::Key::Up, false);
    rt.frame(1.0 / 60.0);
    assert_eq!(scrolled(&rt), 40.0);

    rt.update(|s, tx| s.run(Cmd::Find, tx));
    rt.frame(1.0 / 60.0);
    press(&mut rt, rune::Key::Down, false);
    rt.frame(1.0 / 60.0);
    assert_eq!(scrolled(&rt), 40.0, "a field keeps its arrows");
}

#[test]
fn the_sidebar_edge_takes_the_keyboard_and_escape_undoes_a_drag() {
    let dir = fixture();
    let mut rt = runtime(vec![dir.join("README.md")]);
    rt.on_key = Some(crate::ui::on_key);
    rt.update(|s, _| {
        s.prefs = crate::prefs::update(|p| {
            p.sidebar_open = true;
            p.sidebar_width = 240.0;
        })
    });
    rt.frame(1.0 / 60.0);
    rt.update(|_, tx| tx.focus("sidebar-resize", true));
    rt.frame(1.0 / 60.0);
    press(&mut rt, rune::Key::Right, false);
    assert_eq!(crate::prefs::get().sidebar_width, 248.0);
    press(&mut rt, rune::Key::Left, false);
    assert_eq!(crate::prefs::get().sidebar_width, 240.0);

    let (x, y) = rt.find("sidebar-resize").unwrap();
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_move(x + 60.0, y);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.prefs.sidebar_width, 300.0);
    press(&mut rt, rune::Key::Escape, false);
    assert_eq!(rt.state.prefs.sidebar_width, 240.0);
    assert_eq!(crate::prefs::get().sidebar_width, 240.0);
}

#[test]
fn showing_search_puts_the_keyboard_in_its_field() {
    use crate::prefs::SidebarMode;
    let dir = fixture();
    let mut rt = runtime(vec![dir.join("README.md")]);
    rt.update(|s, tx| {
        s.set_folder(&dir);
        s.run(Cmd::Sidebar(SidebarMode::Search), tx);
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.folder_search.query.focused);
    rt.update(|s, tx| s.run(Cmd::Sidebar(SidebarMode::Files), tx));
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.folder_search.query.focused);
}

/// How long a frame takes while a reply streams into a long chat in the companion.
/// `cargo test --release bench_companion_frame -- --ignored --nocapture`
#[test]
#[ignore]
fn bench_companion_frame() {
    let dir = fixture();
    let mut rt = runtime(vec![dir.join("README.md")]);
    for turns in [1, 20, 100] {
        rt.update_if(|s, _| {
            s.companion = Default::default();
            s.companion.bench_transcript(turns);
            true
        });
        rt.frame(1.0 / 60.0);
        let mut times = Vec::new();
        for _ in 0..60 {
            rt.update_if(|s, _| {
                s.companion.bench_word();
                true
            });
            let began = std::time::Instant::now();
            rt.frame(1.0 / 60.0);
            times.push(began.elapsed());
        }
        times.sort();
        eprintln!(
            "{turns:>3} turns: median {:?}, worst {:?} a frame",
            times[times.len() / 2],
            times[times.len() - 1]
        );
    }
}

/// How long find takes in a big document, the first time (flattening its texts) and after.
/// `MDOW_BENCH=big.md cargo test --release bench_find -- --ignored --nocapture`
#[test]
#[ignore]
fn bench_find() {
    let path = PathBuf::from(std::env::var("MDOW_BENCH").expect("MDOW_BENCH=path/to/big.md"));
    let doc = crate::app::LoadedDoc::load(&path, 1);
    for query in ["a", "as", "asy", "async", "async", "zzzq", "café"] {
        let mut times = Vec::new();
        let mut n = 0;
        for _ in 0..5 {
            let began = std::time::Instant::now();
            n = crate::reader::find(&doc, query).len();
            times.push(began.elapsed());
        }
        times.sort();
        eprintln!("{query:>6}: {n:>5} matches, first {:?}, best {:?}", times[4], times[0]);
    }
}

/// How long `App::poll` takes in a frame where nothing happens, with a big folder open in a
/// dozen tabs, a filter on the Files tree and a search in it.
/// `MDOW_BENCH_DIR=~/.cargo/registry/src cargo test --release bench_poll -- --ignored --nocapture`
#[test]
#[ignore]
fn bench_poll() {
    let dir = PathBuf::from(std::env::var("MDOW_BENCH_DIR").expect("MDOW_BENCH_DIR=folder"));
    let mut rt = runtime(Vec::new());
    rt.update(|s, tx| {
        s.set_folder(&dir);
        for _ in 0..11 {
            s.run(Cmd::NewTab, tx);
        }
        s.files_filter.replace_text("readme");
        s.run(Cmd::FindInFolder, tx);
        s.folder_search.query.replace_text("zzzq");
    });
    for i in 0..10 {
        rt.frame(i as f64 / 60.0);
    }
    let mut times = Vec::new();
    for i in 0..200 {
        rt.update_if(|s, tx| {
            let began = std::time::Instant::now();
            s.poll(1.0 + i as f64 / 60.0, tx);
            times.push(began.elapsed());
            false
        });
    }
    times.sort();
    eprintln!("poll: median {:?}, worst {:?}", times[times.len() / 2], times[times.len() - 1]);
}

/// How long files coming and going in a big folder hold the window up, with it open in one tab and
/// in a dozen: one at a time, then 200 made 10 ms apart. It writes in the folder: give it a copy.
/// `MDOW_BENCH_DIR=/tmp/docs cargo test --release bench_changes -- --ignored --nocapture`
#[test]
#[ignore]
fn bench_changes() {
    const FRAME: f64 = 1.0 / 60.0;
    let dir = PathBuf::from(std::env::var("MDOW_BENCH_DIR").expect("MDOW_BENCH_DIR=folder"));
    let new = dir.join("bench-changes");
    std::fs::create_dir_all(&new).unwrap();
    for tabs in [1, 12] {
        let mut rt = runtime(Vec::new());
        rt.update(|s, tx| {
            s.set_folder(&dir);
            for _ in 1..tabs {
                s.run(Cmd::NewTab, tx);
            }
        });
        rt.frame(FRAME);
        let mut step = |now: f64, changes: &[PathBuf]| {
            let mut took = 0.0;
            rt.update_if(|s, tx| {
                let began = std::time::Instant::now();
                if !changes.is_empty() {
                    s.handle_changes(changes, tx);
                }
                s.poll(now, tx);
                took = began.elapsed().as_secs_f64();
                false
            });
            took
        };
        let mut now = 1.0;
        let mut times = Vec::new();
        for i in 0..20 {
            let path = new.join("one.md");
            let done = if i % 2 == 0 {
                std::fs::write(&path, "# New\n")
            } else {
                std::fs::remove_file(&path)
            };
            done.unwrap();
            let mut took = step(now, &[path]);
            for _ in 0..30 {
                now += FRAME;
                std::thread::sleep(std::time::Duration::from_secs_f64(FRAME));
                took += step(now, &[]);
            }
            times.push(took * 1000.0);
        }
        times.sort_by(f64::total_cmp);
        let (start, mut made, mut total, mut worst) = (now, 0, 0.0, 0.0f64);
        while now < start + 4.0 {
            let until = (((now - start) / 0.01) as usize + 1).min(200);
            let paths: Vec<_> = (made..until).map(|i| new.join(format!("{i}.md"))).collect();
            for path in &paths {
                std::fs::write(path, "# New\n").unwrap();
            }
            made = until;
            let took = step(now, &paths);
            total += took;
            worst = worst.max(took);
            std::thread::sleep(std::time::Duration::from_secs_f64((FRAME - took).max(0.0)));
            now += took.max(FRAME);
        }
        for i in 0..made {
            std::fs::remove_file(new.join(format!("{i}.md"))).unwrap();
        }
        eprintln!(
            "{tabs:>2} tabs: a file {:.1} ms, best {:.1}; 200 in 2 s {:.0} ms, worst frame {:.1}",
            times[10],
            times[0],
            total * 1000.0,
            worst * 1000.0
        );
    }
    std::fs::remove_dir(&new).unwrap();
}

/// How long scanning a big folder takes, and filtering Quick Open's files over it.
/// `MDOW_BENCH_DIR=~/.cargo/registry/src cargo test --release bench_folder -- --ignored --nocapture`
#[test]
#[ignore]
fn bench_folder() {
    let dir = PathBuf::from(std::env::var("MDOW_BENCH_DIR").expect("MDOW_BENCH_DIR=folder"));
    let mut times = Vec::new();
    let mut scan = Default::default();
    for _ in 0..5 {
        let began = std::time::Instant::now();
        scan = crate::files::scan_folder(&dir);
        times.push(began.elapsed());
    }
    times.sort();
    let n = crate::files::count_files(&scan.tree);
    eprintln!(
        "scan: {n} documents, {} folders, best {:?}, median {:?}",
        scan.dirs.len(),
        times[0],
        times[2]
    );
    let mut app = App::new("bench".into(), Vec::new());
    app.tab_mut().scan = Some(scan.into());
    for query in ["", "r", "readme", "srcmd", "zzzq"] {
        let mut times = Vec::new();
        let mut n = 0;
        for _ in 0..5 {
            let began = std::time::Instant::now();
            n = crate::quick_open::items(&app, query).len();
            times.push(began.elapsed());
        }
        times.sort();
        eprintln!("quick open {query:>7}: {n} items, best {:?}, median {:?}", times[0], times[2]);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn the_more_menu_opens_picks_and_closes() {
    let dir = fixture();
    let mut rt = runtime(vec![dir.join("README.md")]);
    rt.click("more");
    rt.frame(1.0 / 60.0);
    assert!(rt.find("popup-item-split").is_some(), "Mdow draws the menu itself");
    rt.click("popup-item-split");
    rt.frame(1.0);
    assert_eq!(rt.state.tab().panes.len(), 2);
    assert!(rt.state.popup.is_none());

    rt.click("more");
    rt.frame(2.0);
    assert!(rt.state.popup.is_some());
    rt.key(rune::KeyEvent { key: rune::Key::Escape, mods: rune::Mods::default() });
    rt.frame(3.0);
    assert!(rt.state.popup.is_none(), "Escape closes it");
    assert_eq!(rt.state.tab().panes.len(), 2);
}

#[test]
fn a_launch_opens_the_paths_that_exist() {
    let dir = fixture();
    let readme = dir.join("README.md");
    let args = ["--flag", "README.md", "gone.md", "-NSDocumentRevisionsDebugMode", "guide"];
    assert_eq!(crate::paths_in(args, &dir), std::slice::from_ref(&readme));
    assert_eq!(crate::paths_in([readme.clone()], Path::new("/")), [readme]);
}

#[test]
fn settings_steppers_step_once_a_press_and_repeat_while_held() {
    let mut rt = runtime(vec![]);
    rt.state.prefs = crate::prefs::update(|p| p.text_size = 16.0);
    rt.update(|s, _| s.sheet = Some(crate::app::Sheet::Settings));
    let run = |rt: &mut Runtime<App>, seconds: f32| {
        for _ in 0..(seconds * 100.0).round() as usize {
            rt.frame(0.01);
        }
    };
    let key = |key| rune::KeyEvent { key, mods: rune::Mods::default() };
    let size = |rt: &Runtime<App>| rt.state.prefs.text_size;
    run(&mut rt, 1.0);

    let [x, y, w, h] = rt.presented("text-larger").unwrap().0;
    let at = (x + w / 2.0, y + h / 2.0);
    rt.pointer_down(at.0, at.1);
    run(&mut rt, 0.1);
    assert_eq!(size(&rt), 17.0, "on the way down");
    rt.pointer_up(at.0, at.1);
    run(&mut rt, 1.0);
    assert_eq!(size(&rt), 17.0, "once a click");

    rt.pointer_down(at.0, at.1);
    run(&mut rt, 0.35);
    assert_eq!(size(&rt), 18.0, "it waits before repeating");
    run(&mut rt, 0.35);
    let held = size(&rt);
    assert!((21.0..=24.0).contains(&held), "about every 60 ms after that: {held}");
    rt.pointer_up(at.0, at.1);
    run(&mut rt, 1.0);
    assert_eq!(size(&rt), held, "letting go stops it");

    for (k, name) in [(rune::Key::Text(" ".into()), "Space"), (rune::Key::Enter, "Return")] {
        let before = size(&rt);
        rt.update(|_, tx| tx.focus("text-smaller", true));
        run(&mut rt, 0.05);
        rt.key(key(k));
        run(&mut rt, 1.0);
        assert_eq!(size(&rt), before - 1.0, "{name} steps once");
    }

    let largest = crate::prefs::TEXT_SIZES.1;
    rt.state.prefs = crate::prefs::update(|p| p.text_size = largest - 1.0);
    run(&mut rt, 0.1);
    rt.pointer_down(at.0, at.1);
    run(&mut rt, 1.0);
    rt.pointer_up(at.0, at.1);
    assert_eq!(size(&rt), largest, "a held press stops at the end");
    run(&mut rt, 0.1);
    assert!(!rt.take_announcements().is_empty(), "each step is read out");
    rt.pointer_down(at.0, at.1);
    run(&mut rt, 1.0);
    rt.pointer_up(at.0, at.1);
    rt.update(|_, tx| tx.focus("text-larger", true));
    rt.key(key(rune::Key::Enter));
    run(&mut rt, 0.1);
    assert_eq!(rt.take_announcements(), [], "a button at its end does nothing");
}

/// Documents `Doc 0` to `Doc n - 1` of a last session.
fn session_docs(dir: &TempDir, n: usize) -> Vec<PathBuf> {
    let doc = |i| {
        let path = crate::files::normalize(&dir.join(format!("doc{i}.md")));
        std::fs::write(&path, format!("---\ntitle: Doc {i}\n---\n\nAs it was.\n")).unwrap();
        path
    };
    (0..n).map(doc).collect()
}

fn restored(paths: &[PathBuf]) -> Runtime<App> {
    let mut rt = runtime(Vec::new());
    rt.state = App::restore("test".into(), paths.to_vec());
    rt.frame(0.0);
    rt
}

fn opening(rt: &Runtime<App>) -> usize {
    use crate::files::ErrorKind::Opening;
    let docs = rt.state.tabs.iter().flat_map(|t| &t.panes).filter_map(|p| p.doc.as_ref());
    docs.filter(|d| d.error == Some(Opening)).count()
}

/// Runs frames until every document that's asked for has come: all of them, or the one in front.
fn wait_for_documents(rt: &mut Runtime<App>, all: bool) {
    use crate::files::ErrorKind::Opening;
    let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let waits = |rt: &Runtime<App>| {
        let front = rt.state.tab().panes.iter().filter_map(|p| p.doc.as_ref()?.error);
        front.into_iter().any(|e| e == Opening) || all && opening(rt) > 0
    };
    while waits(rt) {
        assert!(std::time::Instant::now() < until, "{} documents never came", opening(rt));
        std::thread::sleep(std::time::Duration::from_millis(1));
        rt.frame(0.0);
    }
}

fn shows(rt: &Runtime<App>, words: &str) -> bool {
    rt.elements().iter().any(|e| e.text.as_ref().is_some_and(|t| t.contains(words)))
}

#[test]
fn sixty_saved_tabs_start_with_one_read_and_the_rest_come() {
    let dir = fixture();
    let mut paths = session_docs(&dir, 60);
    let notes = crate::files::normalize(&dir.join("notes.txt"));
    std::fs::rename(std::mem::replace(&mut paths[7], notes.clone()), &notes).unwrap();
    let mut rt = restored(&paths);
    assert_eq!((rt.state.session(), rt.state.active), (paths.clone(), 59), "every tab, in order");
    assert_eq!((opening(&rt), rt.state.window_title()), (59, "Doc 59".into()));
    assert!(shows(&rt, "As it was."), "the one in front is in the first frame");
    rt.state.read_behind();
    wait_for_documents(&mut rt, true);
    assert_eq!((rt.state.session(), rt.state.active), (paths.clone(), 59));
    let kind = crate::recents::known().kind(&notes);
    assert_eq!(kind, crate::recents::Kind::File, "known to be a document, whatever its name");
    for i in 0..60 {
        rt.update(|s, tx| s.select_tab(i, tx));
        rt.frame(1.0 / 60.0);
        assert!(shows(&rt, "As it was."), "{i}");
        assert_eq!(rt.state.window_title(), format!("Doc {i}"));
    }
}

#[test]
fn a_restored_session_ends_up_as_if_each_document_was_opened() {
    let dir = fixture();
    let docs = session_docs(&dir, 5);
    let gone = |i: usize| dir.join(format!("gone{i}.md"));
    let pick = |list: &[usize]| list.iter().map(|i| docs[*i].clone()).collect::<Vec<_>>();
    let with_gone = vec![gone(0), docs[0].clone(), gone(1), docs[1].clone(), gone(2), gone(3)];
    for in_tabs in [true, false] {
        for session in [pick(&[0, 1, 2, 3, 4]), pick(&[0, 1, 0]), with_gone.clone(), vec![gone(0)]]
        {
            // Settings are kept by thread, so each starts afresh on its own.
            let state = |restore: bool| {
                let session = session.clone();
                let run = move || {
                    crate::prefs::update(|p| p.open_in_tabs = in_tabs);
                    let rt = if restore {
                        let mut rt = restored(&session);
                        rt.state.read_behind();
                        wait_for_documents(&mut rt, true);
                        rt
                    } else {
                        runtime(session.into_iter().filter(|p| p.exists()).collect())
                    };
                    let s = &rt.state;
                    let back = |t: &crate::app::Tab| {
                        t.pane().back.iter().map(|l| l.path.clone()).collect::<Vec<_>>()
                    };
                    let recents: Vec<_> =
                        s.prefs.recents.iter().filter(|p| p.exists()).cloned().collect();
                    let backs: Vec<_> = s.tabs.iter().map(back).collect();
                    (s.session(), s.active, s.window_title(), backs, recents)
                };
                std::thread::spawn(run).join().unwrap()
            };
            assert_eq!(state(true), state(false), "in tabs: {in_tabs}, {session:?}");
        }
    }
}

/// What the window's threads read from now on, kept from it as a slow disk would.
struct HeldReads {
    window: std::sync::mpsc::Sender<crate::app::Read>,
    held: std::sync::mpsc::Receiver<crate::app::Read>,
}

impl HeldReads {
    fn hold(rt: &mut Runtime<App>) -> HeldReads {
        let (tell, held) = std::sync::mpsc::channel();
        HeldReads { window: std::mem::replace(&mut rt.state.reads.0, tell), held }
    }

    fn give_back(self, rt: &mut Runtime<App>) {
        let HeldReads { window, held } = self;
        rt.state.reads.0 = window.clone();
        // Until the last thread that tells it is done.
        std::thread::spawn(move || held.into_iter().for_each(|read| drop(window.send(read))));
    }
}

#[test]
fn a_match_in_a_document_thats_still_being_read_opens_at_once() {
    let dir = fixture();
    let paths = session_docs(&dir, 3);
    std::fs::write(&paths[1], "Needle.\n\nNeedle.\n\nNeedle.\n").unwrap();
    let mut rt = restored(&paths);
    let _reads = HeldReads::hold(&mut rt);
    rt.update(|s, tx| {
        s.run(Cmd::SelectTab(1), tx);
        s.set_folder(&dir);
        s.run(Cmd::FindInFolder, tx);
        s.folder_search.query.replace_text("needle");
    });
    finish_search(&mut rt);
    assert_eq!(opening(&rt), 2);
    rt.update(|s, tx| crate::folder_search::open_hit(s, &paths[1], 2, false, tx));
    let find = rt.state.find.as_ref().unwrap();
    assert_eq!((find.matches.len(), find.current, opening(&rt)), (3, Some(2), 1));
    assert!(rt.state.tab().pane().back.is_empty(), "it was here already");
}

#[test]
fn a_document_changed_while_it_was_being_read_shows_at_once() {
    let dir = fixture();
    let paths = session_docs(&dir, 3);
    let mut rt = restored(&paths);
    let HeldReads { window, held } = HeldReads::hold(&mut rt);
    rt.state.read_behind();
    let early = [held.recv().unwrap(), held.recv().unwrap()];
    // One is shorter now, and one is as long and written at the same time.
    let at = std::fs::metadata(&paths[1]).unwrap().modified().unwrap();
    std::fs::write(&paths[0], "Now.\n").unwrap();
    let as_long = std::fs::read_to_string(&paths[1]).unwrap().replace("As it was", "It is now");
    std::fs::write(&paths[1], as_long).unwrap();
    std::fs::File::options().write(true).open(&paths[1]).unwrap().set_modified(at).unwrap();
    rt.update(|s, tx| {
        s.handle_changes(&paths[..2], tx);
    });
    early.into_iter().for_each(|read| window.send(read).unwrap());
    rt.frame(1.0 / 60.0);
    let state = |rt: &Runtime<App>| -> Vec<(String, u64)> {
        let docs = rt.state.tabs[..2].iter().map(|t| t.pane().doc.as_ref().unwrap());
        docs.map(|d| (crate::reader::plain_text(&d.doc), d.version)).collect()
    };
    let shown = state(&rt);
    assert_eq!([shown[0].0.as_str(), shown[1].0.as_str()], ["Now.", "It is now."]);
    for _ in 0..4 {
        rt.frame(0.4);
    }
    assert_eq!(state(&rt), shown, "loaded once more, and only once");
}

/// Stands in for a share that stops answering, in the app's own reading: the thread is held up
/// for good after its first document, and what's asked for since never comes.
#[test]
fn a_document_that_never_comes_holds_nothing_up() {
    let dir = fixture();
    let paths = session_docs(&dir, 5);
    let mut rt = restored(&paths);
    let (_hold, held) = std::sync::mpsc::channel::<()>();
    let (woken, wakes) = std::sync::mpsc::channel();
    let ends = std::sync::Mutex::new((woken, held));
    rt.state.waker = Some(std::sync::Arc::new(move || {
        let (woken, held) = &*ends.lock().unwrap();
        let _ = woken.send(());
        let _ = held.recv();
    }));
    rt.state.read_behind();
    wakes.recv().unwrap();
    rt.frame(1.0 / 60.0);
    assert_eq!(opening(&rt), 3, "the first is in before the next is read");
    // If the window looked at one of them itself, it would find it gone.
    paths[1..4].iter().for_each(|p| std::fs::remove_file(p).unwrap());
    let reads = HeldReads::hold(&mut rt);

    let started = std::time::Instant::now();
    rt.update(|s, tx| s.run(Cmd::SelectTab(1), tx));
    rt.frame(1.0 / 60.0);
    let waits = |rt: &Runtime<App>| shows(rt, "slow to answer") && !shows(rt, "not found");
    assert!(waits(&rt), "neither a new tab, nor an empty document, nor one that's gone");
    assert_eq!(rt.state.window_title(), "doc1.md");
    rt.update(|s, tx| {
        s.handle_changes(&[paths[1].clone(), dir.to_path_buf()], tx);
    });
    for cmd in [Cmd::Reload, Cmd::Find, Cmd::ToggleSplit, Cmd::ZoomIn, Cmd::ToggleSplit] {
        rt.update(|s, tx| s.run(cmd, tx));
        rt.frame(1.0);
        assert!(waits(&rt));
    }
    // Another document in its place goes back to it.
    rt.update(|s, tx| s.open_in_front(&dir.join("README.md"), false, tx));
    rt.frame(1.0 / 60.0);
    assert!(shows(&rt, "Usage"));
    rt.update(|s, tx| s.run(Cmd::Back, tx));
    rt.frame(1.0 / 60.0);
    assert!(waits(&rt));
    assert_eq!(rt.state.session(), paths, "it isn't lost by quitting now");
    // Its tab closes, and the one after it comes forward, which waits as well.
    rt.update(|s, tx| s.run(Cmd::CloseTab, tx));
    rt.frame(1.0 / 60.0);
    assert!(waits(&rt));
    assert_eq!(rt.state.window_title(), "doc2.md");
    rt.update(|s, tx| s.run(Cmd::SelectTab(3), tx));
    rt.frame(1.0 / 60.0);
    assert!(shows(&rt, "As it was."));
    let took = started.elapsed();
    assert!(took < std::time::Duration::from_secs(20), "{took:?}");

    // It answers after all, with a document in front that's gone by then.
    rt.update(|s, tx| s.run(Cmd::SelectTab(1), tx));
    reads.give_back(&mut rt);
    wait_for_documents(&mut rt, false);
    assert!(shows(&rt, "Document not found"));
    assert_eq!(rt.state.session()[1], paths[2]);
}

#[test]
fn a_document_changed_while_it_was_being_read_shows_as_it_is_now() {
    for what in ["nothing", "told", "reload"] {
        let dir = fixture();
        let paths = session_docs(&dir, 3);
        let mut rt = restored(&paths);
        let reads = HeldReads::hold(&mut rt);
        for i in [0, 1] {
            rt.update(|s, tx| s.select_tab(i, tx));
            rt.frame(0.0);
        }
        rt.update(|s, tx| s.run(Cmd::ToggleSplit, tx));
        rt.frame(0.0);
        // Both have been read, and the window hasn't heard yet.
        let read: Vec<_> = (0..2).map(|_| reads.held.recv().unwrap()).collect();
        for path in &paths[..if what == "nothing" { 0 } else { 2 }] {
            std::fs::write(path, "It is now.\n").unwrap();
            // Later than before, however coarse the disk's times are.
            let later = std::time::SystemTime::now() + std::time::Duration::from_secs(10);
            std::fs::File::options().write(true).open(path).unwrap().set_modified(later).unwrap();
        }
        rt.update(|s, tx| {
            // The system says so, or the reader asks.
            match what {
                "told" => s.handle_changes(&paths[..2], tx),
                "reload" => s.run(Cmd::Reload, tx),
                _ => {}
            }
        });
        read.into_iter().for_each(|read| reads.window.send(read).unwrap());
        reads.give_back(&mut rt);
        wait_for_documents(&mut rt, true);
        rt.frame(0.4);
        let panes = rt.state.tabs.iter().take(2).flat_map(|t| &t.panes);
        let texts = panes.map(|p| crate::reader::plain_text(&p.doc.as_ref().unwrap().doc));
        let texts: Vec<_> = texts.map(|t| t.trim().to_string()).collect();
        let now = if what == "nothing" { "As it was." } else { "It is now." };
        assert_eq!(texts, [now; 3], "{what}: in a tab, and in both panes of a split");
    }
}

#[test]
fn a_document_opened_while_it_was_being_read_is_kept_as_it_is_on_the_disk() {
    let dir = fixture();
    let paths = session_docs(&dir, 4);
    let mut rt = restored(&paths);
    // A share that answers nobody but the window.
    let _reads = HeldReads::hold(&mut rt);
    let text = |rt: &Runtime<App>, tab: usize| {
        let doc = rt.state.tabs[tab].pane().doc.as_ref().unwrap();
        doc.error.map_or(crate::reader::plain_text(&doc.doc), |e| format!("{e:?}"))
    };
    rt.update(|s, tx| s.select_tab(0, tx));
    rt.frame(0.0);
    assert_eq!(text(&rt, 0), "Opening");
    rt.update(|s, tx| s.run(Cmd::CloseTab, tx));
    rt.update(|s, tx| s.open_in_front(&paths[0], true, tx));
    // And one that another tab still waits for.
    rt.update(|s, tx| s.open_in_front(&paths[1], true, tx));
    rt.frame(0.0);
    assert_eq!((text(&rt, 0).trim(), opening(&rt)), ("As it was.", 1), "that tab has it too");

    for path in &paths[..2] {
        std::fs::write(path, "It is now.\n").unwrap();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(10);
        std::fs::File::options().write(true).open(path).unwrap().set_modified(later).unwrap();
    }
    rt.update(|s, tx| {
        s.handle_changes(&paths[..2], tx);
    });
    for _ in 0..5 {
        rt.frame(0.2);
    }
    for tab in [0, 3, 4] {
        assert_eq!(text(&rt, tab).trim(), "It is now.", "{tab}");
    }
    rt.update(|s, tx| s.run(Cmd::ToggleSplit, tx));
    rt.update(|s, tx| s.open_in_front(&dir.join("README.md"), false, tx));
    rt.update(|s, tx| s.run(Cmd::Back, tx));
    rt.frame(0.0);
    assert_eq!(opening(&rt), 1, "only the one that nobody has opened");
}

#[test]
fn back_to_a_document_that_a_saved_tab_waits_for_is_where_it_was_read() {
    let dir = fixture();
    let paths = session_docs(&dir, 2);
    std::fs::write(&paths[0], tall(0, 200)).unwrap();
    let mut rt = restored(&paths);
    let reads = HeldReads::hold(&mut rt);
    rt.update(|s, tx| s.open_in_front(&paths[0], false, tx));
    rt.frame(0.02);
    let before = read_into(&mut rt, 6130.0);
    rt.update(|s, tx| s.open_in_front(&dir.join("README.md"), false, tx));
    rt.frame(0.02);
    rt.update(|s, tx| s.run(Cmd::Back, tx));
    rt.frame(0.02);
    rt.update(|s, tx| s.run(Cmd::ToggleSplit, tx));
    rt.frame(0.02);
    reads.give_back(&mut rt);
    wait_for_documents(&mut rt, false);
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(reading(&rt), before);
}

#[test]
fn the_document_in_front_is_in_the_first_frame_though_an_earlier_tab_has_it() {
    let dir = fixture();
    let mut paths = session_docs(&dir, 2);
    let notes = crate::files::normalize(&dir.join("notes.txt"));
    std::fs::rename(std::mem::replace(&mut paths[0], notes.clone()), &notes).unwrap();
    paths.push(notes.clone());
    let mut rt = runtime(Vec::new());
    rt.state = App::restore("test".into(), paths.clone());
    let kind = crate::recents::known().kind(&notes);
    let _reads = HeldReads::hold(&mut rt);
    rt.frame(0.0);
    assert!(shows(&rt, "As it was."));
    assert_eq!((rt.state.session(), rt.state.active), (paths[..2].to_vec(), 0));
    assert_eq!((opening(&rt), kind), (1, crate::recents::Kind::File));
}

#[test]
fn documents_are_read_in_the_window_when_there_can_be_no_thread() {
    let dir = fixture();
    let mut rt = restored(&session_docs(&dir, 4));
    crate::app::NO_READ_THREAD.set(true);
    rt.update(|s, tx| s.select_tab(1, tx));
    rt.frame(0.0);
    assert!(shows(&rt, "As it was."));
    rt.state.read_behind();
    rt.frame(0.0);
    crate::app::NO_READ_THREAD.set(false);
    assert_eq!(opening(&rt), 0);
}

/// Does `act` to files, unless they're gone. Windows may refuse while one is being read.
fn act_on_files(act: &dyn Fn() -> std::io::Result<()>) {
    let done = (0..500).any(|_| {
        let done = act().map_or_else(|e| e.kind() == std::io::ErrorKind::NotFound, |()| true);
        if !done {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        done
    });
    assert!(done, "{:?}", act());
}

/// SplitMix64.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % n as u64) as usize
    }
}

/// The thread reading behind the window, let go one document at a time.
struct Behind {
    left: usize,
    started: bool,
    read: std::sync::mpsc::Receiver<()>,
    go: std::sync::mpsc::Sender<()>,
}

impl Behind {
    fn start(rt: &mut Runtime<App>) -> Behind {
        let ((told, read), (go, wait)) =
            (std::sync::mpsc::channel(), std::sync::mpsc::channel::<()>());
        let ends = std::sync::Mutex::new((told, wait));
        rt.state.waker = Some(std::sync::Arc::new(move || {
            let (told, wait) = &*ends.lock().unwrap();
            let _ = told.send(());
            let _ = wait.recv();
        }));
        rt.state.read_behind();
        rt.state.waker = None;
        let gone = rt.state.session().iter().filter(|p| !p.exists()).count();
        let mut behind = Behind { left: opening(rt), started: false, read, go };
        // It has looked for them all, and told of those that are gone, before anything else.
        (0..gone.max(1)).for_each(|_| behind.next());
        rt.frame(0.0);
        behind
    }

    /// Has the next document read, and waits until it has been.
    fn next(&mut self) {
        if self.left > 0 {
            if std::mem::replace(&mut self.started, true) {
                self.go.send(()).unwrap();
            }
            self.read.recv().unwrap();
            self.left -= 1;
        }
    }
}

/// Runs frames until every document that's here is up to date: one rests a second at most after a
/// reload, and one that's gone shows for a moment longer. Another may land in the last of them.
fn catch_up(rt: &mut Runtime<App>) {
    loop {
        let before = opening(rt);
        for _ in 0..5 {
            rt.frame(0.4);
        }
        if opening(rt) == before {
            return;
        }
    }
}

/// The first row on the page in front, and how far below the page's top it starts. How far the page
/// is scrolled says less: rows above that were never drawn count towards it with a guessed height.
fn top_row(rt: &Runtime<App>) -> (u32, f32) {
    let pane = rt.state.tab().pane();
    let doc = pane.doc.as_ref().unwrap();
    let all = rt.elements();
    let rect = |key: String| {
        all.iter().find(|e| !e.exiting && e.key.as_ref() == Some(&key)).map(|e| e.rect)
    };
    let page = rect(crate::reader::scroll_key(pane.id)).unwrap()[1];
    let on_page = |row: &u32| {
        let [_, y, _, h] = rect(crate::reader::row_key(pane.id, *row))?;
        (y + h > page + 0.5).then(|| (*row, (y - page).round()))
    };
    doc.rows.iter().find_map(on_page).unwrap()
}

/// What a reader would find: each tab's documents, with their text and place, and the session.
fn found_in(rt: &mut Runtime<App>, dir: &Path, been_gone: &HashSet<PathBuf>) -> Vec<String> {
    let short = |p: &Path| p.strip_prefix(dir).unwrap_or(p).display().to_string();
    let mut out = Vec::new();
    let active = rt.state.active;
    for i in 0..rt.state.tabs.len() {
        rt.update(|s, tx| s.select_tab(i, tx));
        for _ in 0..20 {
            rt.frame(1.0 / 60.0);
        }
        let tab = rt.state.tab();
        out.push(format!("{i}: {} focus {}", rt.state.window_title(), tab.focus));
        for pane in &tab.panes {
            let been = |list: &[crate::app::Location]| -> Vec<_> {
                list.iter().map(|l| (short(&l.path), l.row, l.offset.round())).collect()
            };
            let Some(d) = pane.doc.as_ref() else { continue };
            let text = crate::reader::plain_text(&d.doc).replace("a word or two. ", "");
            let error = d.error;
            let (back, forward) = (been(&pane.back), been(&pane.forward));
            out.push(format!("  {} {error:?} {back:?} {forward:?} {text:?}", short(&d.path)));
        }
        let there = tab.pane().doc.as_ref().is_some_and(|d| d.error.is_none());
        out.push(format!("  at {:?}", there.then(|| top_row(rt))));
    }
    let s = &rt.state;
    let list = |paths: &[PathBuf]| paths.iter().map(|p| short(p)).collect::<Vec<_>>();
    // One that's gone at a restart moves up in the recents: nobody sees that unless it comes back.
    let recents = s.prefs.recents.iter().filter(|p| p.exists() && !been_gone.contains(*p));
    let recents: Vec<_> = recents.cloned().collect();
    out.push(format!("front {active}, session {:?}", list(&s.session())));
    out.push(format!("recents {:?}, zoom {}", list(&recents), s.prefs.zoom));
    out
}

/// A pane as it is before everything is in: its document, and its text, unless that's still to
/// come. For the one in front, where it's scrolled to.
#[derive(Debug, PartialEq)]
struct Page {
    path: Option<PathBuf>,
    text: Option<String>,
    at: Option<(u32, f32)>,
}

impl Page {
    /// Whether this is what `first` shows, where all was read first, or still to come.
    fn agrees(&self, first: &Page) -> bool {
        self.path == first.path && (self.text.is_none() || self == first)
    }
}

fn pages(rt: &Runtime<App>, dir: &Path) -> Vec<Page> {
    let panes = || rt.state.tabs.iter().flat_map(|t| &t.panes);
    let front = rt.state.tab().pane().id;
    let page = |pane: &crate::app::Pane| {
        let Some(d) = pane.doc.as_ref() else { return Page { path: None, text: None, at: None } };
        let opening = d.error == Some(crate::files::ErrorKind::Opening);
        let mut same = panes().filter_map(|p| p.doc.as_ref()).filter(|o| o.path == d.path);
        let text = match d.error {
            // Nobody waits for what's already here.
            Some(_) if opening && same.all(|o| o.error == d.error) => None,
            Some(error) => Some(format!("{error:?}")),
            None => Some(crate::reader::plain_text(&d.doc).replace("a word or two. ", "")),
        };
        let path = Some(d.path.strip_prefix(dir).unwrap_or(&d.path).to_path_buf());
        let at = (pane.id == front && d.error.is_none()).then(|| top_row(rt));
        Page { path, text, at }
    };
    panes().map(page).collect()
}

/// A last session, and a reader's random doings in it, up to `steps`. With `behind`, documents
/// are read behind the window, and come at random times; without, all are read first, as
/// `App::new` does and always has. A page is drawn before it's scrolled or searched in, or a link
/// in it followed: nobody can do that with one that isn't there. Returns what each first frame
/// and some of the steps show, and what there is at the end.
fn random_session(seed: u64, steps: usize, behind: bool) -> (Vec<Vec<Page>>, Vec<String>) {
    let dir = TempDir::new("restored");
    let dir: &Path = &crate::files::normalize(&dir);
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    let (mut dice, mut held) = (Dice(seed), Dice(!seed));
    let mut stamp = 0;
    // Each write has a time of its own, however coarse the disk's are.
    let mut write = |path: &Path, what: &str| {
        stamp += 1;
        let part =
            |i| format!("## Part {i}\n\n{what} {stamp}, {}\n\n", "a word or two. ".repeat(40));
        std::fs::write(path, (0..12).map(part).collect::<String>()).unwrap();
        let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000 + stamp * 10);
        std::fs::File::options().write(true).open(path).unwrap().set_modified(at).unwrap();
    };
    let docs: Vec<PathBuf> = (0..9)
        .map(|i| dir.join(if i % 3 == 2 { format!("sub/doc{i}.md") } else { format!("doc{i}.md") }))
        .collect();
    docs.iter().for_each(|p| write(p, "As it was"));
    let in_tabs = dice.roll(8) > 0;
    crate::prefs::update(|p| p.open_in_tabs = in_tabs);

    let open = |session: Vec<PathBuf>, seen: &mut Vec<Vec<Page>>| {
        let key = format!("restored {seed} {behind}");
        let mut rt = runtime(Vec::new());
        rt.state = if behind {
            App::restore(key, session)
        } else {
            App::new(key, session.into_iter().filter(|p| p.exists()).collect())
        };
        // The page in front is in the first frame, without waiting for a thread.
        let reads = behind.then(|| HeldReads::hold(&mut rt));
        rt.update(|_, _| {});
        rt.frame(0.0);
        let front = rt.state.tab().pane().path().and_then(|p| p.strip_prefix(dir).ok());
        let mut page = pages(&rt, dir);
        page.retain(|p| p.at.is_some() || p.path.as_deref() == front);
        assert!(page.iter().all(|p| p.path.is_none() || p.text.is_some()), "{seed}: {page:?}");
        seen.push(page);
        if let Some(reads) = reads {
            reads.give_back(&mut rt);
        }
        let thread = behind.then(|| Behind::start(&mut rt));
        (rt, thread)
    };
    let n = 2 + dice.roll(7);
    let first: Vec<PathBuf> = (0..n)
        .map(|_| if dice.roll(12) == 0 { dir.join("gone.md") } else { docs[dice.roll(9)].clone() })
        .collect();
    let mut seen = Vec::new();
    let (mut rt, mut thread) = open(first, &mut seen);
    let mut closed = None;
    let mut away: Option<HeldReads> = None;
    let mut been_gone = HashSet::new();
    let there = |rt: &mut Runtime<App>, away: &mut Option<HeldReads>| {
        if let Some(reads) = away.take() {
            reads.give_back(rt);
        }
        wait_for_documents(rt, false);
        catch_up(rt);
    };

    for _ in 0..steps {
        let (session, any) = (rt.state.session(), docs[dice.roll(9)].clone());
        // One that's open, more often than not.
        let doc = session.get(dice.roll(2 * session.len().max(1))).cloned().unwrap_or(any);
        let (what, i, tabs) = (dice.roll(27), dice.roll(100), rt.state.tabs.len());
        let mut told = Vec::new();
        let mut cmd = None;
        match what {
            0..=5 => rt.update(|s, tx| s.select_tab(i % tabs, tx)),
            6 if tabs > 1 => {
                closed = rt.state.tab().pane().path().map(Path::to_path_buf);
                cmd = Some(Cmd::CloseTab);
            }
            7 => cmd = Some(Cmd::Open(vec![doc])),
            8 => {
                // From Quick Open.
                let again = closed.take().unwrap_or(doc);
                rt.update(|s, tx| s.open_in_front(&again, i % 2 == 0, tx));
            }
            9 => cmd = Some(Cmd::ToggleSplit),
            10 => cmd = Some(Cmd::Reload),
            11 => cmd = Some([Cmd::ZoomIn, Cmd::ZoomOut, Cmd::ActualSize][i % 3].clone()),
            12 | 13 => cmd = Some(if i % 3 == 0 { Cmd::Forward } else { Cmd::Back }),
            14 => cmd = Some(Cmd::NewTab),
            15 => {
                there(&mut rt, &mut away);
                if rt.state.tab().pane().doc.as_ref().is_some_and(|d| d.error.is_none()) {
                    scroll_to(&mut rt, (i * 13) as f32);
                }
            }
            16 => {
                there(&mut rt, &mut away);
                let id = rt.state.tab().pane().id;
                let part = Some(format!("part-{}", i % 12));
                rt.update(|s, tx| s.open_document(id, &doc, part, i % 2 == 0, tx));
            }
            17 => {
                there(&mut rt, &mut away);
                rt.update(|s, tx| {
                    s.run(Cmd::Find, tx);
                    if let Some(find) = s.find.as_mut() {
                        find.query.replace_text(["word", "part 7", "was"][i % 3]);
                        s.find_changed(tx);
                        s.run(Cmd::FindNext, tx);
                    }
                });
            }
            18 | 23 => {
                write(&doc, "Edited");
                told.push(doc);
            }
            19 => {
                act_on_files(&|| std::fs::remove_file(&doc));
                been_gone.insert(doc.clone());
                told.push(doc);
            }
            20 => {
                let to = docs[i % 9].clone();
                act_on_files(&|| std::fs::rename(&doc, &to));
                been_gone.extend([doc.clone(), to.clone()]);
                told.extend([doc, to]);
            }
            21 => {
                // As a branch checked out does: other documents under the same names.
                act_on_files(&|| std::fs::remove_dir_all(dir.join("old")));
                act_on_files(&|| std::fs::rename(dir.join("sub"), dir.join("old")));
                std::fs::create_dir(dir.join("sub")).unwrap();
                docs.iter().skip(2).step_by(3).skip(i % 2).for_each(|p| write(p, "Another"));
                been_gone.extend(docs.iter().skip(2).step_by(3).cloned());
                told.push(dir.join("sub"));
            }
            22 => {
                // Quit and started again, from what the settings have.
                let key = std::mem::replace(&mut rt.state.key, crate::windows::MAIN.into());
                rt.state.save_session();
                rt.state.key = key;
                let saved = crate::prefs::get().session;
                assert_eq!(saved, [rt.state.session()], "seed {seed}");
                away = None;
                (rt, thread) = open(saved.into_iter().next().unwrap(), &mut seen);
            }
            24 | 25 if session.len() > 1 => {
                // Opens what an earlier tab has, reads on in it, follows a link and comes back.
                let doc = &session[i % (session.len() - 1)];
                let id = rt.state.tab().pane().id;
                rt.update(|s, tx| s.open_document(id, doc, None, false, tx));
                there(&mut rt, &mut away);
                if rt.state.tab().pane().doc.as_ref().is_some_and(|d| d.error.is_none()) {
                    scroll_to(&mut rt, 100.0 + (i * 13) as f32);
                }
                rt.update(|s, tx| s.open_document(id, &docs[i % 9], None, false, tx));
                rt.frame(1.0 / 60.0);
                if behind {
                    away = Some(HeldReads::hold(&mut rt));
                }
                rt.update(|s, tx| s.run(Cmd::Back, tx));
                rt.frame(1.0 / 60.0);
                there(&mut rt, &mut away);
                seen.push(pages(&rt, dir));
            }
            26 if tabs > 1 => {
                // Closes a tab, opens its document again from Quick Open, and edits it elsewhere.
                rt.update(|s, tx| s.select_tab(i % (tabs - 1), tx));
                let again = rt.state.tab().pane().path().map(Path::to_path_buf);
                rt.update(|s, tx| s.run(Cmd::CloseTab, tx));
                if let Some(doc) = again {
                    rt.update(|s, tx| s.open_in_front(&doc, true, tx));
                    rt.frame(1.0 / 60.0);
                    write(&doc, "Edited");
                    rt.update(|s, tx| {
                        s.handle_changes(&[doc], tx);
                    });
                    catch_up(&mut rt);
                    seen.push(pages(&rt, dir));
                }
            }
            _ => {}
        }
        if let Some(cmd) = cmd {
            rt.update(|s, tx| s.run(cmd, tx));
        }
        if !told.is_empty() {
            // The system says so a little later.
            if i % 4 == 0 {
                rt.frame(0.0);
            }
            rt.update(|s, tx| {
                s.handle_changes(&told, tx);
            });
        }
        if let Some(thread) = thread.as_mut() {
            if held.roll(3) == 0 {
                thread.next();
            }
            // One asked for by itself comes at once, or some steps later.
            match held.roll(4) {
                0 if away.is_none() => away = Some(HeldReads::hold(&mut rt)),
                1 => {
                    if let Some(reads) = away.take() {
                        reads.give_back(&mut rt);
                    }
                }
                _ => {}
            }
        }
        if i % 5 > 0 {
            rt.frame([0.0, 1.0 / 60.0, 0.12, 0.4][i % 4]);
        }
        if i % 3 == 0 {
            catch_up(&mut rt);
            seen.push(pages(&rt, dir));
        }
    }

    if let Some(thread) = thread.as_mut() {
        (0..thread.left).for_each(|_| thread.next());
    }
    there(&mut rt, &mut away);
    wait_for_documents(&mut rt, true);
    catch_up(&mut rt);
    (seen, found_in(&mut rt, dir, &been_gone))
}

#[test]
fn whatever_a_reader_does_documents_read_behind_end_up_as_if_read_first() {
    let number = |name: &str| std::env::var(name).ok().and_then(|n| n.parse::<u64>().ok());
    let (from, cases) = (number("MDOW_SEED").unwrap_or(1), number("MDOW_CASES").unwrap_or(100));
    let next = std::sync::atomic::AtomicU64::new(from);
    let run = |seed, steps, behind| {
        // Settings are kept by thread, so each window has its own.
        std::thread::spawn(move || random_session(seed, steps, behind)).join().unwrap()
    };
    std::thread::scope(|scope| {
        for _ in 0..std::thread::available_parallelism().map_or(2, |n| n.get().min(4)) {
            scope.spawn(|| {
                loop {
                    let seed = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if seed >= from + cases {
                        break;
                    }
                    let steps = 5 + seed as usize % 30;
                    let (behind, first) = (run(seed, steps, true), run(seed, steps, false));
                    assert_eq!(behind.0.len(), first.0.len(), "MDOW_SEED={seed}");
                    for (n, (behind, first)) in behind.0.iter().zip(&first.0).enumerate() {
                        let agree = behind.iter().zip(first).all(|(b, f)| b.agrees(f));
                        let agree = agree && behind.len() == first.len();
                        assert!(agree, "MDOW_SEED={seed}, look {n}: {behind:?} for {first:?}");
                    }
                    let (behind, first) = (behind.1, first.1);
                    for (behind, first) in behind.iter().zip(&first) {
                        assert_eq!(behind, first, "MDOW_SEED={seed}");
                    }
                    assert_eq!(behind.len(), first.len(), "MDOW_SEED={seed}");
                }
            });
        }
    });
}
