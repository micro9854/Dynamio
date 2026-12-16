//! UI-thread application state. Lives in a thread-local so both service events
//! (via `invoke_from_event_loop`) and UI callbacks (via `defer`) can reach it.

use crate::launcher::{self, Action, Builtin, Entry};
use crate::wipe;
use crate::{
    AppEntry, BarWindow, DockEntry, DockWindow, DrawerWindow, KeyRow, KeybindsWindow, MenuItem, MenuWindow, Theme, TransitionWindow,
    TrayEntry, WallCard, WallpaperWindow,
};
use dynamio_core::WallThumb;
use dynamio_services::wallpapers::CardSize;
use dynamio_core::config::{Appearance, Backdrop, BarStyle, Config, TaskbarMode};
use dynamio_core::theme::ThemeMode;
use dynamio_win::display::{self, Mode};
use std::time::Instant;
use dynamio_core::spectrum::SpectrumFrame;
use dynamio_core::{
    ArtImage, AudioState, Desktops, DockItem, HotkeyAction, MediaState, PowerState, Rgb, ServiceEvent, Sink,
    SystemStats, ThemeTokens,
};
use dynamio_services::{media::Cmd as MediaCmd, Services};
use dynamio_win::appbar::{self, Edge};
use dynamio_win::{monitor, shell, time, window as win};
use slint::{
    Color, ComponentHandle, Image, Model, ModelRc, PhysicalPosition, PhysicalSize, Rgba8Pixel, SharedPixelBuffer,
    SharedString, Timer, TimerMode, VecModel,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Called from the keyboard-hook thread when Win is tapped on its own.
pub fn on_win_tap() {
    let _ = slint::invoke_from_event_loop(|| with_app(|a| a.toggle_drawer_at(TAB_LAUNCHER)));
}

/// Runs `f` against the app if it's installed and not already borrowed.
/// Quits cleanly (main's teardown then restores the taskbar and screen space).
pub fn quit() {
    with_app(|a| a.quit());
}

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

const TAB_LAUNCHER: i32 = 0;
const TAB_MEDIA: i32 = 1;
const BAR_METER_BANDS: [usize; 5] = [1, 4, 8, 13, 19];

pub struct App {
    cfg: Config,
    cfg_path: PathBuf,
    /// When Sign out was first chosen: a second choice within a few seconds confirms it.
    sign_out_armed: Option<Instant>,
    bar: BarWindow,
    drawer: DrawerWindow,
    dock: DockWindow,
    dock_model: Rc<VecModel<DockEntry>>,
    dock_keys: Vec<String>,
    dock_items: Vec<DockItem>,
    tray_keys: Vec<String>,
    tray_images: HashMap<String, (usize, Image)>,
    tray_model: Rc<VecModel<TrayEntry>>,
    menu: MenuWindow,
    transition: TransitionWindow,
    wipe: Wipe,
    /// Screen-fitted pictures ready to wipe to (the last couple picked or highlighted).
    wipe_cache: Vec<Arc<wipe::Picture>>,
    wipe_loading: Vec<PathBuf>,
    wipe_frames: u32,
    /// Picked while a wipe was running; goes next.
    wipe_queued: Option<PathBuf>,
    transition_styled: bool,
    transition_timer: Timer,
    menu_actions: Vec<MenuAction>,
    menu_open: bool,
    menu_styled: bool,
    menu_timer: Timer,
    dock_icons: HashMap<String, (usize, Image)>,
    dock_styled: bool,
    fullscreen: bool,
    walls: WallpaperWindow,
    wall_files: Vec<PathBuf>,
    wall_cache: HashMap<PathBuf, WallEntry>,
    /// Indices into `wall_files` currently shown (after colour + search filters).
    wall_visible: Vec<usize>,
    wall_model: Rc<VecModel<WallCard>>,
    wall_current: Option<PathBuf>,
    wall_open: bool,
    wall_was_foreground: bool,
    wall_styled: bool,
    wall_timer: Timer,
    wall_card_px: Option<CardSize>,
    keys: KeybindsWindow,
    keys_open: bool,
    keys_was_foreground: bool,
    keys_styled: bool,
    keys_timer: Timer,
    modes: Vec<Mode>,
    mode_countdown: i32,
    mode_timer: Timer,
    bar_reveal_until: Instant,
    dock_reveal_until: Instant,
    bar_win_hidden: bool,
    dock_win_hidden: bool,
    edge_timer: Timer,
    services: Services,
    theme: ThemeTokens,
    audio: AudioState,
    desktops: Desktops,
    media: Option<MediaState>,
    art_id: usize,
    entries: Vec<Entry>,
    /// Everything Start can launch (refreshed in the background).
    app_index: Vec<dynamio_win::shell::StartMenuEntry>,
    app_index_at: Option<Instant>,
    app_index_busy: bool,
    /// The launcher's current query, for the "Run" row.
    run_query: String,
    visible: Vec<usize>,
    model: Rc<VecModel<AppEntry>>,
    spectrum: Rc<VecModel<f32>>,
    meter: Rc<VecModel<f32>>,
    swatches: Rc<VecModel<Color>>,
    selected: usize,
    drawer_open: bool,
    drawer_was_foreground: bool,
    bar_styled: bool,
    drawer_styled: bool,
    close_timer: Timer,
    clock_timer: Timer,
    focus_timer: Timer,
}

impl App {
    pub fn install(
        cfg: Config,
        cfg_path: PathBuf,
        bar: BarWindow,
        drawer: DrawerWindow,
        dock: DockWindow,
        walls: WallpaperWindow,
        menu: MenuWindow,
        transition: TransitionWindow,
        keys: KeybindsWindow,
    ) -> anyhow::Result<()> {
        let sink: Sink = Arc::new(|ev: ServiceEvent| {
            let _ = slint::invoke_from_event_loop(move || with_app(|app| app.handle(ev)));
        });
        let services = Services::start(&cfg, cfg_path.clone(), sink);
        dynamio_win::winkey::set_enabled(cfg.general.win_key_opens_launcher);

        let model = Rc::new(VecModel::<AppEntry>::default());
        let spectrum = Rc::new(VecModel::from(vec![0.0f32; cfg.visualizer.bands * 2]));
        let meter = Rc::new(VecModel::from(vec![0.0f32; BAR_METER_BANDS.len()]));
        let swatches = Rc::new(VecModel::<Color>::default());
        drawer.set_apps(ModelRc::from(model.clone()));
        drawer.set_spectrum(ModelRc::from(spectrum.clone()));
        drawer.set_swatches(ModelRc::from(swatches.clone()));
        bar.set_meter(ModelRc::from(meter.clone()));
        let dock_model = Rc::new(VecModel::<DockEntry>::default());
        dock.set_items(ModelRc::from(dock_model.clone()));
        let tray_model = Rc::new(VecModel::<TrayEntry>::default());
        bar.set_tray(ModelRc::from(tray_model.clone()));
        let wall_model = Rc::new(VecModel::<WallCard>::default());
        walls.set_cards(ModelRc::from(wall_model.clone()));

        let app = App {
            dock,
            dock_model,
            dock_keys: Vec::new(),
            dock_items: Vec::new(),
            tray_keys: Vec::new(),
            tray_images: HashMap::new(),
            tray_model,
            menu,
            transition,
            wipe: Wipe::Idle,
            wipe_cache: Vec::new(),
            wipe_loading: Vec::new(),
            wipe_frames: 0,
            wipe_queued: None,
            transition_styled: false,
            transition_timer: Timer::default(),
            menu_actions: Vec::new(),
            menu_open: false,
            menu_styled: false,
            menu_timer: Timer::default(),
            dock_icons: HashMap::new(),
            dock_styled: false,
            fullscreen: false,
            walls,
            wall_files: Vec::new(),
            wall_cache: HashMap::new(),
            wall_visible: Vec::new(),
            wall_model,
            wall_current: None,
            wall_open: false,
            wall_was_foreground: false,
            wall_styled: false,
            wall_timer: Timer::default(),
            wall_card_px: None,
            keys,
            keys_open: false,
            keys_was_foreground: false,
            keys_styled: false,
            keys_timer: Timer::default(),
            modes: Vec::new(),
            mode_countdown: 0,
            mode_timer: Timer::default(),
            bar_reveal_until: Instant::now(),
            dock_reveal_until: Instant::now(),
            bar_win_hidden: false,
            dock_win_hidden: false,
            edge_timer: Timer::default(),
            entries: launcher::build_entries(&cfg, &[]),
            app_index: Vec::new(),
            app_index_at: None,
            app_index_busy: false,
            run_query: String::new(),
            theme: ThemeTokens::fallback(true),
            cfg,
            cfg_path,
            sign_out_armed: None,
            bar,
            drawer,
            services,
            audio: AudioState::default(),
            desktops: Desktops { count: 1, current: 0 },
            media: None,
            art_id: 0,
            visible: Vec::new(),
            model,
            spectrum,
            meter,
            swatches,
            selected: 0,
            drawer_open: false,
            drawer_was_foreground: false,
            bar_styled: false,
            drawer_styled: false,
            close_timer: Timer::default(),
            clock_timer: Timer::default(),
            focus_timer: Timer::default(),
        };
        APP.with(|cell| *cell.borrow_mut() = Some(app));
        with_app(|app| {
            app.wire_callbacks();
            app.start_clock();
            app.apply_theme();
            app.apply_bar_config();
            app.apply_dock_config();
            app.apply_windows_config();
            // Bar, dock and dashboard on every virtual desktop.
            dynamio_win::pin::start();
            app.refresh_app_index();
            dynamio_win::autostart::refresh_path();
            app.init_transition();
            app.init_snapshots();
            app.apply_settings_ui();
            app.refresh_modes();
            app.update_edge_watch();
        });
        Ok(())
    }

    /// Gives back reserved screen space, then drops services (which restores the taskbar).
    pub fn uninstall() {
        with_app(|a| {
            for h in [a.bar.window().window_handle(), a.dock.window().window_handle()] {
                if let Ok(hwnd) = win::hwnd_of(&h) {
                    appbar::release(hwnd);
                }
            }
        });
        APP.with(|cell| cell.borrow_mut().take());
    }

    fn quit(&self) {
        dynamio_win::genie::stop();
        dynamio_win::tiling::stop();
        dynamio_win::focus::stop();
        dynamio_win::windrag::stop();
        let _ = self.bar.hide();
        let _ = self.drawer.hide();
        let _ = self.dock.hide();
        let _ = slint::quit_event_loop();
    }

    fn wire_callbacks(&self) {
        let bar = &self.bar;
        bar.on_open_dashboard(|tab| defer(move |a| a.toggle_drawer_at(tab)));
        bar.on_switch_desktop(|i| defer(move |a| a.switch_desktop(i as usize)));
        bar.on_media_toggle(|| defer(|a| a.services.media(MediaCmd::Toggle)));
        bar.on_toggle_mute(|| defer(|a| a.services.toggle_mute()));
        bar.on_volume_step(|dir| {
            defer(move |a| a.services.set_volume((a.audio.volume + dir as f32 * 0.04).clamp(0.0, 1.0)))
        });

        let w = &self.walls;
        w.on_select(|i| defer(move |a| a.wall_select(i)));
        w.on_apply(|i| defer(move |a| a.wall_apply(i)));
        w.on_close_requested(|| defer(|a| a.close_wallpapers()));
        self.keys.on_close_requested(|| defer(|a| a.close_keybinds()));
        w.on_mood_picked(|m| {
            defer(move |a| {
                a.walls.set_mood(m);
                a.wall_filter();
            })
        });
        w.on_query_edited(|_| defer(|a| a.wall_filter()));

        let k = &self.dock;
        k.on_clicked(|i| defer(move |a| a.dock_action(i as usize, false)));
        k.on_launch_new(|i| defer(move |a| a.dock_action(i as usize, true)));
        k.on_context(|i| defer(move |a| a.open_dock_menu(i as usize)));
        k.on_reorder(|from, to| defer(move |a| a.dock_reorder(from.max(0) as usize, to.max(0) as usize)));
        self.bar.on_tray_click(|i, kind| {
            defer(move |a| {
                use dynamio_win::tray::Button;
                let Some(key) = a.tray_keys.get(i as usize) else { return };
                let button = match kind {
                    1 => Button::Right,
                    2 => Button::Middle,
                    3 => Button::Double,
                    _ => Button::Left,
                };
                let (x, y) = dynamio_win::apps::cursor_pos();
                a.services.tray_click(key, button, x, y);
            })
        });
        self.menu.on_picked(|i| defer(move |a| a.menu_pick(i as usize)));
        self.menu.on_dismissed(|| defer(|a| a.close_menu()));
        k.on_open_launcher(|| defer(|a| a.toggle_drawer_at(TAB_LAUNCHER)));

        let d = &self.drawer;
        d.on_query_edited(|q| defer(move |a| a.filter(&q)));
        d.on_move_selection(|n| defer(move |a| a.move_selection(n)));
        d.on_launch(|i| defer(move |a| a.activate(i as usize)));
        d.on_submit(|| defer(|a| a.activate(a.selected)));
        d.on_close_requested(|| defer(|a| a.close_drawer()));
        d.on_tab_picked(|t| defer(move |a| a.set_tab(t)));
        d.on_set_volume(|v| defer(move |a| a.services.set_volume(v)));
        d.on_toggle_mute(|| defer(|a| a.services.toggle_mute()));
        d.on_media_prev(|| defer(|a| a.services.media(MediaCmd::Previous)));
        d.on_media_toggle(|| defer(|a| a.services.media(MediaCmd::Toggle)));
        d.on_media_next(|| defer(|a| a.services.media(MediaCmd::Next)));
        d.on_setting(|key, v| defer(move |a| a.change_setting(&key, v)));
        d.on_display_apply(|i| defer(move |a| a.display_apply(i as usize)));
        d.on_display_keep(|| defer(|a| a.display_finish(true)));
        d.on_display_revert(|| defer(|a| a.display_finish(false)));
        d.on_action(|id| {
            defer(move |a| {
                let b = match id.as_str() {
                    "lock" => Builtin::Lock,
                    "signout" => {
                        if a.confirm_sign_out() {
                            a.close_drawer();
                            a.run_builtin(Builtin::SignOut);
                        }
                        return;
                    }
                    "settings" => Builtin::Settings,
                    "palette" => Builtin::RefreshPalette,
                    "config" => Builtin::OpenConfig,
                    "reload" => Builtin::ReloadConfig,
                    "wallpapers" => Builtin::Wallpapers,
                    "quit" => Builtin::Quit,
                    other => return log::warn!("unknown action {other}"),
                };
                a.close_drawer();
                a.run_builtin(b);
            })
        });
    }

    fn start_clock(&self) {
        let tick = {
            let bar = self.bar.as_weak();
            let drawer = self.drawer.as_weak();
            let mut last = String::new();
            move || {
                let t = time::now();
                let seconds = with_seconds();
                let clock = if seconds { format!("{}:{:02}", t.clock(), t.second) } else { t.clock() };
                if clock == last {
                    return;
                }
                last = clock.clone();
                let date = t.date();
                if let Some(bar) = bar.upgrade() {
                    bar.set_clock(clock.as_str().into());
                    bar.set_date(date.as_str().into());
                }
                if let Some(d) = drawer.upgrade() {
                    d.set_clock(t.clock().into());
                    d.set_date(date.as_str().into());
                    let greeting = match t.hour {
                        5..=11 => "Good morning",
                        12..=17 => "Good afternoon",
                        _ => "Good evening",
                    };
                    d.set_greeting(greeting.into());
                }
            }
        };
        let mut tick = tick;
        tick();
        // 250 ms keeps the seconds digit from visibly stuttering against the wall clock.
        self.clock_timer.start(TimerMode::Repeated, Duration::from_millis(250), tick);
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
            ServiceEvent::Wallpaper(p) => {
                log::info!("wallpaper: {:?}", p);
                if matches!(self.wipe, Wipe::Holding) {
                    // Give Explorer a moment to paint it before the overlay goes.
                    self.transition_timer.start(TimerMode::SingleShot, Duration::from_millis(400), || {
                        with_app(|a| a.wipe_finish())
                    });
                }
                if p.is_some() && p != self.wall_current {
                    self.wall_current = p;
                    self.wall_refresh_rows();
                }
            }
            ServiceEvent::WallpaperList(files) => self.wall_list(files),
            ServiceEvent::WallpaperThumb(t) => self.wall_thumb(*t),
            ServiceEvent::WallpaperBroken(p) => self.wall_broken(&p),
            ServiceEvent::Stats(s) => self.apply_stats(s),
            ServiceEvent::Audio(a) => {
                self.audio = a;
                self.bar.set_volume(a.volume);
                self.bar.set_muted(a.muted);
                self.drawer.set_volume(a.volume);
                self.drawer.set_muted(a.muted);
            }
            ServiceEvent::Power(p) => self.apply_power(p),
            ServiceEvent::Desktops(d) => {
                self.desktops = d;
                self.bar.set_desktop_count(d.count as i32);
                self.bar.set_desktop_current(d.current as i32);
            }
            ServiceEvent::Media(m) => self.apply_media(m.map(|b| *b)),
            ServiceEvent::Spectrum(f) => self.apply_spectrum(&f),
            ServiceEvent::ConfigReloaded(cfg) => self.apply_config(*cfg),
            ServiceEvent::ConfigError(e) => self.drawer.set_status(format!("Config error: {e}").into()),
            ServiceEvent::Hotkey(HotkeyAction::ToggleDrawer) => self.toggle_drawer_at(TAB_LAUNCHER),
            ServiceEvent::Hotkey(HotkeyAction::ToggleWallpapers) => {
                log::debug!("wallpaper hotkey (open: {})", self.wall_open);
                if self.wall_open {
                    self.close_wallpapers();
                } else {
                    self.open_wallpapers();
                }
            }
            ServiceEvent::Hotkey(HotkeyAction::ToggleKeybinds) => {
                if self.keys_open {
                    self.close_keybinds();
                } else {
                    self.open_keybinds();
                }
            }
            ServiceEvent::Dock(items) => self.apply_dock(items),
            ServiceEvent::Tray(icons) => self.apply_tray(icons),
            ServiceEvent::Fullscreen(fs) => self.apply_fullscreen(fs),
        }
    }

    // ---- shortcut sheet (Win + /) ---------------------------------------------------------

    fn open_keybinds(&mut self) {
        if self.drawer_open {
            self.close_drawer();
        }
        if self.wall_open {
            self.close_wallpapers();
        }
        self.keys_timer.stop();
        let (left, right) = keybind_rows(&self.cfg);
        // Size the window to the rows (logical px, as laid out in keybinds.slint).
        let col = |rows: &[KeyRow]| rows.iter().map(|r| if r.header { 40.0 } else { 36.0 }).sum::<f32>();
        let pad = self.keys.get_pad();
        let lw = 2.0 * pad + 2.0 * 26.0 + 2.0 * 340.0 + 36.0;
        let lh = 2.0 * pad + 22.0 + 30.0 + 10.0 + 1.0 + 10.0 + col(&left).max(col(&right)) + 26.0;
        let m = monitor::primary_monitor();
        let (w, h) = ((lw * m.scale).round() as i32, (lh * m.scale).round() as i32);
        self.keys.window().set_size(PhysicalSize::new(w as u32, h as u32));
        self.keys.window().set_position(PhysicalPosition::new(m.full.x + (m.full.w - w) / 2, m.full.y + (m.full.h - h) / 2));
        self.keys.set_left(ModelRc::new(VecModel::from(left)));
        self.keys.set_right(ModelRc::new(VecModel::from(right)));
        let hint = match self.cfg.general.keybinds_hotkey.trim() {
            "" => "Esc to close".to_string(),
            k => format!("Esc or {} to close", k.replace('+', " + ")),
        };
        self.keys.set_close_hint(hint.into());
        if let Err(e) = self.keys.show() {
            log::error!("show shortcuts: {e}");
            return;
        }
        self.keys_open = true;
        self.keys_was_foreground = false;
        style_when_ready(Surface::Keys, 0);
        self.keys.invoke_focus_keys();
        Timer::single_shot(Duration::from_millis(16), || with_app(|a| a.keys.set_open(a.keys_open)));
        // As with the picker: releasing Win can hand focus back to the shell for a moment, so
        // take it back at first; after that, losing focus (a click elsewhere) closes the sheet.
        let opened = Instant::now();
        self.keys_timer.start(TimerMode::Repeated, Duration::from_millis(150), move || {
            with_app(|a| {
                if !a.keys_open {
                    return;
                }
                let handle = a.keys.window().window_handle();
                if win::is_foreground(&handle) {
                    a.keys_was_foreground = true;
                } else if opened.elapsed() < Duration::from_millis(1200) {
                    win::focus(&handle);
                } else if a.keys_was_foreground {
                    a.close_keybinds();
                }
            })
        });
    }

    fn close_keybinds(&mut self) {
        if !self.keys_open {
            return;
        }
        self.keys_open = false;
        self.keys_timer.stop();
        self.keys.set_open(false);
        let keys = self.keys.as_weak();
        Timer::single_shot(Duration::from_millis(300), move || {
            if let Some(k) = keys.upgrade() {
                if !k.get_open() {
                    let _ = k.hide();
                }
            }
        });
    }

    fn style_keys(&self) -> bool {
        let handle = self.keys.window().window_handle();
        if win::hwnd_of(&handle).is_err() {
            return false;
        }
        let style = win::OverlayStyle { round_corners: false, ..self.overlay_style(Backdrop::None, false, false) };
        if let Err(e) = win::apply_overlay_style(&handle, &style) {
            log::warn!("shortcut sheet styling failed: {e:#}");
        }
        true
    }

    // ---- wallpaper picker ----------------------------------------------------------------

    fn open_wallpapers(&mut self) {
        if self.drawer_open {
            self.close_drawer();
        }
        self.wall_timer.stop();
        let m = monitor::primary_monitor();
        let s = m.scale;
        // Logical window: wide strip across the middle of the screen.
        let w = ((m.full.w as f32 * 0.94) as i32).max(600);
        let h = (440.0 * s).round() as i32;
        self.walls.window().set_size(PhysicalSize::new(w as u32, h as u32));
        self.walls.window().set_position(PhysicalPosition::new(m.full.x + (m.full.w - w) / 2, m.full.y + (m.full.h - h) / 2));

        // Thumbnails are rendered for the current scale; a DPI change invalidates them.
        let px = |l: f32| (l * s).round() as u32;
        let card = CardSize {
            wide: px(self.walls.get_card_w() / 1.0),
            narrow: px(self.walls.get_card_n()),
            height: px(self.walls.get_card_h()),
            slant: px(self.walls.get_card_s()),
        };
        if self.wall_card_px != Some(card) {
            self.wall_cache.clear();
            self.wall_card_px = Some(card);
        }
        self.wall_current = dynamio_win::wallpaper::current_wallpaper();
        self.walls.set_status(SharedString::new());
        self.walls.set_scanning(self.wall_files.is_empty());
        self.services.wallpaper_scan(card, self.wall_cache.keys().cloned().collect());

        if let Err(e) = self.walls.show() {
            log::error!("show wallpapers: {e}");
            return;
        }
        self.wall_open = true;
        self.wall_was_foreground = false;
        log::debug!("wallpaper picker shown");
        style_when_ready(Surface::Walls, 0);
        self.walls.invoke_focus_search();
        // Let the window appear before flipping `open`, so the cards animate in.
        Timer::single_shot(Duration::from_millis(16), || with_app(|a| a.walls.set_open(a.wall_open)));

        // Opened from a shortcut, the modifiers are still held: releasing Win can briefly hand
        // focus back to the shell. For a short while, take focus back instead of closing.
        let opened = std::time::Instant::now();
        self.wall_timer.start(TimerMode::Repeated, Duration::from_millis(150), move || {
            with_app(|a| {
                if !a.wall_open {
                    return;
                }
                let handle = a.walls.window().window_handle();
                if win::is_foreground(&handle) {
                    a.wall_was_foreground = true;
                } else if opened.elapsed() < Duration::from_millis(1200) {
                    win::focus(&handle);
                } else if a.wall_was_foreground {
                    log::debug!("wallpaper picker lost focus; closing");
                    a.close_wallpapers();
                }
            })
        });
    }

    fn close_wallpapers(&mut self) {
        if !self.wall_open {
            return;
        }
        log::debug!("closing wallpaper picker");
        self.wall_open = false;
        self.wall_timer.stop();
        self.walls.set_open(false);
        let walls = self.walls.as_weak();
        Timer::single_shot(Duration::from_millis(350), move || {
            if let Some(w) = walls.upgrade() {
                if !w.get_open() {
                    let _ = w.hide();
                }
            }
        });
    }

    fn wall_list(&mut self, files: Vec<PathBuf>) {
        // Note the selection before the list changes: `wall_visible` indexes the old list.
        let keep = self.wall_selected_path();
        self.wall_cache.retain(|p, _| files.contains(p));
        self.wall_files = files;
        self.walls.set_scanning(false);
        self.walls.set_total(self.wall_files.len() as i32);
        self.wall_filter_keeping(keep);
    }

    /// The file under the highlight, if any.
    fn wall_selected_path(&self) -> Option<PathBuf> {
        let sel = self.walls.get_selected().max(0) as usize;
        self.wall_visible.get(sel).and_then(|&i| self.wall_files.get(i)).cloned()
    }

    fn wall_thumb(&mut self, t: WallThumb) {
        let entry = WallEntry {
            wide: to_image(&t.wide),
            narrow: to_image(&t.narrow),
            mood: t.mood,
            info: format!("{} × {}", t.width, t.height),
        };
        let path = t.path;
        let mood = entry.mood as i32;
        self.wall_cache.insert(path.clone(), entry);
        // Under a colour filter, a picture only shows up once its colour is known; rebuild the
        // strip only when this one joins it, not for every thumbnail that arrives.
        let filter = self.walls.get_mood();
        if filter >= 0 {
            if mood == filter {
                self.wall_filter();
            }
            return;
        }
        if let Some(row) = self.wall_visible.iter().position(|&i| self.wall_files[i] == path) {
            self.wall_model.set_row_data(row, self.wall_card(&path));
        }
    }

    /// Drops a picture that can't be read, instead of leaving its card "loading…" for good.
    fn wall_broken(&mut self, path: &std::path::Path) {
        let before = self.wall_files.len();
        let keep = self.wall_selected_path().filter(|p| !same_path(p, path));
        self.wall_files.retain(|f| !same_path(f, path));
        if self.wall_files.len() != before {
            self.walls.set_total(self.wall_files.len() as i32);
            self.wall_filter_keeping(keep);
        }
    }

    fn wall_card(&self, path: &PathBuf) -> WallCard {
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let current = self.wall_current.as_ref().is_some_and(|c| same_path(c, path));
        match self.wall_cache.get(path) {
            Some(e) => WallCard {
                wide: e.wide.clone(),
                narrow: e.narrow.clone(),
                ready: true,
                current,
                name: name.into(),
                info: if current { format!("{}  ·  in use", e.info) } else { e.info.clone() }.into(),
            },
            None => WallCard { ready: false, current, name: name.into(), info: "loading…".into(), ..Default::default() },
        }
    }

    /// Applies the colour + search filters, keeping the selection on the same file if possible.
    fn wall_filter(&mut self) {
        let keep = self.wall_selected_path();
        self.wall_filter_keeping(keep);
    }

    fn wall_filter_keeping(&mut self, keep: Option<PathBuf>) {
        let mood = self.walls.get_mood();
        let query = self.walls.get_query().to_lowercase();
        self.wall_visible = (0..self.wall_files.len())
            .filter(|&i| {
                let p = &self.wall_files[i];
                let name_ok = query.is_empty()
                    || p.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().contains(&query));
                let mood_ok = mood < 0 || self.wall_cache.get(p).is_some_and(|e| e.mood as i32 == mood);
                name_ok && mood_ok
            })
            .collect();
        let rows: Vec<WallCard> = self.wall_visible.iter().map(|&i| self.wall_card(&self.wall_files[i])).collect();
        self.wall_model.set_vec(rows);

        let find = |p: &PathBuf| self.wall_visible.iter().position(|&i| same_path(&self.wall_files[i], p));
        let sel = keep.as_ref().and_then(find).or_else(|| self.wall_current.as_ref().and_then(find)).unwrap_or(0);
        self.walls.set_selected(sel as i32);
        self.wall_prefetch(sel as i32);
    }

    /// Get the highlighted wallpaper ready so picking it starts the wipe at once.
    fn wall_prefetch(&mut self, i: i32) {
        if let Some(&idx) = self.wall_visible.get(i.max(0) as usize) {
            let path = self.wall_files[idx].clone();
            self.wipe_prefetch(&path);
        }
    }

    fn wall_refresh_rows(&mut self) {
        for (row, &i) in self.wall_visible.iter().enumerate() {
            let card = self.wall_card(&self.wall_files[i]);
            self.wall_model.set_row_data(row, card);
        }
    }

    fn wall_select(&mut self, i: i32) {
        let n = self.wall_visible.len() as i32;
        if n > 0 {
            self.walls.set_selected(i.clamp(0, n - 1));
            self.wall_prefetch(i.clamp(0, n - 1));
        }
    }

    fn wall_apply(&mut self, i: i32) {
        let Some(&idx) = self.wall_visible.get(i as usize) else { return };
        let path = self.wall_files[idx].clone();
        log::info!("set wallpaper: {}", path.display());
        self.wall_current = Some(path.clone());
        self.wall_refresh_rows();
        self.walls.set_selected(i);
        self.transition_to(path);
    }

    // ---- wallpaper transition ------------------------------------------------------------

    /// Wipe to a new wallpaper: the picture closes in over the desktop, then the real
    /// wallpaper is switched underneath it and the overlay goes away.
    fn transition_to(&mut self, path: PathBuf) {
        if !self.transition_styled {
            // Overlay not ready (or styling failed): change the wallpaper without the wipe.
            self.services.wallpaper_apply(path);
            return;
        }
        match &self.wipe {
            Wipe::Idle | Wipe::Loading(_) => {}
            Wipe::Running { .. } | Wipe::Holding => {
                self.wipe_queued = Some(path);
                return;
            }
        }
        if let Some(pic) = self.wipe_cache.iter().find(|p| same_path(&p.path, &path)).cloned() {
            self.wipe_start(pic);
            return;
        }
        self.wipe = Wipe::Loading(path.clone());
        self.wipe_prefetch(&path);
        // A slow decode shouldn't hold the change up for long.
        self.transition_timer.start(TimerMode::SingleShot, Duration::from_millis(1500), || {
            with_app(|a| {
                if let Wipe::Loading(p) = std::mem::replace(&mut a.wipe, Wipe::Idle) {
                    log::info!("wallpaper wipe: picture not ready; changing directly");
                    a.services.wallpaper_apply(p);
                }
            })
        });
    }

    /// Decodes and screen-fits a wallpaper in the background so the wipe can start at once.
    fn wipe_prefetch(&mut self, path: &std::path::Path) {
        if self.wipe_cache.iter().any(|p| same_path(&p.path, path)) || self.wipe_loading.iter().any(|p| same_path(p, path)) {
            return;
        }
        self.wipe_loading.push(path.to_path_buf());
        let m = monitor::primary_monitor();
        let (w, h) = (m.full.w.max(1) as u32, m.full.h.max(1) as u32);
        let path = path.to_path_buf();
        std::thread::spawn(move || {
            let started = Instant::now();
            let res = wipe::Picture::load(&path, w, h).map(Arc::new);
            log::debug!("wipe picture {} in {:?}", path.display(), started.elapsed());
            let _ = slint::invoke_from_event_loop(move || with_app(|a| a.wipe_loaded(path, res)));
        });
    }

    fn wipe_loaded(&mut self, path: PathBuf, res: anyhow::Result<Arc<wipe::Picture>>) {
        self.wipe_loading.retain(|p| !same_path(p, &path));
        let waiting = matches!(&self.wipe, Wipe::Loading(p) if same_path(p, &path));
        match res {
            Ok(pic) => {
                self.wipe_cache.retain(|p| !same_path(&p.path, &path));
                self.wipe_cache.push(pic.clone());
                if self.wipe_cache.len() > 2 {
                    self.wipe_cache.remove(0);
                }
                if waiting {
                    self.wipe_start(pic);
                }
            }
            Err(e) => {
                log::warn!("wallpaper wipe: can't load {}: {e:#}", path.display());
                if waiting {
                    self.wipe = Wipe::Idle;
                    self.transition_timer.stop();
                    self.services.wallpaper_apply(path);
                }
            }
        }
    }

    fn wipe_start(&mut self, pic: Arc<wipe::Picture>) {
        self.place_transition();
        let t = &self.transition;
        win::place_above_desktop(&t.window().window_handle());
        t.set_picture(pic.image());
        self.wipe = Wipe::Running { pic, start: Instant::now() };
        self.wipe_frames = 0;
        self.wipe_frame();
        self.transition.set_active(true);
        // Frames are paced by painting (see init_transition): the next one is built only
        // after the last was drawn, so the event loop always gets to repaint. This timer is
        // just a backstop in case a paint gets skipped.
        self.transition_timer.start(TimerMode::Repeated, Duration::from_millis(40), || with_app(|a| a.wipe_frame()));
    }

    fn wipe_frame(&mut self) {
        const LENGTH: f32 = 0.68; // seconds
        let Wipe::Running { pic, start } = &self.wipe else {
            self.transition_timer.stop();
            return;
        };
        let pic = pic.clone();
        let t = start.elapsed().as_secs_f32() / LENGTH;
        let tr = &self.transition;
        if t >= 1.0 {
            // Fully covered: show the plain picture, then switch the real wallpaper under it.
            self.transition_timer.stop();
            log::debug!("wipe: {} frames", self.wipe_frames);
            tr.set_top_clip(pic.h as f32);
            tr.set_bottom_clip(pic.h as f32);
            tr.set_strip_rows(0.0);
            tr.set_top_strip(Image::default());
            tr.set_bottom_strip(Image::default());
            self.wipe = Wipe::Holding;
            self.services.wallpaper_apply(pic.path.clone());
            // Normally the Wallpaper event ends it sooner.
            self.transition_timer.start(TimerMode::SingleShot, Duration::from_millis(3000), || {
                with_app(|a| a.wipe_finish())
            });
            return;
        }
        let g = wipe::Geometry::at(wipe::ease(t), pic.h);
        let (y_top, y_bot, rows) = g.strips();
        tr.set_top_clip(y_top as f32);
        tr.set_bottom_clip((y_bot + rows as i32) as f32);
        tr.set_strip_rows(rows as f32);
        tr.set_top_strip_y(y_top as f32);
        tr.set_bottom_strip_y(y_bot as f32);
        tr.set_top_strip(wipe::strip(&pic, &g, y_top, rows, true));
        tr.set_bottom_strip(wipe::strip(&pic, &g, y_bot, rows, false));
        self.wipe_frames += 1;
    }

    /// The real wallpaper now matches the overlay: drop it.
    fn wipe_finish(&mut self) {
        if !matches!(self.wipe, Wipe::Holding) {
            return;
        }
        self.transition_timer.stop();
        self.transition.set_active(false);
        self.transition.set_picture(Image::default());
        self.wipe = Wipe::Idle;
        if let Some(next) = self.wipe_queued.take() {
            self.transition_to(next);
        }
    }

    /// Developer aid: with `DYNAMIO_SNAPSHOT_DIR` set, creating `<dir>/request` saves a
    /// transparent PNG of every visible Dynamio window (named after the request's contents).
    fn init_snapshots(&mut self) {
        let Some(dir) = std::env::var_os("DYNAMIO_SNAPSHOT_DIR").map(PathBuf::from) else { return };
        log::info!("snapshot requests watched in {}", dir.display());
        let timer = Timer::default();
        timer.start(TimerMode::Repeated, Duration::from_millis(250), move || {
            let req = dir.join("request");
            let Ok(label) = std::fs::read_to_string(&req) else { return };
            let _ = std::fs::remove_file(&req);
            let label = label.trim().to_string();
            with_app(|a| {
                let wins: [(&str, &slint::Window); 5] = [
                    ("bar", a.bar.window()),
                    ("drawer", a.drawer.window()),
                    ("dock", a.dock.window()),
                    ("walls", a.walls.window()),
                    ("menu", a.menu.window()),
                ];
                for (name, w) in wins {
                    if !w.is_visible() {
                        continue;
                    }
                    match w.take_snapshot() {
                        Ok(buf) => {
                            let path = dir.join(format!("{label}-{name}.png"));
                            let img = image::RgbaImage::from_raw(buf.width(), buf.height(), buf.as_bytes().to_vec());
                            match img.map(|i| i.save(&path)) {
                                Some(Ok(())) => log::info!("snapshot: {}", path.display()),
                                other => log::warn!("snapshot {name}: {other:?}"),
                            }
                        }
                        Err(e) => log::warn!("snapshot {name}: {e}"),
                    }
                }
            });
        });
        std::mem::forget(timer); // lives as long as the app
    }

    fn place_transition(&self) {
        let m = monitor::primary_monitor();
        let w = self.transition.window();
        w.set_size(PhysicalSize::new(m.full.w as u32, m.full.h as u32));
        w.set_position(PhysicalPosition::new(m.full.x, m.full.y));
    }

    /// Shows the (empty, click-through) transition window once at startup.
    fn init_transition(&mut self) {
        self.place_transition();
        if let Err(e) = self.transition.show() {
            log::warn!("transition window unavailable: {e}");
            return;
        }
        let paced = self.transition.window().set_rendering_notifier(|state, _| {
            if matches!(state, slint::RenderingState::AfterRendering) {
                // Build the next wipe frame once this one is on screen.
                Timer::single_shot(Duration::ZERO, || {
                    with_app(|a| {
                        if matches!(a.wipe, Wipe::Running { .. }) {
                            a.wipe_frame();
                        }
                    })
                });
            }
        });
        if let Err(e) = paced {
            log::warn!("wipe pacing unavailable ({e:?}); using a timer");
        }
        style_when_ready(Surface::Transition, 0);
    }

    fn style_transition(&self) -> bool {
        let handle = self.transition.window().window_handle();
        if win::hwnd_of(&handle).is_err() {
            return false;
        }
        let style = win::OverlayStyle {
            topmost: false,
            round_corners: false,
            ..self.overlay_style(Backdrop::None, true, true)
        };
        if let Err(e) = win::apply_overlay_style(&handle, &style) {
            log::warn!("transition styling failed: {e:#}");
        }
        win::place_above_desktop(&handle);
        true
    }

    fn style_walls(&self) -> bool {
        let handle = self.walls.window().window_handle();
        if win::hwnd_of(&handle).is_err() {
            return false;
        }
        let style = win::OverlayStyle { round_corners: false, ..self.overlay_style(Backdrop::None, false, false) };
        if let Err(e) = win::apply_overlay_style(&handle, &style) {
            log::warn!("wallpaper picker styling failed: {e:#}");
        }
        true
    }

    // ---- tray ------------------------------------------------------------------------

    /// Updates tray rows in place (keeps hover and animations) and converts an icon to a
    /// texture only when its pixels actually changed.
    fn apply_tray(&mut self, icons: Vec<dynamio_core::TrayIcon>) {
        let cache = &mut self.tray_images;
        let rows: Vec<TrayEntry> = icons
            .iter()
            .map(|t| {
                let icon = t.icon.as_ref().map(|a| {
                    let id = Arc::as_ptr(a) as usize;
                    match cache.get(&t.key) {
                        Some((cached, img)) if *cached == id => img.clone(),
                        _ => {
                            let img = to_image(a);
                            cache.insert(t.key.clone(), (id, img.clone()));
                            img
                        }
                    }
                });
                TrayEntry { icon: icon.unwrap_or_default(), tip: t.tip.as_str().into() }
            })
            .collect();
        let keys: Vec<String> = icons.iter().map(|t| t.key.clone()).collect();
        cache.retain(|k, _| keys.contains(k));
        if keys == self.tray_keys && self.tray_model.row_count() == rows.len() {
            for (i, r) in rows.into_iter().enumerate() {
                if self.tray_model.row_data(i).as_ref() != Some(&r) {
                    self.tray_model.set_row_data(i, r);
                }
            }
        } else {
            self.tray_model.set_vec(rows);
        }
        self.tray_keys = keys;
    }

    // ---- dock ------------------------------------------------------------------------

    fn apply_dock(&mut self, items: Vec<DockItem>) {
        let count_changed = items.len() != self.dock_keys.len();
        let old_keys = std::mem::take(&mut self.dock_keys);
        self.dock_keys = items.iter().map(|i| i.key.clone()).collect();
        self.dock_items = items.clone();
        let icons = &mut self.dock_icons;
        let rows: Vec<DockEntry> = items
            .iter()
            .map(|it| {
                let icon = it.icon.as_ref().map(|a| {
                    let id = Arc::as_ptr(a) as usize;
                    match icons.get(&it.key) {
                        Some((cached, img)) if *cached == id => img.clone(),
                        _ => {
                            let img = to_image(a);
                            icons.insert(it.key.clone(), (id, img.clone()));
                            img
                        }
                    }
                });
                DockEntry {
                    name: it.name.as_str().into(),
                    has_icon: icon.is_some(),
                    icon: icon.unwrap_or_default(),
                    running: it.windows > 0,
                    focused: it.focused,
                    pinned: it.pinned,
                }
            })
            .collect();
        self.dock_icons.retain(|k, _| self.dock_keys.contains(k));
        // Update rows in place where possible so per-row animations keep their state.
        if self.dock_model.row_count() == rows.len() {
            for (i, r) in rows.into_iter().enumerate() {
                if self.dock_model.row_data(i).as_ref() != Some(&r) {
                    self.dock_model.set_row_data(i, r);
                }
            }
        } else if !splice_rows(&self.dock_model, &old_keys, &self.dock_keys, &rows) {
            self.dock_model.set_vec(rows);
        }
        if count_changed {
            self.place_dock();
        }
        self.update_genie_targets();
    }

    /// Tells the minimize animation where each app's icon is on screen. Windows of apps
    /// without an icon, or while the dock is away, pour into the bottom centre.
    fn update_genie_targets(&self) {
        let m = monitor::primary_monitor();
        let s = m.scale;
        let icon = self.cfg.dock.icon_size.clamp(16, 128) as f32;
        let fallback = monitor::Rect {
            x: m.full.x + m.full.w / 2 - (icon * s / 2.0) as i32,
            y: m.full.y + m.full.h - (icon * s) as i32 - (8.0 * s) as i32,
            w: (icon * s) as i32,
            h: (icon * s) as i32,
        };
        dynamio_win::genie::set_fallback(fallback);
        let mut map = HashMap::new();
        if self.cfg.dock.enabled && !self.dock_win_hidden && !self.dock.get_away() {
            let r = self.dock_rect();
            let n = self.dock_items.len() as f32;
            let gap = 6.0;
            // Mirrors the pill layout in dock.slint (un-magnified).
            let base = 20.0 + icon + 1.0 + n * icon + (n + 1.0) * gap;
            let x0 = r.x as f32 + (r.w as f32 - base * s) / 2.0 + 10.0 * s;
            let y = r.y as f32 + r.h as f32 - (9.0 + icon) * s;
            for (i, it) in self.dock_items.iter().enumerate() {
                let x = x0 + (icon + gap + 1.0 + gap + i as f32 * (icon + gap)) * s;
                let rect = monitor::Rect { x: x as i32, y: y as i32, w: (icon * s) as i32, h: (icon * s) as i32 };
                for &h in &it.hwnds {
                    map.insert(h, rect);
                }
            }
        }
        dynamio_win::genie::set_targets(map);
    }

    /// An icon was dragged from `from` to `to`. Pinned apps reorder within the pinned group
    /// (saved to config); a running app dropped among the pinned ones gets pinned there;
    /// running apps reorder among themselves.
    fn dock_reorder(&mut self, from: usize, to: usize) {
        let Some(it) = self.dock_items.get(from).cloned() else { return };
        let pinned = self.dock_items.iter().filter(|i| i.pinned).count();
        let pinnable = !it.exe.is_empty();
        let to = to.min(self.dock_items.len().saturating_sub(1));
        let dest = match it.pin_index {
            Some(_) => to.min(pinned.saturating_sub(1)),
            None if to < pinned && pinnable => to,
            None => to.max(pinned),
        };
        if dest == from {
            return;
        }
        // Show the new order at once; the dock service catches up a moment later.
        let item = self.dock_items.remove(from);
        self.dock_items.insert(dest, item);
        let key = self.dock_keys.remove(from);
        self.dock_keys.insert(dest, key);
        if from < self.dock_model.row_count() {
            let row = self.dock_model.remove(from);
            self.dock_model.insert(dest.min(self.dock_model.row_count()), row);
        }
        self.update_genie_targets();

        let result = match it.pin_index {
            Some(p) => crate::config_file::move_pinned(&self.cfg_path, p, dest),
            None if dest < pinned => crate::config_file::pin_app_at(&self.cfg_path, &it.name, &it.exe, dest),
            None => {
                self.services.dock_move_running(it.key.clone(), dest - pinned);
                return;
            }
        };
        match result {
            Ok(()) => self.services.reload_config(),
            Err(e) => log::error!("dock reorder: {e:#}"),
        }
    }

    /// Right-click on a dock icon: pin / unpin / new window / close.
    fn open_dock_menu(&mut self, index: usize) {
        let Some(it) = self.dock_items.get(index).cloned() else { return };
        if self.drawer_open {
            self.close_drawer();
        }
        let mut items = Vec::new();
        let mut actions = Vec::new();
        let mut add = |glyph: &str, label: &str, danger: bool, action: MenuAction| {
            items.push(MenuItem { glyph: glyph.into(), label: label.into(), danger });
            actions.push(action);
        };
        if let Some(i) = it.pin_index {
            add("\u{E77A}", "Unpin from dock", false, MenuAction::Unpin(i));
        } else if !it.exe.is_empty() {
            add("\u{E718}", "Pin to dock", false, MenuAction::Pin { name: it.name.clone(), exe: it.exe.clone() });
        }
        if it.pin_index.is_some() || !it.exe.is_empty() {
            add("\u{E710}", "New window", false, MenuAction::Launch(it.key.clone()));
        }
        if it.windows > 0 {
            let label = if it.windows > 1 { format!("Close {} windows", it.windows) } else { "Close window".into() };
            add("\u{E711}", &label, true, MenuAction::Close(it.key.clone()));
        }
        if items.is_empty() {
            return;
        }
        let m = &self.menu;
        m.set_heading(it.name.as_str().into());
        let icon = self.dock_icons.get(&it.key).map(|(_, img)| img.clone());
        m.set_has_icon(icon.is_some());
        m.set_app_icon(icon.unwrap_or_default());
        m.set_current(-1);
        let n = items.len() as f32;
        m.set_items(ModelRc::new(VecModel::from(items)));
        self.menu_actions = actions;

        // Size to fit, centred on the pointer, just above the dock pill.
        let mon = monitor::primary_monitor();
        let s = mon.scale;
        let w = ((m.get_menu_w() + 8.0) * s).round() as i32;
        let h = ((2.0 * m.get_pad() + m.get_head_h() + 4.0 + n * m.get_row_h() + 4.0 + 8.0) * s).round() as i32;
        let (cx, _) = dynamio_win::apps::cursor_pos();
        let dock = self.dock_rect();
        let (pill_h, _, _) = self.dock_metrics();
        let pill_top = dock.y + dock.h - (pill_h * s).round() as i32;
        let x = (cx - w / 2).clamp(mon.full.x + 4, mon.full.x + mon.full.w - w - 4);
        let y = pill_top - h - (6.0 * s) as i32;
        m.window().set_size(PhysicalSize::new(w as u32, h as u32));
        m.window().set_position(PhysicalPosition::new(x, y));
        if let Err(e) = m.show() {
            log::error!("show menu: {e}");
            return;
        }
        self.menu_open = true;
        style_when_ready(Surface::Menu, 0);
        m.invoke_focus_keys();
        Timer::single_shot(Duration::from_millis(16), || with_app(|a| a.menu.set_open(a.menu_open)));

        // Close on click-away (focus moving elsewhere), with a short grace period.
        let opened = Instant::now();
        let mut was_fg = false;
        self.menu_timer.start(TimerMode::Repeated, Duration::from_millis(100), move || {
            with_app(|a| {
                if !a.menu_open {
                    return;
                }
                let handle = a.menu.window().window_handle();
                if win::is_foreground(&handle) {
                    was_fg = true;
                } else if opened.elapsed() < Duration::from_millis(600) {
                    win::focus(&handle);
                } else if was_fg || opened.elapsed() > Duration::from_secs(2) {
                    a.close_menu();
                }
            })
        });
    }

    fn close_menu(&mut self) {
        if !self.menu_open {
            return;
        }
        self.menu_open = false;
        self.menu_timer.stop();
        self.menu.set_open(false);
        let menu = self.menu.as_weak();
        Timer::single_shot(Duration::from_millis(200), move || {
            if let Some(m) = menu.upgrade() {
                if !m.get_open() {
                    let _ = m.hide();
                }
            }
        });
    }

    fn menu_pick(&mut self, index: usize) {
        let Some(action) = self.menu_actions.get(index).cloned() else { return };
        self.close_menu();
        let result = match action {
            MenuAction::Pin { name, exe } => crate::config_file::pin_app(&self.cfg_path, &name, &exe),
            MenuAction::Unpin(i) => crate::config_file::unpin_app(&self.cfg_path, i),
            MenuAction::Launch(key) => {
                self.services.dock_launch(key);
                Ok(())
            }
            MenuAction::Close(key) => {
                self.services.dock_close(key);
                Ok(())
            }
        };
        match result {
            // The config watcher would notice too; reloading now makes the dock update at once.
            Ok(()) => self.services.reload_config(),
            Err(e) => log::error!("dock menu: {e:#}"),
        }
    }

    fn style_menu(&self) -> bool {
        let handle = self.menu.window().window_handle();
        if win::hwnd_of(&handle).is_err() {
            return false;
        }
        let style = win::OverlayStyle { round_corners: false, ..self.overlay_style(Backdrop::None, false, false) };
        if let Err(e) = win::apply_overlay_style(&handle, &style) {
            log::warn!("menu styling failed: {e:#}");
        }
        true
    }

    fn dock_action(&mut self, index: usize, new_instance: bool) {
        let Some(key) = self.dock_keys.get(index).cloned() else { return };
        if self.drawer_open {
            self.close_drawer();
        }
        if new_instance { self.services.dock_launch(key) } else { self.services.dock_click(key) }
    }

    /// Over fullscreen apps the bar stays (unless `hide_in_fullscreen`) and the dock
    /// slides away until the mouse touches the bottom edge.
    fn apply_fullscreen(&mut self, fs: bool) {
        self.fullscreen = fs;
        if fs {
            self.dock_reveal_until = Instant::now();
            // The fullscreen window came to the front: put ours back above it.
            if !self.bar_win_hidden {
                win::raise_topmost(&self.bar.window().window_handle());
            }
            if !self.dock_win_hidden {
                win::raise_topmost(&self.dock.window().window_handle());
            }
        }
        self.update_edge_watch();
    }

    /// Tiling and focus-follows-mouse.
    fn apply_windows_config(&self) {
        let w = &self.cfg.windows;
        if w.tiling {
            dynamio_win::tiling::start(dynamio_win::tiling::Settings {
                gaps_out: w.gaps_out.min(200),
                gaps_in: w.gaps_in.min(200),
                animation_ms: w.animation_ms.min(2000),
                float_apps: w.float_apps.clone(),
                warp_cursor: w.focus_follows_mouse,
            });
        } else {
            dynamio_win::tiling::stop();
        }
        dynamio_win::focus::start(w.focus_follows_mouse, w.focus_delay_ms.min(2000), w.hover_border);
        dynamio_win::deskslide::set_enabled(w.desktop_slide);
        if w.win_drag {
            dynamio_win::windrag::start();
        } else {
            dynamio_win::windrag::stop();
        }
    }

    fn apply_dock_config(&mut self) {
        let d = &self.cfg.dock;
        if !d.enabled {
            if let Ok(h) = win::hwnd_of(&self.dock.window().window_handle()) {
                appbar::release(h);
            }
            dynamio_win::genie::stop();
            // Slide it down out of view, then hide the window (unless it was turned back on).
            self.dock.set_away(true);
            Timer::single_shot(Duration::from_millis(550), || {
                with_app(|a| {
                    if !a.cfg.dock.enabled {
                        let _ = a.dock.hide();
                    }
                })
            });
            return;
        }
        // Turned (back) on: start below the screen so it slides up into place.
        let was_hidden = !self.dock.window().is_visible();
        if was_hidden {
            self.dock.set_away(true);
        }
        self.dock.set_icon_size(d.icon_size.clamp(16, 128) as f32);
        if d.minimize_animation {
            if let Ok(h) = win::hwnd_of(&self.dock.window().window_handle()) {
                dynamio_win::genie::set_dock(h.0 as isize);
            }
            dynamio_win::genie::start();
        } else {
            dynamio_win::genie::stop();
        }
        self.place_dock();
        if let Err(e) = self.dock.show() {
            log::error!("show dock: {e}");
            return;
        }
        if was_hidden {
            // One frame below the screen, then the usual rule (auto-hide, fullscreen) decides.
            Timer::single_shot(Duration::from_millis(16), || with_app(|a| a.sync_away()));
        }
        if self.dock_styled {
            self.reserve_dock();
        } else {
            style_when_ready(Surface::Dock, 0);
        }
    }

    /// Logical sizes the dock needs: (pill height, window width, window height).
    fn dock_metrics(&self) -> (f32, f32, f32) {
        let icon = self.cfg.dock.icon_size.clamp(16, 128) as f32;
        let n = self.dock_keys.len() as f32 + 1.0; // + launcher button
        let pill_h = icon + 20.0;
        // padding + icons + spacing + separator + room for the magnified neighbours.
        let w = 20.0 + n * icon + n * 6.0 + 1.0 + 30.0 + 24.0;
        (pill_h, w.max(120.0), pill_h + 16.0)
    }

    fn place_dock(&self) {
        if !self.cfg.dock.enabled {
            return;
        }
        let r = self.dock_rect();
        self.dock.window().set_size(PhysicalSize::new(r.w as u32, r.h as u32));
        self.dock.window().set_position(PhysicalPosition::new(r.x, r.y));
    }

    fn reserve_dock(&self) {
        let Ok(hwnd) = win::hwnd_of(&self.dock.window().window_handle()) else { return };
        if self.cfg.dock.enabled && self.cfg.dock.reserve_space && !self.cfg.dock.auto_hide {
            let m = monitor::primary_monitor();
            let (pill_h, _, _) = self.dock_metrics();
            let margin = self.cfg.bar.margin as f32;
            let thickness = ((pill_h + margin * 1.5) * m.scale).round() as i32;
            appbar::reserve(hwnd, Edge::Bottom, m.full, thickness);
        } else {
            appbar::release(hwnd);
        }
        reposition_soon();
    }

    fn reserve_bar(&self) {
        let Ok(hwnd) = win::hwnd_of(&self.bar.window().window_handle()) else { return };
        let b = &self.cfg.bar;
        if b.enabled && b.reserve_space && !b.auto_hide {
            let m = monitor::primary_monitor();
            let extra = if b.style == BarStyle::Edge { 0.0 } else { b.margin as f32 * 1.5 };
            let thickness = ((b.height as f32 + extra) * m.scale).round() as i32;
            appbar::reserve(hwnd, Edge::Top, m.full, thickness);
        } else {
            appbar::release(hwnd);
        }
        reposition_soon();
    }

    fn place_bar(&self) {
        let r = self.bar_rect();
        self.bar.window().set_size(PhysicalSize::new(r.w as u32, r.h as u32));
        self.bar.window().set_position(PhysicalPosition::new(r.x, r.y));
    }

    // ---- theme & config --------------------------------------------------------------

    fn apply_theme(&self) {
        set_theme(&self.bar.global::<Theme>(), &self.theme, &self.cfg.appearance);
        set_theme(&self.drawer.global::<Theme>(), &self.theme, &self.cfg.appearance);
        set_theme(&self.dock.global::<Theme>(), &self.theme, &self.cfg.appearance);
        set_theme(&self.walls.global::<Theme>(), &self.theme, &self.cfg.appearance);
        set_theme(&self.keys.global::<Theme>(), &self.theme, &self.cfg.appearance);
        set_theme(&self.menu.global::<Theme>(), &self.theme, &self.cfg.appearance);
        set_theme(&self.transition.global::<Theme>(), &self.theme, &self.cfg.appearance);
        let t = &self.theme;
        // The hover border wears the palette's accent unless the config names a colour.
        let border = Rgb::from_hex(&self.cfg.windows.border_color).unwrap_or(t.primary);
        dynamio_win::focus::set_border_color(border.r, border.g, border.b);
        self.swatches.set_vec(
            [t.primary, t.secondary, t.tertiary, t.primary_container, t.surface_container_high, t.on_surface]
                .into_iter()
                .map(color)
                .collect::<Vec<_>>(),
        );
    }

    fn apply_config(&mut self, cfg: Config) {
        self.services.reconfigure(&cfg, &self.cfg_path);
        if cfg.visualizer.bands != self.cfg.visualizer.bands {
            self.spectrum.set_vec(vec![0.0; cfg.visualizer.bands * 2]);
        }
        self.cfg = cfg;
        SHOW_SECONDS.with(|s| s.set(self.cfg.bar.show_seconds));
        self.drawer.set_status(SharedString::new());
        self.entries = launcher::build_entries(&self.cfg, &self.app_index);
        self.filter(&self.drawer.get_query());
        self.apply_theme();
        self.apply_bar_config();
        self.apply_dock_config();
        self.apply_windows_config();
        self.restyle_windows();
        self.update_visualizer();
        self.apply_settings_ui();
        self.update_edge_watch();
        dynamio_win::winkey::set_enabled(self.cfg.general.win_key_opens_launcher);
    }

    // ---- settings page ---------------------------------------------------------------

    fn apply_settings_ui(&self) {
        let (c, d) = (&self.cfg, &self.drawer);
        let style = match c.bar.style {
            BarStyle::Floating => 0,
            BarStyle::Islands => 1,
            BarStyle::Edge => 2,
        };
        d.set_s_bar_style(style);
        self.bar.set_bar_style(style);
        d.set_s_bar_autohide(c.bar.auto_hide);
        d.set_s_seconds(c.bar.show_seconds);
        d.set_s_taskbar(match c.dock.windows_taskbar {
            TaskbarMode::Visible => 0,
            TaskbarMode::AutoHide => 1,
            TaskbarMode::Hidden => 2,
        });
        d.set_s_dock(c.dock.enabled);
        d.set_s_dock_autohide(c.dock.auto_hide);
        d.set_s_theme(match c.appearance.mode {
            ThemeMode::Auto => 0,
            ThemeMode::Dark => 1,
            ThemeMode::Light => 2,
        });
        d.set_s_visualizer(c.visualizer.enabled);
        d.set_s_winkey(c.general.win_key_opens_launcher);
        d.set_s_autostart(dynamio_win::autostart::is_enabled());
        d.set_s_tiling(c.windows.tiling);
        d.set_s_focus_follows(c.windows.focus_follows_mouse);
    }

    /// Writes one setting to config.toml (keeping comments) and reloads immediately.
    fn change_setting(&mut self, key: &str, v: i32) {
        // Lives in the registry, not config.toml.
        if key == "system.autostart" {
            if let Err(e) = dynamio_win::autostart::set(v != 0) {
                self.drawer.set_status(format!("Could not change startup: {e}").into());
            }
            self.drawer.set_s_autostart(dynamio_win::autostart::is_enabled());
            return;
        }
        let pick = |opts: &[&str]| opts.get(v as usize).copied().unwrap_or(opts[0]).to_string();
        let Some((section, name)) = key.split_once('.') else { return };
        let value: toml_edit::Value = match key {
            "bar.style" => pick(&["floating", "islands", "edge"]).into(),
            "dock.windows_taskbar" => pick(&["visible", "autohide", "hidden"]).into(),
            "appearance.mode" => pick(&["auto", "dark", "light"]).into(),
            _ => (v != 0).into(),
        };
        match crate::config_file::set(&self.cfg_path, section, name, value) {
            Ok(()) => self.services.reload_config(),
            Err(e) => self.drawer.set_status(format!("Could not save setting: {e}").into()),
        }
    }

    fn refresh_modes(&mut self) {
        self.modes = display::modes();
        let current = display::current();
        let labels: Vec<SharedString> = self.modes.iter().map(|m| m.to_string().into()).collect();
        self.drawer.set_display_modes(ModelRc::new(VecModel::from(labels)));
        self.drawer.set_display_current(current.map(|m| m.to_string()).unwrap_or_default().into());
        let idx = current.and_then(|c| self.modes.iter().position(|m| *m == c)).unwrap_or(0);
        self.drawer.set_display_index(idx as i32);
    }

    /// Tries a mode; it reverts by itself unless the user clicks Keep within 15 s.
    fn display_apply(&mut self, index: usize) {
        let Some(&mode) = self.modes.get(index) else { return };
        if let Err(e) = display::try_mode(mode) {
            self.drawer.set_status(e.into());
            return;
        }
        self.mode_countdown = 15;
        self.drawer.set_display_pending(true);
        self.drawer.set_display_countdown(15);
        self.relayout_soon();
        self.mode_timer.start(TimerMode::Repeated, Duration::from_secs(1), || {
            with_app(|a| {
                a.mode_countdown -= 1;
                a.drawer.set_display_countdown(a.mode_countdown);
                if a.mode_countdown <= 0 {
                    a.display_finish(false);
                }
            })
        });
    }

    fn display_finish(&mut self, keep: bool) {
        self.mode_timer.stop();
        self.drawer.set_display_pending(false);
        if keep {
            if let Some(m) = display::current() {
                if let Err(e) = display::keep(m) {
                    self.drawer.set_status(e.into());
                }
            }
        } else {
            display::revert();
        }
        self.refresh_modes();
        self.relayout_soon();
    }

    /// After a resolution change: re-measure the monitor and put everything back in place.
    fn relayout_soon(&self) {
        Timer::single_shot(Duration::from_millis(600), || {
            with_app(|a| {
                a.apply_bar_config();
                a.apply_dock_config();
                if a.drawer_open {
                    a.place_drawer();
                }
            })
        });
    }

    // ---- auto-hide -------------------------------------------------------------------

    fn update_edge_watch(&mut self) {
        let any = (self.cfg.bar.enabled && self.cfg.bar.auto_hide)
            || (self.cfg.dock.enabled && (self.cfg.dock.auto_hide || self.fullscreen));
        if any {
            if !self.edge_timer.running() {
                self.edge_timer.start(TimerMode::Repeated, Duration::from_millis(60), || with_app(|a| a.edge_tick()));
            }
        } else {
            self.edge_timer.stop();
        }
        self.sync_away();
    }

    fn edge_tick(&mut self) {
        let (cx, cy) = dynamio_win::apps::cursor_pos();
        let m = monitor::primary_monitor();
        let now = Instant::now();
        let hold = Duration::from_millis(700);
        let inside = |r: monitor::Rect| cx >= r.x && cx < r.x + r.w && cy >= r.y && cy < r.y + r.h;
        let on_monitor = cx >= m.full.x && cx < m.full.x + m.full.w;

        let bar_hot =
            self.drawer_open || (on_monitor && cy <= m.full.y + 1) || (!self.bar_win_hidden && inside(self.bar_rect()));
        if bar_hot {
            self.bar_reveal_until = now + hold;
        }
        let dock_hot = (on_monitor && cy >= m.full.y + m.full.h - 2) || (!self.dock_win_hidden && inside(self.dock_rect()));
        if dock_hot {
            self.dock_reveal_until = now + hold;
        }
        self.sync_away();
    }

    /// Slides the bar/dock away (fullscreen or auto-hidden) or back, hiding the native
    /// window once it is out of view so it never blocks clicks.
    fn sync_away(&mut self) {
        let now = Instant::now();
        let bar_away = (self.fullscreen && self.cfg.bar.hide_in_fullscreen)
            || (self.cfg.bar.auto_hide && now > self.bar_reveal_until);
        let dock_away = (self.cfg.dock.auto_hide || self.fullscreen) && now > self.dock_reveal_until;

        if self.cfg.bar.enabled {
            if bar_away && self.fullscreen && self.cfg.bar.hide_in_fullscreen && !self.bar_win_hidden {
                // Over a video or game: gone this frame, no slide.
                self.bar.set_away(true);
                let _ = self.bar.hide();
                self.bar_win_hidden = true;
            }
            if bar_away != self.bar.get_away() {
                self.bar.set_away(bar_away);
                if bar_away {
                    Timer::single_shot(Duration::from_millis(450), || {
                        with_app(|a| {
                            if a.bar.get_away() && !a.bar_win_hidden {
                                let _ = a.bar.hide();
                                a.bar_win_hidden = true;
                            }
                        })
                    });
                }
            }
            if !bar_away && self.bar_win_hidden {
                self.bar_win_hidden = false;
                let _ = self.bar.show();
            }
        }

        if self.cfg.dock.enabled {
            if dock_away != self.dock.get_away() {
                self.dock.set_away(dock_away);
                self.update_genie_targets();
                if dock_away {
                    Timer::single_shot(Duration::from_millis(550), || {
                        with_app(|a| {
                            if a.dock.get_away() && !a.dock_win_hidden {
                                let _ = a.dock.hide();
                                a.dock_win_hidden = true;
                            }
                        })
                    });
                }
            }
            if !dock_away && self.dock_win_hidden {
                self.dock_win_hidden = false;
                let _ = self.dock.show();
                if self.fullscreen {
                    win::raise_topmost(&self.dock.window().window_handle());
                }
            }
        }
    }

    fn bar_margin_px(&self, scale: f32) -> i32 {
        if self.cfg.bar.style == BarStyle::Edge { 0 } else { (self.cfg.bar.margin as f32 * scale).round() as i32 }
    }

    fn bar_rect(&self) -> monitor::Rect {
        let m = monitor::primary_monitor();
        let margin = self.bar_margin_px(m.scale);
        let h = (self.cfg.bar.height as f32 * m.scale).round() as i32;
        monitor::Rect { x: m.full.x + margin, y: m.full.y + margin, w: (m.full.w - 2 * margin).max(200), h }
    }

    fn dock_rect(&self) -> monitor::Rect {
        let m = monitor::primary_monitor();
        let s = m.scale;
        let (_, w, h) = self.dock_metrics();
        let (w, h) = ((w * s).round() as i32, (h * s).round() as i32);
        let margin = (self.cfg.bar.margin as f32 * s).round() as i32;
        monitor::Rect { x: m.full.x + (m.full.w - w) / 2, y: m.full.y + m.full.h - h - margin, w, h }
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

    fn apply_power(&self, p: PowerState) {
        self.bar.set_has_battery(p.battery.is_some());
        self.bar.set_battery(p.battery.unwrap_or(100) as i32);
        self.bar.set_charging(p.charging);
    }

    fn apply_media(&mut self, m: Option<MediaState>) {
        let active = m.is_some();
        self.bar.set_media_active(active);
        self.drawer.set_has_media(active);
        if let Some(m) = &m {
            let (b, d) = (&self.bar, &self.drawer);
            b.set_media_title(m.title.as_str().into());
            b.set_media_artist(m.artist.as_str().into());
            b.set_media_playing(m.playing);
            d.set_media_title(m.title.as_str().into());
            d.set_media_artist(m.artist.as_str().into());
            d.set_media_album(m.album.as_str().into());
            d.set_media_source(m.source.as_str().into());
            d.set_media_playing(m.playing);
            d.set_media_progress(if m.duration > 0.0 { (m.position / m.duration) as f32 } else { 0.0 });
            d.set_media_pos_label(fmt_time(m.position).into());
            d.set_media_dur_label(fmt_time(m.duration).into());

            // Only rebuild the image when the art actually changed.
            let id = m.art.as_ref().map_or(0, |a| Arc::as_ptr(a) as usize);
            if id != self.art_id {
                self.art_id = id;
                let img = m.art.as_ref().map(|a| {
                    Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&a.rgba, a.width, a.height))
                });
                let has = img.is_some();
                let img = img.unwrap_or_default();
                b.set_media_art(img.clone());
                b.set_media_has_art(has);
                d.set_media_art(img);
                d.set_media_has_art(has);
            }
        } else {
            self.drawer.set_media_playing(false);
            self.bar.set_media_playing(false);
        }
        self.media = m;
        self.update_visualizer();
    }

    fn apply_spectrum(&self, f: &SpectrumFrame) {
        // Mirror (bass in the middle) for the dashboard, a 5-bar digest for the bar.
        let mut mirrored: Vec<f32> = f.bands.iter().rev().copied().collect();
        mirrored.extend_from_slice(&f.bands);
        if self.spectrum.row_count() == mirrored.len() {
            for (i, v) in mirrored.into_iter().enumerate() {
                self.spectrum.set_row_data(i, v);
            }
        } else {
            self.spectrum.set_vec(mirrored);
        }
        for (slot, &band) in BAR_METER_BANDS.iter().enumerate() {
            let v = f.bands.get(band.min(f.bands.len().saturating_sub(1))).copied().unwrap_or(0.0);
            self.meter.set_row_data(slot, v);
        }
        self.drawer.set_level(f.level);
    }

    /// Capture audio only when something on screen is showing it.
    fn update_visualizer(&mut self) {
        let v = &self.cfg.visualizer;
        let playing = self.media.as_ref().is_some_and(|m| m.playing);
        let bar_needs = self.cfg.bar.enabled && self.cfg.bar.show_media && v.bar_meter && playing;
        let drawer_needs = self.drawer_open && self.drawer.get_tab() == TAB_MEDIA;
        self.services.set_visualizer_active(v.enabled && (bar_needs || drawer_needs));
    }

    fn switch_desktop(&mut self, to: usize) {
        // Optimistic: animate the pill immediately, the poller confirms shortly after.
        self.bar.set_desktop_current(to as i32);
        self.services.switch_desktop(to);
    }

    // ---- windows ---------------------------------------------------------------------

    fn apply_bar_config(&mut self) {
        let b = &self.cfg.bar;
        self.bar.set_show_desktops(b.show_desktops);
        self.bar.set_show_media(b.show_media);
        self.bar.set_show_tray(b.tray);
        self.bar.set_show_meter(self.cfg.visualizer.enabled && self.cfg.visualizer.bar_meter);
        SHOW_SECONDS.with(|s| s.set(b.show_seconds));
        if !b.enabled {
            self.reserve_bar();
            let _ = self.bar.hide();
            return;
        }
        // Positioned against the full monitor: the work area shrinks once we reserve space.
        self.place_bar();
        if self.bar_win_hidden || self.bar.get_away() {
            if self.bar_styled {
                self.reserve_bar();
            }
            return;
        }
        if let Err(e) = self.bar.show() {
            log::error!("show bar: {e}");
            return;
        }
        if self.bar_styled {
            self.reserve_bar();
        } else {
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
            m.full.y + self.bar_margin_px(s) + margin + (self.cfg.bar.height as f32 * s).round() as i32
        } else {
            m.full.y + margin
        };
        self.drawer.window().set_size(PhysicalSize::new(w.max(300) as u32, h.max(300) as u32));
        self.drawer.window().set_position(PhysicalPosition::new(m.full.x + (m.full.w - w) / 2, top));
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
        let b = &self.cfg.bar;
        // Islands need see-through gaps and auto-hide slides the panel inside the window,
        // so neither can use a system backdrop (it fills the whole window rect).
        let backdrop = if b.style == BarStyle::Islands || b.auto_hide { Backdrop::None } else { self.cfg.appearance.backdrop };
        let style = win::OverlayStyle {
            round_corners: b.style == BarStyle::Floating,
            ..self.overlay_style(backdrop, b.click_through, true)
        };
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
        // No system backdrop or DWM rounding: the panel morphs inside the window, and DWM
        // effects would apply to the whole window rect.
        let style = win::OverlayStyle { round_corners: false, ..self.overlay_style(Backdrop::None, false, false) };
        if let Err(e) = win::apply_overlay_style(&handle, &style) {
            log::warn!("drawer styling failed: {e:#}");
        }
        true
    }

    fn style_dock(&self) -> bool {
        let handle = self.dock.window().window_handle();
        if win::hwnd_of(&handle).is_err() {
            return false;
        }
        // No-activate: clicking the dock must not steal focus from the app it acts on.
        let style = win::OverlayStyle { round_corners: false, ..self.overlay_style(Backdrop::None, false, true) };
        if let Err(e) = win::apply_overlay_style(&handle, &style) {
            log::warn!("dock styling failed: {e:#}");
        }
        true
    }

    fn restyle_windows(&self) {
        if self.bar_styled && self.cfg.bar.enabled {
            self.style_bar();
        }
        if self.dock_styled && self.cfg.dock.enabled {
            self.style_dock();
        }
        if self.drawer_styled {
            self.style_drawer();
        }
    }

    // ---- dashboard -------------------------------------------------------------------

    /// Opens on `tab`; if already open on that tab, closes; if open elsewhere, switches.
    fn toggle_drawer_at(&mut self, tab: i32) {
        if !self.drawer_open {
            self.open_drawer(tab);
        } else if self.drawer.get_tab() == tab {
            self.close_drawer();
        } else {
            self.set_tab(tab);
        }
    }

    fn set_tab(&mut self, tab: i32) {
        self.drawer.set_tab(tab.clamp(0, 3));
        if tab == 3 {
            self.refresh_modes();
        }
        self.drawer.invoke_focus_page();
        self.update_visualizer();
    }

    fn open_drawer(&mut self, tab: i32) {
        self.refresh_app_index();
        self.close_timer.stop();
        self.drawer_open = true;
        self.drawer_was_foreground = false;
        self.drawer.set_query(SharedString::new());
        self.drawer.set_tab(tab);
        self.filter("");
        self.place_drawer();
        if let Err(e) = self.drawer.show() {
            log::error!("show drawer: {e}");
            return;
        }
        style_when_ready(Surface::Drawer, 0);
        self.drawer.invoke_focus_page();
        self.drawer.set_open(true);
        self.bar.set_drawer_open(true);
        self.update_visualizer();

        // Close when the user clicks away (once we've actually had focus).
        self.focus_timer.start(TimerMode::Repeated, Duration::from_millis(200), || {
            with_app(|a| {
                if !a.drawer_open {
                    return;
                }
                let fg = win::is_foreground(&a.drawer.window().window_handle());
                if fg {
                    a.drawer_was_foreground = true;
                } else if a.drawer_was_foreground {
                    a.close_drawer();
                }
            })
        });
    }

    fn close_drawer(&mut self) {
        if !self.drawer_open {
            return;
        }
        self.drawer_open = false;
        self.focus_timer.stop();
        self.drawer.set_open(false);
        self.bar.set_drawer_open(false);
        self.update_visualizer();
        // Hide only after the collapse animation has played.
        let drawer = self.drawer.as_weak();
        self.close_timer.start(TimerMode::SingleShot, Duration::from_millis(300), move || {
            if let Some(d) = drawer.upgrade() {
                if !d.get_open() {
                    let _ = d.hide();
                }
            }
        });
    }

    /// Re-reads the Start index on a background thread (at most every 30 s).
    fn refresh_app_index(&mut self) {
        if self.app_index_busy || self.app_index_at.is_some_and(|t| t.elapsed() < Duration::from_secs(30)) {
            return;
        }
        self.app_index_busy = true;
        std::thread::spawn(|| {
            let started = Instant::now();
            let index = dynamio_win::shell::start_menu_entries();
            log::info!("indexed {} apps in {:?}", index.len(), started.elapsed());
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|a| {
                    a.app_index = index;
                    a.app_index_at = Some(Instant::now());
                    a.app_index_busy = false;
                    a.entries = launcher::build_entries(&a.cfg, &a.app_index);
                    if a.drawer_open {
                        let q = a.drawer.get_query();
                        let keep = a.selected;
                        a.filter(&q);
                        a.selected = keep.min(a.model.row_count().saturating_sub(1));
                        a.drawer.set_selected(a.selected as i32);
                    }
                })
            });
        });
    }

    fn filter(&mut self, query: &str) {
        let max = self.cfg.launcher.max_results.max(1);
        self.visible = dynamio_core::launcher::rank(self.entries.iter().map(|e| e.name.as_str()), query, max);
        let mut rows: Vec<AppEntry> = self
            .visible
            .iter()
            .map(|&i| {
                let e = &self.entries[i];
                AppEntry { name: e.name.as_str().into(), subtitle: e.subtitle.as_str().into(), glyph: e.glyph.as_str().into() }
            })
            .collect();
        // Like Win+R: whatever was typed can always be run as a command, path or website.
        self.run_query = query.trim().to_string();
        if !self.run_query.is_empty() {
            self.visible.push(RUN_ROW);
            rows.push(AppEntry {
                name: format!("Run \u{201C}{}\u{201D}", self.run_query).into(),
                subtitle: "Command, file, folder or website".into(),
                glyph: "\u{E756}".into(),
            });
        }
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
        if self.visible.get(visible_index) == Some(&RUN_ROW) {
            let (file, args) = shell::split_command(&self.run_query);
            log::info!("run: {file} {args:?}");
            self.close_drawer();
            shell::launch(file, args);
            return;
        }
        let Some(entry) = self.visible.get(visible_index).and_then(|&i| self.entries.get(i)) else { return };
        let action = entry.action.clone();
        let name = entry.name.clone();
        if matches!(action, Action::Builtin(Builtin::SignOut)) && !self.confirm_sign_out() {
            return; // asked once: the dashboard stays open for the second press
        }
        log::info!("launch: {name}");
        self.close_drawer();
        match action {
            Action::Shell { target, args } => shell::launch(target, args),
            Action::Builtin(b) => self.run_builtin(b),
        }
    }

    /// Signing out closes every app, so it takes two presses: the first arms it (the tile
    /// turns red and the dashboard says what will happen), a second within 4 s confirms.
    fn confirm_sign_out(&mut self) -> bool {
        const WINDOW: Duration = Duration::from_secs(4);
        if self.sign_out_armed.is_some_and(|t| t.elapsed() < WINDOW) {
            self.sign_out_armed = None;
            self.drawer.set_sign_out_armed(false);
            return true;
        }
        self.sign_out_armed = Some(Instant::now());
        self.drawer.set_sign_out_armed(true);
        self.drawer.set_status("Sign out? Open apps will close. Choose Sign out again to confirm.".into());
        Timer::single_shot(WINDOW, || {
            with_app(|a| {
                if a.sign_out_armed.is_some_and(|t| t.elapsed() >= WINDOW) {
                    a.sign_out_armed = None;
                    a.drawer.set_sign_out_armed(false);
                    a.drawer.set_status(SharedString::new());
                }
            })
        });
        false
    }

    fn run_builtin(&mut self, b: Builtin) {
        match b {
            Builtin::ReloadConfig => self.services.reload_config(),
            Builtin::OpenConfig => shell::launch(self.cfg_path.to_string_lossy(), None),
            Builtin::RefreshPalette => self.services.refresh_palette(),
            Builtin::Lock => shell::lock_workstation(),
            Builtin::SignOut => {
                log::info!("signing out");
                shell::sign_out();
                // Hand the taskbar and screen space back while Windows closes everything.
                self.quit();
            }
            Builtin::Settings => shell::launch("ms-settings:", None),
            Builtin::Wallpapers => {
                // Opened after the dashboard's close animation has started.
                Timer::single_shot(Duration::from_millis(120), || with_app(|a| a.open_wallpapers()));
            }
            Builtin::Quit => self.quit(),
        }
    }
}

