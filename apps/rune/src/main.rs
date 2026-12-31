//! Mdow on Rune: the reader, its chrome and behaviour, drawn by Rune's GPU renderer on Linux,
//! the Mac and Windows.
//!
//! `cargo run -- README.md docs/` opens a window. Rune's headless tools work too:
//! `cargo run -- --snap out.png --size 1200x800 README.md` renders the window without one.

// Without this Windows opens a console beside the window.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod actions;
mod app;
mod companion;
mod doc;
mod export;
mod files;
mod folder_search;
mod highlight;
mod icons;
mod media;
mod menu;
mod notion;
mod omarchy;
mod perf;
mod platform;
mod prefs;
mod quick_open;
mod reader;
mod recents;
mod rex_themes;
mod sheets;
mod sidebar;
mod theme;
mod themes;
mod ui;
mod watch;
mod webview;
mod welcome;
mod windows;
mod zoom;

use app::App;
use rune::{AppSpec, Chrome, Titlebar};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// The desktop entry's name, which docks and window rules know the windows by.
pub const APP_ID: &str = "com.zain.mdow";

fn paths_in(args: impl IntoIterator<Item = impl Into<OsString>>, cwd: &Path) -> Vec<PathBuf> {
    let mut args = args.into_iter().map(Into::into);
    let mut out = Vec::new();
    while let Some(arg) = args.next() {
        let text = arg.to_string_lossy();
        // AppKit's own settings, each with a value.
        if text.starts_with("-Apple") || text.starts_with("-NS") {
            args.next();
            continue;
        }
        let path = cwd.join(&arg);
        if !text.starts_with("--") && path.exists() {
            out.push(path);
        }
    }
    out
}

fn open_from_outside(paths: Vec<PathBuf>) {
    let target = windows::document_target();
    match DOCUMENTS.with_borrow(|d| d.get(&target).cloned()) {
        Some(window) => window.open(),
        None => windows::show_main(),
    }
    if !paths.is_empty() {
        windows::send(&target, app::Cmd::Open(paths));
    }
}

static THEME: LazyLock<()> = LazyLock::new(omarchy::start);

fn init_main() -> App {
    let cwd = std::env::current_dir().unwrap_or_default();
    let mut paths = paths_in(rune::extra_args(), &cwd);
    if paths.is_empty() && !rune::is_headless() && platform::keeps_windows() {
        // Reopen last session's tabs, when "Close windows when quitting an application" is off.
        paths = prefs::get()
            .session
            .into_iter()
            .next()
            .unwrap_or_default()
            .into_iter()
            .filter(|p| p.exists())
            .collect();
    }
    let app = App::new(windows::MAIN.to_string(), paths);
    #[cfg(target_os = "linux")]
    if !rune::is_headless() {
        warm_layout();
    }
    LazyLock::force(&THEME);
    app
}

fn init_window() -> App {
    let (key, paths) = windows::take_pending().unwrap_or_else(|| (windows::new_key(), Vec::new()));
    App::new(key, paths)
}

/// A document window's size, where the screen has room.
const WINDOW: (f32, f32) = (1180.0, 800.0);

fn spec(init: fn() -> App) -> AppSpec<App> {
    AppSpec {
        fonts: theme::FONTS,
        families: (theme::UI_FAMILY, theme::MONO_FAMILY),
        min_size: Some((640.0, 420.0)),
        setup: Some(|s, waker| s.setup(waker)),
        poll: Some(|s, now, tx| s.poll(now, tx)),
        on_key: Some(ui::on_key),
        scenes: SCENES,
        ..AppSpec::new(
            "Mdow",
            rune_mac::saved_size(windows::MAIN).unwrap_or(platform::window_fit(WINDOW).0),
            init,
            ui::view,
        )
    }
}

