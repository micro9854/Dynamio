//! Wallpaper wipe: the new wallpaper closes in from the top and bottom edges with
//! diamond teeth, leaving a row of shrinking diamonds of the old one in the middle.
//!
//! The overlay shows the new image scaled exactly like Windows' "Fill" (cover, centred),
//! so when the real wallpaper is switched underneath nothing moves. Most of the revealed
//! area is a plain clipped copy of that image; only the two toothed edge strips are drawn
//! here, every frame, with anti-aliasing and a glow.

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use std::path::{Path, PathBuf};

/// The new wallpaper, cover-fitted to the screen in physical pixels.
pub struct Picture {
    pub path: PathBuf,
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
    /// Glow colour: a bright, saturated colour from the picture.
    pub accent: [u8; 3],
}

impl Picture {
    pub fn load(path: &Path, w: u32, h: u32) -> anyhow::Result<Self> {
        let img = image::ImageReader::open(path)?.with_guessed_format()?.decode()?;
        let rgba = img.resize_to_fill(w, h, image::imageops::FilterType::Triangle).to_rgba8().into_raw();
        let accent = accent_of(&rgba, w, h);
        Ok(Self { path: path.to_path_buf(), w, h, rgba, accent })
    }

    pub fn image(&self) -> Image {
        Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&self.rgba, self.w, self.h))
    }
}

/// Mean of the most vivid sampled pixels, lifted so the glow reads on dark images.
fn accent_of(rgba: &[u8], w: u32, h: u32) -> [u8; 3] {
    let mut picks: Vec<(f32, [f32; 3])> = Vec::new();
    for gy in 0..36 {
        for gx in 0..64 {
            let x = (gx * w / 64) as usize;
            let y = (gy * h / 36) as usize;
            let i = (y * w as usize + x) * 4;
            let c = [rgba[i] as f32, rgba[i + 1] as f32, rgba[i + 2] as f32];
            let max = c[0].max(c[1]).max(c[2]);
            let min = c[0].min(c[1]).min(c[2]);
            let sat = if max > 0.0 { (max - min) / max } else { 0.0 };
            picks.push((sat * sat * max, c));
        }
    }
    picks.sort_by(|a, b| b.0.total_cmp(&a.0));
    let top = &picks[..picks.len() / 12];
    let mut m = [0f32; 3];
    for (_, c) in top {
        for k in 0..3 {
            m[k] += c[k] / top.len() as f32;
        }
    }
    let max = m[0].max(m[1]).max(m[2]).max(1.0);
    let lift = if max < 200.0 { 200.0 / max } else { 1.0 };
    if picks[0].0 < 8.0 {
        return [235, 235, 245]; // greyscale picture: white glow
    }
    m.map(|v| (v * lift).min(255.0) as u8)
}

/// Where the edges are at progress `e` (0..1, already eased).
#[derive(Clone, Copy, Debug)]
pub struct Geometry {
    /// Valley line of the top edge: rows above it are fully revealed.
    pub top: f32,
    /// Valley line of the bottom edge: rows from it down are fully revealed.
    pub bottom: f32,
    /// Tooth depth; the period is twice this, so the faces are at 45°.
    pub depth: f32,
    /// Sideways drift of the teeth, in periods.
    pub phase: f32,
    /// Glow strength 0..1.
    pub glow: f32,
    /// Extra rows above/below each strip for the glow.
    pub margin: f32,
}

impl Geometry {
    pub fn at(e: f32, h: u32) -> Self {
        let h = h as f32;
        let depth = (h * 0.055).round().max(8.0);
        let margin = (h / 1080.0 * 10.0).round().max(6.0);
        let mid = h / 2.0;
        // Fade the glow in quickly and out as the diamonds close.
        let glow = (e * 6.0).min(1.0) * (1.0 - smoothstep(0.82, 1.0, e));
        Self {
            top: -depth + (mid + depth) * e,
            bottom: h + depth - (mid + depth) * e,
            depth,
            phase: 0.3 * e,
            glow,
            margin,
        }
    }

