//! Polls the config file's mtime and publishes parsed configs. Polling (rather than
//! filesystem notifications) copes with editors that save via rename/replace.

use dynamio_core::config::Config;
use dynamio_core::{ServiceEvent, Sink};
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, SystemTime};

pub enum Cmd {
    ForceReload,
    Shutdown,
}

pub fn spawn(path: PathBuf, sink: Sink) -> Sender<Cmd> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("dynamio-config".into())
        .spawn(move || {
            let mtime = || std::fs::metadata(&path).and_then(|m| m.modified()).ok();
            let mut last: Option<SystemTime> = mtime();
            loop {
                let force = match rx.recv_timeout(Duration::from_millis(750)) {
                    Ok(Cmd::ForceReload) => true,
                    Ok(Cmd::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => false,
                };
                let now = mtime();
                if !force && now == last {
                    continue;
                }
                last = now;
                match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|s| Config::parse(&s).map_err(|e| e.to_string())) {
                    Ok(cfg) => {
                        log::info!("config reloaded from {}", path.display());
                        sink(ServiceEvent::ConfigReloaded(Box::new(cfg)));
                    }
                    Err(e) => {
                        log::error!("config error (keeping previous config): {e}");
                        sink(ServiceEvent::ConfigError(e));
                    }
                }
            }
        })
        .expect("spawn config thread");
    tx
}
