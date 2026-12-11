//! Dock model: pinned apps + running windows grouped per executable, focus state,
//! fullscreen detection, and keeping the Windows taskbar hidden.

use dynamio_core::config::{AppSpec, TaskbarMode};
use dynamio_core::{ArtImage, DockItem, ServiceEvent, Sink};
use dynamio_win::{apps, icons, shell, taskbar};
use std::collections::HashMap;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Duration;

pub enum Cmd {
    /// Activate / minimize / launch the item with this key.
    Click(String),
    /// Always launch a new instance.
    Launch(String),
    /// Ask every window of the item to close.
    Close(String),
    /// Put a running (unpinned) app at this position among the running apps.
    MoveRunning(String, usize),
    Reconfigure(Settings),
    Shutdown,
}

#[derive(Clone, PartialEq)]
pub struct Settings {
    pub pinned: Vec<AppSpec>,
    pub icon_px: u32,
    pub taskbar: TaskbarMode,
}

struct Group {
    key: String,
    name: String,
    exe: String,
    command: Option<(String, Option<String>)>,
    pin_index: Option<usize>,
    windows: Vec<isize>,
}

pub fn spawn(settings: Settings, sink: Sink) -> Sender<Cmd> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("dynamio-dock".into())
        .spawn(move || {
            dynamio_win::com_init_sta();
            let me = std::process::id();
            let mut settings = settings;
            let mut icon_cache: HashMap<String, Option<Arc<ArtImage>>> = HashMap::new();
            let mut order: Vec<String> = Vec::new();
            let mut last_items: Option<Vec<DockItem>> = None;
            let mut last_fullscreen = false;
            let mut groups: Vec<Group> = Vec::new();
            let mut cycle: HashMap<String, usize> = HashMap::new();
            let mut wait = Duration::ZERO;

            loop {
                match rx.recv_timeout(wait) {
                    Ok(Cmd::Click(key)) => {
                        // If focus is somewhere outside the dock's apps (an overlay, the
                        // desktop), treat the top-most app window as the focused one.
                        let fg = apps::foreground();
                        let fg = if groups.iter().any(|g| g.windows.contains(&fg)) {
                            fg
                        } else {
                            apps::app_windows(me).first().map_or(fg, |w| w.hwnd)
                        };
                        if let Some(g) = groups.iter().find(|g| g.key == key) {
                            click(g, fg, &mut cycle);
                        }
                        std::thread::sleep(Duration::from_millis(60));
                    }
                    Ok(Cmd::Launch(key)) => {
                        if let Some(g) = groups.iter().find(|g| g.key == key) {
                            launch(g);
                        }
                    }
                    Ok(Cmd::MoveRunning(key, to)) => {
                        if let Some(pos) = order.iter().position(|k| *k == key) {
                            let k = order.remove(pos);
                            // `order` can hold keys of apps that are now pinned: count only running ones.
                            let running: Vec<usize> = (0..order.len())
                                .filter(|&i| groups.iter().any(|g| g.key == order[i] && g.pin_index.is_none()))
                                .collect();
                            let at = running.get(to).copied().unwrap_or(order.len());
                            order.insert(at, k);
                            last_items = None; // re-send even if nothing else changed
                        }
                    }
                    Ok(Cmd::Close(key)) => {
                        if let Some(g) = groups.iter().find(|g| g.key == key) {
                            g.windows.iter().for_each(|&h| apps::close(h));
                        }
                    }
                    Ok(Cmd::Reconfigure(s)) => {
                        if s.icon_px != settings.icon_px {
                            icon_cache.clear();
                            last_items = None;
                        }
                        if s.taskbar != settings.taskbar {
                            taskbar::apply(s.taskbar);
                        }
                        settings = s;
                    }
                    Ok(Cmd::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => {}
                }
                wait = Duration::from_millis(350);

                if settings.taskbar == TaskbarMode::Hidden {
                    taskbar::keep_hidden();
                }
                let fs = apps::foreground_is_fullscreen(me);
                if fs != last_fullscreen {
                    last_fullscreen = fs;
                    sink(ServiceEvent::Fullscreen(fs));
                }

                groups = build_groups(&settings.pinned, &apps::app_windows(me), &mut order);
                let fg = apps::foreground();
                let items: Vec<DockItem> = groups
                    .iter()
                    .map(|g| {
                        let icon = icon_cache
                            .entry(g.key.clone())
                            .or_insert_with(|| icons::icon_for_path(&g.exe, settings.icon_px * 2).map(Arc::new))
                            .clone();
                        DockItem {
                            key: g.key.clone(),
                            name: g.name.clone(),
                            icon,
                            pinned: g.pin_index.is_some(),
                            pin_index: g.pin_index,
                            // Frame-hosted (UWP) windows share one host exe: not pinnable.
                            exe: if g.key.starts_with("hwnd:") { String::new() } else { g.exe.clone() },
                            windows: g.windows.len(),
                            focused: g.windows.contains(&fg),
                        }
                    })
                    .collect();
                if last_items.as_ref() != Some(&items) {
                    sink(ServiceEvent::Dock(items.clone()));
                    last_items = Some(items);
                }
            }
        })
        .expect("spawn dock thread");
    tx
}

