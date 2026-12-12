//! Watches the pointer for two things:
//! * focus follows the mouse: the app window under the pointer gets focus without a click,
//!   once the pointer has rested on it for a moment;
//! * the hover border: the window under the pointer gets a coloured frame (Windows 11's own
//!   DWM border, so it tracks the window exactly), cleared when the pointer leaves it.
//!
//! A light thread samples the pointer every 8 ms. Focus only moves when the pointer itself
//! moved onto a window, so windows sliding under a still pointer (tiling, animations) don't
//! steal focus. It holds off while a mouse button is down (drags, selections), while a menu,
//! Alt+Tab, Start or Dynamio's own launcher is open, while Alt or Win is held, and over
//! fullscreen games. The desktop, the bar and the dock never take focus.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, IsWindowEnabled, VK_LBUTTON, VK_LMENU, VK_LWIN, VK_MBUTTON, VK_RBUTTON, VK_RMENU, VK_RWIN,
    VK_XBUTTON1, VK_XBUTTON2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetAncestor, GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId, WindowFromPoint, GA_ROOT,
    GUITHREADINFO, GUI_INMENUMODE, GUI_INMOVESIZE, GUI_POPUPMENUMODE, GUI_SYSTEMMENUMODE,
};

static RUNNING: AtomicBool = AtomicBool::new(false);
static FOLLOW: AtomicBool = AtomicBool::new(false);
static BORDER: AtomicBool = AtomicBool::new(false);
/// Border colour as a COLORREF (0x00BBGGRR).
static COLOR: AtomicU32 = AtomicU32::new(0x00F0B070);
static DELAY_MS: AtomicU32 = AtomicU32::new(50);
/// Bumped on every start so an old thread notices it was replaced.
static GENERATION: AtomicU32 = AtomicU32::new(0);

const TICK: Duration = Duration::from_millis(8);

/// Starts (or retunes) the pointer watcher. Stops it if both features are off.
pub fn start(follow: bool, delay_ms: u32, border: bool) {
    FOLLOW.store(follow, Ordering::Relaxed);
    BORDER.store(border, Ordering::Relaxed);
    DELAY_MS.store(delay_ms, Ordering::Relaxed);
    if !follow && !border {
        stop();
        return;
    }
    if RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let _ = std::thread::Builder::new().name("dynamio-focus".into()).spawn(move || run(generation));
}

pub fn stop() {
    RUNNING.store(false, Ordering::SeqCst);
}

/// The hover border's colour.
pub fn set_border_color(r: u8, g: u8, b: u8) {
    COLOR.store(r as u32 | (g as u32) << 8 | (b as u32) << 16, Ordering::Relaxed);
}

/// DWMWA_BORDER_COLOR; Windows 10 ignores it.
const DWMWA_BORDER_COLOR: u32 = 34;
const DWMWA_COLOR_DEFAULT: u32 = 0xFFFF_FFFF;

fn set_border(h: isize, color: u32) {
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};
    if h == 0 {
        return;
    }
    unsafe {
        let _ = DwmSetWindowAttribute(
            windows::Win32::Foundation::HWND(h as *mut std::ffi::c_void),
            DWMWINDOWATTRIBUTE(DWMWA_BORDER_COLOR as i32),
            &color as *const u32 as *const std::ffi::c_void,
            4,
        );
    }
}

fn down(vk: u16) -> bool {
    unsafe { GetAsyncKeyState(vk as i32) < 0 }
}

/// Shell surfaces that, while in front, mean "the user is doing something else".
fn busy_shell(class: &str) -> bool {
    matches!(
        class,
        "MultitaskingViewFrame"          // Alt+Tab, Task View
            | "XamlExplorerHostIslandWindow" // Alt+Tab (Windows 11), snap layouts
            | "ForegroundStaging"
            | "Windows.UI.Core.CoreWindow"   // Start, search, notification centre, quick settings
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "TaskListThumbnailWnd"
            | "NotifyIconOverflowWindow"
            | "#32768" // a popup menu
    )
}

