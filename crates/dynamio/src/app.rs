//! UI-thread application state. Lives in a thread-local so both service events
//! (via `invoke_from_event_loop`) and UI callbacks (via `defer`) can reach it.

use crate::launcher::{self, Action, Builtin, Entry};
use crate::{AppEntry, BarWindow, DrawerWindow, Theme};
use dynamio_core::config::{Appearance, Backdrop, Config};
use dynamio_core::{AudioState, HotkeyAction, Rgb, ServiceEvent, Sink, SystemStats, ThemeTokens};
use dynamio_services::Services;
use dynamio_win::{monitor, shell, time, window as win};
use slint::{ComponentHandle, Model, ModelRc, PhysicalPosition, PhysicalSize, SharedString, Timer, TimerMode, VecModel};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Runs `f` against the app if it's installed and not already borrowed.
fn with_app(f: impl FnOnce(&mut App)) {
    APP.with(|cell| match cell.try_borrow_mut() {
        Ok(mut guard) => {
            if let Some(app) = guard.as_mut() {
                f(app)
            }
        }
        Err(_) => log::error!("re-entrant App access; event dropped"),
    });
}

/// Schedules `f` on the next event-loop turn. All UI callbacks go through this, so a
/// callback fired while `App` is mid-update can never cause a double borrow.
fn defer(f: impl FnOnce(&mut App) + 'static) {
    Timer::single_shot(Duration::ZERO, move || with_app(f));
}

pub struct App {
    cfg: Config,
    cfg_path: PathBuf,
    bar: BarWindow,
    drawer: DrawerWindow,
    services: Services,
    theme: ThemeTokens,
    audio: AudioState,
    entries: Vec<Entry>,
    visible: Vec<usize>,
    model: Rc<VecModel<AppEntry>>,
    selected: usize,
    drawer_open: bool,
    bar_styled: bool,
    drawer_styled: bool,
    close_timer: Timer,
    clock_timer: Timer,
}

impl App {
    pub fn install(cfg: Config, cfg_path: PathBuf, bar: BarWindow, drawer: DrawerWindow) -> anyhow::Result<()> {
        let sink: Sink = Arc::new(|ev: ServiceEvent| {
            let _ = slint::invoke_from_event_loop(move || with_app(|app| app.handle(ev)));
        });
        let services = Services::start(&cfg, cfg_path.clone(), sink);
        let model = Rc::new(VecModel::<AppEntry>::default());
        drawer.set_apps(ModelRc::from(model.clone()));

        let app = App {
            entries: launcher::build_entries(&cfg),
            theme: ThemeTokens::fallback(true),
            cfg,
            cfg_path,
            bar,
            drawer,
            services,
            audio: AudioState::default(),
            visible: Vec::new(),
            model,
            selected: 0,
            drawer_open: false,
            bar_styled: false,
            drawer_styled: false,
            close_timer: Timer::default(),
            clock_timer: Timer::default(),
        };
        APP.with(|cell| *cell.borrow_mut() = Some(app));
        with_app(|app| {
            app.wire_callbacks();
            app.start_clock();
            app.apply_theme();
            app.apply_bar_config();
        });
        Ok(())
    }

    /// Drops services (stopping threads and unregistering hotkeys).
    pub fn uninstall() {
        APP.with(|cell| cell.borrow_mut().take());
    }

    fn wire_callbacks(&self) {
        self.bar.on_toggle_drawer(|| defer(|a| a.toggle_drawer()));
        self.bar.on_toggle_mute(|| defer(|a| a.services.toggle_mute()));
        self.bar.on_volume_step(|dir| {
            defer(move |a| a.services.set_volume((a.audio.volume + dir as f32 * 0.04).clamp(0.0, 1.0)))
        });

        self.drawer.on_query_edited(|q| defer(move |a| a.filter(&q)));
        self.drawer.on_move_selection(|d| defer(move |a| a.move_selection(d)));
        self.drawer.on_launch(|i| defer(move |a| a.activate(i as usize)));
        self.drawer.on_submit(|| defer(|a| a.activate(a.selected)));
        self.drawer.on_close_requested(|| defer(|a| a.close_drawer()));
        self.drawer.on_set_volume(|v| defer(move |a| a.services.set_volume(v)));
        self.drawer.on_toggle_mute(|| defer(|a| a.services.toggle_mute()));
    }

