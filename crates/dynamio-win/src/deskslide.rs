//! Hyprland-style desktop switching: the windows slide out sideways, the new desktop's windows
//! slide in from the other side, and the bar and wallpaper stay where they are.
//!
//! Windows only ever shows one virtual desktop, so the two halves run one after the other:
//! 1. this desktop's windows slide off screen (fast, on Hyprland's curve);
//! 2. the next desktop's windows (hidden, on their own desktop) are parked just off the other
//!    edge, and Windows switches while nothing is in view;
//! 3. they slide in and settle with the slightest overshoot;
//! 4. the windows left behind (hidden now) go back to exactly where they were.
//!
//! The tiler is held for the whole switch so it doesn't "fix" windows mid-slide, and every
//! window is put back where it was even if the switch never happens.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, GetWindowRect, IsIconic, SetWindowPos, SM_CXVIRTUALSCREEN, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE,
    SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER,
};

static ENABLED: AtomicBool = AtomicBool::new(true);
static BUSY: AtomicBool = AtomicBool::new(false);

/// Slide-out and slide-in lengths. Out is short (the old windows just get out of the way);
/// in carries the overshoot.
const OUT: Duration = Duration::from_millis(150);
const IN: Duration = Duration::from_millis(320);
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

/// Runs `frame(eased progress)` once per display frame for `dur`, ending exactly on 1.0.
fn animate(dur: Duration, mut frame: impl FnMut(f32)) {
    let start = Instant::now();
    loop {
        let t = (start.elapsed().as_secs_f32() / dur.as_secs_f32()).min(1.0);
        frame(crate::tiling::ease(t));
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

/// Switches from desktop `from` to `to` with the slide. `switch` does the actual switch
/// (it's sent while this desktop's windows are out of view). Blocks until done.
pub(crate) fn run(from: usize, to: usize, switch: impl FnOnce()) {
    if from == to {
        return;
    }
    if BUSY.swap(true, Ordering::SeqCst) {
        switch(); // already sliding: don't stack animations, just go
        return;
    }
    unsafe {
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let ids = crate::desktops::ids();
    let here = ids.get(from).copied();
    let there = ids.get(to).copied(); // None: a desktop that doesn't exist yet (it starts empty)
    let me = unsafe { GetCurrentProcessId() };

    // Who moves: app windows on this desktop (shown) and on the next one (hidden). Minimized
    // and full-screen windows stay put.
    let mut out: Vec<(isize, RECT)> = Vec::new();
    let mut inn: Vec<(isize, RECT)> = Vec::new();
    for h in crate::apps::top_level_windows() {
        if !crate::apps::is_app_window_any_desktop(h, me)
            || unsafe { IsIconic(hwnd(h)).as_bool() }
            || crate::apps::is_fullscreen_window(h)
            || !crate::apps::passes_test_filter(h)
        {
            continue;
        }
        let Some(r) = rect_of(h) else { continue };
        let desk = crate::desktops::window_desktop(h);
        if desk.is_some() && desk == here && !crate::apps::is_cloaked(h) {
            out.push((h, r));
        } else if desk.is_some() && desk == there && crate::apps::shell_cloaked(h) {
            inn.push((h, r));
        }
    }

    // Going right (a higher desktop) the windows leave to the left and the new ones come in
    // from the right, like Hyprland. A full virtual-screen width clears every monitor.
    let width = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) }.max(1);
    let shift = if to > from { -width } else { width };
    log::debug!("desktop slide {from} -> {to}: {} out, {} in", out.len(), inn.len());

    crate::tiling::hold(true);
    animate(OUT, |e| {
        for (h, r) in &out {
            move_to(*h, r.left + (shift as f32 * e).round() as i32, r.top);
        }
    });
    for (h, r) in &inn {
        move_to(*h, r.left - shift, r.top);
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
                move_to(*h, r.left - (shift as f32 * (1.0 - e)).round() as i32, r.top);
            }
        });
    } else {
        log::warn!("desktop switch {from} -> {to} didn't happen; putting windows back");
        for (h, r) in &inn {
            move_to(*h, r.left, r.top);
        }
    }
    // Back where they were, on the desktop we left (hidden now, unless the switch failed).
    for (h, r) in &out {
        move_to(*h, r.left, r.top);
    }
    crate::tiling::hold(false);
    BUSY.store(false, Ordering::SeqCst);
}