type Scene = (&'static str, fn(&mut App));

const SCENES: &[Scene] = &[
    ("dark", |s| s.prefs = prefs::update(|p| p.appearance = prefs::Appearance::Dark)),
    ("light", |s| s.prefs = prefs::update(|p| p.appearance = prefs::Appearance::Light)),
    // The document in the theme named by MDOW_THEME: `MDOW_THEME=ink-meridian`.
    ("theme", |s| {
        let id = std::env::var("MDOW_THEME").unwrap_or_default();
        let dark = theme::options(true).any(|(dark, _)| dark == id);
        s.prefs = prefs::update(|p| {
            p.pick_theme(dark, &id);
            p.appearance = if dark { prefs::Appearance::Dark } else { prefs::Appearance::Light };
        });
    }),
    ("themes", |s| {
        let dark = s.system_dark();
        s.themes = Some(themes::ThemePicker::new(&s.prefs, dark, dark));
    }),
    ("quick-open", |s| {
        s.quick_open = Some(app::QuickOpen::new("", false));
    }),
    ("notion", |_| notion::demo()),
    ("notion-open", |s| {
        notion::demo();
        let mut q = app::QuickOpen::new("ingest", false);
        q.query_changed();
        s.quick_open = Some(q);
    }),
    ("notion-pages", |s| {
        notion::demo();
        s.quick_open = Some(app::QuickOpen::new("", true));
    }),
    ("notion-page", |s| {
        notion::demo();
        s.add_tab();
        s.show(&notion::page_path(&"1".repeat(32)));
    }),
    ("notion-companion", |s| {
        notion::demo();
        s.show(&notion::page_path(&"1".repeat(32)));
        s.companion.demo_ready();
    }),
    ("notion-off", |s| {
        notion::settings::want();
        s.sheet = Some(app::Sheet::Settings);
    }),
    ("notion-connect", |s| {
        notion::turn_on();
        notion::settings::want();
        s.sheet = Some(app::Sheet::Settings);
    }),
    ("notion-ntn", |s| {
        notion::demo_ntn();
        notion::settings::want();
        s.sheet = Some(app::Sheet::Settings);
    }),
    ("notion-login", |s| {
        notion::demo_login();
        notion::settings::want();
        s.sheet = Some(app::Sheet::Settings);
    }),
    ("notion-expired", |s| {
        notion::demo_expired();
        notion::settings::want();
        s.sheet = Some(app::Sheet::Settings);
    }),
    ("notion-connected", |s| {
        notion::demo();
        notion::settings::want();
        s.sheet = Some(app::Sheet::Settings);
    }),
    ("settings", |s| s.sheet = Some(app::Sheet::Settings)),
    ("themes-light", |s| {
        s.sheet = Some(app::Sheet::Settings);
        s.themes_shown = Some(false);
    }),
    ("themes-dark", |s| {
        s.sheet = Some(app::Sheet::Settings);
        s.themes_shown = Some(true);
    }),
    ("shortcuts", |s| s.sheet = Some(app::Sheet::Shortcuts)),
    ("files", |s| {
        s.prefs = prefs::update(|p| {
            p.sidebar_open = true;
            p.sidebar_mode = prefs::SidebarMode::Files;
        });
        if let Some(dir) = s.tab().pane().path().and_then(|p| p.parent()).map(|p| p.to_path_buf()) {
            s.set_folder(&dir);
        }
    }),
    ("recents", |s| {
        s.prefs = prefs::update(|p| {
            p.sidebar_open = true;
            p.sidebar_mode = prefs::SidebarMode::Recents;
        })
    }),
    ("search", |s| {
        if s.tab().folder.is_none()
            && let Some(dir) =
                s.tab().pane().path().and_then(|p| p.parent()).map(|p| p.to_path_buf())
        {
            s.set_folder(&dir);
        }
        s.prefs = prefs::update(|p| {
            p.sidebar_open = true;
            p.sidebar_mode = prefs::SidebarMode::Search;
        });
        s.folder_search.query.replace_text("the");
        s.folder_search.query.focused = true;
    }),
    ("no-sidebar", |s| s.prefs = prefs::update(|p| p.sidebar_open = false)),
    ("split", |s| {
        let tab = s.tab_mut();
        let path = tab.pane().path().map(|p| p.to_path_buf());
        if let Some(path) = path {
            s.open_split_of(&path);
        }
    }),
    ("companion", |s| s.companion.open = true),
    ("companion-demo", |s| s.companion.demo()),
    ("image-zoom", |s| s.zoomed = zoom::first(s, s.tab().pane().id)),
];

/// The Mac's window buttons sit in the header, and so do the ones Rune draws on Windows. Linux
/// keeps the frame its desktop draws.
const CHROME: Chrome = Chrome {
    full_size_content: true,
    traffic_lights: if platform::MAC { Some((16.0, 13.0)) } else { None },
    drag_regions: true,
};

thread_local! {
    static DOCUMENTS: std::cell::RefCell<std::collections::HashMap<String, rune::WindowHandle>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    static PANELS: std::cell::RefCell<std::collections::HashMap<&'static str, rune::WindowHandle>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    static NEXT_PANEL: std::cell::Cell<Option<app::Sheet>> = const { std::cell::Cell::new(None) };
}

fn init_panel() -> App {
    let kind = NEXT_PANEL.with(|n| n.take()).unwrap_or(app::Sheet::Settings);
    let mut app = App::new(panel_key(kind).to_string(), Vec::new());
    app.panel = Some(kind);
    app
}

fn panel_key(kind: app::Sheet) -> &'static str {
    match kind {
        app::Sheet::Settings => "settings",
        app::Sheet::Shortcuts => "shortcuts",
    }
}

