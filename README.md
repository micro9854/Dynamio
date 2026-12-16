# Dynamio

A wallpaper-themed desktop shell overlay for Windows 10/11, written in Rust + Slint,
inspired by Quickshell rices like Caelestia.

[![Watch the Dynamio trailer (20 s)](docs/screenshots/ad-poster.jpg)](docs/dynamio-ad.mp4)

*Click the image to watch the 20-second trailer.*

![Media page](docs/screenshots/media.jpg)

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for design, crate layout and milestones.

## Features

* **Live palette**: colours are extracted from your wallpaper (k-means in OKLCH) and every
  surface cross-fades to the new scheme when the wallpaper changes. Exported to `scheme.json`.
* **Bar**: springy virtual-desktop pills (click to switch), stacked clock, now-playing chip
  with spinning album art and a live audio meter, CPU/RAM/volume/battery pills.
* **No overlap**: the bar and dock reserve their screen space (Windows AppBars), so maximized
  windows stop between them instead of sliding underneath.
* **Dock** (replaces the Windows taskbar): pinned + running apps with real icons, hover
  magnification, running dots that stretch for the focused app. Click to focus/minimize/cycle,
  middle-click for a new window. The Windows taskbar is hidden while Dynamio runs and restored
  on quit (or on the next start, if Dynamio crashed). Bar and dock get out of the way for
  fullscreen games and video.
* **Bar styles**: *floating* (one rounded pill), *islands* (separate pills for each group) or
  *edge* (full width, flush with the screen edge). Bar and dock can each auto-hide.
* **Tiling**, Hyprland-style (dwindle): each new window splits the focused one, and windows
  slide into their tiles. Drag a window onto another to swap them, drag an edge to resize.
  Maximized and fullscreen windows keep their tile and come back to it. Dialogs, fixed-size
  and always-on-top windows float. Shortcuts (all changeable under `[windows]` in `config.toml`):

  | Keys | Does |
  |---|---|
  | Win + arrows | focus the window in that direction |
  | Win + Shift + arrows | swap with the window in that direction |
  | Win + Alt + arrows | move the window's edge |
  | Win + J | side by side ⇄ stacked |
  | Win + Shift + Space | float the window, or tile it again |
  | Win + F | maximize over the tiles, or put it back |
  | Win + Shift + T | tiling on/off |
  | Win + 1 … 9 | go to that virtual desktop (made if it doesn't exist yet, like Linux workspaces) |
  | Win + left-drag | move the window from anywhere inside it (drop a tiled one on another to swap) |
  | Win + / | show every shortcut in a floating window (Esc or Win + / closes it) |
* **Focus follows mouse**: point at a window to type in it, no click needed (it holds off
  during drags, menus and Alt+Tab). The window under the pointer gets a border in the
  wallpaper palette's accent colour (Windows 11).
* **Every desktop**: the bar, dock and one wallpaper follow you across virtual desktops.
* **Bouncy desktops**: switching desktops (Win + 1 … 9 or the bar) glides the next desktop's
  windows in from the side you're heading toward, with a little bounce as they land. Windows
  never leave their spots, and the bar and wallpaper stay put. Set `desktop_slide = false`
  under `[windows]` for Windows' own switch.
* **Win key** opens the launcher (Win+key shortcuts still work). Turn it off in Settings.
* **Lock and sign out** from the dashboard's System page or the launcher. Sign out asks for a
  second click within 4 s first, since it closes your apps.
* **Settings page**: bar style, auto-hide, Windows taskbar (visible / auto-hide / hidden),
  dock, theme, visualizer, Win key, tiling, focus follows mouse, and display resolution with a 15 s "keep or revert".
  Changes are written to `config.toml` with your comments kept.
* **Dashboard** (Win, or Win+Alt+Space), a panel that unfolds from the bar with three sliding pages:
  * **Launcher**: fuzzy search over your apps, Start Menu and built-in actions.
  * **Media**: an "orbit" around the album art with rings that pulse to the beat, info nodes,
    transport controls and a mirrored spectrum visualizer of whatever is playing.
  * **System**: radial CPU/RAM/volume gauges, palette swatches, volume slider and quick actions.

## Install

1. Open the [Releases](../../releases) page and download `Dynamio-Setup-<version>.exe`.
2. Run it. Windows SmartScreen may warn that the app is unrecognised (the installer isn't
   code-signed yet): click **More info**, then **Run anyway**.
3. Leave **Start Dynamio when I sign in** ticked if you want it at every sign-in, and finish.
4. Dynamio starts: tap **Win** for the launcher, **Win+Alt+W** for wallpapers.

To remove it, use Settings > Apps > Installed apps > Dynamio > Uninstall.

The installer It installs for your user only (no admin prompt) into
`%LOCALAPPDATA%\Programs\Dynamio`, can start Dynamio when you sign in, and its uninstaller quits
Dynamio cleanly so the Windows taskbar comes back. A portable zip is attached too.

To build the installer yourself (needs [Inno Setup 6](https://jrsoftware.org/isinfo.php)):

```powershell
powershell -ExecutionPolicy Bypass -File packaging\build.ps1        # -> target\installer\
```

Publishing: push a tag like `v0.2.0` and the Release workflow builds and attaches the installer.

## Run

```powershell
cargo run                 # debug build, console logs
cargo run --release       # no console window
cargo test --workspace
```

| Input | Action |
|---|---|
| Win (tap), Win+Alt+Space | Toggle dashboard (Launcher page) |
| Win+Alt+W | Toggle wallpaper picker |
| Win+/ | Show all keyboard shortcuts |
| Ctrl+Tab / Ctrl+Shift+Tab | Next / previous page |
| ↑ ↓ Tab, Enter | Pick and launch (Launcher) |
| Space, ← → | Play/pause, previous/next (Media) |
| Esc, or click elsewhere | Close |
| Click media chip / power button | Open Media / System page |
| Scroll on volume pill | Change volume |

Config: `%APPDATA%\Dynamio\config.toml` (created on first run, hot-reloaded).
Override with `$env:DYNAMIO_CONFIG = "path\to\config.toml"`. Quit from the System page.

## Layout

```
crates/
  dynamio-core/      pure Rust: config, colour science, palette, theme tokens, FFT spectrum, fuzzy match
  dynamio-win/       Win32/WinRT/COM wrappers: DWM, hotkeys, media session, WASAPI loopback, desktops
  dynamio-services/  background threads: palette, telemetry, media, visualizer, config watcher, hotkeys
  dynamio/           binary: Slint UI (ui/*.slint) + App state
config/default.toml  default config (embedded into the binary)
```

## License

Licensed under either of

* Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
* MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion
in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above,
without any additional terms or conditions.
