//! The menu bar: File, Edit (with Find), View, Go, Window and
//! Help, plus Settings in the app menu. Rune adds the standard Edit and Window items (Copy,
//! Select All, Minimize).
//!
//! Each item queues its command for the window in front (see `windows`).

use crate::app::{App, Cmd};
use crate::files;
use crate::prefs::{ReadingWidth, SidebarMode};
use crate::windows;
use rune::{Key, KeyEvent, MenuItem, Shortcut, Tx};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

static INSTALLED: AtomicBool = AtomicBool::new(false);

pub fn installed() -> bool {
    INSTALLED.load(Ordering::Relaxed)
}

fn route(s: &mut App, tx: &mut Tx, cmd: Cmd) {
    let target = windows::target();
    if target == windows::MAIN && !matches!(cmd, Cmd::NewWindow | Cmd::Settings | Cmd::Shortcuts) {
        windows::show_main_if_hidden();
    }
    if target == s.key || !windows::keys().contains(&target) {
        s.run(cmd, tx);
    } else {
        windows::send(&target, cmd);
    }
}

fn key(chord: &str) -> Shortcut {
    chord.parse().unwrap_or_else(|_| panic!("bad chord {chord}"))
}

fn command(title: &str, chord: Option<&str>, cmd: Cmd) -> MenuItem<App> {
    let item = MenuItem::with_action(title, move |s, tx| route(s, tx, cmd.clone()));
    match chord {
        Some(chord) => item.key_equivalent(key(chord)),
        None => item,
    }
}

fn item(menu: &str, title: &str, chord: Option<&str>, cmd: Cmd) -> MenuItem<App> {
    command(title, chord, cmd).menu(menu).id(format!("{menu}/{title}"))
}

fn items(recents: &[PathBuf], width: ReadingWidth, notion: bool) -> Vec<MenuItem<App>> {
    let mut v = vec![
        command("Settings…", Some("cmd+comma"), Cmd::Settings).id("settings"),
        // File
        item("File", "New Window", Some("cmd+n"), Cmd::NewWindow),
        item("File", "New Tab", Some("cmd+t"), Cmd::NewTab),
        item("File", "Open…", Some("cmd+o"), Cmd::OpenDialog),
        item("File", "Open Folder…", Some("cmd+shift+o"), Cmd::OpenFolderDialog),
        MenuItem::submenu("Open Recent", recent_items(recents)).menu("File"),
        MenuItem::separator().menu("File"),
        item("File", "Close Tab", Some("cmd+w"), Cmd::CloseTab),
        item("File", "Close Window", Some("cmd+shift+w"), Cmd::CloseWindow),
        item("File", "Reload", Some("cmd+r"), Cmd::Reload),
        MenuItem::separator().menu("File"),
        item("File", "Show in Finder", Some("cmd+alt+r"), Cmd::ShowInFinder),
        item("File", "Open in Editor", Some("cmd+shift+e"), Cmd::OpenInEditor),
        item("File", "Copy Path", Some("cmd+alt+c"), Cmd::CopyPath),
        MenuItem::separator().menu("File"),
        item("File", "Export as PDF…", None, Cmd::ExportPdf),
        item("File", "Page Setup…", Some("cmd+shift+p"), Cmd::PageSetup),
        item("File", "Print…", Some("cmd+p"), Cmd::Print),
        // Edit: Rune adds Undo, Cut, Copy, Paste and Select All.
        MenuItem::separator().menu("Edit"),
        MenuItem::submenu(
            "Find",
            [
                command("Find in Document…", Some("cmd+f"), Cmd::Find),
                command("Find in Folder…", Some("cmd+shift+f"), Cmd::FindInFolder),
                command("Find Next", Some("cmd+g"), Cmd::FindNext),
                command("Find Previous", Some("cmd+shift+g"), Cmd::FindPrevious),
                command("Use Selection for Find", Some("cmd+e"), Cmd::UseSelectionForFind),
                command("Jump to Selection", Some("cmd+j"), Cmd::JumpToSelection),
            ],
        )
        .menu("Edit"),
        MenuItem::submenu(
            "Speech",
            [
                command("Start Speaking", None, Cmd::StartSpeaking),
                command("Stop Speaking", None, Cmd::StopSpeaking),
            ],
        )
        .menu("Edit"),
        // View
        item("View", "Toggle Sidebar", Some("cmd+ctrl+s"), Cmd::ToggleSidebar),
        item("View", "Show Outline", Some("cmd+ctrl+1"), Cmd::Sidebar(SidebarMode::Outline)),
        item("View", "Show Files", Some("cmd+ctrl+2"), Cmd::Sidebar(SidebarMode::Files)),
        item("View", "Show Recents", Some("cmd+ctrl+3"), Cmd::Sidebar(SidebarMode::Recents)),
        item("View", "Show Search", Some("cmd+ctrl+4"), Cmd::Sidebar(SidebarMode::Search)),
        item("View", "Toggle Companion", Some("cmd+alt+0"), Cmd::ToggleCompanion),
        MenuItem::separator().menu("View"),
        item("View", "Toggle Split View", Some("cmd+backslash"), Cmd::ToggleSplit),
        MenuItem::separator().menu("View"),
        item("View", "Actual Size", Some("cmd+0"), Cmd::ActualSize),
        item("View", "Zoom In", Some("cmd+plus"), Cmd::ZoomIn),
        item("View", "Zoom Out", Some("cmd+minus"), Cmd::ZoomOut),
        MenuItem::submenu(
            "Text Width",
            [
                ("Narrow", ReadingWidth::Narrow),
                ("Standard", ReadingWidth::Standard),
                ("Wide", ReadingWidth::Wide),
                ("Full Width", ReadingWidth::Full),
            ]
            .map(|(title, w)| command(title, None, Cmd::ReadingWidth(w)).checked(w == width)),
        )
        .menu("View"),
        MenuItem::separator().menu("View"),
        item("View", "Change Theme…", Some("cmd+shift+l"), Cmd::Themes),
        item("View", "Toggle Light and Dark", None, Cmd::ToggleAppearance),
        item("View", "Enter Full Screen", Some("cmd+ctrl+f"), Cmd::FullScreen),
        // Go
        item("Go", "Back", Some("cmd+["), Cmd::Back),
        item("Go", "Forward", Some("cmd+]"), Cmd::Forward),
        MenuItem::separator().menu("Go"),
        item("Go", "Previous Heading", Some("cmd+alt+up"), Cmd::PreviousHeading),
        item("Go", "Next Heading", Some("cmd+alt+down"), Cmd::NextHeading),
        MenuItem::separator().menu("Go"),
        item("Go", "Quick Open…", Some("cmd+k"), Cmd::QuickOpen),
        // Window
        MenuItem::separator().menu("Window"),
        item("Window", "Previous Tab", Some("cmd+shift+["), Cmd::PreviousTab),
        item("Window", "Next Tab", Some("cmd+shift+]"), Cmd::NextTab),
        // The same two again: an item holds one shortcut.
        item("Window", "Next Tab", Some("ctrl+tab"), Cmd::NextTab).id("Window/Next Tab/ctrl"),
        item("Window", "Previous Tab", Some("ctrl+shift+tab"), Cmd::PreviousTab)
            .id("Window/Previous Tab/ctrl"),
        // Help
        item("Help", "Keyboard Shortcuts", Some("cmd+slash"), Cmd::Shortcuts),
    ];
    if notion {
        v.push(item("Go", "Open from Notion…", Some("cmd+shift+k"), Cmd::OpenFromNotion));
    }
    for i in 0..9 {
        let title =
            if i == 8 { "Go to Last Tab".to_string() } else { format!("Go to Tab {}", i + 1) };
        v.push(
            command(&title, Some(&format!("cmd+{}", i + 1)), Cmd::SelectTab(i))
                .menu("Window")
                .id(format!("tab-{i}"))
                .keys_first(),
        );
    }
    v
}