    fn start_clock(&self) {
        let tick = {
            let bar = self.bar.as_weak();
            move || {
                if let Some(bar) = bar.upgrade() {
                    let t = time::now();
                    bar.set_clock(t.clock().into());
                    bar.set_date(t.date().into());
                }
            }
        };
        tick();
        self.clock_timer.start(TimerMode::Repeated, Duration::from_secs(1), tick);
    }

    fn handle(&mut self, ev: ServiceEvent) {
        match ev {
            ServiceEvent::Theme(t) => {
                let dark_changed = t.dark != self.theme.dark;
                self.theme = *t;
                self.apply_theme();
                if dark_changed {
                    self.restyle_windows();
                }
            }
            ServiceEvent::Wallpaper(p) => log::info!("wallpaper: {:?}", p),
            ServiceEvent::Stats(s) => self.apply_stats(s),
            ServiceEvent::Audio(a) => {
                self.audio = a;
                self.bar.set_volume(a.volume);
                self.bar.set_muted(a.muted);
                self.drawer.set_volume(a.volume);
                self.drawer.set_muted(a.muted);
            }
            ServiceEvent::ConfigReloaded(cfg) => self.apply_config(*cfg),
            ServiceEvent::ConfigError(e) => self.drawer.set_status(format!("Config error: {e}").into()),
            ServiceEvent::Hotkey(HotkeyAction::ToggleDrawer) => self.toggle_drawer(),
        }
    }

    // ---- theme & config --------------------------------------------------------------

    fn apply_theme(&self) {
        set_theme(&self.bar.global::<Theme>(), &self.theme, &self.cfg.appearance);
        set_theme(&self.drawer.global::<Theme>(), &self.theme, &self.cfg.appearance);
    }

    fn apply_config(&mut self, cfg: Config) {
        self.services.reconfigure(&cfg, &self.cfg_path);
        self.cfg = cfg;
        self.drawer.set_status(SharedString::new());
        self.entries = launcher::build_entries(&self.cfg);
        self.filter(&self.drawer.get_query());
        self.apply_theme();
        self.apply_bar_config();
        self.restyle_windows();
    }

    fn apply_stats(&self, s: SystemStats) {
        let gib = |b: u64| b as f64 / (1024.0 * 1024.0 * 1024.0);
        let label: SharedString = format!("{:.1}/{:.0}G", gib(s.mem_used), gib(s.mem_total)).into();
        self.bar.set_cpu(s.cpu);
        self.bar.set_mem(s.mem_fraction());
        self.bar.set_mem_label(label.clone());
        self.drawer.set_cpu(s.cpu);
        self.drawer.set_mem(s.mem_fraction());
        self.drawer.set_mem_label(label);
    }

    // ---- windows ---------------------------------------------------------------------

    fn apply_bar_config(&mut self) {
        if !self.cfg.bar.enabled {
            let _ = self.bar.hide();
            return;
        }
        let m = monitor::primary_monitor();
        let margin = (self.cfg.bar.margin as f32 * m.scale).round() as i32;
        let h = (self.cfg.bar.height as f32 * m.scale).round() as u32;
        let w = (m.work.w - 2 * margin).max(200) as u32;
        self.bar.window().set_size(PhysicalSize::new(w, h));
        self.bar.window().set_position(PhysicalPosition::new(m.work.x + margin, m.work.y + margin));
        if let Err(e) = self.bar.show() {
            log::error!("show bar: {e}");
            return;
        }
        if !self.bar_styled {
            style_when_ready(Surface::Bar, 0);
        }
    }