/// Shows the Settings or Keyboard Shortcuts window, making it the first time.
pub fn open_panel(kind: app::Sheet) {
    let key = panel_key(kind);
    if let Some(handle) = PANELS.with_borrow(|p| p.get(key).cloned()) {
        handle.open();
        return;
    }
    NEXT_PANEL.with(|n| n.set(Some(kind)));
    let size = match kind {
        app::Sheet::Settings => (560.0, 680.0),
        app::Sheet::Shortcuts => (480.0, 640.0),
    };
    let (size, centre) = platform::window_fit(size);
    let mut spec = spec(init_panel);
    spec.size = size;
    let min_width = if kind == app::Sheet::Settings { 500.0 } else { 420.0 };
    spec.min_size = Some((min_width, 360.0));
    // Closing hides it; it comes back as it was.
    let app = ui::draw_menus(rune::App::new(spec)).keep_running();
    let spec = rune::WindowSpec::from_app(key, app)
        .chrome(CHROME)
        .titlebar(Titlebar::new(theme::HEADER_HEIGHT));
    let spec = if centre { spec.centered() } else { spec };
    let handle = rune::open_window(spec);
    PANELS.with_borrow_mut(|p| p.insert(key, handle));
}

/// Opens another window (⌘N), with `paths` in it.
pub fn open_new_window(paths: Vec<PathBuf>) {
    let key = windows::new_key();
    windows::push_pending(key.clone(), paths);
    // Closing it ends it for good: commands stop going to it.
    let attach_key = key.clone();
    let app = ui::draw_menus(rune::App::new(spec(init_window)))
        .on_window(move |w| webview::attach(&attach_key, w))
        .on_close(|s: &mut App, _tx| {
            s.companion.shutdown();
            crate::windows::unregister(&s.key);
            DOCUMENTS.with_borrow_mut(|d| d.remove(&s.key));
        });
    let spec = rune::WindowSpec::from_app(key.clone(), app)
        .chrome(CHROME)
        .titlebar(Titlebar::new(theme::HEADER_HEIGHT));
    let spec = if platform::window_fit(WINDOW).1 { spec.centered() } else { spec };
    let handle = rune::open_window(spec);
    DOCUMENTS.with_borrow_mut(|d| d.insert(key, handle));
}

/// Register Rune's thread-local layout and text destructors before Vulkan's
/// dlopen can block the first Wayland resize on the loader lock.
#[cfg(target_os = "linux")]
fn warm_layout() {
    use rune::text::{FontConfig, TextSystem};
    use rune::{Env, Runtime, row};

    drop(row().child(row().child(row())));
    rune::text::outline::trim_thread_scratch(false);
    let text = TextSystem::with_config(FontConfig::new().system_fonts(false).bundled_fonts(false));
    let mut rt = Runtime::with_text_hosted(
        true,
        |extra, _| {
            rune::text::content_widths("", &[], theme::ui(12.0, 400.0));
            let root = row().child(row().absolute(0.0, 0.0));
            if *extra { root.child(row()) } else { root }
        },
        (1.0, 1.0),
        Env::new(false, 1.0),
        text,
    );
    rt.frame(0.0);
    rt.update(|extra, _| *extra = false);
    rt.frame(0.0);
}

fn main() {
    let start = perf::enabled().then(std::time::Instant::now);
    // Paragraphs don't end on a lone word. Set before any text is laid out.
    rune::text::set_pretty_wrap(true);
    rune::set_app_id(APP_ID);
    if !cfg!(debug_assertions) && !rune::is_headless() && !rune::single_instance(APP_ID) {
        return;
    }
    rune_mac::launch();
    let linux_window = cfg!(target_os = "linux") && !rune::is_headless();
    if linux_window {
        let _ = std::thread::Builder::new().spawn(|| {
            LazyLock::force(&THEME);
        });
    } else {
        rune::prewarm_gpu();
    }
    rune::fast_exit(|| {
        companion::stop_server();
        notion::finish_deleting();
    });
    let app = ui::draw_menus(rune::App::new(spec(init_main)))
        .on_window(|w| webview::attach(windows::MAIN, w))
        .on_open_files(|_, paths, _| open_from_outside(paths.to_vec()))
        .on_open_args(|_, launch, _| {
            let cwd = launch.cwd().map(Path::to_path_buf).unwrap_or_default();
            open_from_outside(paths_in(launch.args, &cwd));
        })
        // A `--settle` snapshot waits for the pictures and formulas it shows.
        .settle_ready(std::time::Duration::from_secs(20), |s: &App| !s.media.loading())
        .chrome(CHROME)
        .titlebar(Titlebar::new(theme::HEADER_HEIGHT));
    let app = if platform::MAC {
        // A Mac app outlives its windows: this one hides, and the next (from the Dock) starts
        // empty.
        app.keep_running().on_close(|s: &mut App, _tx| {
            s.save_session();
            s.reset();
        })
    } else {
        // Elsewhere closing the window ends the app.
        app.on_close(|s: &mut App, _tx| {
            s.save_session();
            s.companion.shutdown();
        })
    };
    let app = if platform::window_fit(WINDOW).1 { app.centered() } else { app };
    windows::set_main(app.handle());
    let app = menu::install(app);
    let app = perf::observe(app, start);
    if linux_window {
        rune::run_windows_with_cpu_first(
            rune::RunOptions::default(),
            rune::CpuFirst::Only,
            move |_| [rune::WindowSpec::from_app(windows::MAIN, app)],
        );
    } else {
        app.run();
    }
}

#[cfg(test)]
mod tests;
