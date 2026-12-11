# Dynamio — Architecture

A Windows 10/11 desktop shell overlay written in Rust: a floating bar, a morphing
launcher/quick-settings drawer, and a palette engine that re-themes everything from the
current wallpaper. Inspired by Quickshell-based Linux shells such as Caelestia.

## 1. High-level shape

```
┌──────────────────────────── dynamio.exe (one process) ────────────────────────────┐
│                                                                                    │
│  UI thread (Slint event loop)                Service threads (no UI types)         │
│  ┌──────────────────────────┐   ServiceEvent  ┌──────────────────────────────────┐ │
│  │ App (thread-local state) │ ◀────────────── │ palette   wallpaper → k-means →   │ │
│  │  ├ BarWindow   (.slint)  │   via Sink +    │           OKLCH scheme → tokens  │ │
│  │  ├ DrawerWindow(.slint)  │ invoke_from_    │ telemetry CPU / RAM / volume     │ │
│  │  ├ Theme global          │   event_loop    │ config    poll + parse TOML      │ │
│  │  └ launcher model        │                 │ hotkeys   RegisterHotKey + msg   │ │
│  └───────────┬──────────────┘                 │           loop                   │ │
│              │ commands (mpsc)                └──────────────┬───────────────────┘ │
│              └──────────────────────────────────────────────▶│                     │
│                                                              ▼                     │
│                        dynamio-win  (all unsafe Win32 / COM / DWM lives here)      │
└────────────────────────────────────────────────────────────────────────────────────┘
```

### Crates

| Crate | Role | Depends on |
|---|---|---|
| `dynamio-core` | Pure Rust, no OS calls. Config schema, hotkey parsing, colour science (Oklab/OKLCH, WCAG contrast), k-means palette extraction, theme-token generation, fuzzy launcher matching, event types. Fully unit-testable on any OS. | serde, toml |
| `dynamio-win` | Thin, safe wrappers over Win32/COM: wallpaper path, light/dark + accent colour, DWM window styling (backdrop, corners, tool-window, click-through), global hotkeys, CPU/RAM, `IAudioEndpointVolume`, `ShellExecuteW`, Start Menu indexing, monitor/DPI info. | windows, window-vibrancy, raw-window-handle |
| `dynamio-services` | Long-running background workers. Each owns its thread, takes commands over `mpsc`, and emits `ServiceEvent`s through a `Sink` closure. Knows nothing about Slint. | core, win, image |
| `dynamio` (bin) | Slint UI (`ui/*.slint`), the `App` state machine, window placement, and the bridge from services into the event loop. | core, win, services, slint |

The rule: **Slint types never leave `dynamio`; Win32 types never leave `dynamio-win`.**
Swapping the UI toolkit later means rewriting one crate.

## 2. UI stack choice

| | **Slint** (chosen) | egui / eframe | iced | WebView2 (Tauri/wry) | raw wgpu + own widgets |
|---|---|---|---|---|---|
| Animation model | Declarative `animate` on any property, easing curves incl. `cubic-bezier` — morphing is a one-liner | Immediate mode; you hand-roll tweens each frame | Elm-style; animations are manual / third-party | CSS transitions — best-in-class | Whatever you build |
| Fit for a Quickshell-style shell | Very high — `.slint` is close to QML, which Caelestia is written in | Medium — great for tools, less for "fluid" | Medium | High | High, huge effort |
| Release binary (MVP) | ~6–10 MB (femtovg) | ~4–8 MB | ~8–12 MB | ~3 MB exe + **WebView2 runtime** (~100 MB RAM per webview) | small |
| Idle CPU/GPU | Redraws only on change | Redraws on input/animation; fine with `request_repaint` discipline | Redraws on change | Chromium compositor — heaviest | You control it |
| Per-pixel transparency | Yes (`background: transparent`, winit) | Yes (`with_transparent`) | Yes | Yes (needs care) | Yes |
| Mica/Acrylic | Via HWND + DWM (we do this ourselves) | Same | Same | Same | Same |
| DPI scaling | Logical px everywhere, per-monitor aware via winit | Good | Good | Good | Manual |
| HWND access | `raw-window-handle-06` feature | `raw-window-handle` | Yes | Yes | Yes |
| Licence | GPLv3 **or** Slint Royalty-Free (free for desktop apps, attribution required) | MIT/Apache | MIT | MIT/Apache | — |

