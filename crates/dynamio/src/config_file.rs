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

/// Rewrites `[[dock.pinned]]` through `edit`, keeping each entry's own comments.
fn edit_pinned(path: &Path, edit: impl FnOnce(&mut Vec<toml_edit::Table>) -> anyhow::Result<()>) -> anyhow::Result<()> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let mut doc: toml_edit::DocumentMut = text.parse()?;
    if !doc.contains_table("dock") {
        doc["dock"] = toml_edit::table();
    }
    let dock = doc["dock"].as_table_mut().ok_or_else(|| anyhow::anyhow!("[dock] is not a table"))?;
    let mut list: Vec<toml_edit::Table> = match dock.get("pinned") {
        Some(item) => item
            .as_array_of_tables()
            .ok_or_else(|| anyhow::anyhow!("dock.pinned is not a [[table]] list"))?
            .iter()
            .cloned()
            .collect(),
        None => Vec::new(),
    };
    // Tables are written in order of their remembered document position, not list order.
    // Spread every position out, then number the pinned entries inside the slot they had.
    let base = list.iter().filter_map(|t| t.position()).min().map(|p| p * GAP);
    edit(&mut list)?;
    spread_positions(doc.as_table_mut());
    let dock = doc["dock"].as_table_mut().ok_or_else(|| anyhow::anyhow!("[dock] is not a table"))?;
    let mut out = toml_edit::ArrayOfTables::new();
    for (i, mut t) in list.into_iter().enumerate() {
        t.set_position(base.map(|b| b + i as isize));
        out.push(t);
    }
    dock.insert("pinned", toml_edit::Item::ArrayOfTables(out));
    std::fs::write(path, doc.to_string())?;
    Ok(())
}

/// Room between neighbouring tables for re-numbered pinned entries.
const GAP: isize = 1000;

fn spread_positions(table: &mut toml_edit::Table) {
    for (_, item) in table.iter_mut() {
        match item {
            toml_edit::Item::Table(t) => {
                if let Some(p) = t.position() {
                    t.set_position(Some(p * GAP));
                }
                spread_positions(t);
            }
            toml_edit::Item::ArrayOfTables(a) => {
                for t in a.iter_mut() {
                    if let Some(p) = t.position() {
                        t.set_position(Some(p * GAP));
                    }
                    spread_positions(t);
                }
            }
            _ => {}
        }
    }
}

/// Inserts an app into `[[dock.pinned]]` at `index` (clamped).
pub fn pin_app_at(path: &Path, name: &str, command: &str, index: usize) -> anyhow::Result<()> {
    edit_pinned(path, |list| {
        let mut t = toml_edit::Table::new();
        t["name"] = toml_edit::value(name);
        t["command"] = toml_edit::value(command);
        let i = index.min(list.len());
        list.insert(i, t);
        Ok(())
    })
}

/// Moves pinned entry `from` to position `to`.
pub fn move_pinned(path: &Path, from: usize, to: usize) -> anyhow::Result<()> {
    edit_pinned(path, |list| {
        anyhow::ensure!(from < list.len(), "pinned entry {from} is gone");
        let t = list.remove(from);
        list.insert(to.min(list.len()), t);
        Ok(())
    })
}

/// Appends an app to `[[dock.pinned]]`, keeping the rest of the file as it is.
pub fn pin_app(path: &Path, name: &str, command: &str) -> anyhow::Result<()> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let mut doc: toml_edit::DocumentMut = text.parse()?;
    if !doc.contains_table("dock") {
        doc["dock"] = toml_edit::table();
    }
    let dock = doc["dock"].as_table_mut().ok_or_else(|| anyhow::anyhow!("[dock] is not a table"))?;
    if dock.get("pinned").is_none() {
        dock.insert("pinned", toml_edit::Item::ArrayOfTables(Default::default()));
    }
    let list = dock["pinned"].as_array_of_tables_mut().ok_or_else(|| anyhow::anyhow!("dock.pinned is not a [[table]] list"))?;
    let mut t = toml_edit::Table::new();
    t["name"] = toml_edit::value(name);
    t["command"] = toml_edit::value(command);
    list.push(t);
    std::fs::write(path, doc.to_string())?;
    Ok(())
}

/// Removes entry `index` of `[[dock.pinned]]`.
pub fn unpin_app(path: &Path, index: usize) -> anyhow::Result<()> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let mut doc: toml_edit::DocumentMut = text.parse()?;
    let list = doc
        .get_mut("dock")
        .and_then(|d| d.get_mut("pinned"))
        .and_then(|p| p.as_array_of_tables_mut())
        .ok_or_else(|| anyhow::anyhow!("no [[dock.pinned]] list"))?;
    anyhow::ensure!(index < list.len(), "pinned entry {index} is gone");
    list.remove(index);
    std::fs::write(path, doc.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_and_unpin_keep_comments() {
        let dir = std::env::temp_dir().join(format!("dynamio-pin-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        std::fs::write(&path, "# top\n[dock]\nicon_size = 44 # big\n\n[[dock.pinned]]\nname = \"A\"\ncommand = \"a.exe\"\n").unwrap();
        pin_app(&path, "B", r"C:\b\b.exe").unwrap();
        let cfg = Config::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(cfg.dock.pinned.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["A", "B"]);
        assert_eq!(cfg.dock.pinned[1].command, r"C:\b\b.exe");
        unpin_app(&path, 0).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("# top") && text.contains("# big"), "comments kept: {text}");
        let cfg = Config::parse(&text).unwrap();
        assert_eq!(cfg.dock.pinned.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["B"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reorder_pinned() {
        let dir = std::env::temp_dir().join(format!("dynamio-move-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        std::fs::write(&path, "[dock]\n\n# first\n[[dock.pinned]]\nname = \"A\"\ncommand = \"a\"\n\n[[dock.pinned]]\nname = \"B\"\ncommand = \"b\"\n\n[[dock.pinned]]\nname = \"C\"\ncommand = \"c\"\n\n[visualizer]\nbands = 10\n").unwrap();
        let names = |p: &Path| Config::parse(&std::fs::read_to_string(p).unwrap()).unwrap().dock.pinned.iter().map(|x| x.name.clone()).collect::<Vec<_>>();
        move_pinned(&path, 0, 2).unwrap();
        assert_eq!(names(&path), ["B", "C", "A"]);
        pin_app_at(&path, "D", "d", 1).unwrap();
        assert_eq!(names(&path), ["B", "D", "C", "A"]);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("# first"), "entry comment kept: {text}");
        assert_eq!(Config::parse(&text).unwrap().visualizer.bands, 10);
        let _ = std::fs::remove_dir_all(&dir);
    }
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