    /// First row of the top strip and of the bottom strip, and the strip height.
    pub fn strips(&self) -> (i32, i32, u32) {
        let rows = (self.depth + 2.0 * self.margin).ceil() as u32;
        let top0 = (self.top - self.margin).floor() as i32;
        let bot0 = (self.bottom - self.depth - self.margin).floor() as i32;
        (top0, bot0, rows)
    }
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 0 at a valley, 1 at a tooth tip.
fn tooth(x: f32, period: f32, phase: f32) -> f32 {
    let u = x / period + phase;
    1.0 - (2.0 * (u - u.floor()) - 1.0).abs()
}

/// Draws one toothed strip starting at row `y0`. `top` picks which edge it is.
pub fn strip(p: &Picture, g: &Geometry, y0: i32, rows: u32, top: bool) -> Image {
    let w = p.w as usize;
    let period = 2.0 * g.depth;
    let scale = p.h as f32 / 1080.0;
    // Glow: a thin bright core and a soft halo, as smooth polynomial bumps (cheap, and
    // exactly zero beyond their radius so most pixels skip the maths).
    let core_r = 2.6 * scale.max(1.0);
    let halo_r = 20.0 * scale.max(1.0);
    let bump = |d: f32, r: f32| {
        let x = d / r;
        let y = (1.0 - x * x).max(0.0);
        y * y
    };
    let [ar, ag, ab] = p.accent.map(|v| v as f32);
    // Tooth boundary per column, computed once per strip.
    let bound: Vec<f32> = (0..w)
        .map(|x| {
            let t = tooth(x as f32 + 0.5, period, g.phase) * g.depth;
            if top { g.top + t } else { g.bottom - t }
        })
        .collect();

    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(p.w, rows);
    let out = buf.make_mut_bytes();
    for r in 0..rows as i32 {
        let y = y0 + r;
        let row_out = &mut out[r as usize * w * 4..(r as usize + 1) * w * 4];
        if y < 0 || y >= p.h as i32 {
            continue; // stays transparent
        }
        let src = &p.rgba[y as usize * w * 4..(y as usize + 1) * w * 4];
        let yc = y as f32 + 0.5;
        for x in 0..w {
            // Signed distance to the 45° edge, positive on the revealed side.
            let dv = if top { bound[x] - yc } else { yc - bound[x] };
            let d = dv * std::f32::consts::FRAC_1_SQRT_2;
            let i = x * 4;
            let far = g.glow <= 0.0 || d.abs() >= halo_r;
            if far {
                if d <= -0.5 {
                    continue; // not revealed yet: stays transparent
                }
                if d >= 0.5 {
                    row_out[i..i + 3].copy_from_slice(&src[i..i + 3]);
                    row_out[i + 3] = 255;
                    continue;
                }
            }
            let cov = (d + 0.5).clamp(0.0, 1.0);
            let glow = if far { 0.0 } else { ((bump(d, core_r) * 0.95 + bump(d, halo_r) * 0.45) * g.glow).min(1.0) };
            if cov <= 0.0 && glow < 0.004 {
                continue;
            }
            // Premultiplied: picture under the glow.
            let keep = 1.0 - glow;
            row_out[i] = (src[i] as f32 * cov * keep + ar * glow) as u8;
            row_out[i + 1] = (src[i + 1] as f32 * cov * keep + ag * glow) as u8;
            row_out[i + 2] = (src[i + 2] as f32 * cov * keep + ab * glow) as u8;
            row_out[i + 3] = ((cov * keep + glow) * 255.0).min(255.0) as u8;
        }
    }
    Image::from_rgba8_premultiplied(buf)
}

/// Ease-in-out with a soft start and a quick, settling finish.
pub fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pic(w: u32, h: u32) -> Picture {
        Picture { path: PathBuf::new(), w, h, rgba: vec![200; (w * h * 4) as usize], accent: [255, 0, 0] }
    }

    #[test]
    fn edges_start_offscreen_and_close() {
        let g0 = Geometry::at(0.0, 1080);
        assert!(g0.top + g0.depth <= 0.0 && g0.bottom - g0.depth >= 1080.0);
        let g1 = Geometry::at(1.0, 1080);
        assert_eq!(g1.top, 540.0);
        assert_eq!(g1.bottom, 540.0);
        assert_eq!(g1.glow, 0.0);
    }

    #[test]
    fn strip_reveals_above_the_teeth_only() {
        let p = pic(64, 100);
        let g = Geometry { top: 40.0, bottom: 200.0, depth: 10.0, phase: 0.0, glow: 0.0, margin: 4.0 };
        let (y0, _, rows) = g.strips();
        let img = strip(&p, &g, y0, rows, true);
        let buf = img.to_rgba8_premultiplied().unwrap();
        let a = |x: u32, y: i32| buf.as_slice()[((y - y0) as u32 * 64 + x) as usize].a;
        // x = 0 is a valley (edge at 40), x = 10 a tip (edge at 50).
        assert_eq!(a(0, 38), 255);
        assert_eq!(a(0, 42), 0);
        assert_eq!(a(10, 47), 255);
        assert_eq!(a(10, 52), 0);
    }
}