fn recent_items(recents: &[PathBuf]) -> Vec<MenuItem<App>> {
    let recents = &recents[..recents.len().min(20)];
    let names: Vec<String> = recents.iter().map(|p| files::display_name(p)).collect();
    let mut items: Vec<_> = recents
        .iter()
        .enumerate()
        .map(|(i, path)| {
            let mut title = names[i].clone();
            if names.iter().filter(|n| **n == title).count() > 1 {
                title = format!("{title} — {}", files::display_dir(path));
            }
            command(&title, None, Cmd::OpenRecent(i)).id(format!("recent-{i}"))
        })
        .collect();
    if !items.is_empty() {
        items.push(MenuItem::separator());
    }
    items.push(command("Clear Recents", None, Cmd::ClearRecents).enabled(!recents.is_empty()));
    items
}

pub fn install(app: rune::App<App>) -> rune::App<App> {
    if rune::is_headless() || !cfg!(target_os = "macos") {
        return app;
    }
    let mut app = app.standard_menus();
    let prefs = crate::prefs::get();
    for item in items(&prefs.recents, prefs.reading_width, prefs.experimental_notion) {
        app = app.menu_item(item);
    }
    INSTALLED.store(true, Ordering::Relaxed);
    app
}

pub fn refresh(prefs: &crate::prefs::Prefs) {
    if installed() {
        windows::set_menu(items(&prefs.recents, prefs.reading_width, prefs.experimental_notion));
    }
}

/// The modifiers held besides Command. Off the Mac, Command is the Control key, so Rune
/// reports both for one press; there Control says nothing more.
pub fn chord_mods(ev: &KeyEvent) -> rune::Mods {
    let mut m = ev.mods;
    if !crate::platform::MAC && m.cmd {
        m.ctrl = false;
    }
    m
}