fn build_groups(pinned: &[AppSpec], windows: &[apps::AppWindow], order: &mut Vec<String>) -> Vec<Group> {
    let mut groups: Vec<Group> = pinned
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let exe = resolve(&p.command);
            Group {
                key: norm(if exe.is_empty() { &p.command } else { &exe }),
                name: p.name.clone(),
                exe,
                command: Some((p.command.clone(), p.args.clone())),
                pin_index: Some(i),
                windows: Vec::new(),
            }
        })
        .collect();

    for w in windows {
        // UWP apps all live in ApplicationFrameHost; give each window its own icon slot.
        let frame_hosted = w.exe.to_ascii_lowercase().ends_with("applicationframehost.exe");
        let key = if frame_hosted { format!("hwnd:{}", w.hwnd) } else if w.exe.is_empty() { format!("pid:{}", w.pid) } else { norm(&w.exe) };
        if let Some(g) = groups.iter_mut().find(|g| g.key == key) {
            g.windows.push(w.hwnd);
            continue;
        }
        let name = if frame_hosted || w.exe.is_empty() { w.title.clone() } else { friendly(&w.exe) };
        groups.push(Group { key, name, exe: w.exe.clone(), command: None, pin_index: None, windows: vec![w.hwnd] });
    }

    // Keep running apps in first-seen order so icons don't jump around.
    for g in &groups {
        if g.pin_index.is_none() && !order.contains(&g.key) {
            order.push(g.key.clone());
        }
    }
    order.retain(|k| groups.iter().any(|g| &g.key == k));
    let pinned_count = pinned.len();
    groups[pinned_count..].sort_by_key(|g| order.iter().position(|k| k == &g.key).unwrap_or(usize::MAX));
    groups
}

fn click(g: &Group, fg: isize, cycle: &mut HashMap<String, usize>) {
    if g.windows.is_empty() {
        launch(g);
        return;
    }
    log::debug!("dock click {}: windows {:?}, focused {fg}", g.key, g.windows);
    if g.windows.contains(&fg) && !apps::is_minimized(fg) {
        if g.windows.len() == 1 {
            apps::minimize(fg);
        } else {
            // Several windows: cycle through them.
            let i = cycle.entry(g.key.clone()).or_insert(0);
            *i = (*i + 1) % g.windows.len();
            apps::activate(g.windows[*i]);
        }
    } else {
        apps::activate(g.windows[0]);
    }
}

fn launch(g: &Group) {
    match &g.command {
        Some((cmd, args)) => shell::launch(cmd.clone(), args.clone()),
        None if !g.exe.is_empty() => shell::launch(g.exe.clone(), None),
        None => {}
    }
}

fn norm(p: &str) -> String {
    p.to_ascii_lowercase().replace('/', "\\")
}

/// Bare exe names ("explorer.exe") -> full path via the search path; others unchanged.
fn resolve(command: &str) -> String {
    let c = command.trim();
    if c.contains('\\') || c.contains('/') {
        return c.to_string();
    }
    if !c.to_ascii_lowercase().ends_with(".exe") {
        return String::new(); // URIs like ms-settings: have no exe
    }
    let mut dirs: Vec<std::path::PathBuf> = std::env::var_os("SystemRoot").map(std::path::PathBuf::from).into_iter().collect();
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    dirs.into_iter().map(|d| d.join(c)).find(|p| p.is_file()).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
}

/// "C:\...\WindowsTerminal.exe" -> "WindowsTerminal", "firefox.exe" -> "Firefox".
fn friendly(exe: &str) -> String {
    let stem = std::path::Path::new(exe).file_stem().and_then(|s| s.to_str()).unwrap_or(exe);
    let mut c = stem.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}
