//! Mdow on Omarchy: the current theme's colours, as the app's palette.
//!
//! Omarchy keeps the applied theme in `~/.local/state/omarchy/current/theme`. Its `colors.toml`
//! holds the palette, resolved here with the same fallbacks as `omarchy-theme-color`, so any
//! theme works, stock or third-party, and `omarchy theme set` recolours open windows at once.
//! Settings › Appearance › Light or Dark goes back to Mdow's own colours, `MDOW_OMARCHY=off`
//! turns this off, and `MDOW_OMARCHY_THEME=<dir>` reads a theme from somewhere else.

use crate::theme::Palette;
use rune::Color;
use rune_kit::over;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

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

fn load() -> Option<Palette> {
    let dir = theme_dir()?;
    let colors = std::fs::read_to_string(dir.join("colors.toml")).ok()?;
    Some(build(&colors, dir.join("light.mode").exists(), hyprland_rounding()))
}

/// Reads the theme and follows it from then on. Does nothing off Linux, with `MDOW_OMARCHY=off`,
/// and in headless runs (which must be repeatable) unless `MDOW_OMARCHY_THEME` names the theme.
pub fn start() {
    let pinned = std::env::var_os("MDOW_OMARCHY_THEME").is_some();
    if !cfg!(target_os = "linux")
        || (rune::is_headless() && !pinned)
        || std::env::var_os("MDOW_OMARCHY").is_some_and(|v| v == "off")
    {
        return;
    }
    *CURRENT.lock().unwrap() = load();
    if palette().is_none() || pinned {
        return;
    }
    let Some(dir) = state_dir() else { return };
    std::thread::spawn(move || {
        use notify::Watcher as _;
        let (tx, rx) = std::sync::mpsc::channel();
        let Ok(mut watcher) = notify::recommended_watcher(move |_| {
            let _ = tx.send(());
        }) else {
            return;
        };
        // The theme directory is swapped as a whole, so watch its parent.
        if watcher.watch(&dir, notify::RecursiveMode::NonRecursive).is_err() {
            return;
        }
        while rx.recv().is_ok() {
            // Wait for the swap (and Hyprland's reload) to finish.
            while rx.recv_timeout(std::time::Duration::from_millis(350)).is_ok() {}
            let next = load();
            let mut current = CURRENT.lock().unwrap();
            if *current != next {
                *current = next;
                drop(current);
                REVISION.fetch_add(1, Ordering::Relaxed);
                crate::windows::wake_all();
            }
        }
    });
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
    let digits = value.trim().strip_prefix('#')?;
    let full = match digits.len() {
        3 => digits.chars().flat_map(|c| [c, c]).collect::<String>(),
        6 => digits.to_string(),
        _ => return None,
    };
    rune::color::hex(&format!("#{full}"))
}

/// A colour's red, green and blue, 0 to 1.
fn rgb(c: Color) -> [f64; 3] {
    let hex = c.hex();
    let part = |i: usize| {
        u8::from_str_radix(hex.get(i..i + 2).unwrap_or("00"), 16).unwrap_or(0) as f64 / 255.0
    };
    [part(1), part(3), part(5)]
}

