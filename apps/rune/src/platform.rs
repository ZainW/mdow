//! What Rune leaves to the app on each system: the default text editor, the Mac's recent
//! documents list, where settings live, and how shortcuts are written.

use crate::app::App;
use rune::{OpenWithRequest, Tx};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const MAC: bool = cfg!(target_os = "macos");

/// Runs a helper and forgets it: nothing to read back, and a failure leaves things as they were.
fn run(program: &str, args: &[&std::ffi::OsStr]) -> bool {
    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|mut child| {
            // Reap it, so helpers that exit at once don't linger as zombies.
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        })
        .is_ok()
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

/// Opens the file in the default text editor.
pub fn open_in_editor(path: &Path, tx: &mut Tx) {
    if MAC {
        let _ = tx.open_with(
            OpenWithRequest::new("/usr/bin/open", [path]).arg("-t"),
            |_: &mut App, _, _| {},
        );
        return;
    }
    // Omarchy knows the editor.
    let fallback = path.to_path_buf();
    let _ =
        tx.open_paths_with_then("omarchy-launch-editor", [path], move |_: &mut App, result, _| {
            if result.is_err() {
                std::thread::spawn(move || open_in_desktop_editor(&fallback));
            }
        });
}

fn open_in_desktop_editor(path: &Path) {
    let ours = |app: &str| app.starts_with(crate::APP_ID);
    // The app for plain text is the editor. The app for markdown may well be Mdow itself, and
    // opening the file there again isn't editing it.
    let editor = default_app("text/plain").filter(|app| !ours(app));
    if let Some(app) = editor
        && run("gtk-launch", &[app.trim_end_matches(".desktop").as_ref(), path.as_os_str()])
    {
        return;
    }
    if !default_app("text/markdown").is_some_and(|app| ours(&app)) {
        run("xdg-open", &[path.as_os_str()]);
    }
}

/// Opens a linked file in its app, but only shows apps, folders, scripts and other executables in
/// Finder: a link in a document should never run something.
pub fn open_with_default_app(path: &Path, tx: &mut Tx) {
    use std::os::unix::fs::PermissionsExt;
    const RUNNABLE: [&str; 12] = [
        "app", "command", "sh", "zsh", "bash", "tool", "pkg", "mpkg", "terminal", "scpt",
        "workflow", "action",
    ];
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    let executable =
        std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0);
    if path.is_dir() || RUNNABLE.contains(&ext.as_str()) || executable {
        let _ = tx.reveal_path(path);
        return;
    }
    let _ = tx.open_path(path);
}

/// Keeps Vulkan from loading NVIDIA's driver on a machine with no NVIDIA GPU. Call first in
/// `main`, before anything starts a thread.
///
/// The Vulkan loader opens every installed driver to ask what it can drive. NVIDIA's takes
/// about half a second to answer "nothing" where its packages are installed without one of its
/// GPUs (an eGPU that isn't plugged in, a card that was swapped out), and that half second is
/// spent before the window's first frame. A driver for hardware that isn't there can't be the
/// one a window draws with, so leaving it out changes nothing but the wait.
pub fn skip_absent_gpu_drivers() {
    const NVIDIA: &str = "0x10de";
    if !cfg!(target_os = "linux") {
        return;
    }
    // Someone who chose their drivers knows better.
    let chosen = ["VK_LOADER_DRIVERS_DISABLE", "VK_LOADER_DRIVERS_SELECT", "VK_ICD_FILENAMES"]
        .iter()
        .chain(&["VK_DRIVER_FILES"])
        .any(|var| std::env::var_os(var).is_some());
    if chosen {
        return;
    }
    let Ok(devices) = std::fs::read_dir("/sys/bus/pci/devices") else { return };
    let mut gpus = 0;
    for device in devices.flatten() {
        let read = |name: &str| std::fs::read_to_string(device.path().join(name));
        // Class 0x03: display controllers.
        if !read("class").is_ok_and(|class| class.trim().starts_with("0x03")) {
            continue;
        }
        gpus += 1;
        if read("vendor").is_ok_and(|vendor| vendor.trim() == NVIDIA) {
            return;
        }
    }
    // With no GPU listed at all (a container, an ARM board), this is the wrong place to look.
    if gpus > 0 {
        // SAFETY: called before any thread exists, so nothing reads the environment meanwhile.
        unsafe { std::env::set_var("VK_LOADER_DRIVERS_DISABLE", "*nvidia*") };
    }
}

/// Where settings are kept: Application Support on macOS, the XDG config folder elsewhere.
pub fn settings_file() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    if MAC {
        return mac_settings_file(&home);
    }
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .unwrap_or_else(|| home.join(".config"))
        .join("mdow/settings.json")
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
    use std::fs;

    let previous = home.join(LEGACY_MAC_SETTINGS);
    let current = mac_settings_file(home);
    if current.exists() || !previous.is_file() {
        return Ok(());
    }

    fs::create_dir_all(current.parent().unwrap())?;
    let staged = current.with_extension(format!("migration-{}", std::process::id()));
    let result = fs::copy(previous, &staged).and_then(|_| fs::hard_link(&staged, current));
    let _ = fs::remove_file(staged);
    result
}

