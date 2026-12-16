//! Wallpaper picker backend: finds images, renders slanted card thumbnails in parallel,
//! and sets the wallpaper.

use dynamio_core::config::WallpapersConfig;
use dynamio_core::palette;
use dynamio_core::{ArtImage, ServiceEvent, Sink, WallThumb};
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};

/// Card geometry in physical pixels. The slant is the horizontal run of the "/" edges.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CardSize {
    pub wide: u32,
    pub narrow: u32,
    pub height: u32,
    pub slant: u32,
}

pub enum Cmd {
    /// Scan folders and render thumbnails for every file not in `have`.
    Scan { cfg: WallpapersConfig, card: CardSize, have: HashSet<PathBuf> },
    Apply(PathBuf),
    Shutdown,
}

const EXTS: [&str; 6] = ["jpg", "jpeg", "png", "bmp", "webp", "gif"];
const WORKERS: usize = 4;

pub fn spawn(sink: Sink) -> Sender<Cmd> {
    let (tx, rx) = mpsc::channel::<Cmd>();
    std::thread::Builder::new()
        .name("dynamio-wallpapers".into())
        .spawn(move || {
            // Bumped on every scan so workers drop stale jobs.
            let generation = Arc::new(AtomicU64::new(0));
            let queue: Arc<Mutex<VecDeque<(u64, PathBuf, CardSize)>>> = Arc::default();
            let (job_tx, job_rx) = mpsc::channel::<()>();
            let job_rx = Arc::new(Mutex::new(job_rx));
            for i in 0..WORKERS {
                let (queue, generation, sink, job_rx) = (queue.clone(), generation.clone(), sink.clone(), job_rx.clone());
                let _ = std::thread::Builder::new().name(format!("dynamio-thumb-{i}")).spawn(move || loop {
                    // Wait for a wake-up, then drain what we can.
                    if job_rx.lock().unwrap().recv().is_err() {
                        return;
                    }
                    loop {
                        let Some((job_gen, path, card)) = queue.lock().unwrap().pop_front() else { break };
                        if job_gen != generation.load(Ordering::Relaxed) {
                            continue;
                        }
                        match render(&path, card) {
                            Ok(t) => sink(ServiceEvent::WallpaperThumb(Box::new(t))),
                            Err(e) => {
                                log::warn!("can't read wallpaper {}: {e:#}", path.display());
                                sink(ServiceEvent::WallpaperBroken(path));
                            }
                        }
                    }
                });
            }

            while let Ok(cmd) = rx.recv() {
                match cmd {
                    Cmd::Scan { cfg, card, have } => {
                        let scan_gen = generation.fetch_add(1, Ordering::Relaxed) + 1;
                        let files = scan(&cfg);
                        sink(ServiceEvent::WallpaperList(files.clone()));
                        // Render the current wallpaper's neighbourhood first.
                        let current = dynamio_win::wallpaper::current_wallpaper();
                        let start = current.and_then(|c| files.iter().position(|f| same(f, &c))).unwrap_or(0);
                        let mut order: Vec<usize> = (0..files.len()).collect();
                        order.sort_by_key(|&i| (i as isize - start as isize).unsigned_abs());
                        let mut q = queue.lock().unwrap();
                        q.clear();
                        for i in order {
                            if !have.contains(&files[i]) {
                                q.push_back((scan_gen, files[i].clone(), card));
                            }
                        }
                        let n = q.len();
                        drop(q);
                        for _ in 0..n.min(WORKERS) {
                            let _ = job_tx.send(());
                        }
                    }
                    Cmd::Apply(path) => {
                        if let Err(e) = dynamio_win::wallpaper::set_wallpaper(&path) {
                            log::warn!("set wallpaper {}: {e}", path.display());
                        }
                    }
                    Cmd::Shutdown => break,
                }
            }
        })
        .expect("spawn wallpaper thread");
    tx
}

fn same(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())
}

fn expand_env(s: &str) -> String {
    let mut out = String::new();
    let mut parts = s.split('%');
    out.push_str(parts.next().unwrap_or(""));
    let mut in_var = true;
    for p in parts {
        if in_var {
            match std::env::var(p) {
                Ok(v) if !p.is_empty() => out.push_str(&v),
                _ => {
                    out.push('%');
                    out.push_str(p);
                    out.push('%');
                }
            }
        } else {
            out.push_str(p);
        }
        in_var = !in_var;
    }
    out
}

/// A folder to look in, and how much to trust that what's in it is meant as a wallpaper.
struct Source {
    dir: PathBuf,
    recursive: bool,
    /// Only take wallpaper-shaped images (big, landscape) - for folders that hold other things too.
    picky: bool,
}

/// Folders that are full of images nobody wants as a wallpaper.
const SKIP_DIRS: [&str; 4] = ["screenshots", "camera roll", "saved pictures", "screen recordings"];

fn default_sources(recursive: bool) -> Vec<Source> {
    let mut out = Vec::new();
    if let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        let pics = home.join("Pictures");
        out.push(Source { dir: pics.join("Wallpapers"), recursive, picky: false });
        out.push(Source { dir: pics, recursive, picky: true });
        // Downloaded wallpapers often stay in Downloads; only big landscape images count.
        out.push(Source { dir: home.join("Downloads"), recursive: false, picky: true });
    }
    if let Some(dir) = dynamio_win::wallpaper::current_wallpaper().and_then(|p| p.parent().map(Path::to_path_buf)) {
        // Skip Windows' own cache folder; this is often Downloads, so don't dig into it.
        if !dir.to_string_lossy().to_ascii_lowercase().contains(r"\microsoft\windows\themes") {
            out.push(Source { dir, recursive: false, picky: true });
        }
    }
    out
}

