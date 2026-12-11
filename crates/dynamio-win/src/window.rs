//! Turning a plain top-level window into an overlay surface: tool-window, topmost,
//! click-through, rounded corners, and Mica/Acrylic backdrops.

use anyhow::{anyhow, Result};
use dynamio_core::config::Backdrop;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::ffi::c_void;
use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
    DWMWCP_ROUND, DWM_WINDOW_CORNER_PREFERENCE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowLongPtrW, SetForegroundWindow, SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos,
    GWL_EXSTYLE, HWND_NOTOPMOST, HWND_TOPMOST, LWA_ALPHA, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OverlayStyle {
    /// Hide from the taskbar and Alt-Tab.
    pub tool_window: bool,
    pub topmost: bool,
    /// Mouse input passes through to windows below.
    pub click_through: bool,
    /// Clicking never takes keyboard focus.
    pub no_activate: bool,
    pub round_corners: bool,
    pub dark: bool,
    pub backdrop: Backdrop,
    /// RGBA tint for acrylic/blur backdrops on Windows 10.
    pub tint: Option<(u8, u8, u8, u8)>,
}

pub fn hwnd_of(handle: &impl HasWindowHandle) -> Result<HWND> {
    match handle.window_handle().map_err(|e| anyhow!("no window handle: {e}"))?.as_raw() {
        RawWindowHandle::Win32(h) => Ok(HWND(h.hwnd.get() as *mut c_void)),
        other => Err(anyhow!("not a Win32 window: {other:?}")),
    }
}

pub fn apply_overlay_style(handle: &impl HasWindowHandle, style: &OverlayStyle) -> Result<()> {
    let hwnd = hwnd_of(handle)?;
    unsafe {
        let mut ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let mut set = |flag: u32, on: bool| {
            if on { ex |= flag as isize } else { ex &= !(flag as isize) }
        };
        set(WS_EX_TOOLWINDOW.0, style.tool_window);
        set(WS_EX_APPWINDOW.0, !style.tool_window);
        set(WS_EX_NOACTIVATE.0, style.no_activate);
        set(WS_EX_TRANSPARENT.0, style.click_through);
        set(WS_EX_LAYERED.0, style.click_through);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex);
        if style.click_through {
            // A layered window is invisible until its attributes are set.
            SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)?;
        }

        let after = if style.topmost { HWND_TOPMOST } else { HWND_NOTOPMOST };
        SetWindowPos(hwnd, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED)?;

        let corners: DWM_WINDOW_CORNER_PREFERENCE = if style.round_corners { DWMWCP_ROUND } else { DWMWCP_DONOTROUND };
        // Fails harmlessly on Windows 10.
        let _ = set_attr(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE.0 as u32, &corners);
        let dark: i32 = style.dark.into();
        let _ = set_attr(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE.0 as u32, &dark);
        // Windows 11 draws a 1px accent border on borderless windows; we draw our own.
        const DWMWA_BORDER_COLOR: u32 = 34;
        const DWMWA_COLOR_NONE: u32 = 0xFFFF_FFFE;
        let _ = set_attr(hwnd, DWMWA_BORDER_COLOR, &DWMWA_COLOR_NONE);
    }
    apply_backdrop(handle, style.backdrop, style.dark, style.tint);
    Ok(())
}

unsafe fn set_attr<T>(hwnd: HWND, attr: u32, value: &T) -> windows::core::Result<()> {
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE(attr as i32),
            value as *const T as *const c_void,
            std::mem::size_of::<T>() as u32,
        )
    }
}

/// Applies a system backdrop, falling back mica -> acrylic -> blur -> none.
/// Returns the backdrop that actually took effect.
pub fn apply_backdrop(handle: &impl HasWindowHandle, wanted: Backdrop, dark: bool, tint: Option<(u8, u8, u8, u8)>) -> Backdrop {
    use window_vibrancy as wv;
    let _ = wv::clear_mica(handle);
    let _ = wv::clear_acrylic(handle);
    let _ = wv::clear_tabbed(handle);
    let _ = wv::clear_blur(handle);

    let chain: &[Backdrop] = match wanted {
        Backdrop::None => return Backdrop::None,
        Backdrop::Mica => &[Backdrop::Mica, Backdrop::Acrylic, Backdrop::Blur],
        Backdrop::Tabbed => &[Backdrop::Tabbed, Backdrop::Mica, Backdrop::Acrylic, Backdrop::Blur],
        Backdrop::Acrylic => &[Backdrop::Acrylic, Backdrop::Blur],
        Backdrop::Blur => &[Backdrop::Blur],
    };
    for &b in chain {
        let res = match b {
            Backdrop::Mica => wv::apply_mica(handle, Some(dark)),
            Backdrop::Tabbed => wv::apply_tabbed(handle, Some(dark)),
            Backdrop::Acrylic => wv::apply_acrylic(handle, tint),
            Backdrop::Blur => wv::apply_blur(handle, tint),
            Backdrop::None => Ok(()),
        };
        match res {
            Ok(()) => return b,
            Err(e) => log::debug!("backdrop {b:?} unavailable: {e}"),
        }
    }
    log::warn!("no system backdrop available; using plain translucency");
    Backdrop::None
}

/// Whether this window currently has the foreground (keyboard focus).
pub fn is_foreground(handle: &impl HasWindowHandle) -> bool {
    hwnd_of(handle).map(|h| unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() } == h).unwrap_or(false)
}

/// Brings a window to the foreground (allowed right after we receive a hotkey).
pub fn focus(handle: &impl HasWindowHandle) {
    if let Ok(hwnd) = hwnd_of(handle) {
        let _ = unsafe { SetForegroundWindow(hwnd) };
    }
}

/// Puts a (non-topmost) window directly above the desktop: under every app window, over
/// the wallpaper and desktop icons. Used for the wallpaper transition.
pub fn place_above_desktop(handle: &impl HasWindowHandle) {
    use windows::core::w;
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetClassNameW, GetWindow, GW_HWNDPREV, HWND_TOP};
    let Ok(me) = hwnd_of(handle) else { return };
    unsafe {
        let class = |h: HWND| {
            let mut buf = [0u16; 32];
            let n = GetClassNameW(h, &mut buf) as usize;
            String::from_utf16_lossy(&buf[..n])
        };
        let Ok(mut desk) = FindWindowW(w!("Progman"), None) else { return };
        // Older Windows puts a WorkerW (wallpaper / icons) just above Progman: skip those too.
        while let Ok(prev) = GetWindow(desk, GW_HWNDPREV) {
            if prev.is_invalid() || prev == me || class(prev) != "WorkerW" {
                break;
            }
            desk = prev;
        }
        let above = GetWindow(desk, GW_HWNDPREV).ok().filter(|h| !h.is_invalid());
        if above == Some(me) {
            return; // already in place
        }
        let after = above.unwrap_or(HWND_TOP);
        let _ = SetWindowPos(me, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

/// Puts a topmost window back at the top of the topmost band (e.g. after a fullscreen
/// window came to the front), without activating it.
pub fn raise_topmost(handle: &impl HasWindowHandle) {
    if let Ok(h) = hwnd_of(handle) {
        let _ = unsafe { SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
    }
}
