//! Now-playing info and transport controls via the system media session
//! (`GlobalSystemMediaTransportControlsSessionManager`) — the same source as the
//! Windows volume flyout, so Spotify, browsers, etc. all work.
//! Blocking calls: use from a background thread with COM/WinRT initialised.

use anyhow::{Context, Result};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Storage::Streams::DataReader;
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;

pub struct MediaInfo {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub source: String,
    pub playing: bool,
    pub position: f64,
    pub duration: f64,
}

pub struct Media {
    manager: Manager,
}

impl Media {
    pub fn new() -> Result<Self> {
        let manager = Manager::RequestAsync()?.join().context("media session manager")?;
        Ok(Self { manager })
    }

    fn session(&self) -> Option<Session> {
        self.manager.GetCurrentSession().ok()
    }

    pub fn info(&self) -> Option<MediaInfo> {
        let s = self.session()?;
        let props = s.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
        let playing = s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).map(|st| st == Status::Playing).unwrap_or(false);
        let (mut position, mut duration) = (0.0, 0.0);
        if let Ok(tl) = s.GetTimelineProperties() {
            let secs = |ticks: i64| ticks as f64 / 10_000_000.0;
            let start = tl.StartTime().map(|t| secs(t.Duration)).unwrap_or(0.0);
            duration = tl.EndTime().map(|t| secs(t.Duration)).unwrap_or(0.0) - start;
            position = tl.Position().map(|t| secs(t.Duration)).unwrap_or(0.0) - start;
            // The session only refreshes position on state changes; extrapolate while playing.
            if playing {
                if let Ok(updated) = tl.LastUpdatedTime() {
                    let now = unsafe { GetSystemTimeAsFileTime() };
                    let now = ((now.dwHighDateTime as i64) << 32) | now.dwLowDateTime as i64;
                    let elapsed = secs(now - updated.UniversalTime);
                    if (0.0..86_400.0).contains(&elapsed) {
                        position += elapsed;
                    }
                }
            }
            if duration > 0.0 {
                position = position.clamp(0.0, duration);
            }
        }
        let source = s.SourceAppUserModelId().map(|h| friendly_source(&h.to_string())).unwrap_or_default();
        Some(MediaInfo {
            title: props.Title().map(|h| h.to_string()).unwrap_or_default(),
            artist: props.Artist().map(|h| h.to_string()).unwrap_or_default(),
            album: props.AlbumTitle().map(|h| h.to_string()).unwrap_or_default(),
            source,
            playing,
            position,
            duration,
        })
    }

    /// Raw (encoded) thumbnail bytes of the current track, usually JPEG/PNG.
    pub fn thumbnail(&self) -> Option<Vec<u8>> {
        let s = self.session()?;
        let props = s.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
        let stream = props.Thumbnail().ok()?.OpenReadAsync().ok()?.join().ok()?;
        let size = stream.Size().ok()? as u32;
        if size == 0 || size > 16 * 1024 * 1024 {
            return None;
        }
        let reader = DataReader::CreateDataReader(&stream).ok()?;
        reader.LoadAsync(size).ok()?.join().ok()?;
        let mut buf = vec![0u8; size as usize];
        reader.ReadBytes(&mut buf).ok()?;
        Some(buf)
    }

    pub fn toggle(&self) {
        if let Some(s) = self.session() {
            let _ = s.TryTogglePlayPauseAsync().and_then(|op| op.join());
        }
    }

    pub fn next(&self) {
        if let Some(s) = self.session() {
            let _ = s.TrySkipNextAsync().and_then(|op| op.join());
        }
    }

    pub fn previous(&self) {
        if let Some(s) = self.session() {
            let _ = s.TrySkipPreviousAsync().and_then(|op| op.join());
        }
    }
}

/// "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify" / "Spotify.exe" / "308046B0AF4A39CB" -> "Spotify"
fn friendly_source(id: &str) -> String {
    let base = id.rsplit('!').next().unwrap_or(id);
    let base = base.trim_end_matches(".exe").trim_end_matches(".EXE");
    let lower = base.to_ascii_lowercase();
    let known = [
        ("spotify", "Spotify"),
        ("chrome", "Chrome"),
        ("msedge", "Edge"),
        ("firefox", "Firefox"),
        ("zunemusic", "Media Player"),
        ("vlc", "VLC"),
        ("discord", "Discord"),
        ("vesktop", "Vesktop"),
    ];
    for (k, v) in known {
        if lower.contains(k) {
            return v.to_string();
        }
    }
    if base.len() > 20 || base.chars().all(|c| c.is_ascii_hexdigit()) {
        return "Media".into();
    }
    base.to_string()
}