**Why Slint:** the thing that makes Caelestia feel good is *declarative, interruptible
animation on every property*. Slint gives that natively, renders on the GPU (femtovg/OpenGL
by default, Skia optional), only repaints dirty frames, and its language maps almost
one-to-one onto QML concepts. egui would be the pick for a dev-tool HUD; WebView2 if you
wanted CSS designers to own the look and could accept the memory cost per surface.

Renderer note: start with the default femtovg renderer. If text quality or blur-style
effects (drop shadows) disappoint, switch on `renderer-skia` (bigger binary, better AA).

## 3. Windows windowing & transparency

Each surface is its own top-level window, so they can have different z-order,
activation and hit-testing behaviour.

| Surface | Styles | Why |
|---|---|---|
| Bar | borderless, `background: transparent`, `WS_EX_TOOLWINDOW` (no taskbar button / Alt-Tab), topmost, `WS_EX_NOACTIVATE` (clicking it never steals focus), DWM rounded corners, optional system backdrop | Persistent strip that behaves like part of the desktop |
| Drawer | borderless, transparent, tool window, topmost, **activatable** (needs keyboard for the search box), no system backdrop by default | The panel morphs *inside* a fixed-size window; a DWM backdrop would blur the whole rectangle and give away the trick |
| HUD (optional, `click_through = true`) | `WS_EX_LAYERED | WS_EX_TRANSPARENT` + `SetLayeredWindowAttributes(255)` | Mouse passes through to what's underneath (OSD-style) |

Backdrops (`appearance.backdrop`): `mica`, `acrylic`, `tabbed`, `blur`, `none`, applied
through the `window-vibrancy` crate which picks the right mechanism per OS build:

* Win11 22H2+: `DWMWA_SYSTEMBACKDROP_TYPE` (Mica / Acrylic(transient) / Tabbed).
* Win10 / older Win11: `SetWindowCompositionAttribute` accent policy (acrylic/blur).
* Fallback chain on failure: mica → acrylic → blur → none (we just draw a tinted
  translucent surface; still looks good).

Other window details:

* **Rounded corners:** `DWMWA_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND` on Win11; the Slint
  panel draws its own radius too so Win10 looks the same.
* **Dark title/chrome hints:** `DWMWA_USE_IMMERSIVE_DARK_MODE` follows the scheme.
* **Global hotkey:** `RegisterHotKey(NULL, …)` on a dedicated thread with its own
  `GetMessageW` loop (WM_HOTKEY is posted to the thread queue). Re-registered on config reload.
  Receiving WM_HOTKEY grants foreground rights, so the drawer can `SetForegroundWindow`.
* **DPI:** winit opts into per-monitor-v2. Placement uses the primary monitor's *work area*
  and `GetDpiForMonitor`, and sizes windows in physical pixels. Multi-monitor = M5.
* **Reserving screen space (AppBar):** `SHAppBarMessage(ABM_NEW/ABM_SETPOS)` so maximised
  windows don't sit under the bar — M3. Until then the bar floats over content.

Known caveat: a GL swap-chain + `WS_EX_LAYERED` can lose per-pixel alpha on some drivers,
which is why click-through is opt-in and off for the bar by default.

## 4. Palette engine

