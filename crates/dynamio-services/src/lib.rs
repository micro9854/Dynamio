//! Background services. Each runs on its own thread, accepts commands over an `mpsc`
//! channel, and reports through a [`Sink`]. Nothing here knows about the UI toolkit.

pub mod config_watch;
pub mod dock;
pub mod media;
pub mod palette;
pub mod telemetry;
pub mod visualizer;
pub mod wallpapers;

use dynamio_core::{config::{Config, TaskbarMode}, hotkey::Hotkey, HotkeyAction, ServiceEvent, Sink};
use dynamio_win::hotkey::HotkeyThread;
use std::path::PathBuf;
use std::sync::mpsc::Sender;

pub struct Services {
    palette: Sender<palette::Cmd>,
    telemetry: Sender<telemetry::Cmd>,
    config: Sender<config_watch::Cmd>,
    media: Sender<media::Cmd>,
    visualizer: Sender<visualizer::Cmd>,
    dock: Sender<dock::Cmd>,
    wallpapers: Sender<wallpapers::Cmd>,
    dock_settings: dock::Settings,
    wallpaper_cfg: dynamio_core::config::WallpapersConfig,
    visualizer_active: bool,
    bands: usize,
    hotkeys: Option<HotkeyThread>,
    hotkey_spec: String,
    sink: Sink,
}

impl Services {
    pub fn start(cfg: &Config, cfg_path: PathBuf, sink: Sink) -> Self {
        let export = scheme_export_path(cfg, &cfg_path);
        let dock_settings = dock_settings(cfg);
        // Remember the user's original taskbar state next to the config, so a crash can
        // never leave them without one: the next start (or quitting) restores it.
        if let Some(dir) = cfg_path.parent() {
            dynamio_win::taskbar::init(&dir.join(".taskbar-hidden"));
        }
        if cfg.dock.enabled {
            dynamio_win::taskbar::apply(dock_settings.taskbar);
        } else {
            dynamio_win::taskbar::restore_if_needed();
        }
        {
            let sink = sink.clone();
            dynamio_win::fullscreen::watch(move |fs| sink(ServiceEvent::Fullscreen(fs)));
        }
        let mut s = Self {
            dock: dock::spawn(dock_settings.clone(), sink.clone()),
            wallpapers: wallpapers::spawn(sink.clone()),
            dock_settings,
            wallpaper_cfg: cfg.wallpapers.clone(),
            palette: palette::spawn(palette::Settings::from_config(cfg, export), sink.clone()),
            telemetry: telemetry::spawn(cfg.telemetry.interval_ms, sink.clone()),
            config: config_watch::spawn(cfg_path, sink.clone()),
            media: media::spawn(sink.clone()),
            visualizer: visualizer::spawn(cfg.visualizer.bands, sink.clone()),
            visualizer_active: false,
            bands: cfg.visualizer.bands,
            hotkeys: None,
            hotkey_spec: String::new(),
            sink,
        };
        s.rebind_hotkeys(&hotkey_specs(cfg));
        s.start_tray(cfg);
        s
    }

    /// Applies a reloaded config to every service.
    pub fn reconfigure(&mut self, cfg: &Config, cfg_path: &std::path::Path) {
        let export = scheme_export_path(cfg, cfg_path);
        let _ = self.palette.send(palette::Cmd::Reconfigure(palette::Settings::from_config(cfg, export)));
        let _ = self.telemetry.send(telemetry::Cmd::Interval(cfg.telemetry.interval_ms));
        if cfg.visualizer.bands != self.bands {
            self.bands = cfg.visualizer.bands;
            let _ = self.visualizer.send(visualizer::Cmd::Bands(self.bands));
        }
        let specs = hotkey_specs(cfg);
        if specs.iter().map(|(_, s)| *s).collect::<Vec<_>>().join("|") != self.hotkey_spec {
            self.rebind_hotkeys(&specs);
        }
        self.wallpaper_cfg = cfg.wallpapers.clone();
        self.start_tray(cfg);
        let ds = dock_settings(cfg);
        if ds != self.dock_settings {
            self.dock_settings = ds.clone();
            let _ = self.dock.send(dock::Cmd::Reconfigure(ds));
        }
    }

    pub fn wallpaper_scan(&self, card: wallpapers::CardSize, have: std::collections::HashSet<PathBuf>) {
        let _ = self.wallpapers.send(wallpapers::Cmd::Scan { cfg: self.wallpaper_cfg.clone(), card, have });
    }

    pub fn wallpaper_apply(&self, path: PathBuf) {
        let _ = self.wallpapers.send(wallpapers::Cmd::Apply(path));
    }

    pub fn dock_click(&self, key: String) {
        let _ = self.dock.send(dock::Cmd::Click(key));
    }

