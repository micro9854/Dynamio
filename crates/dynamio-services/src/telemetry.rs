//! CPU/RAM sampling and volume control. Owns the COM audio endpoint, so volume
//! commands are routed here rather than called from the UI thread.

use dynamio_core::{AudioState, ServiceEvent, Sink};
use dynamio_win::{audio::Audio, stats::StatsSampler};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

pub enum Cmd {
    SetVolume(f32),
    ToggleMute,
    Interval(u64),
    Shutdown,
}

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
            let mut next_tick = Instant::now();

            let publish_audio = |last: &mut Option<AudioState>| {
                if let Some(a) = audio.as_ref().and_then(|a| a.state().ok()) {
                    if *last != Some(a) {
                        *last = Some(a);
                        sink(ServiceEvent::Audio(a));
                    }
                }
            };

            loop {
                let now = Instant::now();
                if now >= next_tick {
                    sink(ServiceEvent::Stats(stats.sample()));
                    publish_audio(&mut last_audio);
                    next_tick = now + interval;
                }
                match rx.recv_timeout(next_tick.saturating_duration_since(Instant::now())) {
                    Ok(Cmd::SetVolume(v)) => {
                        if let Some(a) = &audio {
                            let _ = a.set_volume(v).map_err(|e| log::warn!("set volume: {e:#}"));
                        }
                        publish_audio(&mut last_audio);
                    }
                    Ok(Cmd::ToggleMute) => {
                        if let Some(a) = &audio {
                            let _ = a.toggle_mute().map_err(|e| log::warn!("toggle mute: {e:#}"));
                        }
                        publish_audio(&mut last_audio);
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
