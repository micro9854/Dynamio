//! macOS-style "genie" minimize: when a window minimizes, its image bends and slides into
//! its dock icon.
//!
//! A thread owns a click-through, content-less overlay window and a WinEvent hook for
//! EVENT_SYSTEM_MINIMIZESTART. On each minimize it streams the window's DWM thumbnail (the
//! same live image Alt+Tab uses, which DWM keeps for minimized windows) onto the overlay as
//! thin horizontal strips, and moves each strip along the genie curve once per composition
//! frame (`DwmFlush`). Windows' own minimize animation is switched off while this runs, for
//! this session only, and switched back on by [`stop`].

use crate::monitor::Rect;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::{Mutex, Once};
use std::time::{Duration, Instant};
use windows::core::w;
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmFlush, DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties, DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION,
    DWM_TNP_RECTSOURCE, DWM_TNP_VISIBLE,
};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromRect, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, GetSystemMetrics, GetWindowLongW,
    GetWindowPlacement, GetWindowThreadProcessId, PostThreadMessageW, RegisterClassW, SetWindowPos, ShowWindow,
    SystemParametersInfoW, TranslateMessage, ANIMATIONINFO, EVENT_SYSTEM_MINIMIZESTART, GWL_EXSTYLE, GWL_STYLE,
    HWND_TOPMOST, MSG, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
    SPI_GETANIMATION, SPI_SETANIMATION, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    WINDOWPLACEMENT, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_QUIT, WNDCLASSW, WPF_RESTORETOMAXIMIZED,
    WS_CHILD, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
    WS_POPUP,
};

/// Where each app window should fly to (screen px), keyed by HWND. Windows not listed fly
/// to [`set_fallback`]'s point.
static TARGETS: Mutex<Option<HashMap<isize, Rect>>> = Mutex::new(None);
static FALLBACK: Mutex<Option<Rect>> = Mutex::new(None);
/// Our dock: the overlay sits just below it, so windows disappear into the dock.
static DOCK: AtomicIsize = AtomicIsize::new(0);
static THREAD: AtomicU32 = AtomicU32::new(0);
static RUNNING: AtomicBool = AtomicBool::new(false);
static OVERLAY: AtomicIsize = AtomicIsize::new(0);
/// Windows' own minimize-animation setting before we turned it off.
static NATIVE_WAS_ON: AtomicBool = AtomicBool::new(false);

const DURATION: Duration = Duration::from_millis(520);

pub fn set_targets(map: HashMap<isize, Rect>) {
    *TARGETS.lock().unwrap() = Some(map);
}

/// Where windows that have no dock icon (or a hidden dock) go: usually the screen's bottom centre.
pub fn set_fallback(r: Rect) {
    *FALLBACK.lock().unwrap() = Some(r);
}

pub fn set_dock(hwnd: isize) {
    DOCK.store(hwnd, Ordering::Relaxed);
}

/// Starts the effect (idempotent).
pub fn start() {
    if RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    set_native_animation(false);
    std::thread::Builder::new()
        .name("dynamio-genie".into())
        .spawn(run)
        .ok();
}

/// Stops the effect and gives Windows its own minimize animation back.
pub fn stop() {
    if !RUNNING.swap(false, Ordering::SeqCst) {
        return;
    }
    let t = THREAD.load(Ordering::SeqCst);
    if t != 0 {
        unsafe {
            let _ = PostThreadMessageW(t, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
    set_native_animation(true);
}

fn native_animation() -> bool {
    let mut ai = ANIMATIONINFO { cbSize: std::mem::size_of::<ANIMATIONINFO>() as u32, iMinAnimate: 0 };
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETANIMATION, ai.cbSize, Some(&mut ai as *mut _ as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
    }
    ai.iMinAnimate != 0
}

/// `on = false` remembers the current setting; `on = true` restores it. Applied to the
/// session only (not saved), so a crash can't leave it off past sign-out.
fn set_native_animation(on: bool) {
    let target = if on {
        NATIVE_WAS_ON.load(Ordering::SeqCst)
    } else {
        NATIVE_WAS_ON.store(native_animation(), Ordering::SeqCst);
        false
    };
    let mut ai = ANIMATIONINFO { cbSize: std::mem::size_of::<ANIMATIONINFO>() as u32, iMinAnimate: target as i32 };
    unsafe {
        let _ = SystemParametersInfoW(SPI_SETANIMATION, ai.cbSize, Some(&mut ai as *mut _ as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
    }
}

unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, w, l) }
}

fn virtual_screen() -> Rect {
    unsafe {
        Rect {
            x: GetSystemMetrics(SM_XVIRTUALSCREEN),
            y: GetSystemMetrics(SM_YVIRTUALSCREEN),
            w: GetSystemMetrics(SM_CXVIRTUALSCREEN),
            h: GetSystemMetrics(SM_CYVIRTUALSCREEN),
        }
    }
}

fn run() {
    unsafe {
        THREAD.store(windows::Win32::System::Threading::GetCurrentThreadId(), Ordering::SeqCst);
        let inst = GetModuleHandleW(None).unwrap_or_default();
        static REG: Once = Once::new();
        REG.call_once(|| {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: inst.into(),
                lpszClassName: w!("DynamioGenie"),
                ..Default::default()
            };
            RegisterClassW(&wc);
        });
        let v = virtual_screen();
        let Ok(overlay) = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
            w!("DynamioGenie"),
            w!("Dynamio Genie"),
            WS_POPUP,
            v.x,
            v.y,
            v.w,
            v.h,
            None,
            None,
            Some(inst.into()),
            None,
        ) else {
            log::warn!("genie: no overlay window");
            return;
        };
        OVERLAY.store(overlay.0 as isize, Ordering::SeqCst);
        let hook = SetWinEventHook(
            EVENT_SYSTEM_MINIMIZESTART,
            EVENT_SYSTEM_MINIMIZESTART,
            None,
            Some(on_event),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let _ = UnhookWinEvent(hook);
        let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(overlay);
        OVERLAY.store(0, Ordering::SeqCst);
        THREAD.store(0, Ordering::SeqCst);
    }
}

unsafe extern "system" fn on_event(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if id_object != 0 || id_child != 0 || hwnd.is_invalid() {
        return;
    }
    unsafe {
        // Only real top-level app windows (not tool windows or children).
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if style & WS_CHILD.0 != 0 || ex & WS_EX_TOOLWINDOW.0 != 0 {
            return;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == std::process::id() {
            return;
        }
    }
    let Some(from) = normal_rect(hwnd) else { return };
    let to = TARGETS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&(hwnd.0 as isize)).copied())
        .or(*FALLBACK.lock().unwrap());
    let Some(to) = to else { return };
    play(hwnd, from, to);
}

