//! sRGB <-> Oklab/OKLCH conversions and WCAG contrast helpers.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// Parses `#rgb` or `#rrggbb` (leading `#` optional).
    pub fn from_hex(s: &str) -> Option<Self> {
        let s = s.trim().trim_start_matches('#');
        let v = |i: usize, n: usize| u8::from_str_radix(&s[i..i + n], 16).ok();
        match s.len() {
            6 => Some(Self::new(v(0, 2)?, v(2, 2)?, v(4, 2)?)),
            3 => Some(Self::new(v(0, 1)? * 17, v(1, 1)? * 17, v(2, 1)? * 17)),
            _ => None,
        }
    }

    pub fn to_hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    pub fn to_linear(self) -> [f32; 3] {
        [srgb_to_linear(self.r), srgb_to_linear(self.g), srgb_to_linear(self.b)]
    }

    /// WCAG relative luminance.
    pub fn luminance(self) -> f32 {
        let [r, g, b] = self.to_linear();
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    pub fn to_oklab(self) -> Oklab {
        Oklab::from_linear(self.to_linear())
    }

    pub fn to_oklch(self) -> Oklch {
        self.to_oklab().to_oklch()
    }
}

impl Serialize for Rgb {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for Rgb {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Rgb::from_hex(&s).ok_or_else(|| serde::de::Error::custom(format!("invalid colour {s:?}")))
    }
}

/// WCAG 2.x contrast ratio, 1.0 ..= 21.0.
pub fn contrast(a: Rgb, b: Rgb) -> f32 {
    let (la, lb) = (a.luminance(), b.luminance());
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

fn srgb_to_linear(c: u8) -> f32 {
    let c = c as f32 / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn linear_to_srgb(c: f32) -> f32 {
    if c <= 0.003_130_8 { 12.92 * c } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Oklab {
    pub l: f32,
    pub a: f32,
    pub b: f32,
}

impl Oklab {
    pub fn from_linear([r, g, b]: [f32; 3]) -> Self {
        let l = 0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b;
        let m = 0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b;
        let s = 0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b;
        let (l, m, s) = (l.cbrt(), m.cbrt(), s.cbrt());
        Self {
            l: 0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
            a: 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
            b: 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
        }
    }

    /// Linear sRGB, possibly out of [0, 1] (out of gamut).
    pub fn to_linear(self) -> [f32; 3] {
        let l = self.l + 0.396_337_78 * self.a + 0.215_803_76 * self.b;
        let m = self.l - 0.105_561_346 * self.a - 0.063_854_17 * self.b;
        let s = self.l - 0.089_484_18 * self.a - 1.291_485_5 * self.b;
        let (l, m, s) = (l * l * l, m * m * m, s * s * s);
        [
            4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
            -1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s,
            -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
        ]
    }

    pub fn to_oklch(self) -> Oklch {
        let c = (self.a * self.a + self.b * self.b).sqrt();
        let h = self.b.atan2(self.a).to_degrees().rem_euclid(360.0);
        Oklch { l: self.l, c, h }
    }

    pub fn dist2(self, o: Oklab) -> f32 {
        let (dl, da, db) = (self.l - o.l, self.a - o.a, self.b - o.b);
        dl * dl + da * da + db * db
    }

    fn in_gamut(self) -> bool {
        self.to_linear().iter().all(|c| (-1e-4..=1.0 + 1e-4).contains(c))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Oklch {
    pub l: f32,
    pub c: f32,
    /// Hue in degrees, 0..360.
    pub h: f32,
}

impl Oklch {
    pub const fn new(l: f32, c: f32, h: f32) -> Self {
        Self { l, c, h }
    }

    pub fn to_oklab(self) -> Oklab {
        let h = self.h.to_radians();
        Oklab { l: self.l, a: self.c * h.cos(), b: self.c * h.sin() }
    }

    /// Converts to sRGB, reducing chroma (keeping L and h) until the colour fits the gamut.
    pub fn to_rgb(self) -> Rgb {
        let l = self.l.clamp(0.0, 1.0);
        let mut lab = Oklch { l, ..self }.to_oklab();
        if !lab.in_gamut() {
            let (mut lo, mut hi) = (0.0_f32, self.c);
            for _ in 0..20 {
                let mid = (lo + hi) / 2.0;
                if Oklch::new(l, mid, self.h).to_oklab().in_gamut() { lo = mid } else { hi = mid }
            }
            lab = Oklch::new(l, lo, self.h).to_oklab();
        }
        let [r, g, b] = lab.to_linear();
        let q = |c: f32| (linear_to_srgb(c.clamp(0.0, 1.0)) * 255.0).round() as u8;
        Rgb::new(q(r), q(g), q(b))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_roundtrip() {
        let c = Rgb::from_hex("#6750a4").unwrap();
        assert_eq!(c, Rgb::new(0x67, 0x50, 0xa4));
        assert_eq!(c.to_hex(), "#6750a4");
        assert_eq!(Rgb::from_hex("fff"), Some(Rgb::new(255, 255, 255)));
        assert_eq!(Rgb::from_hex("#12"), None);
    }

    #[test]
    fn oklab_roundtrip() {
        for c in [Rgb::new(0, 0, 0), Rgb::new(255, 255, 255), Rgb::new(200, 30, 90), Rgb::new(12, 180, 240)] {
            assert_eq!(c.to_oklch().to_rgb(), c, "roundtrip {c:?}");
        }
    }

    #[test]
    fn white_lightness() {
        let w = Rgb::new(255, 255, 255).to_oklab();
        assert!((w.l - 1.0).abs() < 1e-3 && w.a.abs() < 1e-3 && w.b.abs() < 1e-3);
    }

    #[test]
    fn contrast_bounds() {
        let r = contrast(Rgb::new(0, 0, 0), Rgb::new(255, 255, 255));
        assert!((r - 21.0).abs() < 0.01);
        assert!((contrast(Rgb::new(50, 50, 50), Rgb::new(50, 50, 50)) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn gamut_mapping_stays_valid() {
        // Absurd chroma must still produce a valid colour with roughly the requested lightness.
        let c = Oklch::new(0.7, 0.5, 140.0).to_rgb();
        assert!((c.to_oklab().l - 0.7).abs() < 0.02);
    }
}
