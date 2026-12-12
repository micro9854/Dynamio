//! Win + left-drag moves the window under the pointer from anywhere inside it, like
//! Hyprland's SUPER + mouse drag.
//!
//! A low-level mouse hook on its own thread watches for a left click while a Win key is held.
//! That click (and its release) is swallowed so the app underneath never sees it; mouse moves
//! pass through untouched. The hook only records where the window should be: a mover thread
//! puts it there once per display frame, waiting for the app to finish each move, so moves
//! never pile up in a slow app's queue and the window stays under the pointer.
//! Tiled windows go back through the tiler on release (swap with the window dropped on).

use std::cell::Cell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicU32, Ordering};
use std::sync::OnceLock;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LWIN, VK_RWIN};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetAncestor, GetMessageW, GetWindowRect, IsZoomed, PostThreadMessageW,
    SetWindowPos, SetWindowsHookExW, ShowWindowAsync, TranslateMessage, GetWindowPlacement, WINDOWPLACEMENT, UnhookWindowsHookEx, WindowFromPoint, GA_ROOT,
    MSG, MSLLHOOKSTRUCT, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER,
    SW_RESTORE, WH_MOUSE_LL, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_QUIT,
};

static RUNNING: AtomicBool = AtomicBool::new(false);
static THREAD: AtomicU32 = AtomicU32::new(0);
/// The window being dragged (0 = none) and where its top-left should be.
static MOVING: AtomicIsize = AtomicIsize::new(0);
static TX: AtomicI32 = AtomicI32::new(0);
static TY: AtomicI32 = AtomicI32::new(0);
static MOVER: OnceLock<std::thread::Thread> = OnceLock::new();

/// Places the dragged window once per frame until the drag ends.
fn mover() {
    unsafe {
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    loop {
        std::thread::park();
        let h = MOVING.load(Ordering::SeqCst);
        if h == 0 {
            continue;
        }
        let mut last = (i32::MIN, i32::MIN);
        loop {
            let still = MOVING.load(Ordering::SeqCst) == h;
            let t = (TX.load(Ordering::SeqCst), TY.load(Ordering::SeqCst));
            if t != last {
                place(h, t.0, t.1);
                last = t;
            }
            if !still {
                // Released: the window is at its final spot; let the tiler decide what's next.
                crate::tiling::drag(h, false);
                break;
            }
            unsafe {
                let _ = DwmFlush();
            }
        }
    }
}

fn set_target(x: i32, y: i32) {
    TX.store(x, Ordering::SeqCst);
    TY.store(y, Ordering::SeqCst);
}

/// The window being dragged and where the pointer grabbed it (offset from its top-left).
#[derive(Clone, Copy)]
struct Grab {
    dx: i32,
    dy: i32,
}

thread_local! {
    static GRAB: Cell<Option<Grab>> = const { Cell::new(None) };
}

pub fn start() {
    if RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    MOVER.get_or_init(|| std::thread::Builder::new().name("dynamio-windrag-move".into()).spawn(mover).unwrap().thread().clone());
    let _ = std::thread::Builder::new().name("dynamio-windrag".into()).spawn(run);
}

pub fn stop() {
    if !RUNNING.swap(false, Ordering::SeqCst) {
        return;
    }
    let t = THREAD.swap(0, Ordering::SeqCst);
    if t != 0 {
        unsafe {
            let _ = PostThreadMessageW(t, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}

fn win_held() -> bool {
    unsafe { GetAsyncKeyState(VK_LWIN.0 as i32) < 0 || GetAsyncKeyState(VK_RWIN.0 as i32) < 0 }
}

fn window_rect(h: isize) -> Option<RECT> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(HWND(h as *mut c_void), &mut r).ok()? };
    Some(r)
}

/// Starts a drag if the pointer is on a window we may move. Returns true if it did.
fn begin(pt: POINT) -> bool {
    let me = std::process::id();
    let h = unsafe { GetAncestor(WindowFromPoint(pt), GA_ROOT) };
    let h = h.0 as isize;
    if h == 0 || !crate::apps::is_app_window(h, me) || crate::apps::is_fullscreen_window(h) {
        return false;
    }
    let w = HWND(h as *mut c_void);
    let zoomed = unsafe { IsZoomed(w).as_bool() };
    let Some(r) = window_rect(h) else { return false };
    if zoomed {
        // Un-maximize to its normal size under the pointer, keeping the grab point
        // proportionally where it was. Async: a hung app must not stall the mouse.
        let mut wp = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        if unsafe { GetWindowPlacement(w, &mut wp) }.is_err() {
            return false;
        }
        let n = wp.rcNormalPosition;
        let (nw, nh) = (n.right - n.left, n.bottom - n.top);
        let fx = (pt.x - r.left) as f32 / (r.right - r.left).max(1) as f32;
        let dx = (fx * nw as f32) as i32;
        let dy = (pt.y - r.top).clamp(0, nh.max(1) - 1);
        unsafe {
            let _ = ShowWindowAsync(w, SW_RESTORE);
        }
        set_target(pt.x - dx, pt.y - dy);
        GRAB.with(|g| g.set(Some(Grab { dx, dy })));
    } else {
        set_target(r.left, r.top);
        GRAB.with(|g| g.set(Some(Grab { dx: pt.x - r.left, dy: pt.y - r.top })));
        // A tiled window can then be dropped onto another to swap. (A maximized one just
        // goes back to its tile on release.)
        crate::tiling::drag(h, true);
    }
    MOVING.store(h, Ordering::SeqCst);
    if let Some(m) = MOVER.get() {
        m.unpark();
    }
    crate::winkey::mark_chord();
    std::thread::spawn(move || crate::apps::activate(h));
    true
}

fn place(h: isize, x: i32, y: i32) {
    unsafe {
        let _ = SetWindowPos(
            HWND(h as *mut c_void),
            None,
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        );
    }
}

unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        if code >= 0 {
            let m = &*(lparam.0 as *const MSLLHOOKSTRUCT);
            let injected = m.flags & 1 != 0; // LLMHF_INJECTED
            match wparam.0 as u32 {
                WM_LBUTTONDOWN if !injected && win_held() => {
                    if begin(m.pt) {
                        return LRESULT(1); // the app under the pointer never sees this click
                    }
                }
                WM_MOUSEMOVE => {
                    if let Some(g) = GRAB.with(|g| g.get()) {
                        set_target(m.pt.x - g.dx, m.pt.y - g.dy);
                    }
                }
                WM_LBUTTONUP => {
                    if let Some(g) = GRAB.with(|g| g.take()) {
                        set_target(m.pt.x - g.dx, m.pt.y - g.dy);
                        MOVING.store(0, Ordering::SeqCst); // the mover finishes and tells the tiler
                        return LRESULT(1);
                    }
                }
                _ => {}
            }
        }
        CallNextHookEx(None, code, wparam, lparam)
    }
}

fn run() {
    unsafe {
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        THREAD.store(GetCurrentThreadId(), Ordering::SeqCst);
        let module = GetModuleHandleW(None).ok();
        let hk = match SetWindowsHookExW(WH_MOUSE_LL, Some(hook), module.map(Into::into), 0) {
            Ok(h) => h,
            Err(e) => {
                log::warn!("Win+drag unavailable: {e}");
                return;
            }
        };
        log::info!("Win+drag on");
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let _ = UnhookWindowsHookEx(hk);
        log::info!("Win+drag off");
    }
}
