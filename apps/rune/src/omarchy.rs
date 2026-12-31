//! Mdow on Omarchy: the current theme's colours, as the app's palette.
//!
//! Omarchy keeps the applied theme in `~/.local/state/omarchy/current/theme`. Its `colors.toml`
//! holds the palette, resolved here with the same fallbacks as `omarchy-theme-color`, so any
//! theme works, stock or third-party, and `omarchy theme set` recolours open windows at once.
//! Settings › Appearance › Light or Dark goes back to Mdow's own colours, `MDOW_OMARCHY=off`
//! turns this off, and `MDOW_OMARCHY_THEME=<dir>` reads a theme from somewhere else.

use crate::theme::{Palette, contrast};
use rune::Color;
use rune_fs_watch::{RecursiveMode, WatchEvent, Watcher};
use rune_kit::{legible_on_all, over};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::Duration;

static CURRENT: Mutex<Option<Palette>> = Mutex::new(None);
static REVISION: AtomicU64 = AtomicU64::new(0);

/// The Omarchy theme's palette, when there is one.
pub fn palette() -> Option<Palette> {
    *CURRENT.lock().unwrap()
}

/// Bumped each time the theme changes.
pub fn revision() -> u64 {
    REVISION.load(Ordering::Relaxed)
}

fn state_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    Some(home.join(".local/state/omarchy/current"))
}

fn theme_dir() -> Option<PathBuf> {
    match std::env::var_os("MDOW_OMARCHY_THEME") {
        Some(dir) => Some(PathBuf::from(dir)),
        None => Some(state_dir()?.join("theme")),
    }
}

fn load(dir: &Path, rounding: impl FnOnce() -> f32) -> Option<Palette> {
    let colors = std::fs::read_to_string(dir.join("colors.toml")).ok()?;
    Some(build(&colors, dir.join("light.mode").exists(), rounding()))
}

pub fn start() {
    let pinned = std::env::var_os("MDOW_OMARCHY_THEME").is_some();
    if !cfg!(target_os = "linux")
        || (rune::is_headless() && !pinned)
        || std::env::var_os("MDOW_OMARCHY").is_some_and(|v| v == "off")
    {
        return;
    }
    let loaded = theme_dir().and_then(|dir| load(&dir, hyprland_rounding));
    *CURRENT.lock().unwrap() = loaded;
    let (Some(shown), Some(dir), false) = (loaded, state_dir(), pinned) else { return };
    std::thread::spawn(move || {
        follow(&dir, Some(shown), hyprland_rounding, |next| {
            *CURRENT.lock().unwrap() = next;
            REVISION.fetch_add(1, Ordering::Relaxed);
            crate::windows::wake_all();
        })
    });
}

/// Watches Omarchy's `dir` and calls `show` with each palette that differs from the one `shown`.
fn follow(
    dir: &Path,
    mut shown: Option<Palette>,
    rounding: impl Fn() -> f32,
    show: impl Fn(Option<Palette>),
) {
    let (tx, rx) = mpsc::channel();
    let Ok(mut watcher) = Watcher::new(move |event| {
        let _ = tx.send(event.is_ok_and(|e| moved_in(&e)));
    }) else {
        return;
    };
    // The theme directory is swapped as a whole, so watch its parent.
    if watcher.watch(dir, RecursiveMode::NonRecursive).is_err() {
        return;
    }
    let theme = dir.join("theme");
    let change = |shown: &mut Option<Palette>, next: Option<Palette>| {
        if *shown != next {
            *shown = next;
            show(next);
        }
    };
    while let Ok(mut whole) = rx.recv() {
        loop {
            // The new colours show at once, with the corners as they are.
            if whole
                && let Some(was) = shown
                && let Some(next) = load(&theme, || was.radius)
            {
                change(&mut shown, Some(next));
            }
            // Wait for the swap (and Hyprland's reload) to finish.
            match rx.recv_timeout(Duration::from_millis(350)) {
                Ok(moved) => whole = moved,
                Err(_) => break,
            }
        }
        change(&mut shown, load(&theme, &rounding));
    }
}

