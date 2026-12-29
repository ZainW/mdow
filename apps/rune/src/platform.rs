//! What Rune leaves to the app on each system: the default text editor, the Mac's recent
//! documents list, where settings live, and how shortcuts are written.

use crate::app::Cmd;
use rune::{KeyPlatform, Keybind, Tx};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const MAC: bool = cfg!(target_os = "macos");
pub const WINDOWS: bool = cfg!(windows);

/// How long a helper is waited for before it is left running.
const HANDOVER: Duration = Duration::from_secs(2);

/// The user's home folder.
pub fn home() -> PathBuf {
    std::env::home_dir().unwrap_or_default()
}

/// Runs a helper and says whether it succeeded. One still running after [`HANDOVER`] has, and is
/// left to it. Not for the main thread: it waits.
fn run(program: &str, args: &[&OsStr]) -> bool {
    let mut child = match Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(_) => return false,
    };
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if started.elapsed() >= HANDOVER => {
                // Reap it later, so helpers that exit don't linger as zombies.
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
                return true;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

/// The desktop entry that opens a type by default, like `org.gnome.TextEditor.desktop`.
fn default_app(mime: &str) -> Option<String> {
    let output = Command::new("xdg-mime")
        .args(["query", "default", mime])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let name = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (!name.is_empty()).then_some(name)
}

/// Opens the file in the default text editor, and says so in window `key` if it couldn't.
pub fn open_in_editor(path: &Path, key: &str) {
    // A script that presses the shortcut opens nothing on this desktop.
    if cfg!(test) || rune::is_headless() {
        return;
    }
    let (path, key) = (path.to_path_buf(), key.to_string());
    std::thread::spawn(move || {
        if !try_editors(&path, run, default_app) {
            crate::windows::send(&key, Cmd::Toast("Couldn’t open a text editor.".into()));
        }
    });
}

/// Tries each way to an editor until `run` says one worked.
fn try_editors(
    path: &Path,
    run: impl Fn(&str, &[&OsStr]) -> bool,
    default_app: impl Fn(&str) -> Option<String>,
) -> bool {
    let path = path.as_os_str();
    if MAC {
        return run("/usr/bin/open", &["-t".as_ref(), path]);
    }
    if WINDOWS {
        // Windows has no default editor to ask for, and the app for .md may be Mdow itself.
        let notepad = std::env::var_os("SystemRoot")
            .map_or_else(|| "notepad.exe".into(), |root| Path::new(&root).join("notepad.exe"));
        return run(&notepad.to_string_lossy(), &[path]);
    }
    // Omarchy knows the editor.
    if run("omarchy-launch-editor", &[path]) {
        return true;
    }
    let ours = |app: &str| app.starts_with(crate::APP_ID);
    // The app for plain text is the editor. The app for markdown may well be Mdow itself, and
    // opening the file there again isn't editing it.
    let editor = default_app("text/plain").filter(|app| !ours(app));
    if let Some(app) = editor
        && run("gtk-launch", &[app.trim_end_matches(".desktop").as_ref(), path])
    {
        return true;
    }
    !default_app("text/markdown").is_some_and(|app| ours(&app)) && run("xdg-open", &[path])
}

/// Whether opening the file could run it.
#[cfg(unix)]
fn runs(path: &Path, ext: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    const RUNNABLE: [&str; 12] = [
        "app", "command", "sh", "zsh", "bash", "tool", "pkg", "mpkg", "terminal", "scpt",
        "workflow", "action",
    ];
    RUNNABLE.contains(&ext)
        || std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// Whether opening the file could run it. Windows goes by the extension, and too many of them run
/// something to list, so this lists the ones that only show something.
#[cfg(windows)]
fn runs(_: &Path, ext: &str) -> bool {
    const SHOWN: [&str; 48] = [
        "txt", "text", "log", "csv", "tsv", "json", "yaml", "yml", "toml", "xml", "pdf", "rtf",
        "epub", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", "png", "jpg",
        "jpeg", "gif", "webp", "avif", "bmp", "ico", "tif", "tiff", "heic", "svg", "mp3", "m4a",
        "wav", "flac", "ogg", "opus", "mp4", "m4v", "mov", "mkv", "webm", "avi", "zip", "7z",
    ];
    !SHOWN.contains(&ext)
}

/// Opens a linked file in its app, but only shows apps, folders, scripts and other executables in
/// the file manager: a link in a document should never run something.
pub fn open_with_default_app(path: &Path, tx: &mut Tx, key: &str) {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    if path.is_dir() || runs(path, &ext) {
        if tx.reveal_path(path).is_err() {
            crate::windows::send(key, Cmd::Toast("Couldn’t open the folder.".into()));
        }
        return;
    }
    if tx.open_path(path).is_err() {
        crate::windows::send(key, Cmd::Toast("Couldn’t open the file.".into()));
    }
}

/// The size to open a window at, and whether to centre it. Windows opens one at the size asked for
/// however small the screen, with the close button past its edge.
pub fn window_fit(size: (f32, f32)) -> ((f32, f32), bool) {
    #[cfg(windows)]
    if let Some(screen) = work_area() {
        return fit(size, screen);
    }
    (size, false)
}

/// `size` within `screen`, and whether it's too tight to leave the place to Windows, which steps
/// each window down and right of the last.
#[cfg(any(windows, test))]
fn fit(size: (f32, f32), screen: (f32, f32)) -> ((f32, f32), bool) {
    const MARGIN: f32 = 32.0;
    const STEPS: f32 = 240.0;
    let fitted = (size.0.min(screen.0 - MARGIN), size.1.min(screen.1 - MARGIN));
    (fitted, size.0 + STEPS > screen.0 || size.1 + STEPS > screen.1)
}

/// The main screen less its taskbar, in points.
#[cfg(windows)]
fn work_area() -> Option<(f32, f32)> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
    use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETWORKAREA, SystemParametersInfoW};
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: SPI_GETWORKAREA writes one RECT, which `r` is.
    let (ok, dpi) = unsafe {
        (SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut r).cast(), 0), GetDpiForSystem())
    };
    let points = |pixels: i32| pixels as f32 * 96.0 / dpi as f32;
    (ok != 0 && dpi != 0).then(|| (points(r.right - r.left), points(r.bottom - r.top)))
}

