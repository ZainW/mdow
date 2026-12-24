//! App settings, shared by every window and saved as JSON in Application Support.
//!
//! Windows hold a copy and compare [`revision`] in `poll`, so a change made in one window (or in
//! Settings) reaches the others on their next frame.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const DEFAULT_TEXT_SIZE: f32 = 16.0;
pub const TEXT_SIZES: (f32, f32) = (11.0, 28.0);
pub const SIDEBAR_WIDTHS: (f32, f32) = (180.0, 420.0);
pub const ZOOM_STEPS: [f32; 13] =
    [0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];
const MAX_RECENTS: usize = 30;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

impl Appearance {
    pub const ALL: [Appearance; 3] = [Appearance::System, Appearance::Light, Appearance::Dark];
    pub fn of(dark: bool) -> Appearance {
        if dark { Appearance::Dark } else { Appearance::Light }
    }
    pub fn name(self) -> &'static str {
        match self {
            Appearance::System => "Automatic",
            Appearance::Light => "Light",
            Appearance::Dark => "Dark",
        }
    }
}

/// Whether Automatic shows the light or the dark theme now: never while it follows Omarchy.
pub fn shows_in_automatic(dark: bool, system_dark: bool) -> bool {
    dark == system_dark && crate::omarchy::palette().is_none()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BodyFont {
    #[default]
    Charter,
    Inter,
    System,
    NewYork,
    Georgia,
    Avenir,
}

impl BodyFont {
    pub const ALL: [BodyFont; 6] = [
        BodyFont::Charter,
        BodyFont::Inter,
        BodyFont::System,
        BodyFont::NewYork,
        BodyFont::Georgia,
        BodyFont::Avenir,
    ];
    pub fn name(self) -> &'static str {
        match self {
            BodyFont::Charter => "Charter",
            BodyFont::Inter => "Inter",
            BodyFont::System => "San Francisco",
            BodyFont::NewYork => "New York",
            BodyFont::Georgia => "Georgia",
            BodyFont::Avenir => "Avenir Next",
        }
    }
    pub fn offered(self) -> bool {
        crate::platform::MAC
            || matches!(self, BodyFont::Charter | BodyFont::Inter | BodyFont::Georgia)
    }
    /// The CSS family list Rune loads: bundled faces first, installed ones on first use.
    pub fn family(self) -> &'static str {
        match self {
            BodyFont::Charter => "Charter",
            BodyFont::Inter => "Inter Variable",
            BodyFont::System => "SF Pro Text, system-ui, Inter Variable",
            BodyFont::NewYork => "New York, Charter",
            BodyFont::Georgia => "Georgia, Charter",
            BodyFont::Avenir => "Avenir Next, Inter Variable",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CodeFont {
    #[default]
    GeistMono,
    SfMono,
    Menlo,
    Monaco,
}

impl CodeFont {
    pub const ALL: [CodeFont; 4] =
        [CodeFont::GeistMono, CodeFont::SfMono, CodeFont::Menlo, CodeFont::Monaco];
    pub fn name(self) -> &'static str {
        match self {
            CodeFont::GeistMono => "Geist Mono",
            CodeFont::SfMono if crate::platform::MAC => "SF Mono",
            CodeFont::SfMono => "System Mono",
            CodeFont::Menlo => "Menlo",
            CodeFont::Monaco => "Monaco",
        }
    }
    pub fn offered(self) -> bool {
        crate::platform::MAC || matches!(self, CodeFont::GeistMono | CodeFont::SfMono)
    }
    pub fn family(self) -> rune::Family {
        match self {
            CodeFont::GeistMono => rune::Family::Named("Geist Mono"),
            CodeFont::SfMono => rune::Family::SystemMono,
            CodeFont::Menlo => rune::Family::Named("Menlo, Geist Mono"),
            CodeFont::Monaco => rune::Family::Named("Monaco, Geist Mono"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LineSpacing {
    Compact,
    #[default]
    Standard,
    Relaxed,
}

impl LineSpacing {
    pub const ALL: [LineSpacing; 3] =
        [LineSpacing::Compact, LineSpacing::Standard, LineSpacing::Relaxed];
    pub fn name(self) -> &'static str {
        match self {
            LineSpacing::Compact => "Compact",
            LineSpacing::Standard => "Standard",
            LineSpacing::Relaxed => "Relaxed",
        }
    }
    /// Line height as a multiple of the font size, measured against the font's own line height
    /// (about 1.2 em), as TextKit's line height multiple is.
    pub fn multiple(self) -> f32 {
        match self {
            LineSpacing::Compact => 1.18 * 1.2,
            LineSpacing::Standard => 1.32 * 1.2,
            LineSpacing::Relaxed => 1.5 * 1.2,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReadingWidth {
    Narrow,
    #[default]
    Standard,
    Wide,
    Full,
}

impl ReadingWidth {
    pub const ALL: [ReadingWidth; 4] =
        [ReadingWidth::Narrow, ReadingWidth::Standard, ReadingWidth::Wide, ReadingWidth::Full];
    pub fn name(self) -> &'static str {
        match self {
            ReadingWidth::Narrow => "Narrow",
            ReadingWidth::Standard => "Standard",
            ReadingWidth::Wide => "Wide",
            ReadingWidth::Full => "Full",
        }
    }
    /// The text column's maximum width in points at the default text size.
    pub fn points(self) -> Option<f32> {
        match self {
            ReadingWidth::Narrow => Some(600.0),
            ReadingWidth::Standard => Some(720.0),
            ReadingWidth::Wide => Some(920.0),
            ReadingWidth::Full => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SidebarMode {
    #[default]
    Outline,
    Files,
    Recents,
    Search,
}

impl SidebarMode {
    pub const ALL: [SidebarMode; 4] =
        [SidebarMode::Outline, SidebarMode::Files, SidebarMode::Recents, SidebarMode::Search];

    pub fn name(self) -> &'static str {
        match self {
            SidebarMode::Outline => "Outline",
            SidebarMode::Files => "Files",
            SidebarMode::Recents => "Recents",
            SidebarMode::Search => "Search",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Prefs {
    pub appearance: Appearance,
    /// The themes for light and for dark, by id: `theme::options`.
    pub light_theme: String,
    pub dark_theme: String,
    pub body_font: BodyFont,
    pub code_font: CodeFont,
    pub line_spacing: LineSpacing,
    pub reading_width: ReadingWidth,
    pub text_size: f32,
    pub zoom: f32,
    pub open_in_tabs: bool,
    pub reload_on_change: bool,
    /// Darken HTML pages that have no dark appearance of their own, in dark mode.
    pub darken_html: bool,
    /// Notion pages in Mdow, while that's an experiment.
    pub experimental_notion: bool,
    /// The companion panel's width.
    pub companion_width: f32,
    pub sidebar_mode: SidebarMode,
    pub sidebar_open: bool,
    pub sidebar_width: f32,
    /// The companion's model, `providerID/modelID`; None uses OpenCode's default.
    pub companion_model: Option<String>,
    /// The companion's agent: "opencode", "claude", "codex" or "cursor".
    pub companion_agent: String,
    /// Each agent's own command, by agent, set by hand here: Settings has no field for it.
    pub companion_agent_commands: std::collections::BTreeMap<String, String>,
    /// The model each ACP agent runs, by agent; missing uses the agent's own default.
    pub companion_agent_models: std::collections::BTreeMap<String, String>,
    /// The effort picked for each ACP model, by `agent/model`.
    pub companion_efforts: std::collections::BTreeMap<String, String>,
    pub recents: Vec<PathBuf>,
    /// The tabs of each window at the last quit, for restoring them.
    pub session: Vec<Vec<PathBuf>>,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            appearance: Appearance::System,
            light_theme: crate::theme::MDOW_THEME.into(),
            dark_theme: crate::theme::MDOW_THEME.into(),
            body_font: BodyFont::Charter,
            code_font: CodeFont::GeistMono,
            line_spacing: LineSpacing::Standard,
            reading_width: ReadingWidth::Standard,
            text_size: DEFAULT_TEXT_SIZE,
            zoom: 1.0,
            open_in_tabs: true,
            reload_on_change: true,
            darken_html: true,
            experimental_notion: false,
            companion_width: 380.0,
            sidebar_mode: SidebarMode::Outline,
            sidebar_open: true,
            sidebar_width: 240.0,
            companion_model: None,
            companion_agent: "opencode".into(),
            companion_agent_commands: Default::default(),
            companion_agent_models: Default::default(),
            companion_efforts: Default::default(),
            recents: Vec::new(),
            session: Vec::new(),
        }
    }
}

impl Prefs {
    /// What decides the window's colours, to tell when they change.
    pub fn look(&self) -> (Appearance, String, String) {
        (self.appearance, self.light_theme.clone(), self.dark_theme.clone())
    }

    fn set_theme(&mut self, dark: bool, id: &str) {
        let theme = if dark { &mut self.dark_theme } else { &mut self.light_theme };
        *theme = id.to_string();
    }

    /// Sets the theme for light or for dark. That appearance comes on too where it's a choice of
    /// one or the other, or where Automatic follows Omarchy and would never show the theme.
    pub fn pick_theme(&mut self, dark: bool, id: &str) {
        self.set_theme(dark, id);
        if self.appearance != Appearance::System || crate::omarchy::palette().is_some() {
            self.appearance = Appearance::of(dark);
        }
    }

    /// Sets a theme and makes sure it's the one that shows, which Automatic may have to go for.
    pub fn wear_theme(&mut self, dark: bool, id: &str, system_dark: bool) {
        self.set_theme(dark, id);
        if self.appearance != Appearance::System || !shows_in_automatic(dark, system_dark) {
            self.appearance = Appearance::of(dark);
        }
    }

    /// Body text size in points, zoom included.
    pub fn font_size(&self) -> f32 {
        (self.text_size * self.zoom).round()
    }

    /// The text column's width; it grows with the text so lines keep their length when zoomed.
    pub fn column_width(&self, available: f32) -> f32 {
        match self.reading_width.points() {
            None => available,
            Some(points) => available.min(points * self.text_size * self.zoom / DEFAULT_TEXT_SIZE),
        }
    }

    pub fn can_zoom_in(&self) -> bool {
        self.zoom < *ZOOM_STEPS.last().unwrap()
    }
    pub fn can_zoom_out(&self) -> bool {
        self.zoom > ZOOM_STEPS[0]
    }
    pub fn zoom_in(&mut self) {
        self.zoom =
            ZOOM_STEPS.iter().copied().find(|z| *z > self.zoom + 0.001).unwrap_or(self.zoom);
    }
    pub fn zoom_out(&mut self) {
        self.zoom =
            ZOOM_STEPS.iter().rev().copied().find(|z| *z < self.zoom - 0.001).unwrap_or(self.zoom);
    }

    pub fn reset_reading(&mut self) {
        let d = Prefs::default();
        self.body_font = d.body_font;
        self.code_font = d.code_font;
        self.line_spacing = d.line_spacing;
        self.reading_width = d.reading_width;
        self.text_size = d.text_size;
        self.zoom = d.zoom;
    }

    pub fn reading_is_default(&self) -> bool {
        let mut reset = self.clone();
        reset.reset_reading();
        reset == *self
    }

    /// These settings within what Settings and the window can set: the file may have been
    /// edited by hand.
    fn clamped(mut self) -> Prefs {
        let d = Prefs::default();
        let within = |v: f32, (min, max): (f32, f32), default: f32| {
            if v.is_finite() { v.clamp(min, max) } else { default }
        };
        let zooms = (ZOOM_STEPS[0], ZOOM_STEPS[ZOOM_STEPS.len() - 1]);
        let companion = (crate::companion::MIN_WIDTH, crate::companion::MAX_WIDTH);
        self.text_size = within(self.text_size, TEXT_SIZES, d.text_size);
        self.zoom = within(self.zoom, zooms, d.zoom);
        self.sidebar_width = within(self.sidebar_width, SIDEBAR_WIDTHS, d.sidebar_width);
        self.companion_width = within(self.companion_width, companion, d.companion_width);
        self.recents.truncate(MAX_RECENTS);
        self
    }

    pub fn note_recent(&mut self, path: &Path) {
        let path = crate::files::normalize(path);
        self.recents.retain(|p| *p != path);
        self.recents.insert(0, path);
        self.recents.truncate(MAX_RECENTS);
    }
}

#[cfg(not(test))]
static PREFS: Mutex<Option<(Prefs, u64)>> = Mutex::new(None);
// Tests run in parallel, each on its own thread, so each keeps its own settings.
#[cfg(test)]
thread_local! {
    static PREFS: Mutex<Option<(Prefs, u64)>> = const { Mutex::new(None) };
}

fn with_prefs<R>(f: impl FnOnce(&mut (Prefs, u64)) -> R) -> R {
    #[cfg(not(test))]
    return f(PREFS.lock().unwrap().get_or_insert_with(|| (load(), 1)));
    #[cfg(test)]
    PREFS.with(|p| f(p.lock().unwrap().get_or_insert_with(|| (load(), 1))))
}

fn file() -> PathBuf {
    crate::platform::settings_file()
}

fn load() -> Prefs {
    // Headless runs (snapshots, scripts, tests) start from the defaults, so they're repeatable.
    if rune::is_headless() || cfg!(test) {
        return Prefs::default();
    }
    crate::platform::migrate_settings();
    std::fs::read(file())
        .ok()
        .and_then(|b| serde_json::from_slice::<Prefs>(&b).ok())
        .map(Prefs::clamped)
        .unwrap_or_default()
}

/// The settings as they stand.
pub fn get() -> Prefs {
    with_prefs(|(p, _)| p.clone())
}

/// Writes the settings whole or not at all: overwritten in place, a crash or a full disk in the
/// middle would leave half a file, which reads as no settings.
fn save(path: &Path, json: &[u8]) -> std::io::Result<()> {
    // Beside the file itself where the settings are a link to it.
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut staged = path.as_os_str().to_owned();
    staged.push(".new");
    let staged = PathBuf::from(staged);
    let done = std::fs::write(&staged, json).and_then(|()| {
        if let Ok(old) = path.metadata() {
            std::fs::set_permissions(&staged, old.permissions())?;
        }
        std::fs::rename(&staged, &path)
    });
    if done.is_err() {
        let _ = std::fs::remove_file(&staged);
    }
    done
}

/// Changes the settings, saves them and bumps the revision every window watches.
pub fn update(f: impl FnOnce(&mut Prefs)) -> Prefs {
    let (before, after) = with_prefs(|(prefs, revision)| {
        let before = prefs.clone();
        f(prefs);
        if *prefs != before {
            *revision += 1;
        }
        (before, prefs.clone())
    });
    if after != before {
        // Like `load`, tests and headless runs keep to memory and leave the real file alone.
        if !rune::is_headless() && !cfg!(test) {
            // One at a time, each of the settings as they are by then: the last is never an old one.
            static SAVING: Mutex<()> = Mutex::new(());
            let _saving = SAVING.lock().unwrap_or_else(|e| e.into_inner());
            if let Ok(json) = serde_json::to_vec_pretty(&get()) {
                let _ = save(&file(), &json);
            }
        }
        crate::windows::wake_all();
    }
    after
}

pub fn revision() -> u64 {
    with_prefs(|(_, revision)| *revision)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hand_edited_settings_are_brought_back_in_range() {
        let json =
            r#"{"textSize": 400, "zoom": 0.001, "sidebarWidth": 1e39, "companionWidth": -5}"#;
        let p = serde_json::from_str::<Prefs>(json).unwrap().clamped();
        assert_eq!((p.text_size, p.zoom), (TEXT_SIZES.1, ZOOM_STEPS[0]));
        assert_eq!(p.sidebar_width, Prefs::default().sidebar_width, "not a number it can draw");
        assert_eq!(p.companion_width, crate::companion::MIN_WIDTH);
        let recents = (0..100).map(|i| PathBuf::from(format!("/{i}.md"))).collect();
        let many = Prefs { recents, ..Prefs::default() };
        assert_eq!(many.clamped().recents.len(), MAX_RECENTS);
        assert_eq!(Prefs::default().clamped(), Prefs::default(), "the defaults are in range");
    }

    #[test]
    fn settings_are_replaced_whole_through_a_link_and_as_open_as_they_were() {
        let dir = crate::tests::TempDir::new("prefs");
        let file = dir.join("settings.json");
        save(&file, b"one").unwrap();
        // What a reader had open stays as it was: nothing is written over it.
        let mut open = std::fs::File::open(&file).unwrap();
        save(&file, b"two").unwrap();
        let mut old = String::new();
        std::io::Read::read_to_string(&mut open, &mut old).unwrap();
        assert_eq!((old.as_str(), std::fs::read(&file).unwrap().as_slice()), ("one", &b"two"[..]));
        #[cfg(unix)]
        {
            use std::os::unix::fs::{PermissionsExt, symlink};
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
            let link = dir.join("link.json");
            symlink(&file, &link).unwrap();
            save(&link, b"three").unwrap();
            assert!(link.is_symlink(), "dotfiles are often links");
            assert_eq!(std::fs::read(&file).unwrap(), b"three");
            assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert_eq!(std::fs::read_dir(&*dir).unwrap().count(), if cfg!(unix) { 2 } else { 1 });
    }
}