/// Whether `next-theme` became `theme`, as Omarchy does once its files are all written. One written
/// where it is may be half there. A rename with one path may be the old theme moved away.
fn moved_in(event: &WatchEvent) -> bool {
    event.kind.is_rename()
        && matches!(&event.paths[..], [from, to]
            if from.ends_with("next-theme") && to.ends_with("theme"))
}

/// Hyprland's `decoration:rounding`, which Omarchy's own surfaces mirror.
fn hyprland_rounding() -> f32 {
    std::process::Command::new("hyprctl")
        .args(["getoption", "decoration:rounding", "-j"])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()
        .and_then(|output| {
            let value: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
            value.get("int")?.as_f64()
        })
        .map_or(0.0, |n| n as f32)
}

/// `key = value` pairs from a flat TOML file, ignoring comments and sections.
fn parse_pairs(text: &str) -> HashMap<String, String> {
    let mut pairs = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        let key = key.trim().trim_matches(['"', '\'']);
        let value = value.trim();
        let value = match value.chars().next() {
            Some(quote @ ('"' | '\'')) => {
                value[1..].split(quote).next().unwrap_or_default().to_string()
            }
            _ => value.split('#').next().unwrap_or_default().trim().to_string(),
        };
        pairs.insert(key.to_string(), value);
    }
    pairs
}

fn parse_color(value: &str) -> Option<Color> {
    rune::color::hex(value.trim()).map(|c| c.alpha(1.0))
}

/// A colour's red, green and blue, 0 to 1.
fn rgb(c: Color) -> [f64; 3] {
    let hex = c.hex();
    let part = |i: usize| {
        u8::from_str_radix(hex.get(i..i + 2).unwrap_or("00"), 16).unwrap_or(0) as f64 / 255.0
    };
    [part(1), part(3), part(5)]
}

