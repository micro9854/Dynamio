//! Primary monitor geometry and DPI.

use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTOPRIMARY};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MonitorInfo {
    /// Full monitor area in physical pixels.
    pub full: Rect,
    /// Area excluding the taskbar and other app bars.
    pub work: Rect,
    /// DPI scale (1.0 == 96 DPI).
    pub scale: f32,
}

/// Physical-pixel values are only correct once the process is DPI-aware
/// (winit makes it per-monitor-v2 aware when the first window is created).
pub fn primary_monitor() -> MonitorInfo {
    unsafe {
        let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(hmon, &mut mi);
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let r = |r: windows::Win32::Foundation::RECT| Rect { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top };
        MonitorInfo { full: r(mi.rcMonitor), work: r(mi.rcWork), scale: dx as f32 / 96.0 }
    }
}