pub fn label(mac: &'static str) -> &'static str {
    if MAC {
        return mac;
    }
    use std::cell::RefCell;
    use std::collections::HashMap;
    // Labels are only made on the window's thread, a fixed set of them, each translated once.
    thread_local! {
        static SEEN: RefCell<HashMap<&'static str, &'static str>> = RefCell::new(HashMap::new());
    }
    SEEN.with_borrow_mut(|seen| {
        *seen.entry(mac).or_insert_with(|| Box::leak(translate(mac).into_boxed_str()))
    })
}

fn translate(mac: &str) -> String {
    let mut out = String::with_capacity(mac.len() + 8);
    let mut chars = mac.chars().peekable();
    while let Some(c) = chars.next() {
        if !matches!(c, '⌘' | '⌃' | '⌥' | '⇧') {
            out.push(c);
            continue;
        }
        let (mut cmd, mut ctrl, mut alt, mut shift) = (false, false, false, false);
        let mut next = Some(c);
        while let Some(m) = next {
            match m {
                '⌘' => cmd = true,
                '⌃' => ctrl = true,
                '⌥' => alt = true,
                '⇧' => shift = true,
                _ => break,
            }
            next = chars.next_if(|n| matches!(n, '⌘' | '⌃' | '⌥' | '⇧'));
        }
        let key = chars.next();
        // ⌃⌘ has no counterpart where ⌘ is Ctrl: these are the Linux app's keys for them.
        if cmd && ctrl {
            match key {
                Some('S') => out.push_str("Ctrl+B"),
                Some(k) => {
                    out.push_str("Ctrl+Alt+");
                    out.push(k);
                }
                None => {}
            }
            continue;
        }
        if cmd || ctrl {
            out.push_str("Ctrl+");
        }
        if alt {
            out.push_str("Alt+");
        }
        if shift {
            out.push_str("Shift+");
        }
        match key {
            Some('↑') => out.push_str("Up"),
            Some('↓') => out.push_str("Down"),
            Some('↩') => out.push_str("Enter"),
            Some('⌫') => out.push_str("Backspace"),
            Some('⇥') => out.push_str("Tab"),
            Some('+') => out.push_str("Plus"),
            Some('-' | '−') => out.push_str("Minus"),
            Some(k) => out.push(k),
            None => {}
        }
    }
    out.replace("Finder", "File Manager")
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
    // Linux desktops have no such setting; the last session's tabs come back, as in the
    // Linux app before this one.
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn links_to_programs_are_shown_and_others_opened() {
        let dir = crate::tests::TempDir::new("open");
        let (image, script) = (dir.join("a.png"), dir.join("run.sh"));
        std::fs::write(&image, "").unwrap();
        std::fs::write(&script, "").unwrap();
        let env = rune::Env { system_dark: false, scale: 2.0 };
        let app = App::new("test".into(), Vec::new());
        let mut rt = rune::Runtime::new(app, crate::ui::view, (800.0, 600.0), env);
        rt.update(|_, tx| {
            for path in [&image, &script, &dir.to_path_buf()] {
                open_with_default_app(path, tx);
            }
        });
        rt.frame(0.0);
        let asked: Vec<_> = rt.take_path_requests().into_iter().map(|r| r.action).collect();
        use rune::PathAction::*;
        assert_eq!(asked, [Open, Reveal, Reveal]);
    }

    #[test]
    fn shortcuts_are_spelled_out_off_the_mac() {
        assert_eq!(translate("⌘O"), "Ctrl+O");
        assert_eq!(translate("⇧⌘O"), "Ctrl+Shift+O");
        assert_eq!(translate("⌥⌘↑"), "Ctrl+Alt+Up");
        assert_eq!(translate("⌃⇥"), "Ctrl+Tab");
        assert_eq!(translate("⌘1–⌘9"), "Ctrl+1–Ctrl+9");
        assert_eq!(translate("Back (⌘[)"), "Back (Ctrl+[)");
        assert_eq!(translate("Show in Finder"), "Show in File Manager");
        assert_eq!(translate("⌘+ and ⌘-"), "Ctrl+Plus and Ctrl+Minus");
        assert_eq!(translate("⌘−"), "Ctrl+Minus");
        assert_eq!(translate(""), "");
    }

    #[test]
    fn chords_with_command_and_control_take_the_linux_keys() {
        assert_eq!(translate("⌃⌘S"), "Ctrl+B");
        assert_eq!(translate("⌃⌘2"), "Ctrl+Alt+2");
    }
}
