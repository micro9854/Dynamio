//! Audio spectrum analyser for the visualizer: Hann-windowed FFT, log-spaced bands,
//! dB normalisation and fast-attack / slow-release smoothing (the "bouncy" look).

pub struct Analyzer {
    size: usize,
    rate: f32,
    window: Vec<f32>,
    history: Vec<f32>,
    smoothed: Vec<f32>,
    peak_level: f32,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SpectrumFrame {
    /// Band magnitudes 0..1, low frequencies first.
    pub bands: Vec<f32>,
    /// Overall loudness 0..1, weighted towards bass (drives pulsing rings).
    pub level: f32,
}

impl Analyzer {
    /// `size` must be a power of two (2048 is a good default at 44.1/48 kHz).
    pub fn new(size: usize, rate: u32, bands: usize) -> Self {
        assert!(size.is_power_of_two());
        let window = (0..size)
            .map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / (size - 1) as f32).cos())
            .collect();
        Self {
            size,
            rate: rate as f32,
            window,
            history: vec![0.0; size],
            smoothed: vec![0.0; bands],
            peak_level: 0.0,
        }
    }

    pub fn set_rate(&mut self, rate: u32) {
        self.rate = rate as f32;
    }

    /// Appends mono samples (most recent last); keeps the last `size`.
    pub fn push(&mut self, samples: &[f32]) {
        if samples.len() >= self.size {
            self.history.copy_from_slice(&samples[samples.len() - self.size..]);
        } else {
            self.history.drain(..samples.len());
            self.history.extend_from_slice(samples);
        }
    }

    /// Computes a new frame; `dt` is seconds since the previous call (for decay).
    pub fn frame(&mut self, dt: f32) -> SpectrumFrame {
        let n = self.size;
        let mut re: Vec<f32> = self.history.iter().zip(&self.window).map(|(s, w)| s * w).collect();
        let mut im = vec![0.0f32; n];
        fft(&mut re, &mut im);

        let bands = self.smoothed.len();
        let bin_hz = self.rate / n as f32;
        let (fmin, fmax) = (35.0f32, 16_000.0f32.min(self.rate / 2.0));
        let norm = 4.0 / n as f32; // Hann window coherent gain is 0.5
        let mut raw = vec![0.0f32; bands];
        for (b, out) in raw.iter_mut().enumerate() {
            let lo = fmin * (fmax / fmin).powf(b as f32 / bands as f32);
            let hi = fmin * (fmax / fmin).powf((b + 1) as f32 / bands as f32);
            let (i0, i1) = ((lo / bin_hz) as usize, ((hi / bin_hz) as usize).max((lo / bin_hz) as usize + 1));
            let mut m = 0.0f32;
            for i in i0.max(1)..i1.min(n / 2) {
                m = m.max((re[i] * re[i] + im[i] * im[i]).sqrt() * norm);
            }
            // Tilt +3 dB/octave so treble isn't dwarfed by bass, then map -62..-6 dB -> 0..1.
            let tilt = 1.0 + (b as f32 / bands as f32) * 2.5;
            let db = 20.0 * (m * tilt).max(1e-9).log10();
            *out = ((db + 62.0) / 56.0).clamp(0.0, 1.0);
        }

        let decay = (dt * 2.8).min(1.0);
        for (s, r) in self.smoothed.iter_mut().zip(&raw) {
            *s = if *r > *s { *s + (*r - *s) * 0.75 } else { (*s - decay * 0.9).max(*r) };
        }
        let bass = self.smoothed.iter().take(bands / 4).sum::<f32>() / (bands / 4).max(1) as f32;
        let all = self.smoothed.iter().sum::<f32>() / bands.max(1) as f32;
        let level = (bass * 0.7 + all * 0.3).clamp(0.0, 1.0);
        self.peak_level = if level > self.peak_level { level } else { (self.peak_level - dt * 1.5).max(level) };
        SpectrumFrame { bands: self.smoothed.clone(), level: self.peak_level }
    }

    pub fn is_silent(&self) -> bool {
        self.smoothed.iter().all(|v| *v < 0.005) && self.peak_level < 0.005
    }
}

/// In-place iterative radix-2 FFT.
pub fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    debug_assert!(n.is_power_of_two() && im.len() == n);
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * std::f32::consts::PI / len as f32;
        let (wr, wi) = (ang.cos(), ang.sin());
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0f32, 0.0f32);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let (tr, ti) = (re[b] * cr - im[b] * ci, re[b] * ci + im[b] * cr);
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                (cr, ci) = (cr * wr - ci * wi, cr * wi + ci * wr);
            }
        }
        len <<= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fft_finds_pure_tone() {
        let n = 256;
        let mut re: Vec<f32> = (0..n).map(|i| (2.0 * std::f32::consts::PI * 10.0 * i as f32 / n as f32).sin()).collect();
        let mut im = vec![0.0; n];
        fft(&mut re, &mut im);
        let mags: Vec<f32> = (0..n / 2).map(|i| (re[i] * re[i] + im[i] * im[i]).sqrt()).collect();
        let peak = mags.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0;
        assert_eq!(peak, 10);
    }

    #[test]
    fn bass_tone_lights_low_bands() {
        let mut a = Analyzer::new(2048, 48_000, 32);
        let tone: Vec<f32> = (0..2048).map(|i| 0.8 * (2.0 * std::f32::consts::PI * 80.0 * i as f32 / 48_000.0).sin()).collect();
        a.push(&tone);
        let f = a.frame(1.0 / 60.0);
        let low = f.bands[..8].iter().cloned().fold(0.0, f32::max);
        let high = f.bands[24..].iter().cloned().fold(0.0, f32::max);
        assert!(low > 0.5 && high < 0.3, "low {low} high {high}");
        assert!(f.level > 0.2);
    }

    #[test]
    fn silence_decays_to_zero() {
        let mut a = Analyzer::new(1024, 48_000, 16);
        a.push(&[0.5; 1024]);
        a.frame(0.016);
        a.push(&[0.0; 1024]);
        for _ in 0..120 {
            a.frame(0.016);
        }
        assert!(a.is_silent());
    }
}