    fn place_drawer(&self) {
        let m = monitor::primary_monitor();
        let s = m.scale;
        let w = (self.cfg.drawer.width as f32 * s).round() as i32;
        let h = (self.cfg.drawer.height as f32 * s).round() as i32;
        let margin = (self.cfg.bar.margin as f32 * s).round() as i32;
        let top = if self.cfg.bar.enabled {
            m.work.y + 2 * margin + (self.cfg.bar.height as f32 * s).round() as i32
        } else {
            m.work.y + margin
        };
        self.drawer.window().set_size(PhysicalSize::new(w.max(200) as u32, h.max(200) as u32));
        self.drawer.window().set_position(PhysicalPosition::new(m.work.x + (m.work.w - w) / 2, top));
    }

    fn overlay_style(&self, backdrop: Backdrop, click_through: bool, no_activate: bool) -> win::OverlayStyle {
        let Rgb { r, g, b } = self.theme.surface;
        win::OverlayStyle {
            tool_window: true,
            topmost: true,
            click_through,
            no_activate,
            round_corners: true,
            dark: self.theme.dark,
            backdrop,
            tint: Some((r, g, b, 0x60)),
        }
    }

    /// Returns false while the native window doesn't exist yet.
    fn style_bar(&self) -> bool {
        let handle = self.bar.window().window_handle();
        if win::hwnd_of(&handle).is_err() {
            return false;
        }
        let style = self.overlay_style(self.cfg.appearance.backdrop, self.cfg.bar.click_through, true);
        if let Err(e) = win::apply_overlay_style(&handle, &style) {
            log::warn!("bar styling failed: {e:#}");
        }
        true
    }

    fn style_drawer(&self) -> bool {
        let handle = self.drawer.window().window_handle();
        if win::hwnd_of(&handle).is_err() {
            return false;
        }
        // No system backdrop: it would blur the whole window rect, not the morphing panel.
        let style = self.overlay_style(Backdrop::None, false, false);
        if let Err(e) = win::apply_overlay_style(&handle, &style) {
            log::warn!("drawer styling failed: {e:#}");
        }
        true
    }

    fn restyle_windows(&self) {
        if self.bar_styled && self.cfg.bar.enabled {
            self.style_bar();
        }
        if self.drawer_styled {
            self.style_drawer();
        }
    }

    // ---- drawer ----------------------------------------------------------------------

    fn toggle_drawer(&mut self) {
        if self.drawer_open { self.close_drawer() } else { self.open_drawer() }
    }

    fn open_drawer(&mut self) {
        self.close_timer.stop();
        self.drawer_open = true;
        self.drawer.set_query(SharedString::new());
        self.filter("");
        self.place_drawer();
        if let Err(e) = self.drawer.show() {
            log::error!("show drawer: {e}");
            return;
        }
        style_when_ready(Surface::Drawer, 0);
        self.drawer.invoke_focus_query();
        self.drawer.set_open(true);
        self.bar.set_drawer_open(true);
    }

    fn close_drawer(&mut self) {
        if !self.drawer_open {
            return;
        }
        self.drawer_open = false;
        self.drawer.set_open(false);
        self.bar.set_drawer_open(false);
        // Hide only after the collapse animation has played.
        let drawer = self.drawer.as_weak();
        self.close_timer.start(TimerMode::SingleShot, Duration::from_millis(340), move || {
            if let Some(d) = drawer.upgrade() {
                if !d.get_open() {
                    let _ = d.hide();
                }
            }
        });
    }

    fn filter(&mut self, query: &str) {
        let max = self.cfg.launcher.max_results.max(1);
        self.visible = dynamio_core::launcher::rank(self.entries.iter().map(|e| e.name.as_str()), query, max);
        let rows: Vec<AppEntry> = self
            .visible
            .iter()
            .map(|&i| {
                let e = &self.entries[i];
                AppEntry { name: e.name.as_str().into(), subtitle: e.subtitle.as_str().into(), glyph: e.glyph.as_str().into() }
            })
            .collect();
        self.model.set_vec(rows);
        self.selected = 0;
        self.drawer.set_selected(0);
    }