    /// Starts the tray host the first time the bar wants tray icons (it then stays up;
    /// turning the option off just hides the icons).
    fn start_tray(&self, cfg: &Config) {
        if cfg.bar.enabled && cfg.bar.tray {
            let sink = self.sink.clone();
            dynamio_win::tray::start(move |icons| sink(ServiceEvent::Tray(icons)));
        }
    }

    pub fn tray_click(&self, key: &str, button: dynamio_win::tray::Button, x: i32, y: i32) {
        dynamio_win::tray::click(key, button, x, y);
    }

    pub fn dock_move_running(&self, key: String, to: usize) {
        let _ = self.dock.send(dock::Cmd::MoveRunning(key, to));
    }

    pub fn dock_close(&self, key: String) {
        let _ = self.dock.send(dock::Cmd::Close(key));
    }

    pub fn dock_launch(&self, key: String) {
        let _ = self.dock.send(dock::Cmd::Launch(key));
    }

    pub fn set_volume(&self, v: f32) {
        let _ = self.telemetry.send(telemetry::Cmd::SetVolume(v));
    }

    pub fn toggle_mute(&self) {
        let _ = self.telemetry.send(telemetry::Cmd::ToggleMute);
    }

    pub fn switch_desktop(&self, index: usize) {
        let _ = self.telemetry.send(telemetry::Cmd::SwitchDesktop(index));
    }

    pub fn media(&self, cmd: media::Cmd) {
        let _ = self.media.send(cmd);
    }

    /// Starts/stops audio capture; only sends on change.
    pub fn set_visualizer_active(&mut self, active: bool) {
        if active != self.visualizer_active {
            self.visualizer_active = active;
            let _ = self.visualizer.send(visualizer::Cmd::SetActive(active));
        }
    }

    pub fn refresh_palette(&self) {
        let _ = self.palette.send(palette::Cmd::Refresh);
    }

    pub fn reload_config(&self) {
        let _ = self.config.send(config_watch::Cmd::ForceReload);
    }

    fn rebind_hotkeys(&mut self, specs: &[(HotkeyAction, &str)]) {
        self.hotkeys = None; // unregister old bindings first
        self.hotkey_spec = specs.iter().map(|(_, s)| *s).collect::<Vec<_>>().join("|");
        // Win+... shortcuts go through the keyboard hook: it sees keys before RegisterHotKey,
        // so they still work when another program has claimed the same combination.
        let mut bindings = Vec::new();
        let mut hooked = Vec::new();
        for (action, spec) in specs {
            if spec.trim().is_empty() {
                continue;
            }
            match spec.parse::<Hotkey>() {
                Ok(hk) if hk.win => hooked.push((action.id(), hk)),
                Ok(hk) => bindings.push((action.id(), hk)),
                Err(e) => log::warn!("{e}"),
            }
        }
        let sink = self.sink.clone();
        dynamio_win::winkey::set_chords(hooked, move |id| {
            if let Some(a) = HotkeyAction::from_id(id) {
                sink(ServiceEvent::Hotkey(a));
            }
        });
        if bindings.is_empty() {
            return;
        }
        let sink = self.sink.clone();
        self.hotkeys = Some(HotkeyThread::spawn(bindings, move |id| {
            if let Some(a) = HotkeyAction::from_id(id) {
                sink(ServiceEvent::Hotkey(a));
            }
        }));
    }
}

fn hotkey_specs(cfg: &Config) -> [(HotkeyAction, &str); 2] {
    [
        (HotkeyAction::ToggleDrawer, cfg.general.hotkey.as_str()),
        (HotkeyAction::ToggleWallpapers, cfg.general.wallpaper_hotkey.as_str()),
    ]
}

impl Services {
}

impl Drop for Services {
    fn drop(&mut self) {
        let _ = self.palette.send(palette::Cmd::Shutdown);
        let _ = self.telemetry.send(telemetry::Cmd::Shutdown);
        let _ = self.config.send(config_watch::Cmd::Shutdown);
        let _ = self.media.send(media::Cmd::Shutdown);
        let _ = self.visualizer.send(visualizer::Cmd::Shutdown);
        let _ = self.dock.send(dock::Cmd::Shutdown);
        let _ = self.wallpapers.send(wallpapers::Cmd::Shutdown);
        // Always give the user their taskbar back.
        dynamio_win::taskbar::show();
    }
}

fn dock_settings(cfg: &Config) -> dock::Settings {
    dock::Settings {
        pinned: cfg.dock.pinned.clone(),
        icon_px: cfg.dock.icon_size.clamp(16, 128),
        // Without the dock, never hide the taskbar completely.
        taskbar: match (cfg.dock.enabled, cfg.dock.windows_taskbar) {
            (false, TaskbarMode::Hidden) => TaskbarMode::Visible,
            (_, m) => m,
        },
    }
}

fn scheme_export_path(cfg: &Config, cfg_path: &std::path::Path) -> Option<PathBuf> {
    cfg.palette.export_scheme.then(|| cfg_path.with_file_name("scheme.json"))
}