/// The menu's shortcuts where there's no native menu bar: on Linux, and in headless scripts
/// and tests. The chords are the menu's, with the Linux app's keys for the ones that need both
/// Command and Control on the Mac.
pub fn fallback_key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let m = chord_mods(ev);
    let linux = !crate::platform::MAC;
    let cmd = match &ev.key {
        Key::Tab if ev.mods.ctrl => {
            if m.shift {
                Cmd::PreviousTab
            } else {
                Cmd::NextTab
            }
        }
        Key::Function(5) if linux => Cmd::Reload,
        Key::Up if m.cmd && m.alt => Cmd::PreviousHeading,
        Key::Down if m.cmd && m.alt => Cmd::NextHeading,
        Key::Left if linux && m.alt && !m.cmd => Cmd::Back,
        Key::Right if linux && m.alt && !m.cmd => Cmd::Forward,
        Key::Left if linux && m.alt && m.cmd => Cmd::PreviousTab,
        Key::Right if linux && m.alt && m.cmd => Cmd::NextTab,
        Key::Command(c) => match (*c, m.shift, m.alt, m.ctrl) {
            ('n', false, false, false) => Cmd::NewWindow,
            ('w', true, false, false) => Cmd::CloseWindow,
            ('e', true, false, false) => Cmd::OpenInEditor,
            ('e', false, false, false) => Cmd::UseSelectionForFind,
            ('r', false, true, false) => Cmd::ShowInFinder,
            ('c', false, true, false) => Cmd::CopyPath,
            ('b', false, false, false) if linux => Cmd::ToggleSidebar,
            ('q', false, false, false) if linux => Cmd::Quit,
            (d @ '1'..='4', false, true, false) if linux => Cmd::Sidebar(sidebar_mode(d)),
            ('t', false, false, false) => Cmd::NewTab,
            ('w', false, false, false) => Cmd::CloseTab,
            ('o', false, false, false) => Cmd::OpenDialog,
            ('o', true, _, _) => Cmd::OpenFolderDialog,
            ('r', false, false, false) => Cmd::Reload,
            ('f', false, false, false) => Cmd::Find,
            ('f' | 'F', true, false, false) => Cmd::FindInFolder,
            ('g', false, false, false) => Cmd::FindNext,
            ('g', true, _, _) => Cmd::FindPrevious,
            ('k', false, false, false) => Cmd::QuickOpen,
            ('k' | 'K', true, false, false) if crate::notion::is_on() => Cmd::OpenFromNotion,
            ('l' | 'L', true, false, false) => Cmd::Themes,
            ('s', false, false, true) => Cmd::ToggleSidebar,
            ('\\', false, false, false) => Cmd::ToggleSplit,
            ('0', false, false, false) => Cmd::ActualSize,
            ('0', false, true, false) => Cmd::ToggleCompanion,
            ('=' | '+', _, false, false) => Cmd::ZoomIn,
            ('-', false, false, false) => Cmd::ZoomOut,
            ('[', false, false, false) => Cmd::Back,
            (']', false, false, false) => Cmd::Forward,
            ('[', true, _, _) | ('{', _, _, _) => Cmd::PreviousTab,
            (']', true, _, _) | ('}', _, _, _) => Cmd::NextTab,
            (',', false, false, false) => Cmd::Settings,
            ('/', false, false, false) => Cmd::Shortcuts,
            (d @ '1'..='9', false, false, false) => Cmd::SelectTab(d as usize - '1' as usize),
            (d @ '1'..='4', false, false, true) => Cmd::Sidebar(sidebar_mode(d)),
            _ => return false,
        },
        _ => return false,
    };
    if !tx.key_repeat() || cmd.repeats() {
        s.run(cmd, tx);
    }
    true
}

/// The sidebar mode ⌃⌘1–4 shows.
fn sidebar_mode(digit: char) -> SidebarMode {
    match digit {
        '1' => SidebarMode::Outline,
        '2' => SidebarMode::Files,
        '3' => SidebarMode::Recents,
        _ => SidebarMode::Search,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recents_with_one_name_show_their_folders() {
        let paths = ["/a/README.md", "/b/README.md", "/b/notes.md"].map(PathBuf::from);
        let items = recent_items(&paths);
        let titles: Vec<&str> = items.iter().map(MenuItem::title).collect();
        assert_eq!(titles, ["README.md — /a", "README.md — /b", "notes.md", "", "Clear Recents"]);
        assert!(!recent_items(&[])[0].is_enabled(), "nothing to clear");
    }

    #[test]
    fn every_shortcut_belongs_to_one_item() {
        fn shortcuts(items: &[MenuItem<App>], out: &mut Vec<Shortcut>) {
            for item in items {
                out.extend(item.key_equivalent_shortcut().cloned());
                shortcuts(item.children().unwrap_or_default(), out);
            }
        }
        let mut all = Vec::new();
        shortcuts(&items(&[], ReadingWidth::Wide, true), &mut all);
        assert!(all.contains(&key("cmd+f")) && all.contains(&key("cmd+comma")));
        for (i, chord) in all.iter().enumerate() {
            assert!(!all[..i].contains(chord), "{chord:?} is taken twice");
        }
    }
}