    fn move_selection(&mut self, delta: i32) {
        let n = self.model.row_count();
        if n == 0 {
            return;
        }
        self.selected = (self.selected as i32 + delta).rem_euclid(n as i32) as usize;
        self.drawer.set_selected(self.selected as i32);
    }

    fn activate(&mut self, visible_index: usize) {
        let Some(entry) = self.visible.get(visible_index).and_then(|&i| self.entries.get(i)) else { return };
        let action = entry.action.clone();
        log::info!("launch: {}", entry.name);
        self.close_drawer();
        match action {
            Action::Shell { target, args } => shell::launch(target, args),
            Action::Builtin(b) => match b {
                Builtin::ReloadConfig => self.services.reload_config(),
                Builtin::OpenConfig => shell::launch(self.cfg_path.to_string_lossy(), None),
                Builtin::RefreshPalette => self.services.refresh_palette(),
                Builtin::Lock => shell::lock_workstation(),
                Builtin::Settings => shell::launch("ms-settings:", None),
                Builtin::Quit => {
                    let _ = self.bar.hide();
                    let _ = self.drawer.hide();
                    let _ = slint::quit_event_loop();
                }
            },
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Surface {
    Bar,
    Drawer,
}

/// Slint (on winit 0.30) creates native windows lazily inside the event loop, so the HWND
/// may not exist right after `show()`. Poll briefly until it does, then style the window.
fn style_when_ready(surface: Surface, attempt: u32) {
    let delay = if attempt == 0 { Duration::ZERO } else { Duration::from_millis(16) };
    Timer::single_shot(delay, move || {
        with_app(|a| {
            let done = match surface {
                Surface::Bar if a.bar_styled => return,
                Surface::Bar => a.style_bar(),
                Surface::Drawer if a.drawer_styled => {
                    win::focus(&a.drawer.window().window_handle());
                    return;
                }
                Surface::Drawer => a.style_drawer(),
            };
            if !done {
                if attempt < 120 {
                    style_when_ready(surface, attempt + 1);
                } else {
                    log::warn!("{surface:?}: native window never appeared; skipping styling");
                }
                return;
            }
            match surface {
                Surface::Bar => {
                    a.bar_styled = true;
                    // Re-show so the taskbar notices WS_EX_TOOLWINDOW and drops the button.
                    let _ = a.bar.hide();
                    let _ = a.bar.show();
                }
                Surface::Drawer => {
                    a.drawer_styled = true;
                    win::focus(&a.drawer.window().window_handle());
                }
            }
            log::debug!("{surface:?} styled after {attempt} retries");
        });
    });
}

fn set_theme(g: &Theme<'_>, t: &ThemeTokens, a: &Appearance) {
    let c = |x: Rgb| slint::Color::from_rgb_u8(x.r, x.g, x.b);
    g.set_dark(t.dark);
    g.set_surface(c(t.surface));
    g.set_surface_container(c(t.surface_container));
    g.set_surface_container_high(c(t.surface_container_high));
    g.set_on_surface(c(t.on_surface));
    g.set_on_surface_variant(c(t.on_surface_variant));
    g.set_primary(c(t.primary));
    g.set_on_primary(c(t.on_primary));
    g.set_primary_container(c(t.primary_container));
    g.set_on_primary_container(c(t.on_primary_container));
    g.set_secondary(c(t.secondary));
    g.set_secondary_container(c(t.secondary_container));
    g.set_tertiary(c(t.tertiary));
    g.set_outline(c(t.outline));
    g.set_outline_variant(c(t.outline_variant));
    g.set_error(c(t.error));
    g.set_surface_opacity(a.surface_opacity.clamp(0.0, 1.0));
    g.set_radius(a.radius.max(0.0));
    g.set_font(a.font.as_str().into());
    g.set_icon_font(a.icon_font.as_str().into());
}
