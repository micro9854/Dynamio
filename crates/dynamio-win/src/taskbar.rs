//! Hiding the Windows taskbar while the dock runs, and always putting it back.
//!
//! Hiding = auto-hide on (frees the work area) + the taskbar windows hidden. The original
//! auto-hide state is saved to a marker file first, so if Dynamio is ever killed without
//! cleaning up, the next start (or `restore_if_needed`) puts things back.

use dynamio_core::config::TaskbarMode;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::Shell::{SHAppBarMessage, ABM_GETSTATE, ABM_SETSTATE, ABS_AUTOHIDE, APPBARDATA};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, IsWindowVisible, ShowWindow, SW_HIDE, SW_SHOWNA};

static MARKER: Mutex<Option<PathBuf>> = Mutex::new(None);

fn taskbars() -> Vec<HWND> {
    let mut out = Vec::new();
    unsafe {
        // Not FindWindow: Dynamio's tray host has the same class and sits in front of it.
        if let Some(h) = crate::tray::real_tray() {
            out.push(h);
        }
        let mut after: Option<HWND> = None;
        while let Ok(h) = FindWindowExW(None, after, w!("Shell_SecondaryTrayWnd"), None) {
            if h.is_invalid() {
                break;
            }
            out.push(h);
            after = Some(h);
        }
    }
    out
}

fn abd(hwnd: HWND) -> APPBARDATA {
    APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, hWnd: hwnd, ..Default::default() }
}

fn get_state() -> u32 {
    let Some(&tray) = taskbars().first() else { return 0 };
    let mut d = abd(tray);
    let _aside = crate::tray::StepAside::new();
    unsafe { SHAppBarMessage(ABM_GETSTATE, &mut d) as u32 }
}

fn set_state(state: u32) {
    let Some(&tray) = taskbars().first() else { return };
    let mut d = abd(tray);
    d.lParam = LPARAM(state as isize);
    let _aside = crate::tray::StepAside::new();
    unsafe {
        SHAppBarMessage(ABM_SETSTATE, &mut d);
    }
}

/// Where the original state is remembered. Call once at startup.
pub fn init(marker: &Path) {
    *MARKER.lock().unwrap() = Some(marker.to_path_buf());
}

fn marker() -> Option<PathBuf> {
    MARKER.lock().unwrap().clone()
}

/// Undoes a hide left over from a previous run that didn't exit cleanly.
pub fn restore_if_needed() {
    if marker().is_some_and(|m| m.exists()) {
        log::warn!("restoring the Windows taskbar left hidden by a previous run");
        show();
    }
}

fn save_original() {
    if let Some(m) = marker() {
        if !m.exists() {
            let _ = std::fs::write(&m, get_state().to_string());
        }
    }
}

/// Puts the taskbar in `mode`. The user's original state is saved first so `show`
/// (called on quit) can always put it back.
pub fn apply(mode: TaskbarMode) {
    save_original();
    match mode {
        TaskbarMode::Visible => {
            set_state(get_state() & !ABS_AUTOHIDE);
            show_windows();
        }
        TaskbarMode::AutoHide => {
            set_state(get_state() | ABS_AUTOHIDE);
            show_windows();
        }
        TaskbarMode::Hidden => {
            set_state(get_state() | ABS_AUTOHIDE);
            keep_hidden();
        }
    }
}

pub fn hide() {
    apply(TaskbarMode::Hidden);
}

fn show_windows() {
    for h in taskbars() {
        unsafe {
            if !IsWindowVisible(h).as_bool() {
                let _ = ShowWindow(h, SW_SHOWNA);
            }
        }
    }
}
/// Re-hides the taskbar if Explorer brought it back (it does on some shell events).
pub fn keep_hidden() {
    for h in taskbars() {
        unsafe {
            if IsWindowVisible(h).as_bool() {
                let _ = ShowWindow(h, SW_HIDE);
            }
        }
    }
}

/// Shows the taskbar and restores the user's original auto-hide setting.
pub fn show() {
    let original = marker()
        .and_then(|m| {
            let s = std::fs::read_to_string(&m).ok();
            let _ = std::fs::remove_file(&m);
            s
        })
        .and_then(|s| s.trim().parse::<u32>().ok());
    if let Some(state) = original {
        set_state(state);
    }
    for h in taskbars() {
        unsafe {
            let _ = ShowWindow(h, SW_SHOWNA);
        }
    }
}