/// The app window under (x, y), or 0 if it's the desktop, a shell surface or one of ours.
fn window_at(x: i32, y: i32, me: u32) -> isize {
    unsafe {
        let w = WindowFromPoint(POINT { x, y });
        if w.is_invalid() {
            return 0;
        }
        let root = GetAncestor(w, GA_ROOT);
        let h = root.0 as isize;
        if h == 0
            || !crate::apps::is_app_window(h, me)
            || !IsWindowEnabled(root).as_bool()
            || !crate::apps::passes_test_filter(h)
        {
            return 0; // also: a window disabled behind its own modal dialog
        }
        h
    }
}

/// True when moving focus now would interrupt something.
fn hold_off(fg: HWND, me: u32) -> bool {
    if [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2, VK_LMENU, VK_RMENU, VK_LWIN, VK_RWIN]
        .iter()
        .any(|k| down(k.0))
    {
        return true;
    }
    if fg.is_invalid() {
        return false;
    }
    let fgh = fg.0 as isize;
    if crate::apps::pid_of(fgh) == me || busy_shell(&crate::apps::class_of(fgh)) {
        return true;
    }
    unsafe {
        let tid = GetWindowThreadProcessId(fg, None);
        let mut gi = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        if GetGUIThreadInfo(tid, &mut gi).is_ok() {
            let busy = GUI_INMENUMODE | GUI_POPUPMENUMODE | GUI_SYSTEMMENUMODE | GUI_INMOVESIZE;
            if gi.flags.0 & busy.0 != 0 || !gi.hwndCapture.is_invalid() || !gi.hwndMenuOwner.is_invalid() {
                return true;
            }
        }
    }
    crate::apps::foreground_is_fullscreen(me)
}

fn run(generation: u32) {
    unsafe {
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let me = std::process::id();
    let mut last_pos = crate::apps::cursor_pos();
    // The window the pointer moved onto, and since when.
    let mut candidate: isize = 0;
    let mut since = Instant::now();
    let mut done: isize = 0;
    // The window wearing the border, and the colour it got.
    let mut bordered: (isize, u32) = (0, DWMWA_COLOR_DEFAULT);
    let mut hovered: isize = 0;
    let mut ticks: u32 = 0;
    log::info!("pointer watcher on");
    while RUNNING.load(Ordering::SeqCst) && GENERATION.load(Ordering::SeqCst) == generation {
        std::thread::sleep(TICK);
        ticks = ticks.wrapping_add(1);
        // The border follows the window under the pointer, re-checked now and then even when
        // the pointer is still (windows slide around it when tiling rearranges).
        if BORDER.load(Ordering::Relaxed) && ticks % 12 == 0 {
            let (x, y) = crate::apps::cursor_pos();
            hovered = window_at(x, y, me);
        }
        let want = if BORDER.load(Ordering::Relaxed) && hovered != 0 {
            (hovered, COLOR.load(Ordering::Relaxed))
        } else {
            (0, DWMWA_COLOR_DEFAULT)
        };
        if want != bordered {
            if bordered.0 != want.0 {
                set_border(bordered.0, DWMWA_COLOR_DEFAULT);
            }
            set_border(want.0, want.1);
            bordered = want;
        }
        let pos = crate::apps::cursor_pos();
        if pos != last_pos {
            last_pos = pos;
            let w = window_at(pos.0, pos.1, me);
            hovered = w;
            if w != candidate {
                candidate = w;
                since = Instant::now();
                done = 0;
            }
        }
        if candidate == 0 || done == candidate || !FOLLOW.load(Ordering::Relaxed) {
            continue;
        }
        if since.elapsed() < Duration::from_millis(DELAY_MS.load(Ordering::Relaxed) as u64) {
            continue;
        }
        let fg = unsafe { GetForegroundWindow() };
        let fg_root = unsafe { GetAncestor(fg, GA_ROOT) };
        if fg_root.0 as isize == candidate || fg.0 as isize == candidate {
            done = candidate;
            continue;
        }
        if hold_off(fg, me) {
            continue; // try again next tick, once the menu/drag/etc. is over
        }
        // Still under the pointer? (It may have closed or moved away.)
        if window_at(pos.0, pos.1, me) != candidate {
            candidate = 0;
            continue;
        }
        crate::apps::activate(candidate);
        done = candidate;
    }
    set_border(bordered.0, DWMWA_COLOR_DEFAULT);
    log::info!("pointer watcher off");
}
