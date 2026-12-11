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

/// Sets `section.key = value` in the config file, keeping the user's comments and layout.
pub fn set(path: &Path, section: &str, key: &str, value: impl Into<toml_edit::Value>) -> anyhow::Result<()> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let mut doc: toml_edit::DocumentMut = text.parse()?;
    if !doc.contains_table(section) {
        doc[section] = toml_edit::table();
    }
    doc[section][key] = toml_edit::value(value);
    std::fs::write(path, doc.to_string())?;
    Ok(())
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
