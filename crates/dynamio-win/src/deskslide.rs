//! Desktop switching with a little life: the windows you leave stay exactly where they are,
//! and the next desktop's windows glide in from the side you're heading toward, overshoot a
//! touch and settle back (a small side bounce). The bar and wallpaper never move.
//!
//! Only a short distance is animated, never a full screen: big moves make heavy apps
//! (browsers, Spotify) smear and lag behind. The order is:
//! 1. the next desktop's windows (hidden on their own desktop) are nudged a little to the side;
//! 2. Windows switches;
//! 3. they spring back to their own spots.
//!
//! The tiler is held for the switch so it doesn't "fix" windows mid-bounce, and every window is
//! put back where it was even if the switch never happens.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::HiDpi::{
    GetDpiForSystem, SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, IsIconic, IsZoomed, SetWindowPos, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOOWNERZORDER,
    SWP_NOSIZE, SWP_NOZORDER,
};

static ENABLED: AtomicBool = AtomicBool::new(true);
static BUSY: AtomicBool = AtomicBool::new(false);

/// How far the arriving windows start from home, at 100 % scale.
const NUDGE_PX: f32 = 72.0;
/// The glide home, including the bounce.
const IN: Duration = Duration::from_millis(460);
/// How long to wait for Windows to finish switching before giving up.
const SWITCH_TIMEOUT: Duration = Duration::from_millis(900);

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::SeqCst);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::SeqCst)
}

fn hwnd(h: isize) -> HWND {
    HWND(h as *mut _)
}

fn rect_of(h: isize) -> Option<RECT> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd(h), &mut r).ok()? };
    Some(r)
}

fn move_to(h: isize, x: i32, y: i32) {
    unsafe {
        let _ = SetWindowPos(
            hwnd(h),
            None,
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS,
        );
    }
}

/// cubic-bezier(0.34, 1.56, 0.64, 1): a quick glide that runs about 10 % past home and
/// settles back, the "side bounce".
fn bounce(t: f32) -> f32 {
    let (x1, y1, x2, y2) = (0.34f32, 1.56f32, 0.64f32, 1.0f32);
    let bez = |a: f32, b: f32, s: f32| 3.0 * a * s * (1.0 - s).powi(2) + 3.0 * b * s * s * (1.0 - s) + s.powi(3);
    let t = t.clamp(0.0, 1.0);
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if bez(x1, x2, mid) < t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    bez(y1, y2, (lo + hi) / 2.0)
}

/// Runs `frame(eased progress)` once per display frame for `dur`, ending exactly on 1.0.
fn animate(dur: Duration, mut frame: impl FnMut(f32)) {
    let start = Instant::now();
    loop {
        let t = (start.elapsed().as_secs_f32() / dur.as_secs_f32()).min(1.0);
        frame(bounce(t));
        if t >= 1.0 {
            break;
        }
        unsafe {
            if DwmFlush().is_err() {
                std::thread::sleep(Duration::from_millis(8));
            }
        }
    }
}

/// Switches from desktop `from` to `to` with the bounce-in. `switch` does the actual switch.
/// Blocks until done.
pub(crate) fn run(from: usize, to: usize, switch: impl FnOnce()) {
    if from == to {
        return;
    }
    if BUSY.swap(true, Ordering::SeqCst) {
        switch(); // already animating: don't stack them, just go
        return;
    }
    unsafe {
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let there = crate::desktops::ids().get(to).copied(); // None: a new desktop (starts empty)
    let me = unsafe { GetCurrentProcessId() };

    // The next desktop's app windows. Minimized, maximized and full-screen ones stay put
    // (nudging those would flash a strip of wallpaper at the screen edge).
    let mut inn: Vec<(isize, RECT)> = Vec::new();
    if there.is_some() {
        for h in crate::apps::top_level_windows() {
            if !crate::apps::is_app_window_any_desktop(h, me)
                || !crate::apps::shell_cloaked(h)
                || unsafe { IsIconic(hwnd(h)).as_bool() || IsZoomed(hwnd(h)).as_bool() }
                || crate::apps::is_fullscreen_window(h)
                || !crate::apps::passes_test_filter(h)
            {
                continue;
            }
            if crate::desktops::window_desktop(h) != there {
                continue;
            }
            if let Some(r) = rect_of(h) {
                inn.push((h, r));
            }
        }
    }

    // Heading right (a higher desktop), the new windows arrive from the right.
    let scale = unsafe { GetDpiForSystem() }.max(96) as f32 / 96.0;
    let nudge = (NUDGE_PX * scale).round() as i32;
    let offset = if to > from { nudge } else { -nudge };
    log::debug!("desktop switch {from} -> {to}: {} windows bounce in", inn.len());

    crate::tiling::hold(true);
    for (h, r) in &inn {
        move_to(*h, r.left + offset, r.top);
    }

    switch();
    let waited = Instant::now();
    let arrived = loop {
        if crate::desktops::current().current == to {
            break true;
        }
        if waited.elapsed() > SWITCH_TIMEOUT {
            break false;
        }
        std::thread::sleep(Duration::from_millis(8));
    };

    if arrived {
        animate(IN, |e| {
            for (h, r) in &inn {
                move_to(*h, r.left + (offset as f32 * (1.0 - e)).round() as i32, r.top);
            }
        });
    } else {
        log::warn!("desktop switch {from} -> {to} didn't happen; putting windows back");
    }
    // Exactly home, whatever happened.
    for (h, r) in &inn {
        move_to(*h, r.left, r.top);
    }
    crate::tiling::hold(false);
    BUSY.store(false, Ordering::SeqCst);
}