/// Where the window was on screen before it minimized (its restored, or maximized, rect).
fn normal_rect(hwnd: HWND) -> Option<Rect> {
    unsafe {
        let mut wp = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        GetWindowPlacement(hwnd, &mut wp).ok()?;
        let n = wp.rcNormalPosition;
        let mon = MonitorFromRect(&n, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(mon, &mut mi).as_bool() {
            return None;
        }
        let (work, full) = (mi.rcWork, mi.rcMonitor);
        if wp.flags.0 & WPF_RESTORETOMAXIMIZED.0 != 0 {
            // A maximized window's visible part is the work area.
            return Some(Rect { x: work.left, y: work.top, w: work.right - work.left, h: work.bottom - work.top });
        }
        // Placement is in workspace coordinates: relative to the work area.
        let (dx, dy) = (work.left - full.left, work.top - full.top);
        Some(Rect { x: n.left + dx, y: n.top + dy, w: n.right - n.left, h: n.bottom - n.top })
    }
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 }
}

/// One frame of the genie: for each strip of the source (top to bottom), where it is drawn
/// as (left, top, right, bottom). `p` runs 0..1.
///
/// The window's sides follow a neck: an S-curve from the window's own edges down to the
/// icon's edges. First the neck forms (the bottom of the window bends in toward the icon);
/// then the content pours down through it, bottom rows first, each row taking the neck's
/// width at the height it has reached, and piles into the icon.
pub fn layout(from: Rect, to: Rect, p: f32, strips: usize) -> Vec<(f32, f32, f32, f32)> {
    let bend = ease_in_out(p / 0.4);
    // Pouring accelerates into the icon and lands right at the end (no hang at the bottom).
    let pour = ((p - 0.12) / 0.88).clamp(0.0, 1.0).powf(1.7);
    let (ft, fh) = (from.y as f32, from.h as f32);
    let (tt, th) = (to.y as f32, to.h as f32);
    let (fl, fr) = (from.x as f32, (from.x + from.w) as f32);
    let (tl, tr) = (to.x as f32, (to.x + to.w) as f32);
    // The neck runs from the window's top edge to the icon's top edge.
    let neck = (tt - ft).max(1.0);
    let lead = 0.6; // how far the bottom rows run ahead of the top ones
    let y_of = |s: f32| {
        let r = (pour * (1.0 + lead) - (1.0 - s) * lead).clamp(0.0, 1.0);
        (ft + s * fh) + ((tt + s * th) - (ft + s * fh)) * r
    };
    let edges = |y: f32| {
        let u = ((y - ft) / neck).clamp(0.0, 1.0);
        let k = smooth(0.0, 1.0, u) * bend.max(if y >= tt { 1.0 } else { 0.0 });
        (fl + (tl - fl) * k, fr + (tr - fr) * k)
    };
    (0..strips)
        .map(|k| {
            let y0 = y_of(k as f32 / strips as f32);
            let y1 = y_of((k + 1) as f32 / strips as f32);
            let (l, r) = edges((y0 + y1) / 2.0);
            (l, y0, r, y1)
        })
        .collect()
}