fn build(colors: &str, light_file: bool, rounding: f32) -> Palette {
    let raw = parse_pairs(colors);
    let get = |key: &str| raw.get(key).and_then(|v| parse_color(v));
    let first = |keys: &[&str]| keys.iter().find_map(|key| get(key));
    let fallback = |hex: &str| rune::color::hex(hex).unwrap_or(Color::BLACK);

    // The cascade from `omarchy-theme-color`: legacy short names, then ANSI `colorN` names,
    // then shades derived from the base colours.
    let bg = first(&["background", "bg", "color0"]).unwrap_or_else(|| fallback("#1a1b26"));
    let fg = first(&["foreground", "fg", "color7"]).unwrap_or_else(|| fallback("#c0caf5"));
    let red = first(&["red", "color1"]).unwrap_or(fg);
    let green = first(&["green", "color2"]).unwrap_or(fg);
    let yellow = first(&["yellow", "color3"]).unwrap_or(fg);
    let blue = first(&["blue", "color4"]).unwrap_or(fg);
    let magenta = first(&["magenta", "purple", "color5"]).unwrap_or(fg);
    let orange = first(&["orange"]).unwrap_or(yellow);
    let dark_fg = first(&["dark_foreground", "dark_fg", "color8"]).unwrap_or(fg);
    let muted = first(&["muted", "color8"]).unwrap_or(dark_fg);
    let accent = first(&["accent"]).unwrap_or(blue);
    let selection = first(&["selection", "selection_background", "color8"]).unwrap_or(bg);
    let chrome =
        first(&["dark_background", "dark_bg"]).unwrap_or_else(|| bg.mix(Color::BLACK, 0.25));
    let bright_magenta = first(&["bright_magenta", "bright_purple", "color13"])
        .unwrap_or_else(|| magenta.mix(Color::WHITE, 0.2));

    // Theme mode, in `omarchy-theme-color`'s order: `mode`, legacy `theme_type`, a `light.mode`
    // file, then the background's brightness.
    let dark = match raw.get("mode").or_else(|| raw.get("theme_type")).map(String::as_str) {
        Some("light") => false,
        Some("dark") => true,
        _ if light_file => false,
        _ => rgb(bg).iter().sum::<f64>() <= 1.5,
    };

    // Several themes make dark_background the same as background, which would lose code blocks
    // and table headers against the page.
    let well = if contrast(chrome, bg) < 1.04 { bg.mix(fg, 0.05) } else { chrome };
    let hover = fg.alpha(0.08);
    let hovered = [over(hover, bg), over(hover, chrome)];
    let surfaces = [bg, chrome, hovered[0], hovered[1]];
    let quiet = |faded: f32, target: f64| {
        (0..=100)
            .map(|step| fg.mix(bg, faded * (1.0 - step as f32 / 100.0)))
            .find(|c| surfaces.iter().all(|s| contrast(*c, *s) >= target))
            .unwrap_or_else(|| legible_on_all(fg, &surfaces, target as f32))
    };
    let least = surfaces.iter().map(|s| contrast(fg, *s)).fold(f64::INFINITY, f64::min);
    let secondary = (4.5 * least).sqrt().clamp(4.5, 6.0);

    Palette {
        id: 0,
        dark,
        // Omarchy's surfaces are flat and square, or as round as Hyprland's windows.
        radius: rounding.clamp(0.0, 16.0),
        chrome,
        paper: bg,
        elevated: bg,
        well,
        track: over(fg.alpha(0.14), bg),
        text: fg,
        secondary: quiet(0.3, secondary),
        tertiary: quiet(0.45, 4.5),
        line: muted.mix(bg, 0.45),
        strong_line: muted,
        hover,
        selected: fg.alpha(0.18),
        accent,
        accent_text: accent,
        on_accent: Color::WHITE,
        accent_soft: accent.alpha(0.14),
        selection: selection.alpha(0.6),
        inline_code_bg: fg.alpha(0.08),
        quote_bar: fg.alpha(0.25),
        mark: yellow.alpha(0.4),
        find_match: yellow,
        find_current: accent,
        on_find_current: Color::WHITE,
        added: green,
        removed: red,
        shadow: Color::BLACK.alpha(0.0),
        syntax: [dark_fg, bright_magenta, green, blue, orange],
        alerts: [blue, green, magenta, yellow, red],
    }
    .legible()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FLEXOKI: &str = "mode = \"light\"\naccent = \"#205EA6\"\nbackground = \"#FFFCF0\"\n\
        dark_background = \"#f2efe4\"\nforeground = \"#100F0F\"\ndark_foreground = \"#878580\"\n\
        muted = \"#B7B5AC\"\nselection = \"#CECDC3\"\nyellow = \"#D0A215\"\ngreen = \"#879A39\"\n";

    #[test]
    fn reads_colours_and_mode() {
        let p = build(FLEXOKI, false, 0.0);
        assert!(!p.dark);
        assert_eq!(p.paper.hex()[..7].to_lowercase(), "#fffcf0");
        assert_eq!(p.chrome.hex()[..7].to_lowercase(), "#f2efe4");
        assert_eq!(p.radius, 0.0);
        assert!(p.id >= 2);
    }

    #[test]
    fn any_colour_changes_the_id() {
        let base = build(FLEXOKI, false, 0.0);
        assert_eq!(base.id, build(FLEXOKI, false, 0.0).id);
        // Same background, foreground and accent; only the muted lines differ.
        let other = build(&FLEXOKI.replace("#B7B5AC", "#807E79"), false, 0.0);
        assert_ne!(base.id, other.id);
    }

    #[test]
    fn follows_the_legacy_cascade() {
        let p = build("bg = \"#101010\"\nfg = \"#eeeeee\"\ncolor4 = \"#3366ff\"\n", false, 24.0);
        assert!(p.dark, "a dark background with no mode is a dark theme");
        assert_eq!(p.paper.hex()[..7], *"#101010");
        assert_eq!(p.radius, 16.0, "rounding is capped");
        assert!(!build("bg = \"#101010\"\n", true, 0.0).dark, "light.mode wins");
    }

    #[test]
    fn text_stays_readable_on_every_surface() {
        let tokyo = "mode = \"dark\"\naccent = \"#7aa2f7\"\nmuted = \"#414868\"\n\
            background = \"#1a1b26\"\ndark_background = \"#13141c\"\nforeground = \"#a9b1d6\"\n\
            dark_foreground = \"#565f89\"\nred = \"#f7768e\"\nyellow = \"#e0af68\"\n\
            green = \"#9ece6a\"\nblue = \"#7aa2f7\"\nmagenta = \"#ad8ee6\"\n";
        let white = "mode = \"light\"\naccent = \"#6e6e6e\"\nmuted = \"#808080\"\n\
            background = \"#ffffff\"\ndark_background = \"#f5f5f5\"\nforeground = \"#000000\"\n\
            yellow = \"#4a4a4a\"\ngreen = \"#3a3a3a\"\nred = \"#2a2a2a\"\n";
        let black = "accent = \"#8d8d8d\"\nbackground = \"#000000\"\nforeground = \"#ffffff\"\n\
            dark_background = \"#090909\"\nyellow = \"#cecece\"\n";
        for theme in [FLEXOKI, tokyo, white, black] {
            crate::theme::tests::reads_everywhere(theme, &build(theme, false, 0.0));
        }
    }

    fn installed() -> Vec<(String, Palette)> {
        let dirs = std::fs::read_dir("/usr/share/omarchy/themes").into_iter().flatten().flatten();
        dirs.filter_map(|dir| {
            let colors = std::fs::read_to_string(dir.path().join("colors.toml")).ok()?;
            let light = dir.path().join("light.mode").exists();
            let name = dir.file_name().to_string_lossy().into_owned();
            Some((name, build(&colors, light, 0.0)))
        })
        .collect()
    }

    #[test]
    fn a_segmented_control_shows_its_selection_on_every_theme() {
        let black = "background = \"#000000\"\ndark_background = \"#090909\"\n\
            foreground = \"#ffffff\"\n";
        let mut themes = installed();
        themes.extend([FLEXOKI, black].map(|t| (t.to_string(), build(t, false, 0.0))));
        for (name, p) in themes {
            // The kit draws the selected segment in `bg_base` on a track of `layer_01`.
            let c = p.kit().c;
            let step = contrast(c.bg_base, c.layer_01);
            assert!(step >= 1.2, "the selected segment is {step:.2} from its track in {name}");
            for (ink, fill) in [(c.text_base, c.bg_base), (c.text_muted, c.layer_01)] {
                let ratio = contrast(ink, fill);
                assert!(ratio >= 4.5, "a segment's label is {ratio:.2} in {name}");
            }
        }
    }

    /// What `follow` did: the page's colour and corners it showed, or its question to Hyprland.
    #[cfg(target_os = "linux")]
    #[derive(Debug, PartialEq)]
    enum Step {
        Shown(Option<(String, f32)>),
        AskedHyprland,
    }

    /// Omarchy's folder with a theme in it, followed.
    #[cfg(target_os = "linux")]
    struct Desktop {
        dir: crate::tests::TempDir,
        steps: mpsc::Receiver<Step>,
        /// What Hyprland answers.
        corners: std::sync::Arc<Mutex<f32>>,
    }

    #[cfg(target_os = "linux")]
    impl Desktop {
        fn new(name: &str) -> Desktop {
            let dir = crate::tests::TempDir::new(name);
            let corners = std::sync::Arc::new(Mutex::new(4.0));
            let (tx, steps) = mpsc::channel();
            let desktop = Desktop { dir, steps, corners: corners.clone() };
            desktop.write("theme", "#101010");
            let path = desktop.dir.to_path_buf();
            std::thread::spawn(move || {
                let shown = load(&path.join("theme"), || 4.0);
                let asked = tx.clone();
                let rounding = move || {
                    // Before the test hears of it, which may change them for the next question.
                    let answer = *corners.lock().unwrap();
                    let _ = asked.send(Step::AskedHyprland);
                    answer
                };
                follow(&path, shown, rounding, |next| {
                    let look = next.map(|p| (p.paper.hex()[..7].to_lowercase(), p.radius));
                    let _ = tx.send(Step::Shown(look));
                });
            });
            // It's watching once a change is answered.
            for _ in 0..20 {
                std::fs::write(desktop.dir.join("theme.name"), "").unwrap();
                match desktop.steps.recv_timeout(Duration::from_secs(1)) {
                    Ok(_) => return desktop,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => panic!("nothing is watched"),
                }
            }
            panic!("no change is answered");
        }

        fn write(&self, folder: &str, background: &str) {
            let folder = self.dir.join(folder);
            std::fs::create_dir_all(&folder).unwrap();
            let colors = format!("mode = \"dark\"\nbackground = \"{background}\"\n");
            std::fs::write(folder.join("colors.toml"), colors).unwrap();
        }

        /// As `omarchy-theme-set` does it: the old theme goes and the next takes its name.
        fn swap(&self, background: &str) {
            self.write("next-theme", background);
            std::fs::remove_dir_all(self.dir.join("theme")).unwrap();
            std::fs::rename(self.dir.join("next-theme"), self.dir.join("theme")).unwrap();
            std::fs::write(self.dir.join("theme.name"), background).unwrap();
        }

        /// Everything done about the changes so far: up to its next question to Hyprland, which
        /// one more change brings.
        fn done(&self) -> Vec<Step> {
            let mut all = Vec::new();
            for last in [false, true] {
                loop {
                    let step = self.steps.recv_timeout(Duration::from_secs(20)).unwrap();
                    let asked = step == Step::AskedHyprland;
                    if !(asked && last) {
                        all.push(step);
                    }
                    if asked {
                        break;
                    }
                }
                if !last {
                    std::fs::write(self.dir.join("theme.name"), "again").unwrap();
                }
            }
            all
        }
    }

    #[cfg(target_os = "linux")]
    fn shown(background: &str, corners: f32) -> Step {
        Step::Shown(Some((background.to_string(), corners)))
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_theme_moved_in_whole_shows_before_hyprland_is_asked() {
        let desktop = Desktop::new("theme-swap");
        desktop.swap("#202020");
        assert_eq!(desktop.done(), [shown("#202020", 4.0), Step::AskedHyprland]);
        desktop.swap("#202020");
        assert_eq!(desktop.done(), [Step::AskedHyprland], "nothing differs");
        *desktop.corners.lock().unwrap() = 9.0;
        desktop.swap("#303030");
        let corners_last = [shown("#303030", 4.0), Step::AskedHyprland, shown("#303030", 9.0)];
        assert_eq!(desktop.done(), corners_last);
    }

    /// The old theme goes with `clear`, and the next is written in its place, half at first.
    #[cfg(target_os = "linux")]
    fn written_in_place(clear: impl Fn(&Path)) {
        let desktop = Desktop::new("theme-half");
        let theme = desktop.dir.join("theme");
        clear(&theme);
        std::fs::create_dir(&theme).unwrap();
        std::fs::write(theme.join("colors.toml"), "background = \"#fff").unwrap();
        std::fs::write(desktop.dir.join("theme.name"), "half").unwrap();
        // Long enough for the half to be read, if it were.
        std::thread::sleep(Duration::from_millis(100));
        desktop.write("theme", "#404040");
        std::fs::write(desktop.dir.join("theme.name"), "whole").unwrap();
        assert_eq!(desktop.done(), [Step::AskedHyprland, shown("#404040", 4.0)]);
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_theme_written_in_place_shows_once_its_whole() {
        written_in_place(|theme| std::fs::remove_dir_all(theme).unwrap());
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_theme_written_where_one_was_moved_away_shows_once_its_whole() {
        let away = crate::tests::TempDir::new("theme-away");
        written_in_place(|theme| std::fs::rename(theme, away.join("theme")).unwrap());
    }

    #[test]
    fn radii_follow_the_theme() {
        assert_eq!(build(FLEXOKI, false, 0.0).r(8.0), 0.0);
        assert_eq!(build(FLEXOKI, false, 6.0).r(8.0), 4.0);
        assert_eq!(build(FLEXOKI, false, 16.0).r(8.0), 8.0, "never rounder than drawn");
        assert_eq!(Palette::get(true).r(8.0), 8.0);
    }
}
