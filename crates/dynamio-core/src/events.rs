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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyAction {
    ToggleDrawer,
}

impl HotkeyAction {
    pub const fn id(self) -> i32 {
        match self {
            HotkeyAction::ToggleDrawer => 1,
        }
    }

    pub fn from_id(id: i32) -> Option<Self> {
        (id == 1).then_some(HotkeyAction::ToggleDrawer)
    }
}

#[derive(Debug, Clone)]
pub enum ServiceEvent {
    Theme(Box<ThemeTokens>),
    Wallpaper(Option<PathBuf>),
    Stats(SystemStats),
    Audio(AudioState),
    ConfigReloaded(Box<Config>),
    ConfigError(String),
    Hotkey(HotkeyAction),
}

/// How services publish events without knowing about the UI toolkit.
pub type Sink = Arc<dyn Fn(ServiceEvent) + Send + Sync>;
