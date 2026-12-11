//! Now-playing poller. Emits `Media` when the track, play state or (coarsely) position
//! changes, and decodes album art once per track.

use dynamio_core::{ArtImage, MediaState, ServiceEvent, Sink};
use dynamio_win::media::Media;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Duration;

pub enum Cmd {
    Toggle,
    Next,
    Previous,
    Shutdown,
}

pub fn spawn(sink: Sink) -> Sender<Cmd> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("dynamio-media".into())
        .spawn(move || {
            dynamio_win::com_init_mta();
            let mut media: Option<Media> = None;
            let mut last: Option<MediaState> = None;
            let mut art_key = String::new();
            let mut art: Option<Arc<ArtImage>> = None;
            let mut sent_none = false;
            let mut poll = Duration::ZERO;
            loop {
                match rx.recv_timeout(poll) {
                    Ok(cmd) => {
                        if let Some(m) = &media {
                            match cmd {
                                Cmd::Toggle => m.toggle(),
                                Cmd::Next => m.next(),
                                Cmd::Previous => m.previous(),
                                Cmd::Shutdown => break,
                            }
                        } else if matches!(cmd, Cmd::Shutdown) {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(120)); // let the player update
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => {}
                }
                poll = Duration::from_millis(500);

                if media.is_none() {
                    media = Media::new().map_err(|e| log::warn!("media sessions unavailable: {e:#}")).ok();
                    if media.is_none() {
                        poll = Duration::from_secs(10);
                        continue;
                    }
                }
                let m = media.as_ref().unwrap();
                let Some(info) = m.info().filter(|i| !(i.title.is_empty() && i.artist.is_empty())) else {
                    if !sent_none {
                        sink(ServiceEvent::Media(None));
                        sent_none = true;
                        last = None;
                    }
                    continue;
                };
                sent_none = false;

                let key = format!("{}\u{1}{}\u{1}{}", info.title, info.artist, info.album);
                if key != art_key {
                    art_key = key;
                    art = m.thumbnail().and_then(|bytes| decode_art(&bytes));
                }
                let state = MediaState {
                    title: info.title,
                    artist: info.artist,
                    album: info.album,
                    source: info.source,
                    playing: info.playing,
                    position: info.position,
                    duration: info.duration,
                    art: art.clone(),
                };
                if last.as_ref() != Some(&state) {
                    sink(ServiceEvent::Media(Some(Box::new(state.clone()))));
                    last = Some(state);
                }
            }
        })
        .expect("spawn media thread");
    tx
}

fn decode_art(bytes: &[u8]) -> Option<Arc<ArtImage>> {
    let img = image::load_from_memory(bytes).map_err(|e| log::debug!("album art decode: {e}")).ok()?;
    // Square-crop (cover) and downscale; the UI shows it at <= 160 px.
    let (w, h) = (img.width(), img.height());
    let side = w.min(h);
    let img = img.crop_imm((w - side) / 2, (h - side) / 2, side, side).thumbnail(320, 320).to_rgba8();
    Some(Arc::new(ArtImage { width: img.width(), height: img.height(), rgba: img.into_raw() }))
}