fn play(src: HWND, from: Rect, to: Rect) {
    let overlay = HWND(OVERLAY.load(Ordering::SeqCst) as _);
    if overlay.is_invalid() || from.w <= 0 || from.h <= 0 {
        return;
    }
    let v = virtual_screen();
    unsafe {
        // Thin strips keep the curved edges smooth and the text from stepping.
        let strips = (from.h as usize / 5).clamp(32, 160);
        let thumbs: Vec<isize> = (0..strips).filter_map(|_| DwmRegisterThumbnail(overlay, src).ok()).collect();
        if thumbs.len() != strips {
            thumbs.iter().for_each(|&t| {
                let _ = DwmUnregisterThumbnail(t);
            });
            return;
        }
        let size = DwmQueryThumbnailSourceSize(thumbs[0]).unwrap_or_default();
        let (sw, sh) = (size.cx.max(1) as f32, size.cy.max(1) as f32);
        // The window's rect includes invisible resize borders (left, right, bottom) that its
        // image doesn't: start the animation exactly where the visible window was.
        let from = if from.w > size.cx && size.cx > 0 {
            Rect { x: from.x + (from.w - size.cx) / 2, y: from.y, w: size.cx, h: size.cy.min(from.h) }
        } else {
            from
        };
        log::debug!("genie: {}x{} source -> {} strips, {from:?} -> {to:?}", size.cx, size.cy, strips);
        // Just below the dock, above everything else.
        let dock = DOCK.load(Ordering::Relaxed);
        let after = if dock != 0 { HWND(dock as _) } else { HWND_TOPMOST };
        let mut shown = false;
        let start = Instant::now();
        loop {
            let p = (start.elapsed().as_secs_f32() / DURATION.as_secs_f32()).min(1.0);
            let rows = layout(from, to, p, strips);
            let fade = 1.0 - smooth(0.94, 1.0, p);
            for (k, (&t, &(l, y0, r, y1))) in thumbs.iter().zip(rows.iter()).enumerate() {
                let src_rect = RECT {
                    left: 0,
                    top: (sh * k as f32 / strips as f32).round() as i32,
                    right: sw as i32,
                    bottom: (sh * (k + 1) as f32 / strips as f32).round() as i32,
                };
                let dest = RECT {
                    left: (l - v.x as f32).round() as i32,
                    top: (y0 - v.y as f32).round() as i32,
                    right: (r - v.x as f32).round() as i32,
                    // Rows meet exactly (rounded the same way), so no seams and no doubled lines.
                    bottom: (y1 - v.y as f32).round() as i32,
                };
                let props = DWM_THUMBNAIL_PROPERTIES {
                    dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE | DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
                    rcDestination: dest,
                    rcSource: src_rect,
                    opacity: (255.0 * fade) as u8,
                    fVisible: BOOL::from(dest.bottom > dest.top && dest.right > dest.left),
                    fSourceClientAreaOnly: BOOL::from(false),
                };
                let _ = DwmUpdateThumbnailProperties(t, &props);
            }
            // Show the overlay only once the first frame is in place (no flash of a blank frame).
            if !shown {
                let _ = SetWindowPos(overlay, Some(after), v.x, v.y, v.w, v.h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
                shown = true;
            }
            // Wait for the compositor's next frame, so motion is paced to the display.
            if DwmFlush().is_err() {
                std::thread::sleep(Duration::from_millis(8));
            }
            if p >= 1.0 {
                break;
            }
        }
        for t in thumbs {
            let _ = DwmUnregisterThumbnail(t);
        }
        let _ = ShowWindow(overlay, SW_HIDE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `GENIE_DUMP=path cargo test -p dynamio-win dump_frames -- --ignored` writes frames as JSON
    /// for looking at the motion offline.
    #[test]
    #[ignore]
    fn dump_frames() {
        let from = Rect { x: 360, y: 160, w: 1000, h: 640 };
        let to = Rect { x: 1100, y: 1010, w: 44, h: 44 };
        let frames: Vec<String> = (0..=30)
            .map(|i| {
                let rows = layout(from, to, i as f32 / 30.0, 128);
                let r: Vec<String> = rows.iter().map(|(l, t, r, b)| format!("[{l:.1},{t:.1},{r:.1},{b:.1}]")).collect();
                format!("[{}]", r.join(","))
            })
            .collect();
        std::fs::write(std::env::var("GENIE_DUMP").unwrap(), format!("[{}]", frames.join(","))).unwrap();
    }

    #[test]
    fn genie_starts_on_the_window_and_ends_in_the_icon() {
        let from = Rect { x: 100, y: 100, w: 800, h: 600 };
        let to = Rect { x: 900, y: 1000, w: 48, h: 48 };
        let a = layout(from, to, 0.0, 10);
        assert!((a[0].0 - 100.0).abs() < 0.5 && (a[0].1 - 100.0).abs() < 0.5);
        assert!((a[9].2 - 900.0).abs() < 0.5 && (a[9].3 - 700.0).abs() < 0.5);
        let z = layout(from, to, 1.0, 10);
        for (l, y0, r, y1) in z {
            assert!(l >= 899.5 && r <= 948.5 && y0 >= 999.5 && y1 <= 1048.5, "{l} {y0} {r} {y1}");
        }
    }
}