/// Where settings are kept: Application Support on macOS, AppData on Windows, the XDG config
/// folder elsewhere.
pub fn settings_file() -> PathBuf {
    let home = home();
    if MAC {
        return mac_settings_file(&home);
    }
    if WINDOWS {
        return std::env::var_os("APPDATA")
            .map_or_else(|| home.join("AppData/Roaming"), PathBuf::from)
            .join("Mdow")
            .join("settings.json");
    }
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .unwrap_or_else(|| home.join(".config"))
        .join("mdow/settings.json")
}

/// Where what Mdow saves for itself is kept: beside the settings on macOS, the part of AppData
/// that stays on this computer on Windows, the XDG data folder elsewhere.
#[cfg_attr(test, allow(dead_code))]
pub fn data_dir() -> PathBuf {
    let home = home();
    if MAC {
        return home.join("Library/Application Support/Mdow");
    }
    if WINDOWS {
        return std::env::var_os("LOCALAPPDATA")
            .map_or_else(|| home.join("AppData/Local"), PathBuf::from)
            .join("Mdow");
    }
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .unwrap_or_else(|| home.join(".local/share"))
        .join("mdow")
}

const LEGACY_MAC_SETTINGS: &str = "Library/Application Support/Mdow Rune/settings.json";

fn mac_settings_file(home: &Path) -> PathBuf {
    home.join("Library/Application Support/Mdow/settings.json")
}

pub fn migrate_settings() {
    if MAC && let Some(home) = std::env::var_os("HOME") {
        let _ = migrate_mac_settings(Path::new(&home));
    }
}

fn migrate_mac_settings(home: &Path) -> std::io::Result<()> {
    let previous = home.join(LEGACY_MAC_SETTINGS);
    let current = mac_settings_file(home);
    if current.exists() || !previous.is_file() {
        return Ok(());
    }
    std::fs::create_dir_all(current.parent().unwrap())?;
    publish_new(&previous, &current)
}

