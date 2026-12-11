use dynamio_core::config::{Config, DEFAULT_TOML};
use std::path::{Path, PathBuf};

/// `DYNAMIO_CONFIG` if set, else `%APPDATA%\Dynamio\config.toml`.
pub fn resolve_path() -> PathBuf {
    if let Some(p) = std::env::var_os("DYNAMIO_CONFIG") {
        return PathBuf::from(p);
    }
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("Dynamio").join("config.toml")
}

/// Loads the config, writing the commented default file on first run.
/// A broken file is reported and the defaults are used, so the shell always starts.
pub fn load_or_create(path: &Path) -> Config {
    if !path.exists() {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Err(e) = std::fs::write(path, DEFAULT_TOML) {
            log::warn!("could not write default config to {}: {e}", path.display());
        }
    }
    match std::fs::read_to_string(path) {
        Ok(s) => Config::parse(&s).unwrap_or_else(|e| {
            log::error!("invalid config, using defaults: {e}");
            Config::default()
        }),
        Err(_) => Config::parse(DEFAULT_TOML).unwrap_or_default(),
    }
}
