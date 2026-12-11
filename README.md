# Dynamio

A wallpaper-themed desktop shell overlay for Windows 10/11, written in Rust + Slint.
Floating bar, morphing launcher/quick-settings drawer, live palette from your wallpaper.

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for design, crate layout and milestones.

## Run

```powershell
cargo run                 # debug build, console logs
cargo run --release       # no console window
cargo test --workspace
```

* **Win+Alt+Space** toggles the drawer (type to search, ↑/↓/Tab, Enter, Esc).
* Scroll on the volume pill to change volume; click to mute.
* Config: `%APPDATA%\Dynamio\config.toml` (created on first run, hot-reloaded).
  Override with `$env:DYNAMIO_CONFIG = "path\to\config.toml"`.
* The generated palette is written to `scheme.json` next to the config.
* Quit from the drawer: "Quit Dynamio".

## Layout

```
crates/
  dynamio-core/      pure Rust: config, colour science, palette, theme tokens, fuzzy match
  dynamio-win/       Win32/COM/DWM wrappers (all unsafe code lives here)
  dynamio-services/  background threads: palette, telemetry, config watcher, hotkeys
  dynamio/           binary: Slint UI (ui/*.slint) + App state
config/default.toml  default config (embedded into the binary)
```