fn publish_new(src: &Path, dst: &Path) -> std::io::Result<()> {
    use std::fs;

    let staged = dst.with_extension(format!("staged-{}", std::process::id()));
    let result = fs::copy(src, &staged).and_then(|_| fs::hard_link(&staged, dst));
    let _ = fs::remove_file(staged);
    result
}

pub const SHOW_IN_FILES: &str = if MAC {
    "Show in Finder"
} else if WINDOWS {
    "Show in File Explorer"
} else {
    "Show in File Manager"
};

pub fn keys(specs: &str) -> String {
    keys_on(specs, KeyPlatform::current())
}

fn keys_on(specs: &str, platform: KeyPlatform) -> String {
    let one = |spec: &str| {
        // ⌃⌘ has no counterpart where ⌘ is Ctrl: these are the Linux app's keys for them.
        let spec = match spec.strip_prefix("mod+ctrl+") {
            Some("s") if platform != KeyPlatform::Mac => "mod+b".into(),
            Some(key) if platform != KeyPlatform::Mac => format!("mod+alt+{key}"),
            _ => spec.to_string(),
        };
        spec.parse::<Keybind>().map(|k| k.label_on(platform)).unwrap_or_default()
    };
    let any = |list: &str| list.split(" or ").map(one).collect::<Vec<_>>().join(" or ");
    specs.split('–').map(any).collect::<Vec<_>>().join("–")
}

/// Adds `path` to the system's recent documents (the Dock menu and Recent Items).
#[cfg(target_os = "macos")]
pub fn note_recent(path: &Path) {
    use objc2_foundation::{NSString, NSURL};
    let Some(mtm) = objc2::MainThreadMarker::new() else { return };
    let controller = objc2_app_kit::NSDocumentController::sharedDocumentController(mtm);
    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    controller.noteNewRecentDocumentURL(&url);
}
#[cfg(not(target_os = "macos"))]
pub fn note_recent(_: &Path) {}

