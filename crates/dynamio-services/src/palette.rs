//! Watches the wallpaper and Windows light/dark mode; regenerates theme tokens on change.

use anyhow::{Context, Result};
use dynamio_core::config::Config;
use dynamio_core::{palette, Rgb, ServiceEvent, Sink, ThemeMode, ThemeTokens};
use dynamio_win::{system_theme, wallpaper};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant, SystemTime};

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub source: String,
    pub mode: ThemeMode,
    pub poll: Duration,
    pub export_path: Option<PathBuf>,
}

impl Settings {
    pub fn from_config(cfg: &Config, export_path: Option<PathBuf>) -> Self {
        Self {
            source: cfg.palette.source.trim().to_string(),
            mode: cfg.appearance.mode,
            poll: Duration::from_millis(cfg.palette.poll_ms.max(250)),
            export_path,
        }
    }
}

pub enum Cmd {
    Reconfigure(Settings),
    Refresh,
    Shutdown,
}

/// Everything that, when changed, requires a new theme.
#[derive(PartialEq)]
struct Key {
    wallpaper: Option<(PathBuf, Option<SystemTime>, u64)>,
    dark: bool,
    accent: Option<Rgb>,
    settings: Settings,
}

pub fn spawn(mut settings: Settings, sink: Sink) -> Sender<Cmd> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("dynamio-palette".into())
        .spawn(move || {
            let mut last: Option<Key> = None;
            let mut last_wallpaper: Option<Option<PathBuf>> = None;
            let mut force = true;
            loop {
                let wp = wallpaper::current_wallpaper();
                let key = Key {
                    wallpaper: wp.as_ref().map(|p| stamp(p)),
                    dark: is_dark(settings.mode),
                    accent: system_theme::accent_color(),
                    settings: settings.clone(),
                };
                if force || last.as_ref() != Some(&key) {
                    force = false;
                    let t0 = Instant::now();
                    let tokens = build_theme(&settings, wp.as_deref(), key.dark, key.accent);
                    log::info!("theme regenerated (seed {}) in {:?}", tokens.seed.to_hex(), t0.elapsed());
                    if let Some(p) = &settings.export_path {
                        if let Err(e) = export(p, &tokens) {
                            log::warn!("scheme export failed: {e:#}");
                        }
                    }
                    sink(ServiceEvent::Theme(Box::new(tokens)));
                    if last_wallpaper.as_ref() != Some(&wp) {
                        sink(ServiceEvent::Wallpaper(wp.clone()));
                        last_wallpaper = Some(wp);
                    }
                    last = Some(key);
                }
                match rx.recv_timeout(settings.poll) {
                    Ok(Cmd::Reconfigure(s)) => settings = s,
                    Ok(Cmd::Refresh) => force = true,
                    Ok(Cmd::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => {}
                }
            }
        })
        .expect("spawn palette thread");
    tx
}

fn stamp(p: &Path) -> (PathBuf, Option<SystemTime>, u64) {
    let meta = std::fs::metadata(p).ok();
    (p.to_path_buf(), meta.as_ref().and_then(|m| m.modified().ok()), meta.map_or(0, |m| m.len()))
}

fn is_dark(mode: ThemeMode) -> bool {
    match mode {
        ThemeMode::Dark => true,
        ThemeMode::Light => false,
        ThemeMode::Auto => !system_theme::apps_use_light_theme().unwrap_or(false),
    }
}

fn build_theme(s: &Settings, wallpaper: Option<&Path>, dark: bool, accent: Option<Rgb>) -> ThemeTokens {
    let seed = match s.source.to_ascii_lowercase().as_str() {
        "wallpaper" => wallpaper
            .and_then(|p| seed_from_image(p).map_err(|e| log::warn!("wallpaper analysis failed: {e:#}")).ok())
            .or(accent),
        "accent" => accent,
        hex => Rgb::from_hex(hex).or_else(|| {
            log::warn!("palette.source {hex:?} is not wallpaper/accent/#rrggbb");
            accent
        }),
    };
    seed.map_or_else(|| ThemeTokens::fallback(dark), |c| ThemeTokens::from_seed(c, dark))
}

pub fn seed_from_image(path: &Path) -> Result<Rgb> {
    let img = image::ImageReader::open(path)
        .with_context(|| format!("open {}", path.display()))?
        .with_guessed_format()? // TranscodedWallpaper has no extension
        .decode()
        .with_context(|| format!("decode {}", path.display()))?;
    let small = img.thumbnail(128, 128).to_rgb8();
    let swatches = palette::extract(small.pixels().map(|p| p.0), 8);
    palette::pick_seed(&swatches).context("image has no pixels")
}

fn export(path: &Path, tokens: &ThemeTokens) -> Result<()> {
    let json = serde_json::to_string_pretty(tokens)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}
