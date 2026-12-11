//! Seed colour -> full light/dark token set, built on OKLCH tone ladders
//! (in the spirit of Material You's "tonal spot" scheme).

use crate::color::{contrast, Oklch, Rgb};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    /// Follow the Windows "app mode" setting.
    #[default]
    Auto,
    Dark,
    Light,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThemeTokens {
    pub dark: bool,
    pub seed: Rgb,
    pub surface: Rgb,
    pub surface_container: Rgb,
    pub surface_container_high: Rgb,
    pub on_surface: Rgb,
    pub on_surface_variant: Rgb,
    pub primary: Rgb,
    pub on_primary: Rgb,
    pub primary_container: Rgb,
    pub on_primary_container: Rgb,
    pub secondary: Rgb,
    pub secondary_container: Rgb,
    pub tertiary: Rgb,
    pub outline: Rgb,
    pub outline_variant: Rgb,
    pub error: Rgb,
}

/// Lightness values for each role, per mode.
struct Ladder {
    surface: f32,
    container: f32,
    container_high: f32,
    on_surface: f32,
    on_surface_variant: f32,
    primary: f32,
    on_primary: f32,
    primary_container: f32,
    on_primary_container: f32,
    secondary_container: f32,
    outline: f32,
    outline_variant: f32,
}

const DARK: Ladder = Ladder {
    surface: 0.17,
    container: 0.215,
    container_high: 0.26,
    on_surface: 0.93,
    on_surface_variant: 0.80,
    primary: 0.80,
    on_primary: 0.27,
    primary_container: 0.37,
    on_primary_container: 0.93,
    secondary_container: 0.33,
    outline: 0.62,
    outline_variant: 0.38,
};

const LIGHT: Ladder = Ladder {
    surface: 0.985,
    container: 0.955,
    container_high: 0.925,
    on_surface: 0.22,
    on_surface_variant: 0.40,
    primary: 0.50,
    on_primary: 0.99,
    primary_container: 0.90,
    on_primary_container: 0.25,
    secondary_container: 0.90,
    outline: 0.56,
    outline_variant: 0.83,
};

impl ThemeTokens {
    pub fn from_seed(seed: Rgb, dark: bool) -> Self {
        let s = seed.to_oklch();
        let h = s.h;
        // Greyscale seeds stay (almost) monochrome instead of inventing a hue.
        let pc = if s.c < 0.03 { s.c.max(0.015) } else { s.c.clamp(0.07, 0.16) };
        let sc = pc * 0.35;
        let tc = pc * 0.75;
        let nc = (pc * 0.12).min(0.014);
        let nvc = (pc * 0.25).min(0.03);
        let t = if dark { DARK } else { LIGHT };
        let tone = |c: f32, hue: f32, l: f32| Oklch::new(l, c, hue).to_rgb();

        let surface = tone(nc, h, t.surface);
        let primary_container = tone(pc, h, t.primary_container);
        let primary = ensure_contrast(Oklch::new(t.primary, pc, h), surface, 4.5);

        Self {
            dark,
            seed,
            surface,
            surface_container: tone(nc, h, t.container),
            surface_container_high: tone(nc, h, t.container_high),
            on_surface: ensure_contrast(Oklch::new(t.on_surface, nc, h), surface, 7.0),
            on_surface_variant: ensure_contrast(Oklch::new(t.on_surface_variant, nvc, h), surface, 4.5),
            primary,
            on_primary: ensure_contrast(Oklch::new(t.on_primary, pc * 0.6, h), primary, 4.5),
            primary_container,
            on_primary_container: ensure_contrast(Oklch::new(t.on_primary_container, pc * 0.6, h), primary_container, 4.5),
            secondary: ensure_contrast(Oklch::new(t.primary, sc, h), surface, 4.5),
            secondary_container: tone(sc, h, t.secondary_container),
            tertiary: ensure_contrast(Oklch::new(t.primary, tc, (h + 60.0) % 360.0), surface, 4.5),
            outline: tone(nvc, h, t.outline),
            outline_variant: tone(nvc, h, t.outline_variant),
            error: ensure_contrast(Oklch::new(t.primary, 0.17, 25.0), surface, 4.5),
        }
    }

    pub fn fallback(dark: bool) -> Self {
        Self::from_seed(Rgb::new(0x67, 0x50, 0xa4), dark)
    }
}

/// Moves `fg`'s lightness away from `bg` until the WCAG contrast reaches `min`.
fn ensure_contrast(mut fg: Oklch, bg: Rgb, min: f32) -> Rgb {
    let step = if bg.to_oklab().l < 0.5 { 0.02 } else { -0.02 };
    for _ in 0..50 {
        let c = fg.to_rgb();
        if contrast(c, bg) >= min {
            return c;
        }
        fg.l = (fg.l + step).clamp(0.0, 1.0);
    }
    fg.to_rgb()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_roles_are_readable() {
        for seed in ["#6750a4", "#ffcc00", "#00ff88", "#808080", "#101010", "#fafafa"] {
            for dark in [true, false] {
                let t = ThemeTokens::from_seed(Rgb::from_hex(seed).unwrap(), dark);
                assert!(contrast(t.on_surface, t.surface) >= 7.0, "{seed} dark={dark}");
                assert!(contrast(t.primary, t.surface) >= 4.5, "{seed} dark={dark}");
                assert!(contrast(t.on_primary, t.primary) >= 4.5, "{seed} dark={dark}");
                assert!(contrast(t.on_primary_container, t.primary_container) >= 4.5, "{seed} dark={dark}");
            }
        }
    }

    #[test]
    fn dark_surfaces_are_dark() {
        let t = ThemeTokens::fallback(true);
        assert!(t.surface.luminance() < 0.05);
        let t = ThemeTokens::fallback(false);
        assert!(t.surface.luminance() > 0.8);
    }

    #[test]
    fn primary_keeps_seed_hue() {
        let seed = Rgb::from_hex("#2a7de1").unwrap();
        let t = ThemeTokens::from_seed(seed, true);
        let dh = (t.primary.to_oklch().h - seed.to_oklch().h).abs();
        assert!(dh < 8.0 || dh > 352.0, "hue drift {dh}");
    }
}