/// WCAG relative luminance.
fn luminance(c: Color) -> f64 {
    let lin = |v: f64| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    let [r, g, b] = rgb(c);
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

fn contrast(a: Color, b: Color) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The nearest colour to `color` that reaches `target` against every surface it sits on.
/// Colours that already pass are untouched, so a theme only changes where it would be hard to
/// read.
fn legible(color: Color, surfaces: &[Color], target: f64) -> Color {
    legible_on(color, |_| surfaces.to_vec(), target)
}

/// [`legible`] for a colour that also tints what it sits on: `surfaces` gives them for each
/// colour tried.
fn legible_on(color: Color, surfaces: impl Fn(Color) -> Vec<Color>, target: f64) -> Color {
    let passes = |c: Color| surfaces(c).iter().all(|s| contrast(c, *s) >= target);
    if passes(color) {
        return color;
    }
    let surfaces = surfaces(color);
    let darkest = surfaces.iter().map(|s| luminance(*s)).fold(1.0, f64::min);
    let lightest = surfaces.iter().map(|s| luminance(*s)).fold(0.0, f64::max);
    let goal = if lightest + darkest > 0.36 { Color::BLACK } else { Color::WHITE };
    (1..=20).map(|step| color.mix(goal, step as f32 / 20.0)).find(|c| passes(*c)).unwrap_or(goal)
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
    // Text fainter than the body's: `faded` of the way to the page, or as much of that as reads
    // everywhere. It is never louder than the text it steps back from.
    let quiet = |faded: f32, target: f64| {
        (0..=100)
            .map(|step| fg.mix(bg, faded * (1.0 - step as f32 / 100.0)))
            .find(|c| surfaces.iter().all(|s| contrast(*c, *s) >= target))
            .unwrap_or_else(|| legible(fg, &surfaces, target))
    };
    // `tertiary` goes to 4.5 and `secondary` halfway from there to the text, so the two stay
    // apart where the text itself has little to spare.
    let least = surfaces.iter().map(|s| contrast(fg, *s)).fold(f64::INFINITY, f64::min);
    let secondary = (4.5 * least).sqrt().clamp(4.5, 6.0);
    let code = |color: Color| legible(color, &[well, bg], 4.5);
    // An alert's label is small text on a tint of its own colour (`Ctx::alert`).
    let tint = |c: Color| over(c.alpha(if dark { 0.09 } else { 0.06 }), bg);
    let alert = |color: Color| legible_on(color, |c| vec![tint(c)], 4.5);
    let alerts = [blue, green, magenta, yellow, red].map(alert);
    // The same for a diff's lines and the pills by it.
    let diff = |color: Color| {
        let on = |c: Color| vec![bg, well, over(c.alpha(0.12), bg), over(c.alpha(0.12), well)];
        legible_on(color, on, 4.5)
    };
    let accent = legible(accent, &[bg, chrome], 4.5);
    let accent_soft = accent.alpha(0.14);
    let mut linked = vec![bg, chrome, well, over(accent_soft, bg)];
    linked.extend(hovered);
    linked.extend(alerts.map(tint));
    let accent_text = legible(accent, &linked, 4.5);
    let on_accent = if contrast(Color::BLACK, accent) >= contrast(Color::WHITE, accent) {
        Color::BLACK
    } else {
        Color::WHITE
    };
    // As strong as leaves the text on it readable.
    let find_match = (0..=12)
        .map(|step| yellow.alpha(0.4 - step as f32 * 0.02))
        .find(|c| contrast(fg, over(*c, bg)) >= 4.5 && contrast(fg, over(*c, well)) >= 4.5)
        .unwrap_or(yellow.alpha(0.16));

    let palette = Palette {
        id: 0,
        dark,
        // Omarchy's surfaces are flat and square, or as round as Hyprland's windows.
        radius: rounding.clamp(0.0, 16.0),
        chrome,
        paper: bg,
        elevated: bg,
        well,
        // `well` can be a hair from the page, which leaves the selected segment unmarked.
        track: over(fg.alpha(0.14), bg),
        text: fg,
        secondary: quiet(0.3, secondary),
        tertiary: quiet(0.45, 4.5),
        line: muted.mix(bg, 0.45),
        strong_line: muted,
        hover,
        selected: fg.alpha(0.18),
        accent,
        accent_text,
        on_accent,
        accent_soft,
        selection: selection.alpha(0.6),
        inline_code_bg: fg.alpha(0.08),
        quote_bar: fg.alpha(0.25),
        mark: yellow.alpha(0.4),
        find_match,
        find_current: accent,
        on_find_current: on_accent,
        added: diff(green),
        removed: diff(red),
        shadow: Color::BLACK.alpha(0.0),
        syntax: [code(dark_fg), code(bright_magenta), code(green), code(blue), code(orange)],
        alerts,
    };
    // The id names this exact palette to the caches of things drawn in its colours, so it is
    // made from every colour in it. Ids 0 and 1 are Mdow's own light and dark.
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hash::hash(&format!("{palette:?}"), &mut hasher);
    Palette { id: (std::hash::Hasher::finish(&hasher) as u32).max(2), ..palette }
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
        // A pale light theme, a mid-contrast dark one, and two with no hues at all.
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
            let p = build(theme, false, 0.0);
            let check = |role: &str, color: Color, surface: Color| {
                let ratio = contrast(color, surface);
                assert!(ratio >= 4.5, "{role} on {}: {ratio:.2} in {theme}", surface.hex());
            };
            for surface in [p.paper, p.chrome] {
                check("accent", p.accent, surface);
                for surface in [surface, over(p.hover, surface)] {
                    check("secondary", p.secondary, surface);
                    check("tertiary", p.tertiary, surface);
                    check("accent text", p.accent_text, surface);
                }
            }
            check("ink on the accent", p.on_accent, p.accent);
            check("the current match", p.on_find_current, p.find_current);
            check("another match", p.text, over(p.find_match, p.paper));
            for color in p.alerts {
                let tint = over(color.alpha(if p.dark { 0.09 } else { 0.06 }), p.paper);
                check("an alert's label", color, tint);
                check("a link in an alert", p.accent_text, tint);
            }
            for color in [p.added, p.removed] {
                check("a diff's mark", color, over(color.alpha(0.12), p.well));
            }
            // The theme's own colours can be too faint for code on paper; they are nudged.
            for token in p.syntax {
                check("code", token, p.well);
                check("code", token, p.paper);
            }
            let step = contrast(p.secondary, p.paper) - contrast(p.tertiary, p.paper);
            assert!(step > 0.4, "secondary stays above tertiary: {step:.2} in {theme}");
        }
    }

    /// The themes Omarchy installs, by name; none off Omarchy.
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

    #[test]
    fn mdow_text_stays_readable_too() {
        for p in [Palette::get(false), Palette::get(true)] {
            for surface in [p.paper, p.chrome, p.elevated] {
                for color in [p.secondary, p.tertiary, p.accent_text] {
                    assert!(contrast(color, surface) >= 4.5, "{} {}", color.hex(), surface.hex());
                }
            }
            assert!(contrast(p.on_accent, p.accent) >= 4.5);
            assert!(contrast(p.on_find_current, over(p.find_current, p.paper)) >= 4.5);
            assert!(contrast(p.syntax[0], p.well) >= 4.5);
        }
    }

    #[test]
    fn radii_follow_the_theme() {
        assert_eq!(build(FLEXOKI, false, 0.0).r(8.0), 0.0);
        assert_eq!(build(FLEXOKI, false, 6.0).r(8.0), 4.0);
        assert_eq!(build(FLEXOKI, false, 16.0).r(8.0), 8.0, "never rounder than drawn");
        assert_eq!(Palette::get(true).r(8.0), 8.0);
    }
}
