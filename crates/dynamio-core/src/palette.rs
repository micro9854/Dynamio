//! Dominant-colour extraction: k-means clustering in Oklab, then a scoring pass that
//! favours colourful, reasonably common clusters (the "accent" of an image).

use crate::color::{Oklab, Rgb};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swatch {
    pub color: Rgb,
    /// Fraction of sampled pixels in this cluster, 0..1.
    pub share: f32,
    /// Suitability as a theme seed; higher is better.
    pub score: f32,
}

/// Clusters `pixels` into at most `k` swatches, sorted by descending score.
/// Callers should downsample first (~128x128 is plenty).
pub fn extract(pixels: impl IntoIterator<Item = [u8; 3]>, k: usize) -> Vec<Swatch> {
    let points: Vec<Oklab> = pixels.into_iter().map(|[r, g, b]| Rgb::new(r, g, b).to_oklab()).collect();
    if points.is_empty() || k == 0 {
        return Vec::new();
    }
    let mut centroids = init_farthest(&points, k);
    let mut assign = vec![0usize; points.len()];

    for _ in 0..10 {
        let mut changed = false;
        for (p, a) in points.iter().zip(assign.iter_mut()) {
            let best = nearest(&centroids, *p);
            if best != *a {
                *a = best;
                changed = true;
            }
        }
        let mut sums = vec![(0.0f32, 0.0f32, 0.0f32, 0usize); centroids.len()];
        for (p, &a) in points.iter().zip(&assign) {
            let s = &mut sums[a];
            s.0 += p.l;
            s.1 += p.a;
            s.2 += p.b;
            s.3 += 1;
        }
        for (c, s) in centroids.iter_mut().zip(&sums) {
            if s.3 > 0 {
                let n = s.3 as f32;
                *c = Oklab { l: s.0 / n, a: s.1 / n, b: s.2 / n };
            }
        }
        if !changed {
            break;
        }
    }

    let mut counts = vec![0usize; centroids.len()];
    for &a in &assign {
        counts[a] += 1;
    }
    let total = points.len() as f32;
    let mut swatches: Vec<Swatch> = centroids
        .iter()
        .zip(&counts)
        .filter(|(_, n)| **n > 0)
        .map(|(c, &n)| {
            let share = n as f32 / total;
            let lch = c.to_oklch();
            // Very dark / very bright clusters make poor accents.
            let light_penalty = if (0.25..=0.9).contains(&lch.l) { 1.0 } else { 0.35 };
            let score = share.sqrt() * (lch.c * 10.0 + 0.1) * light_penalty;
            Swatch { color: lch.to_rgb(), share, score }
        })
        .collect();
    swatches.sort_by(|a, b| b.score.total_cmp(&a.score));
    swatches
}

/// The best seed colour, ignoring clusters that cover < 1% of the image.
pub fn pick_seed(swatches: &[Swatch]) -> Option<Rgb> {
    swatches.iter().find(|s| s.share >= 0.01).or(swatches.first()).map(|s| s.color)
}

/// Colour families used to filter wallpapers, in display order.
pub const MOODS: [&str; 9] = ["Mono", "Red", "Orange", "Yellow", "Green", "Cyan", "Blue", "Purple", "Pink"];

/// Which colour family (index into [`MOODS`]) a wallpaper's seed colour belongs to.
pub fn mood_of(seed: Rgb) -> u8 {
    let c = seed.to_oklch();
    if c.c < 0.035 {
        return 0;
    }
    match c.h {
        // OKLCH hues: pure red sits near 29°, orange ~55°, yellow ~100°, green ~140°,
        // cyan ~195°, blue ~260°, purple ~305°, pink ~350°.
        h if !(42.0..345.0).contains(&h) => {
            if (345.0..360.0).contains(&h) && c.l > 0.6 { 8 } else { 1 } // light reds read as pink
        }
        h if h < 75.0 => 2,  // orange
        h if h < 120.0 => 3, // yellow
        h if h < 170.0 => 4, // green
        h if h < 230.0 => 5, // cyan
        h if h < 285.0 => 6, // blue
        h if h < 330.0 => 7, // purple
        _ => 8,              // pink
    }
}

#[cfg(test)]
mod mood_tests {
    use super::*;

    #[test]
    fn moods_match_obvious_colours() {
        let m = |hex: &str| MOODS[mood_of(Rgb::from_hex(hex).unwrap()) as usize];
        assert_eq!(m("#808080"), "Mono");
        assert_eq!(m("#e02020"), "Red");
        assert_eq!(m("#f08020"), "Orange");
        assert_eq!(m("#e8d020"), "Yellow");
        assert_eq!(m("#30b040"), "Green");
        assert_eq!(m("#20c0d0"), "Cyan");
        assert_eq!(m("#2050e0"), "Blue");
        assert_eq!(m("#8030d0"), "Purple");
        assert_eq!(m("#e040a0"), "Pink");
    }
}

fn nearest(centroids: &[Oklab], p: Oklab) -> usize {
    let mut best = (0, f32::MAX);
    for (i, c) in centroids.iter().enumerate() {
        let d = c.dist2(p);
        if d < best.1 {
            best = (i, d);
        }
    }
    best.0
}

/// Deterministic farthest-point initialisation (no RNG => stable themes across runs).
fn init_farthest(points: &[Oklab], k: usize) -> Vec<Oklab> {
    let n = points.len() as f32;
    let mean = points.iter().fold(Oklab::default(), |acc, p| Oklab { l: acc.l + p.l / n, a: acc.a + p.a / n, b: acc.b + p.b / n });
    let mut centroids = vec![mean];
    let mut min_d: Vec<f32> = points.iter().map(|p| p.dist2(mean)).collect();
    while centroids.len() < k {
        let (idx, &d) = min_d.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap();
        if d <= 1e-6 {
            break; // fewer distinct colours than k
        }
        let c = points[idx];
        centroids.push(c);
        for (m, p) in min_d.iter_mut().zip(points) {
            *m = m.min(p.dist2(c));
        }
    }
    centroids
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_colourful_minority_over_grey_majority() {
        // 70% grey, 30% saturated orange -> orange should be the seed.
        let mut px = vec![[120u8, 120, 120]; 700];
        px.extend(std::iter::repeat_n([230u8, 120, 20], 300));
        let sw = extract(px, 6);
        let seed = pick_seed(&sw).unwrap();
        assert!(seed.r > 180 && seed.b < 80, "seed was {seed:?}");
    }

    #[test]
    fn handles_flat_and_empty_images() {
        assert!(extract(Vec::<[u8; 3]>::new(), 8).is_empty());
        let sw = extract(vec![[10u8, 20, 30]; 50], 8);
        assert_eq!(sw.len(), 1);
        assert!((sw[0].share - 1.0).abs() < 1e-6);
    }
}
