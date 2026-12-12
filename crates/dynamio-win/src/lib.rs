//! Every `unsafe` Win32 call in Dynamio lives in this crate behind a safe API.
#![cfg(windows)]

pub mod appbar;
pub mod autostart;
pub mod apps;
pub mod audio;
pub mod desktops;
pub mod deskslide;
pub mod hotkey;
pub mod focus;
pub mod fullscreen;
pub mod genie;
pub mod icons;
pub mod instance;
pub mod display;
pub mod taskbar;
pub mod tray;
pub mod winkey;
pub mod loopback;
pub mod media;
pub mod monitor;
pub mod pin;
pub mod power;
pub mod shell;
pub mod stats;
pub mod system_theme;
pub mod tiling;
pub mod time;
pub mod wallpaper;
pub mod window;
pub mod windrag;

/// Initialises COM for the current thread (multi-threaded apartment). Safe to call repeatedly.
pub fn com_init_mta() {
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
    // S_FALSE / RPC_E_CHANGED_MODE are fine: COM is usable either way.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
}

/// Initialises COM for the current thread (single-threaded apartment), as the Shell prefers.
pub fn com_init_sta() {
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
}