thread_local! {
    static SHOW_SECONDS: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

fn with_seconds() -> bool {
    SHOW_SECONDS.with(|s| s.get())
}

fn fmt_time(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

fn color(x: Rgb) -> Color {
    Color::from_rgb_u8(x.r, x.g, x.b)
}

/// Windows nudges topmost windows into the work area when it shrinks, which would push
/// the bar and dock into the very space they just reserved. Put them back afterwards.
fn reposition_soon() {
    for ms in [50, 400] {
        Timer::single_shot(Duration::from_millis(ms), || {
            with_app(|a| {
                if a.cfg.bar.enabled {
                    a.place_bar();
                }
                a.place_dock();
            })
        });
    }
}

/// `visible` index meaning "run what was typed".
const RUN_ROW: usize = usize::MAX;

/// What a dock menu row does.
#[derive(Clone, Debug)]
enum MenuAction {
    Pin { name: String, exe: String },
    Unpin(usize),
    Launch(String),
    Close(String),
}

/// A wallpaper's rendered card images, kept while Dynamio runs so reopening is instant.
struct WallEntry {
    wide: Image,
    narrow: Image,
    mood: u8,
    info: String,
}

fn same_path(a: &std::path::Path, b: &std::path::Path) -> bool {
    a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())
}

fn to_image(a: &ArtImage) -> Image {
    Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&a.rgba, a.width, a.height))
}

