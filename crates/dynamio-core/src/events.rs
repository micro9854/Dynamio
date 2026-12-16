//! Messages flowing from background services to the UI.

use crate::{config::Config, theme::ThemeTokens};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SystemStats {
    /// Total CPU usage, 0..1.
    pub cpu: f32,
    pub mem_used: u64,
    pub mem_total: u64,
}

impl SystemStats {
    pub fn mem_fraction(&self) -> f32 {
        if self.mem_total == 0 { 0.0 } else { self.mem_used as f32 / self.mem_total as f32 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct AudioState {
    /// Master volume, 0..1.
    pub volume: f32,
    pub muted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PowerState {
    /// `None` on desktops without a battery.
    pub battery: Option<u8>,
    pub charging: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Desktops {
    pub count: usize,
    /// Zero-based index of the active virtual desktop.
    pub current: usize,
}

/// Decoded RGBA album art.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct MediaState {
    pub title: String,
    pub artist: String,
    pub album: String,
    /// Friendly name of the source app, e.g. "Spotify".
    pub source: String,
    pub playing: bool,
    /// Seconds.
    pub position: f64,
    pub duration: f64,
    pub art: Option<Arc<ArtImage>>,
}

impl MediaState {
    pub fn is_empty(&self) -> bool {
        self.title.is_empty() && self.artist.is_empty()
    }
}

/// One icon in the dock: a pinned app, a running app, or both.
#[derive(Debug, Clone, PartialEq)]
pub struct DockItem {
    /// Stable identity (normalised exe path, or a window handle for frame-hosted apps).
    pub key: String,
    pub name: String,
    pub icon: Option<Arc<ArtImage>>,
    pub pinned: bool,
    /// Position in `dock.pinned`, for unpinning.
    pub pin_index: Option<usize>,
    /// Executable path, empty when unknown (used for pinning).
    pub exe: String,
    pub windows: usize,
    /// The app's top-level windows (for the minimize animation's target).
    pub hwnds: Vec<isize>,
    pub focused: bool,
}

/// A background app's notification-area (system tray) icon.
#[derive(Debug, Clone, PartialEq)]
pub struct TrayIcon {
    pub key: String,
    pub tip: String,
    pub icon: Option<Arc<ArtImage>>,
}

/// A wallpaper card for the picker: two pre-masked slanted thumbnails (wide = selected).
#[derive(Debug, Clone)]
pub struct WallThumb {
    pub path: std::path::PathBuf,
    pub wide: ArtImage,
    pub narrow: ArtImage,
    /// Colour family, index into `palette::MOODS`.
    pub mood: u8,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyAction {
    ToggleDrawer,
    ToggleWallpapers,
    /// The floating list of every keyboard shortcut.
    ToggleKeybinds,
}

impl HotkeyAction {
    pub const fn id(self) -> i32 {
        match self {
            HotkeyAction::ToggleDrawer => 1,
            HotkeyAction::ToggleWallpapers => 2,
            HotkeyAction::ToggleKeybinds => 3,
        }
    }

    pub fn from_id(id: i32) -> Option<Self> {
        match id {
            1 => Some(HotkeyAction::ToggleDrawer),
            2 => Some(HotkeyAction::ToggleWallpapers),
            3 => Some(HotkeyAction::ToggleKeybinds),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum ServiceEvent {
    Theme(Box<ThemeTokens>),
    Wallpaper(Option<PathBuf>),
    Stats(SystemStats),
    Audio(AudioState),
    Power(PowerState),
    Desktops(Desktops),
    /// `None` when no media session exists.
    Media(Option<Box<MediaState>>),
    Spectrum(crate::spectrum::SpectrumFrame),
    Dock(Vec<DockItem>),
    Tray(Vec<TrayIcon>),
    /// Wallpaper files found by a scan (sorted), before any thumbnails exist.
    WallpaperList(Vec<std::path::PathBuf>),
    WallpaperThumb(Box<WallThumb>),
    /// A listed wallpaper that couldn't be read (corrupt, deleted, not really an image).
    WallpaperBroken(std::path::PathBuf),
    /// A fullscreen app (game, video) owns the foreground on the primary monitor.
    Fullscreen(bool),
    ConfigReloaded(Box<Config>),
    ConfigError(String),
    Hotkey(HotkeyAction),
}

/// How services publish events without knowing about the UI toolkit.
pub type Sink = Arc<dyn Fn(ServiceEvent) + Send + Sync>;
