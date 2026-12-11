//! CPU/RAM, volume, battery and virtual desktops. Owns the COM audio endpoint, so
//! volume commands are routed here rather than called from the UI thread.

use dynamio_core::{AudioState, Desktops, PowerState, ServiceEvent, Sink};
use dynamio_win::{audio::Audio, desktops, power, stats::StatsSampler};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

pub enum Cmd {
    SetVolume(f32),
    ToggleMute,
    Interval(u64),
    SwitchDesktop(usize),
    Shutdown,
}

/// Desktops and volume are polled fast so the UI reacts to keyboard shortcuts instantly.
const FAST: Duration = Duration::from_millis(150);

pub fn spawn(interval_ms: u64, sink: Sink) -> Sender<Cmd> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("dynamio-telemetry".into())
        .spawn(move || {
            dynamio_win::com_init_mta();
            let audio = Audio::new().map_err(|e| log::warn!("audio unavailable: {e:#}")).ok();
            let mut stats = StatsSampler::new();
            let mut interval = Duration::from_millis(interval_ms.max(100));
            let mut last_audio: Option<AudioState> = None;
            let mut last_power: Option<PowerState> = None;
            let mut last_desktops: Option<Desktops> = None;
            let mut next_slow = Instant::now();

            let publish_audio = |last: &mut Option<AudioState>| {
                if let Some(a) = audio.as_ref().and_then(|a| a.state().ok()) {
                    if *last != Some(a) {
                        *last = Some(a);
                        sink(ServiceEvent::Audio(a));
                    }
                }
            };
            let publish_desktops = |last: &mut Option<Desktops>| {
                let d = desktops::current();
                if *last != Some(d) {
                    *last = Some(d);
                    sink(ServiceEvent::Desktops(d));
                }
            };

            loop {
                if Instant::now() >= next_slow {
                    sink(ServiceEvent::Stats(stats.sample()));
                    let p = power::status();
                    if last_power != Some(p) {
                        last_power = Some(p);
                        sink(ServiceEvent::Power(p));
                    }
                    next_slow = Instant::now() + interval;
                }
                publish_audio(&mut last_audio);
                publish_desktops(&mut last_desktops);

                match rx.recv_timeout(FAST) {
                    Ok(Cmd::SetVolume(v)) => {
                        if let Some(a) = &audio {
                            let _ = a.set_volume(v).map_err(|e| log::warn!("set volume: {e:#}"));
                        }
                    }
                    Ok(Cmd::ToggleMute) => {
                        if let Some(a) = &audio {
                            let _ = a.toggle_mute().map_err(|e| log::warn!("toggle mute: {e:#}"));
                        }
                    }
                    Ok(Cmd::SwitchDesktop(to)) => {
                        let from = desktops::current().current;
                        desktops::switch(from, to);
                    }
                    Ok(Cmd::Interval(ms)) => interval = Duration::from_millis(ms.max(100)),
                    Ok(Cmd::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => {}
                }
            }
        })
        .expect("spawn telemetry thread");
    tx
}