/// Whether macOS keeps windows when an app quits: System Settings › Desktop & Dock › "Close
/// windows when quitting an application", off.
pub fn keeps_windows() -> bool {
    #[cfg(target_os = "macos")]
    {
        let defaults = objc2_foundation::NSUserDefaults::standardUserDefaults();
        defaults.boolForKey(&objc2_foundation::NSString::from_str("NSQuitAlwaysKeepsWindows"))
    }
    // Windows and Linux desktops have no such setting; the last session's tabs come back, as in
    // the Linux app before this one.
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;

    #[test]
    fn a_window_opens_within_the_screen() {
        let size = (1180.0, 800.0);
        // A big screen, a 1080p laptop at 150%, and a small one, each less its taskbar.
        assert_eq!(fit(size, (2560.0, 1392.0)), (size, false));
        assert_eq!(fit(size, (1280.0, 672.0)), ((1180.0, 640.0), true));
        assert_eq!(fit(size, (1024.0, 720.0)), ((992.0, 688.0), true));
    }

    #[test]
    fn the_website_lists_every_shortcut_as_the_app_spells_it() {
        use KeyPlatform::{Linux, Mac};
        let page = include_str!("../../web/content/docs/shortcuts.md").replace("\\\\", "\\");
        let listed: std::collections::HashSet<&str> = page
            .lines()
            .filter(|line| line.starts_with('|'))
            .flat_map(|line| line.split('|'))
            .map(str::trim)
            .flat_map(|cell| cell.split(", "))
            .flat_map(|cell| cell.split(" or "))
            .flat_map(|cell| cell.split('–'))
            .collect();
        let mut missing = Vec::new();
        for (_, items) in crate::sheets::SHORTCUTS {
            for (label, spec) in *items {
                for platform in [Mac, Linux] {
                    if platform == Linux && crate::sheets::MAC_ONLY_KEYS.contains(spec) {
                        continue;
                    }
                    let keys = keys_on(spec, platform);
                    for chord in keys.split(" or ").flat_map(|c| c.split('–')) {
                        if !listed.contains(chord) {
                            missing.push(format!("{label}: {chord}"));
                        }
                    }
                }
            }
        }
        assert_eq!(missing, Vec::<String>::new());
    }

    #[test]
    fn migrates_mac_settings_only_if_the_new_file_is_missing() {
        use std::fs;

        let home = crate::tests::TempDir::new("mac-settings");
        let previous = home.join(LEGACY_MAC_SETTINGS);
        let current = home.join("Library/Application Support/Mdow/settings.json");

        migrate_mac_settings(&home).unwrap();
        assert!(!home.join("Library").exists());

        fs::create_dir_all(previous.parent().unwrap()).unwrap();
        fs::write(&previous, br#"{"textSize":20}"#).unwrap();
        migrate_mac_settings(&home).unwrap();
        assert_eq!(fs::read(&current).unwrap(), br#"{"textSize":20}"#);
        assert_eq!(fs::read(&previous).unwrap(), br#"{"textSize":20}"#);

        fs::write(&current, br#"{"textSize":22}"#).unwrap();
        migrate_mac_settings(&home).unwrap();
        assert_eq!(fs::read(&current).unwrap(), br#"{"textSize":22}"#);
    }

    #[cfg(unix)]
    #[test]
    fn a_helper_that_fails_is_a_failure() {
        let sh = |code: &str| run("/bin/sh", &[OsStr::new("-c"), OsStr::new(code)]);
        assert!(sh("exit 0"));
        assert!(!sh("exit 3"));
        assert!(!sh("kill -TERM $$"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn an_editor_that_fails_leaves_it_to_the_next() {
        let tried = std::cell::RefCell::new(Vec::new());
        let open = |works: &str| {
            tried.borrow_mut().clear();
            let run = |program: &str, _: &[&OsStr]| {
                tried.borrow_mut().push(program.to_string());
                program == works
            };
            try_editors(Path::new("/a.md"), run, |_| Some("org.gnome.TextEditor.desktop".into()))
        };
        assert!(open("omarchy-launch-editor"));
        assert_eq!(*tried.borrow(), ["omarchy-launch-editor"]);
        assert!(open("xdg-open"));
        assert_eq!(*tried.borrow(), ["omarchy-launch-editor", "gtk-launch", "xdg-open"]);
        assert!(!open(""));
    }

    #[test]
    fn links_to_programs_are_shown_and_others_opened() {
        let dir = crate::tests::TempDir::new("open");
        let script = if WINDOWS { "run.lnk" } else { "run.sh" };
        let (image, script) = (dir.join("a.png"), dir.join(script));
        std::fs::write(&image, "").unwrap();
        std::fs::write(&script, "").unwrap();
        let env = rune::Env { system_dark: false, scale: 2.0 };
        let app = App::new("test".into(), Vec::new());
        let mut rt = rune::Runtime::new(app, crate::ui::view, (800.0, 600.0), env);
        rt.update(|_, tx| {
            for path in [&image, &script, &dir.to_path_buf()] {
                open_with_default_app(path, tx, "test");
            }
        });
        rt.frame(0.0);
        let asked: Vec<_> = rt.take_path_requests().into_iter().map(|r| r.action).collect();
        use rune::PathAction::*;
        assert_eq!(asked, [Open, Reveal, Reveal]);
    }

    #[test]
    fn shortcuts_read_as_the_system_writes_them() {
        use KeyPlatform::{Linux, Mac};
        for (spec, mac, linux) in [
            ("mod+o", "⌘O", "Ctrl+O"),
            ("mod+shift+o", "⇧⌘O", "Ctrl+Shift+O"),
            ("mod+shift+[ or ctrl+shift+tab", "⇧⌘[ or ⌃⇧⇥", "Ctrl+Shift+[ or Ctrl+Shift+Tab"),
            ("mod+1–mod+9", "⌘1–⌘9", "Ctrl+1–Ctrl+9"),
            ("mod+ctrl+s", "⌃⌘S", "Ctrl+B"),
            ("mod+ctrl+2", "⌃⌘2", "Ctrl+Alt+2"),
            ("", "", ""),
        ] {
            assert_eq!((keys_on(spec, Mac).as_str(), keys_on(spec, Linux).as_str()), (mac, linux));
        }
    }

    #[test]
    fn every_listed_shortcut_is_one() {
        for (_, items) in crate::sheets::SHORTCUTS {
            for (title, spec) in *items {
                assert!(!keys(spec).is_empty(), "{title}: {spec}");
            }
        }
    }
}