/// True for images that look like they were made to be a wallpaper.
fn wallpaper_shaped(path: &Path) -> bool {
    image::image_dimensions(path).is_ok_and(|(w, h)| w >= 1280 && h > 0 && (1.2..=4.0).contains(&(w as f32 / h as f32)))
}

/// All image files in the configured folders, de-duplicated and sorted by name.
pub fn scan(cfg: &WallpapersConfig) -> Vec<PathBuf> {
    let sources = if cfg.folders.is_empty() {
        default_sources(cfg.recursive)
    } else {
        // Folders the user named are taken at their word.
        cfg.folders
            .iter()
            .map(|f| Source { dir: PathBuf::from(expand_env(f)), recursive: cfg.recursive, picky: false })
            .collect()
    };
    let mut seen = HashSet::new();
    let mut files = Vec::new();
    let current = dynamio_win::wallpaper::current_wallpaper();
    for src in sources {
        walk(&src.dir, src.recursive, 0, &mut |p| {
            let is_current = current.as_deref().is_some_and(|c| same(c, &p));
            if (!src.picky || is_current || wallpaper_shaped(&p)) && seen.insert(p.to_string_lossy().to_ascii_lowercase()) {
                files.push(p);
            }
        });
    }
    files.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    let max = cfg.max.max(1);
    if files.len() > max {
        // Never cut the wallpaper in use: it's what the picker opens on.
        let keep = current.as_deref().and_then(|c| files.iter().position(|f| same(f, c))).filter(|&i| i >= max);
        if let Some(i) = keep {
            let cur = files.remove(i);
            files.truncate(max - 1);
            files.push(cur);
            files.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
        } else {
            files.truncate(max);
        }
    }
    files
}

fn walk(dir: &Path, recursive: bool, depth: u32, f: &mut impl FnMut(PathBuf)) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            let name = e.file_name().to_string_lossy().to_lowercase();
            if recursive && depth < 3 && !SKIP_DIRS.contains(&name.as_str()) && !name.starts_with('.') {
                walk(&p, recursive, depth + 1, f);
            }
        } else if p.extension().and_then(|x| x.to_str()).is_some_and(|x| EXTS.contains(&x.to_ascii_lowercase().as_str())) {
            // Skip tiny images (icons, thumbnails).
            if e.metadata().is_ok_and(|m| m.len() > 40_000) {
                f(p);
            }
        }
    }
}

fn render(path: &Path, card: CardSize) -> anyhow::Result<WallThumb> {
    let img = image::ImageReader::open(path)?.with_guessed_format()?.decode()?;
    let (width, height) = (img.width(), img.height());
    // Shrink once with the fast filter, then fill each card shape with a nicer one.
    let base = img.thumbnail(card.wide * 2, card.height * 2);
    drop(img);
    let wide = slanted(&base, card.wide, card.height, card.slant);
    let narrow = slanted(&base, card.narrow, card.height, card.slant);
    let small = base.thumbnail(64, 64).to_rgb8();
    let swatches = palette::extract(small.pixels().map(|p| p.0), 5);
    let mood = palette::pick_seed(&swatches).map(palette::mood_of).unwrap_or(0);
    Ok(WallThumb { path: path.to_path_buf(), wide, narrow, mood, width, height })
}

/// Fills a `w`×`h` parallelogram ("/" edges, `slant` px run) with the image, anti-aliased.
fn slanted(img: &image::DynamicImage, w: u32, h: u32, slant: u32) -> ArtImage {
    let mut rgba = img.resize_to_fill(w, h, image::imageops::FilterType::Triangle).to_rgba8();
    let (s, hf, wf) = (slant as f32, h as f32, w as f32);
    for (x, y, px) in rgba.enumerate_pixels_mut() {
        let (xc, yc) = (x as f32 + 0.5, y as f32 + 0.5);
        let left = s * (1.0 - yc / hf);
        let right = wf - s * yc / hf;
        let cover = (xc - left + 0.5).clamp(0.0, 1.0) * (right - xc + 0.5).clamp(0.0, 1.0);
        px.0[3] = (px.0[3] as f32 * cover) as u8;
    }
    ArtImage { width: w, height: h, rgba: rgba.into_raw() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_vars_expand() {
        // SAFETY: single-threaded test.
        unsafe { std::env::set_var("DYNAMIO_TEST_DIR", r"C:\X") };
        assert_eq!(expand_env(r"%DYNAMIO_TEST_DIR%\Walls"), r"C:\X\Walls");
        assert_eq!(expand_env(r"%NOPE_NOT_SET%\a"), r"%NOPE_NOT_SET%\a");
        assert_eq!(expand_env("plain"), "plain");
    }

    #[test]
    fn slant_masks_corners_only() {
        let img = image::DynamicImage::new_rgba8(10, 10);
        let mut img = img.to_rgba8();
        img.pixels_mut().for_each(|p| p.0 = [255, 0, 0, 255]);
        let a = slanted(&image::DynamicImage::ImageRgba8(img), 40, 20, 8);
        let alpha = |x: u32, y: u32| a.rgba[((y * 40 + x) * 4 + 3) as usize];
        assert_eq!(alpha(0, 0), 0, "top-left is cut away");
        assert_eq!(alpha(39, 19), 0, "bottom-right is cut away");
        assert_eq!(alpha(20, 10), 255, "centre is solid");
        assert_eq!(alpha(1, 19), 255, "bottom-left is kept");
    }
}
