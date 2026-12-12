//! Platform-independent core for Dynamio. No OS calls live here, so everything is
//! unit-testable on any machine.

pub mod color;
pub mod config;
pub mod events;
pub mod hotkey;
pub mod launcher;
pub mod palette;
pub mod spectrum;
pub mod theme;
pub mod tiling;

pub use color::{Oklab, Oklch, Rgb};
pub use config::Config;
pub use events::{
    ArtImage, AudioState, Desktops, DockItem, TrayIcon, WallThumb, HotkeyAction, MediaState, PowerState, ServiceEvent, Sink, SystemStats,
};
pub use theme::{ThemeMode, ThemeTokens};