```
wallpaper path ──▶ decode (image crate, format sniffed — handles TranscodedWallpaper)
   (SPI_GETDESKWALLPAPER,      │
    poll path+mtime+size)      ▼
                       thumbnail ≤128 px  ──▶ Oklab points
                                                │ k-means (k=8, farthest-point init, 10 iters)
                                                ▼
                                swatches {colour, share, score}
                                score = √share · (chroma·10 + 0.1) · lightness penalty
                                                │ best swatch = seed
                                                ▼
     OKLCH tonal scheme: primary (seed hue), secondary (low chroma), tertiary (hue+60°),
     neutral + neutral-variant surfaces, outline, error; dark & light tone ladders;
     gamut-mapped by chroma reduction; text roles pushed until WCAG ≥ 4.5:1
                                                │
                                                ▼
                          ThemeTokens ──▶ UI `Theme` global (animated) + scheme.json export
```

Seed source is configurable: `wallpaper` (falls back to the Windows accent colour when
the wallpaper is a solid colour/slideshow we can't read), `accent`, or a fixed `#rrggbb`.
Light/dark `auto` follows `AppsUseLightTheme`. `scheme.json` lets other tools (terminal,
editor, Rainmeter, etc.) follow the same palette — the equivalent of Caelestia's scheme files.

## 5. Threading & events

* Services never block the UI. Each is `thread + mpsc::Receiver<Cmd>` with
  `recv_timeout(interval)` as its tick, so commands are handled immediately.
* Services emit through `Sink = Arc<dyn Fn(ServiceEvent) + Send + Sync>`; the app's sink
  calls `slint::invoke_from_event_loop`, which runs the handler on the UI thread against the
  thread-local `App`.
* UI callbacks never touch `App` directly; they `defer()` a closure with a zero-length
  `slint::Timer`. That rules out re-entrant `RefCell` borrows from callbacks that fire while
  the app is mid-update.
* COM: the telemetry thread initialises MTA COM and owns the audio endpoint; launches run on
  a short-lived STA thread.

## 6. Config

`%APPDATA%\Dynamio\config.toml` (override with `DYNAMIO_CONFIG=path`). Created from
`config/default.toml` on first run. Polled every 750 ms; a parse error keeps the old config
and logs the error. Hot-reload re-applies theme, window styles, launcher entries, hotkey,
poll intervals.

## 7. Milestones

| | Goal | Exit criteria |
|---|---|---|
| **M0** ✅ scaffold | Workspace, crates, config, palette maths with tests, windows open | `cargo test` + `cargo run` show a themed bar |
| **M1** ✅ (scaffold) palette live | Wallpaper change → re-theme within ~2 s with animated colour transition; `scheme.json` written | Change wallpaper in Settings, watch bar recolour |
| **M2** ✅ (basic) drawer | Hotkey toggles morphing drawer; fuzzy search over config apps + Start Menu; Enter launches; Esc closes; quick actions | Launch 3 apps from keyboard only |
| **M3** desktop citizen | AppBar space reservation, close-on-focus-loss, tray icon (quit/reload), single-instance mutex, autostart toggle, `PerMonitorV2` manifest | Maximised windows stop under the bar |
| **M4** ◐ media & OSD (media, visualizer, desktops done) | `GlobalSystemMediaTransportControlsSessionManager` now-playing + controls; volume/brightness OSD (click-through HUD); event-driven audio via `IAudioEndpointVolumeCallback` | Media keys show OSD |
| **M5** multi-monitor & polish | Per-monitor bars, `WM_SETTINGCHANGE`/`WM_DISPLAYCHANGE` listeners instead of polling, per-monitor wallpaper via `IDesktopWallpaper` | Hot-plug a monitor |
| **M6** extensibility | Widget modules in config, more scheme variants (vibrant/expressive/monochrome), theme export templates | — |

## 8. Risks / open questions

* Transparent GL + DWM backdrop behaviour varies by GPU driver; keep `backdrop = "none"` as
  a safe default if artifacts appear.
* Windows Spotlight / slideshow wallpapers: `SPI_GETDESKWALLPAPER` may point at a cached
  transcoded file; we sniff format and fall back to accent colour.
* Slint licence: fine for a personal/open-source shell; read the Royalty-Free licence
  before distributing closed-source.