enum Wipe {
    Idle,
    /// Waiting for the picture to be decoded.
    Loading(PathBuf),
    Running { pic: Arc<wipe::Picture>, start: Instant },
    /// Fully covered; waiting for Windows to show the new wallpaper underneath.
    Holding,
}

#[derive(Clone, Copy, Debug)]
enum Surface {
    Bar,
    Drawer,
    Dock,
    Walls,
    Menu,
    Transition,
    Keys,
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
                Surface::Dock if a.dock_styled => return,
                Surface::Dock => a.style_dock(),
                Surface::Walls if a.wall_styled => {
                    win::focus(&a.walls.window().window_handle());
                    return;
                }
                Surface::Walls => a.style_walls(),
                Surface::Menu if a.menu_styled => {
                    win::focus(&a.menu.window().window_handle());
                    return;
                }
                Surface::Menu => a.style_menu(),
                Surface::Transition if a.transition_styled => {
                    win::place_above_desktop(&a.transition.window().window_handle());
                    return;
                }
                Surface::Transition => a.style_transition(),
                Surface::Keys if a.keys_styled => {
                    win::focus(&a.keys.window().window_handle());
                    return;
                }
                Surface::Keys => a.style_keys(),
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
                    a.reserve_bar();
                }
                Surface::Transition => a.transition_styled = true,
                Surface::Menu => {
                    a.menu_styled = true;
                    win::focus(&a.menu.window().window_handle());
                }
                Surface::Keys => {
                    a.keys_styled = true;
                    win::focus(&a.keys.window().window_handle());
                }
                Surface::Walls => {
                    a.wall_styled = true;
                    win::focus(&a.walls.window().window_handle());
                }
                Surface::Dock => {
                    a.dock_styled = true;
                    let _ = a.dock.hide();
                    let _ = a.dock.show();
                    a.reserve_dock();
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

/// The shortcut sheet's two columns, built from the live config so rebound keys show as set.
fn keybind_rows(cfg: &Config) -> (Vec<KeyRow>, Vec<KeyRow>) {
    fn cap(part: &str) -> String {
        match part.trim().to_ascii_uppercase().as_str() {
            "LEFT" => "←".into(),
            "RIGHT" => "→".into(),
            "UP" => "↑".into(),
            "DOWN" => "↓".into(),
            "CTRL" | "CONTROL" => "Ctrl".into(),
            "WIN" | "SUPER" | "META" => "Win".into(),
            "SHIFT" => "Shift".into(),
            "ALT" => "Alt".into(),
            "SPACE" => "Space".into(),
            "ENTER" | "RETURN" => "Enter".into(),
            "ESC" | "ESCAPE" => "Esc".into(),
            "TAB" => "Tab".into(),
            "BACKQUOTE" | "GRAVE" => "`".into(),
            "SLASH" => "/".into(),
            _ => part.trim().to_string(),
        }
    }
    fn caps(spec: &str) -> Vec<String> {
        // "Win+/" and "Ctrl++" style: split on '+' but keep a trailing '+' key
        let mut v: Vec<String> = spec.split('+').filter(|p| !p.trim().is_empty()).map(cap).collect();
        if spec.trim_end().ends_with("++") {
            v.push("+".into());
        }
        v
    }
    fn row(label: &str, keys: Vec<String>) -> KeyRow {
        KeyRow {
            header: false,
            label: label.into(),
            keys: ModelRc::new(VecModel::from(keys.into_iter().map(SharedString::from).collect::<Vec<_>>())),
        }
    }
    fn head(label: &str) -> KeyRow {
        KeyRow { header: true, label: label.to_uppercase().into(), keys: ModelRc::default() }
    }
    fn bind(out: &mut Vec<KeyRow>, label: &str, spec: &str) {
        if !spec.trim().is_empty() {
            out.push(row(label, caps(spec)));
        }
    }
    // Four arrow shortcuts that share their modifiers become one row: "Win + Shift + ←→↑↓".
    fn arrows(out: &mut Vec<KeyRow>, label: &str, specs: [&str; 4]) {
        let mods = |s: &str| s.rsplit_once('+').map(|(m, _)| m.trim().to_ascii_uppercase());
        let m0 = mods(specs[0]);
        if m0.is_some() && specs.iter().all(|s| mods(s) == m0) {
            let mut k = caps(specs[0]);
            k.pop();
            k.push("← ↑ ↓ →".into());
            out.push(row(label, k));
        } else {
            for (s, dir) in specs.iter().zip(["left", "right", "up", "down"]) {
                bind(out, &format!("{label} {dir}"), s);
            }
        }
    }

    let g = &cfg.general;
    let w = &cfg.windows;
    let mut left = vec![head("Dynamio")];
    if g.win_key_opens_launcher {
        left.push(row("Launcher (tap)", vec!["Win".into()]));
    }
    bind(&mut left, "Dashboard", &g.hotkey);
    bind(&mut left, "Wallpaper picker", &g.wallpaper_hotkey);
    bind(&mut left, "This list", &g.keybinds_hotkey);
    if w.desktop_keys {
        left.push(head("Desktops"));
        left.push(row("Go to desktop 1 to 9", vec!["Win".into(), "1…9".into()]));
    }
    left.push(head("In the dashboard"));
    left.push(row("Next / previous page", vec!["Ctrl".into(), "Tab".into()]));
    left.push(row("Play / pause (Media)", vec!["Space".into()]));
    left.push(row("Previous / next track", vec!["←".into(), "→".into()]));
    left.push(row("Close", vec!["Esc".into()]));

    let mut right = vec![head("Windows")];
    if w.tiling {
        arrows(&mut right, "Focus", [&w.focus_left, &w.focus_right, &w.focus_up, &w.focus_down]);
        arrows(&mut right, "Swap", [&w.swap_left, &w.swap_right, &w.swap_up, &w.swap_down]);
        arrows(&mut right, "Resize", [&w.grow_left, &w.grow_right, &w.grow_up, &w.grow_down]);
        bind(&mut right, "Float / tile", &w.toggle_float);
        bind(&mut right, "Side by side / stacked", &w.toggle_split);
        bind(&mut right, "Maximize over the tiles", &w.maximize);
    }
    bind(&mut right, if w.tiling { "Tiling off" } else { "Tiling on" }, &w.toggle_tiling);
    if w.win_drag {
        right.push(row("Move a window", vec!["Win".into(), "Drag".into()]));
    }
    (left, right)
}

fn set_theme(g: &Theme<'_>, t: &ThemeTokens, a: &Appearance) {
    g.set_dark(t.dark);
    g.set_surface(color(t.surface));
    g.set_surface_container(color(t.surface_container));
    g.set_surface_container_high(color(t.surface_container_high));
    g.set_on_surface(color(t.on_surface));
    g.set_on_surface_variant(color(t.on_surface_variant));
    g.set_primary(color(t.primary));
    g.set_on_primary(color(t.on_primary));
    g.set_primary_container(color(t.primary_container));
    g.set_on_primary_container(color(t.on_primary_container));
    g.set_secondary(color(t.secondary));
    g.set_secondary_container(color(t.secondary_container));
    g.set_tertiary(color(t.tertiary));
    g.set_outline(color(t.outline));
    g.set_outline_variant(color(t.outline_variant));
    g.set_error(color(t.error));
    g.set_surface_opacity(a.surface_opacity.clamp(0.0, 1.0));
    g.set_radius(a.radius.max(0.0));
    g.set_font(a.font.as_str().into());
    g.set_icon_font(a.icon_font.as_str().into());
}

/// Brings `model` (rows for `old` keys) to `new` by removing and inserting rows, so rows
/// that stay keep their animation state. False if the surviving keys changed order.
fn splice_rows(model: &VecModel<DockEntry>, old: &[String], new: &[String], rows: &[DockEntry]) -> bool {
    let kept_old: Vec<&String> = old.iter().filter(|k| new.contains(k)).collect();
    let kept_new: Vec<&String> = new.iter().filter(|k| old.contains(k)).collect();
    if kept_old != kept_new || model.row_count() != old.len() {
        return false;
    }
    for i in (0..old.len()).rev() {
        if !new.contains(&old[i]) {
            model.remove(i);
        }
    }
    for (i, k) in new.iter().enumerate() {
        if !old.contains(k) {
            model.insert(i, rows[i].clone());
        } else if model.row_data(i).as_ref() != Some(&rows[i]) {
            model.set_row_data(i, rows[i].clone());
        }
    }
    true
}
