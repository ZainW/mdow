//! What Rune leaves to the app on each system: the default text editor, the Mac's recent
//! documents list, where settings live, and how shortcuts are written.

use crate::app::App;
use rune::{KeyPlatform, Keybind, OpenWithRequest, Tx};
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

pub const SHOW_IN_FILES: &str = if MAC { "Show in Finder" } else { "Show in File Manager" };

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
