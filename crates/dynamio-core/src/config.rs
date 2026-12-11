//! TOML configuration schema. Every field has a default, so partial files are valid.

use crate::theme::ThemeMode;
use serde::{Deserialize, Serialize};

pub const DEFAULT_TOML: &str = include_str!("../../../config/default.toml");

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub general: General,
    pub appearance: Appearance,
    pub palette: PaletteConfig,
    pub bar: BarConfig,
    pub drawer: DrawerConfig,
    pub telemetry: TelemetryConfig,
    pub launcher: LauncherConfig,
    pub visualizer: VisualizerConfig,
    pub dock: DockConfig,
    pub wallpapers: WallpapersConfig,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WallpapersConfig {
    /// Folders to browse. Empty = Pictures\Wallpapers, Pictures, and the current wallpaper's folder.
    /// `%VAR%` environment variables are expanded.
    pub folders: Vec<String>,
    /// Look inside sub-folders too.
    pub recursive: bool,
    /// Upper bound on wallpapers shown (keeps memory in check).
    pub max: usize,
}

impl Default for WallpapersConfig {
    fn default() -> Self {
        Self { folders: Vec::new(), recursive: true, max: 100 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DockConfig {
    pub enabled: bool,
    /// What to do with the Windows taskbar while Dynamio runs (restored on quit).
    pub windows_taskbar: TaskbarMode,
    /// Slide away until the mouse touches the bottom edge.
    pub auto_hide: bool,
    /// Keep maximized windows from going under the dock.
    pub reserve_space: bool,
    pub icon_size: u32,
    /// Minimized windows bend and pour into their dock icon (macOS "genie").
    pub minimize_animation: bool,
    pub pinned: Vec<AppSpec>,
}

impl Default for DockConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            windows_taskbar: TaskbarMode::Hidden,
            auto_hide: false,
            reserve_space: true,
            icon_size: 44,
            minimize_animation: true,
            pinned: vec![AppSpec {
                name: "File Explorer".into(),
                command: "explorer.exe".into(),
                args: None,
                glyph: None,
            }],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VisualizerConfig {
    /// Capture system audio (WASAPI loopback) for the spectrum + reactive rings.
    pub enabled: bool,
    pub bands: usize,
    /// Tiny live meter next to the now-playing chip in the bar.
    pub bar_meter: bool,
}

impl Default for VisualizerConfig {
    fn default() -> Self {
        Self { enabled: true, bands: 36, bar_meter: true }
    }
}

impl Config {
    pub fn parse(s: &str) -> Result<Self, toml::de::Error> {
        toml::from_str(s)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct General {
    pub hotkey: String,
    /// Opens/closes the wallpaper picker. Empty disables it.
    pub wallpaper_hotkey: String,
    /// Tapping the Windows key on its own opens the launcher instead of Start.
    pub win_key_opens_launcher: bool,
}

impl Default for General {
    fn default() -> Self {
        Self { hotkey: "Win+Alt+Space".into(), wallpaper_hotkey: "Win+Alt+W".into(), win_key_opens_launcher: true }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Backdrop {
    None,
    Mica,
    #[default]
    Acrylic,
    Tabbed,
    Blur,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub mode: ThemeMode,
    pub backdrop: Backdrop,
    pub surface_opacity: f32,
    pub radius: f32,
    pub font: String,
    pub icon_font: String,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            mode: ThemeMode::Auto,
            backdrop: Backdrop::Acrylic,
            surface_opacity: 0.78,
            radius: 14.0,
            font: "Segoe UI Variable Text".into(),
            icon_font: "Segoe Fluent Icons".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PaletteConfig {
    /// `wallpaper`, `accent`, or a `#rrggbb` colour.
    pub source: String,
    pub poll_ms: u64,
    pub export_scheme: bool,
}

impl Default for PaletteConfig {
    fn default() -> Self {
        Self { source: "wallpaper".into(), poll_ms: 2000, export_scheme: true }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BarConfig {
    pub enabled: bool,
    pub height: u32,
    pub margin: u32,
    pub click_through: bool,
    /// Register as an AppBar so maximized windows stop below the bar.
    pub reserve_space: bool,
    pub show_desktops: bool,
    pub show_media: bool,
    pub show_seconds: bool,
    /// Background apps' tray icons (the notification area).
    pub tray: bool,
    pub style: BarStyle,
    /// Slide away until the mouse touches the top edge (gives the space back to apps).
    pub auto_hide: bool,
    /// Get out of the way the moment a fullscreen app (game, video) is in front. Off: the bar stays.
    pub hide_in_fullscreen: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BarStyle {
    /// One rounded pill with a margin around it.
    #[default]
    Floating,
    /// Separate pills for the left, centre and right groups.
    Islands,
    /// Full width, flush with the screen edge, square corners.
    Edge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskbarMode {
    /// The normal Windows taskbar.
    Visible,
    /// Windows taskbar with auto-hide on.
    AutoHide,
    /// Hidden completely; the dock replaces it.
    #[default]
    Hidden,
}

impl Default for BarConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            height: 44,
            margin: 8,
            click_through: false,
            reserve_space: true,
            show_desktops: true,
            show_media: true,
            show_seconds: true,
            tray: true,
            style: BarStyle::Floating,
            auto_hide: false,
            hide_in_fullscreen: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DrawerConfig {
    pub width: u32,
    pub height: u32,
}

impl Default for DrawerConfig {
    fn default() -> Self {
        Self { width: 780, height: 600 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TelemetryConfig {
    pub interval_ms: u64,
}

impl Default for TelemetryConfig {
    fn default() -> Self {
        Self { interval_ms: 1000 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LauncherConfig {
    pub index_start_menu: bool,
    pub max_results: usize,
    pub apps: Vec<AppSpec>,
}

impl Default for LauncherConfig {
    fn default() -> Self {
        Self { index_start_menu: true, max_results: 7, apps: Vec::new() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppSpec {
    pub name: String,
    /// Anything `ShellExecute` accepts: exe, path, .lnk, URI (`ms-settings:`), ...
    pub command: String,
    #[serde(default)]
    pub args: Option<String>,
    #[serde(default)]
    pub glyph: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_file_parses() {
        let c = Config::parse(DEFAULT_TOML).expect("default.toml must parse");
        assert_eq!(c.general.hotkey, "Win+Alt+Space");
        assert!(!c.launcher.apps.is_empty());
    }

    #[test]
    fn partial_file_uses_defaults() {
        let c = Config::parse("[bar]\nheight = 32\n").unwrap();
        assert_eq!(c.bar.height, 32);
        assert_eq!(c.bar.margin, 8);
        assert_eq!(c.appearance.backdrop, Backdrop::Acrylic);
    }
}
