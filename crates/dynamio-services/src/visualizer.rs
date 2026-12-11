//! System-audio spectrum at ~60 fps while active. Idle (no capture) otherwise, so it
//! costs nothing when nobody is looking.

use dynamio_core::spectrum::{Analyzer, SpectrumFrame};
use dynamio_core::{ServiceEvent, Sink};
use dynamio_win::loopback::Loopback;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

pub enum Cmd {
    SetActive(bool),
    Bands(usize),
    Shutdown,
}

pub fn spawn(bands: usize, sink: Sink) -> Sender<Cmd> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("dynamio-visualizer".into())
        .spawn(move || {
            dynamio_win::com_init_mta();
            let mut bands = bands.clamp(4, 128);
            let mut active = false;
            let mut capture: Option<Loopback> = None;
            let mut analyzer = Analyzer::new(2048, 48_000, bands);
            let mut samples = Vec::with_capacity(8192);
            let mut last = Instant::now();
            let mut was_silent = true;
            let frame = Duration::from_micros(16_667);

            loop {
                let wait = if active { frame.saturating_sub(last.elapsed()) } else { Duration::from_secs(3600) };
                match rx.recv_timeout(wait) {
                    Ok(Cmd::SetActive(a)) => {
                        active = a;
                        if !a {
                            capture = None; // stop the WASAPI stream
                            sink(ServiceEvent::Spectrum(SpectrumFrame { bands: vec![0.0; bands], level: 0.0 }));
                        }
                        continue;
                    }
                    Ok(Cmd::Bands(b)) => {
                        bands = b.clamp(4, 128);
                        analyzer = Analyzer::new(2048, capture.as_ref().map_or(48_000, |c| c.rate), bands);
                        continue;
                    }
                    Ok(Cmd::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => {}
                }
                if !active {
                    continue;
                }
                if capture.is_none() {
                    match Loopback::new() {
                        Ok(c) => {
                            analyzer.set_rate(c.rate);
                            capture = Some(c);
                        }
                        Err(e) => {
                            log::debug!("loopback unavailable: {e:#}");
                            std::thread::sleep(Duration::from_millis(500));
                            continue;
                        }
                    }
                }
                samples.clear();
                if let Err(e) = capture.as_ref().unwrap().read(&mut samples) {
                    log::debug!("loopback read failed, reopening: {e:#}");
                    capture = None;
                    continue;
                }
                analyzer.push(&samples);
                let dt = last.elapsed().as_secs_f32().min(0.1);
                last = Instant::now();
                let f = analyzer.frame(dt);
                let silent = analyzer.is_silent();
                // Don't flood the UI with identical all-zero frames.
                if !(silent && was_silent) {
                    sink(ServiceEvent::Spectrum(f));
                }
                was_silent = silent;
            }
        })
        .expect("spawn visualizer thread");
    tx
}
