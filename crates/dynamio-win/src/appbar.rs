//! Registering a window as an AppBar so Windows shrinks the work area around it —
//! maximized windows then stop at the bar instead of sliding underneath.

use crate::monitor::Rect;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::Shell::{
    SHAppBarMessage, ABE_BOTTOM, ABE_TOP, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, APPBARDATA,
};
use windows::Win32::UI::WindowsAndMessaging::WM_USER;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Top,
    Bottom,
}

fn data(hwnd: HWND) -> APPBARDATA {
    APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        hWnd: hwnd,
        uCallbackMessage: WM_USER + 0x4D,
        ..Default::default()
    }
}

/// Reserves `thickness` physical pixels along `edge` of `monitor` (full monitor rect).
/// Returns the reserved rectangle. Safe to call again to change the thickness.
pub fn reserve(hwnd: HWND, edge: Edge, monitor: Rect, thickness: i32) -> Rect {
    let mut abd = data(hwnd);
    unsafe {
        // ABM_NEW fails harmlessly if already registered.
        SHAppBarMessage(ABM_NEW, &mut abd);
        abd.uEdge = match edge {
            Edge::Top => ABE_TOP,
            Edge::Bottom => ABE_BOTTOM,
        };
        abd.rc = RECT { left: monitor.x, top: monitor.y, right: monitor.x + monitor.w, bottom: monitor.y + monitor.h };
        SHAppBarMessage(ABM_QUERYPOS, &mut abd);
        match edge {
            Edge::Top => abd.rc.bottom = abd.rc.top + thickness,
            Edge::Bottom => abd.rc.top = abd.rc.bottom - thickness,
        }
        SHAppBarMessage(ABM_SETPOS, &mut abd);
    }
    let r = abd.rc;
    Rect { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top }
}

/// Gives the reserved space back.
pub fn release(hwnd: HWND) {
    let mut abd = data(hwnd);
    unsafe {
        SHAppBarMessage(ABM_REMOVE, &mut abd);
    }
}
