//! Hyprland-style tiling: app windows are laid out in a dwindle tree per monitor (see
//! `dynamio_core::tiling`) and slide into their tiles.
//!
//! A thread owns all the state. WinEvent hooks tell it when windows appear, vanish,
//! minimize, maximize, move between virtual desktops or get dragged; each burst of events
//! leads to one "reconcile": list the windows that should tile, update the trees, and
//! animate every window whose tile changed. Animation runs on the same thread, one
//! `SetWindowPos` per window per display frame (paced by `DwmFlush`), asynchronous so a
//! slow app can't stall the others. Events that arrive mid-animation retarget it smoothly.
//!
//! Maximized and fullscreen windows keep their tile but are left where they are, so
//! restoring them puts them back. Dialogs, fixed-size, always-on-top and elevated windows
//! (which we may not move) float. Drag a tiled window onto another to swap them; drag an
//! edge to resize the split live.

use dynamio_core::tiling::{neighbour, Dir, Dwindle, Gaps, Rect};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::BOOL;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmFlush, DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, HDC, HMONITOR, MONITORINFO,
    MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThreadId, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::HiDpi::{
    GetDpiForMonitor, SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, MDT_EFFECTIVE_DPI,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetForegroundWindow, GetMessageW, GetWindowLongPtrW, GetWindowRect, IsIconic, IsZoomed,
    PeekMessageW, PostThreadMessageW, SetCursorPos, SetWindowPos, ShowWindow, TranslateMessage, GWL_EXSTYLE,
    GWL_STYLE, MSG, PM_NOREMOVE, PM_REMOVE, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOZORDER,
    SW_MAXIMIZE, SW_RESTORE, SW_SHOWNOACTIVATE, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_APP, WM_QUIT,
    WS_EX_TOPMOST, WS_THICKFRAME,
};

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// Gap at the screen edge and between windows, in logical px (scaled per monitor).
    pub gaps_out: u32,
    pub gaps_in: u32,
    pub animation_ms: u32,
    /// Exe-name patterns (`*` wildcards, case-insensitive) that always float.
    pub float_apps: Vec<String>,
    /// Move the pointer onto the window that keyboard shortcuts focus (keeps
    /// focus-follows-mouse from snapping focus back).
    pub warp_cursor: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmd {
    Focus(Dir),
    Swap(Dir),
    Grow(Dir),
    ToggleFloat,
    ToggleSplit,
    ToggleMaximize,
}

static RUNNING: AtomicBool = AtomicBool::new(false);
static THREAD: AtomicU32 = AtomicU32::new(0);
static SETTINGS: Mutex<Option<Settings>> = Mutex::new(None);
static CMDS: Mutex<Vec<Cmd>> = Mutex::new(Vec::new());
/// Drags done by Dynamio itself (Win+drag), which fire no move/size events: (hwnd, started).
static DRAGS: Mutex<Vec<(isize, bool)>> = Mutex::new(Vec::new());
/// Set while something else (the desktop slide) is moving windows: events wait until it's over.
static HOLD: AtomicBool = AtomicBool::new(false);

/// "Something is queued": events, commands or new settings.
const WM_WAKE: u32 = WM_APP + 0x31;
/// How far one Grow shortcut moves an edge, as a share of the split.
const GROW_STEP: f32 = 0.05;
/// Re-placements allowed for one target before we accept where the window insists on being
/// (apps with a minimum size larger than their tile).
const MAX_PUSHES: u8 = 3;

/// Starts tiling, or applies new settings if it already runs.
pub fn start(settings: Settings) {
    *SETTINGS.lock().unwrap() = Some(settings);
    if RUNNING.swap(true, Ordering::SeqCst) {
        wake();
        return;
    }
    let _ = std::thread::Builder::new().name("dynamio-tiling".into()).spawn(run);
}

/// Stops tiling. Windows stay where they are.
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

pub fn is_running() -> bool {
    RUNNING.load(Ordering::SeqCst)
}

/// Turns tiling off, or back on with the last settings. Returns whether it is now on.
pub fn toggle() -> bool {
    if is_running() {
        stop();
        false
    } else {
        let s = SETTINGS.lock().unwrap().clone();
        match s {
            Some(s) => {
                start(s);
                true
            }
            None => false,
        }
    }
}

/// Runs a shortcut's action (safe to call from the keyboard hook: it only queues it).
pub fn command(c: Cmd) {
    if !is_running() {
        return;
    }
    CMDS.lock().unwrap().push(c);
    wake();
}

/// A window drag that Windows doesn't report (Win+drag): treat it like a title-bar drag,
/// so a tiled window swaps with the one it's dropped on, or returns to its tile.
/// Holds the tiler still while another part of Dynamio moves windows on purpose (the desktop
/// slide); releasing it catches up on everything that happened meanwhile.
pub fn hold(on: bool) {
    HOLD.store(on, Ordering::SeqCst);
    if !on {
        wake();
    }
}

pub fn drag(hwnd: isize, started: bool) {
    if !is_running() {
        return;
    }
    DRAGS.lock().unwrap().push((hwnd, started));
    wake();
}

fn wake() {
    let t = THREAD.load(Ordering::SeqCst);
    if t != 0 {
        unsafe {
            let _ = PostThreadMessageW(t, WM_WAKE, WPARAM(0), LPARAM(0));
        }
    }
}

// ---------------------------------------------------------------- thread state

#[derive(Debug, Clone, Copy)]
enum Ev {
    /// Something that may change which windows tile (show, hide, minimize, desktop switch...).
    Changed,
    /// A top-level window moved or resized.
    Moved(isize),
    DragStart(isize),
    DragEnd(isize),
    Foreground(isize),
}

struct Anim {
    from: Rect,
    to: Rect,
    start: Instant,
    dur: Duration,
    last: Rect,
    /// Invisible resize borders: window rect minus the visible frame (left, top, right, bottom).
    margins: (i32, i32, i32, i32),
    /// The window rect last asked for, and how many frames we've waited for the app to get
    /// there. A new position is only sent once the last one has landed, so a slow app never
    /// builds up a backlog of moves (which played back late as stutter and rubber-banding).
    sent: Option<Rect>,
    waited: u8,
}

/// Frames to wait for a lagging app before sending the next position anyway (an app that
/// refuses a size, say, would otherwise never "arrive").
const MAX_WAIT_FRAMES: u8 = 3;

struct Monitor {
    work: Rect,
    scale: f32,
}

struct Drag {
    hwnd: isize,
    start: Rect,
}

#[derive(Default)]
struct State {
    me: u32,
    me_elevated: bool,
    settings: Option<Settings>,
    started: bool,
    trees: HashMap<isize, Dwindle>,
    /// Tiled window -> the monitor whose tree holds it.
    home: HashMap<isize, isize>,
    /// Windows the user took out of the tiles.
    floating: HashSet<isize>,
    /// Every window seen since tiling started (only brand-new windows get the pop-in and
    /// are un-maximized).
    known: HashSet<isize>,
    /// Tiled windows currently maximized or fullscreen: they keep their tile, untouched.
    parked: HashSet<isize>,
    target: HashMap<isize, Rect>,
    pushes: HashMap<isize, u8>,
    anims: HashMap<isize, Anim>,
    drag: Option<Drag>,
    focus: isize,
    /// pid -> (lower-case exe file name, elevated)
    procs: HashMap<u32, (String, bool)>,
    monitors: HashMap<isize, Monitor>,
    /// The virtual desktop the trees belong to, and the other desktops' trees and homes,
    /// put aside untouched until we're back there.
    desk: Option<u128>,
    away: HashMap<u128, (HashMap<isize, Dwindle>, HashMap<isize, isize>)>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
    static EVENTS: RefCell<Vec<Ev>> = const { RefCell::new(Vec::new()) };
    static WOKEN: RefCell<bool> = const { RefCell::new(false) };
}

fn hwnd(h: isize) -> HWND {
    HWND(h as *mut c_void)
}

fn push_event(e: Ev) {
    EVENTS.with(|q| q.borrow_mut().push(e));
    // One wake-up per burst.
    let first = WOKEN.with(|w| !std::mem::replace(&mut *w.borrow_mut(), true));
    if first {
        wake();
    }
}

const EVENT_OBJECT_DESTROY: u32 = 0x8001;
const EVENT_OBJECT_HIDE: u32 = 0x8003;
const EVENT_OBJECT_LOCATIONCHANGE: u32 = 0x800B;
const EVENT_OBJECT_NAMECHANGE: u32 = 0x800C;
const EVENT_OBJECT_CLOAKED: u32 = 0x8017;
const EVENT_OBJECT_UNCLOAKED: u32 = 0x8018;
const EVENT_SYSTEM_FOREGROUND: u32 = 0x0003;
const EVENT_SYSTEM_MOVESIZESTART: u32 = 0x000A;
const EVENT_SYSTEM_MOVESIZEEND: u32 = 0x000B;
const EVENT_SYSTEM_MINIMIZESTART: u32 = 0x0016;
const EVENT_SYSTEM_MINIMIZEEND: u32 = 0x0017;

unsafe extern "system" fn on_event(_: HWINEVENTHOOK, event: u32, h: HWND, id_object: i32, id_child: i32, _: u32, _: u32) {
    // Only whole windows, not carets, cursors, scroll bars or list items.
    if id_object != 0 || id_child != 0 || h.is_invalid() {
        return;
    }
    let h = h.0 as isize;
    let e = match event {
        EVENT_OBJECT_LOCATIONCHANGE => Ev::Moved(h),
        EVENT_SYSTEM_MOVESIZESTART => Ev::DragStart(h),
        EVENT_SYSTEM_MOVESIZEEND => Ev::DragEnd(h),
        EVENT_SYSTEM_FOREGROUND => Ev::Foreground(h),
        EVENT_OBJECT_NAMECHANGE => {
            // Titles change constantly; only a window that has none yet matters (it may have
            // been skipped for being untitled).
            let tracked = STATE.with(|s| s.try_borrow().map(|s| s.known.contains(&h)).unwrap_or(true));
            if tracked {
                return;
            }
            Ev::Changed
        }
        _ => Ev::Changed,
    };
    push_event(e);
}

fn run() {
    unsafe {
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let mut msg = MSG::default();
        let _ = PeekMessageW(&mut msg, None, WM_APP, WM_APP, PM_NOREMOVE); // create the queue
        THREAD.store(GetCurrentThreadId(), Ordering::SeqCst);
        if !RUNNING.load(Ordering::SeqCst) {
            THREAD.store(0, Ordering::SeqCst);
            return;
        }
        let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        let ranges = [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_MOVESIZEEND),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE),
            (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_NAMECHANGE),
            (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
        ];
        let hooks: Vec<HWINEVENTHOOK> =
            ranges.iter().map(|(a, b)| SetWinEventHook(*a, *b, None, Some(on_event), 0, 0, flags)).collect();
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            *s = State::default();
            s.me = std::process::id();
            s.me_elevated = elevated(GetCurrentProcess());
            s.focus = GetForegroundWindow().0 as isize;
        });
        log::info!("tiling on");
        push_event(Ev::Changed);
        'outer: while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            if !process() {
                break;
            }
            // Animate until every window has arrived, still handling events between frames.
            let (t0, mut frames, mut worst, mut prev) = (Instant::now(), 0u32, Duration::ZERO, Instant::now());
            while STATE.with(|s| !s.borrow().anims.is_empty()) {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    if msg.message == WM_QUIT {
                        break 'outer;
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                if !process() {
                    break 'outer;
                }
                STATE.with(|s| step(&mut s.borrow_mut()));
                let _ = DwmFlush();
                frames += 1;
                worst = worst.max(prev.elapsed());
                prev = Instant::now();
            }
            if frames > 0 {
                log::debug!("tiling: {frames} frames in {} ms, worst frame {} ms", t0.elapsed().as_millis(), worst.as_millis());
            }
        }
        for h in hooks {
            let _ = UnhookWinEvent(h);
        }
        log::info!("tiling off");
    }
}

/// Handles everything queued. Returns false when the thread should exit.
fn process() -> bool {
    if !RUNNING.load(Ordering::SeqCst) {
        return false;
    }
    WOKEN.with(|w| *w.borrow_mut() = false);
    if HOLD.load(Ordering::SeqCst) {
        return true; // events stay queued until the hold ends
    }
    let mut events = EVENTS.with(|q| std::mem::take(&mut *q.borrow_mut()));
    events.extend(
        std::mem::take(&mut *DRAGS.lock().unwrap())
            .into_iter()
            .map(|(h, start)| if start { Ev::DragStart(h) } else { Ev::DragEnd(h) }),
    );
    let cmds = std::mem::take(&mut *CMDS.lock().unwrap());
    let settings = SETTINGS.lock().unwrap().clone();
    STATE.with(|s| {
        let mut st = s.borrow_mut();
        let mut dirty = false;
        if settings != st.settings {
            st.settings = settings;
            st.target.clear(); // gaps may have changed: re-place everything
            dirty = true;
        }
        for e in events {
            dirty |= st.event(e);
        }
        for c in cmds {
            st.command(c);
            dirty = true;
        }
        if dirty {
            st.reconcile();
        }
    });
    true
}

// ---------------------------------------------------------------- geometry helpers

fn to_rect(r: RECT) -> Rect {
    Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top)
}

fn window_rect(h: isize) -> Option<Rect> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd(h), &mut r).ok()? };
    Some(to_rect(r))
}

/// The visible frame (without the invisible resize borders Windows 10/11 add).
fn visible_rect(h: isize) -> Option<Rect> {
    let mut r = RECT::default();
    let ok = unsafe {
        DwmGetWindowAttribute(hwnd(h), DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut RECT as *mut c_void, std::mem::size_of::<RECT>() as u32)
    };
    if ok.is_ok() && r.right > r.left {
        Some(to_rect(r))
    } else {
        window_rect(h)
    }
}

fn margins(h: isize) -> (i32, i32, i32, i32) {
    match (window_rect(h), visible_rect(h)) {
        (Some(w), Some(v)) => (v.x - w.x, v.y - w.y, (w.x + w.w) - (v.x + v.w), (w.y + w.h) - (v.y + v.h)),
        _ => (0, 0, 0, 0),
    }
}

fn place(h: isize, r: Rect, m: (i32, i32, i32, i32)) {
    unsafe {
        let _ = SetWindowPos(
            hwnd(h),
            None,
            r.x - m.0,
            r.y - m.1,
            r.w + m.0 + m.2,
            r.h + m.1 + m.3,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS,
        );
    }
}

fn near(a: Rect, b: Rect) -> bool {
    (a.x - b.x).abs() <= 2 && (a.y - b.y).abs() <= 2 && (a.w - b.w).abs() <= 2 && (a.h - b.h).abs() <= 2
}

fn lerp_rect(a: Rect, b: Rect, t: f32) -> Rect {
    let l = |x: i32, y: i32| (x as f32 + (y - x) as f32 * t).round() as i32;
    Rect::new(l(a.x, b.x), l(a.y, b.y), l(a.w, b.w).max(1), l(a.h, b.h).max(1))
}

fn scaled_about_centre(r: Rect, k: f32) -> Rect {
    let (w, h) = ((r.w as f32 * k) as i32, (r.h as f32 * k) as i32);
    Rect::new(r.cx() - w / 2, r.cy() - h / 2, w, h)
}

/// cubic-bezier(0.22, 1, 0.36, 1.03): a quick start that glides in and settles with the
/// slightest overshoot. Gentler than Hyprland's default (0.05, 0.9, 0.1, 1.05), which puts
/// ~90 % of the move in the first frames and reads as a jump when an app drops one.
pub(crate) fn ease(t: f32) -> f32 {
    let (x1, y1, x2, y2) = (0.22f32, 1.0f32, 0.36f32, 1.03f32);
    let bez = |a: f32, b: f32, s: f32| 3.0 * a * s * (1.0 - s).powi(2) + 3.0 * b * s * s * (1.0 - s) + s.powi(3);
    let t = t.clamp(0.0, 1.0);
    // Solve x(s) = t by bisection (x is monotonic for these control points).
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

fn monitors() -> HashMap<isize, Monitor> {
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, lp: LPARAM) -> BOOL {
        unsafe { (*(lp.0 as *mut Vec<HMONITOR>)).push(m) };
        true.into()
    }
    let mut list: Vec<HMONITOR> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut list as *mut _ as isize));
    }
    list.into_iter()
        .filter_map(|m| unsafe {
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            if !GetMonitorInfoW(m, &mut mi).as_bool() {
                return None;
            }
            let (mut dx, mut dy) = (96u32, 96u32);
            let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            Some((m.0 as isize, Monitor { work: to_rect(mi.rcWork), scale: dx as f32 / 96.0 }))
        })
        .collect()
}

fn monitor_of(h: isize) -> isize {
    unsafe { MonitorFromWindow(hwnd(h), MONITOR_DEFAULTTONEAREST).0 as isize }
}

fn monitor_at(x: i32, y: i32) -> isize {
    unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST).0 as isize }
}

/// Covers its whole monitor: a game or a video in fullscreen.
fn is_fullscreen(h: isize) -> bool {
    let Some(r) = window_rect(h) else { return false };
    unsafe {
        let m = MonitorFromWindow(hwnd(h), MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(m, &mut mi).as_bool() {
            return false;
        }
        let f = mi.rcMonitor;
        r.x <= f.left && r.y <= f.top && r.x + r.w >= f.right && r.y + r.h >= f.bottom
    }
}

fn elevated(proc: HANDLE) -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(proc, TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut e = TOKEN_ELEVATION::default();
        let mut len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut e as *mut _ as *mut c_void),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && e.TokenIsElevated != 0
    }
}

/// `*` matches any run of characters; case-insensitive.
fn glob(pattern: &str, name: &str) -> bool {
    let (p, n) = (pattern.to_ascii_lowercase(), name.to_ascii_lowercase());
    let parts: Vec<&str> = p.split('*').collect();
    if parts.len() == 1 {
        return p == n;
    }
    let mut rest = n.as_str();
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        if i == 0 {
            match rest.strip_prefix(part) {
                Some(r) => rest = r,
                None => return false,
            }
        } else if i == parts.len() - 1 {
            return rest.ends_with(part);
        } else {
            match rest.find(part) {
                Some(at) => rest = &rest[at + part.len()..],
                None => return false,
            }
        }
    }
    true
}

// ---------------------------------------------------------------- the tiler

enum Kind {
    /// Not ours to tile.
    Skip,
    /// Tiles.
    Tile,
    /// Tiles, but is maximized or fullscreen right now: keep its tile, don't move it.
    Parked,
}

impl State {
    fn gaps(&self, mon: isize) -> Gaps {
        let scale = self.monitors.get(&mon).map(|m| m.scale).unwrap_or(1.0);
        let s = self.settings.as_ref();
        let g = |v: Option<u32>| (v.unwrap_or(8) as f32 * scale).round() as i32;
        Gaps { outer: g(s.map(|s| s.gaps_out)), inner: g(s.map(|s| s.gaps_in)) }
    }

    fn area(&self, mon: isize) -> Rect {
        self.monitors.get(&mon).map(|m| m.work).unwrap_or_default()
    }

    fn proc_info(&mut self, pid: u32) -> (String, bool) {
        self.procs
            .entry(pid)
            .or_insert_with(|| {
                let exe = crate::apps::exe_of_pid(pid);
                let name = exe.rsplit(['\\', '/']).next().unwrap_or("").to_ascii_lowercase();
                let up = unsafe {
                    match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                        Ok(p) => {
                            let e = elevated(p);
                            let _ = CloseHandle(p);
                            e
                        }
                        Err(_) => true, // can't even look at it: assume we can't move it either
                    }
                };
                (name, up)
            })
            .clone()
    }

    fn classify(&mut self, h: isize) -> Kind {
        if !crate::apps::is_app_window(h, self.me)
            || unsafe { IsIconic(hwnd(h)).as_bool() }
            || !crate::apps::passes_test_filter(h)
        {
            return Kind::Skip;
        }
        if self.floating.contains(&h) {
            return Kind::Skip;
        }
        let style = unsafe { GetWindowLongPtrW(hwnd(h), GWL_STYLE) } as u32;
        let ex = unsafe { GetWindowLongPtrW(hwnd(h), GWL_EXSTYLE) } as u32;
        if style & WS_THICKFRAME.0 == 0 || ex & WS_EX_TOPMOST.0 != 0 || crate::apps::class_of(h) == "#32770" {
            return Kind::Skip;
        }
        let (exe, up) = self.proc_info(crate::apps::pid_of(h));
        if up && !self.me_elevated {
            return Kind::Skip;
        }
        if let Some(s) = &self.settings {
            if s.float_apps.iter().any(|p| glob(p, &exe)) {
                return Kind::Skip;
            }
        }
        let zoomed = unsafe { IsZoomed(hwnd(h)).as_bool() };
        // A window that opens maximized joins the tiles instead (as in Hyprland).
        if zoomed && self.started && !self.known.contains(&h) {
            unsafe {
                let _ = ShowWindow(hwnd(h), SW_SHOWNOACTIVATE);
            }
            return Kind::Tile;
        }
        if zoomed || is_fullscreen(h) {
            Kind::Parked
        } else {
            Kind::Tile
        }
    }

    /// Returns true if the layout needs another look.
    fn event(&mut self, e: Ev) -> bool {
        match e {
            Ev::Changed => true,
            Ev::Foreground(h) => {
                if self.home.contains_key(&h) {
                    self.focus = h;
                }
                false
            }
            Ev::DragStart(h) => {
                if self.home.contains_key(&h) {
                    self.anims.remove(&h);
                    if let Some(start) = visible_rect(h) {
                        self.drag = Some(Drag { hwnd: h, start });
                    }
                }
                false
            }
            Ev::DragEnd(h) => {
                let Some(drag) = self.drag.take().filter(|d| d.hwnd == h) else { return true };
                self.drop(drag);
                true
            }
            Ev::Moved(h) => {
                if self.anims.contains_key(&h) {
                    return false; // our own animation
                }
                if let Some(d) = &self.drag {
                    if d.hwnd == h {
                        self.live_resize(h);
                        return false;
                    }
                }
                if !self.home.contains_key(&h) {
                    return false;
                }
                // Maximized, restored, gone fullscreen, or moved by the app itself.
                let parked = unsafe { IsZoomed(hwnd(h)).as_bool() } || is_fullscreen(h);
                if parked != self.parked.contains(&h) {
                    return true;
                }
                !parked && self.target.get(&h).zip(visible_rect(h)).is_some_and(|(t, v)| !near(*t, v))
            }
        }
    }

    /// A drag ended: a moved window swaps with the one it was dropped on (or moves to the
    /// monitor it was dropped on); a resized one keeps its new size and the split follows.
    fn drop(&mut self, d: Drag) {
        let h = d.hwnd;
        let Some(now) = visible_rect(h) else { return };
        let Some(&mon) = self.home.get(&h) else { return };
        self.pushes.insert(h, 0);
        self.target.remove(&h);
        if unsafe { IsZoomed(hwnd(h)).as_bool() } {
            return; // dropped onto the top edge: Windows maximized it
        }
        let resized = (now.w - d.start.w).abs() > 4 || (now.h - d.start.h).abs() > 4;
        if resized {
            let (area, gaps) = (self.area(mon), self.gaps(mon));
            if let Some(t) = self.trees.get_mut(&mon) {
                t.fit(h, now, area, gaps);
            }
            return;
        }
        let (cx, cy) = crate::apps::cursor_pos();
        let over = self
            .target
            .iter()
            .find(|(o, r)| **o != h && r.contains(cx, cy) && !self.parked.contains(o))
            .map(|(o, _)| *o);
        if let Some(other) = over {
            self.swap_windows(h, other);
            return;
        }
        let dest = monitor_at(cx, cy);
        if dest != mon && self.monitors.contains_key(&dest) {
            if let Some(t) = self.trees.get_mut(&mon) {
                t.remove(h);
            }
            let (area, gaps) = (self.area(dest), self.gaps(dest));
            self.trees.entry(dest).or_default().insert(h, None, area, gaps);
            self.home.insert(h, dest);
        }
    }

    /// While an edge is dragged, the neighbours follow without animation.
    fn live_resize(&mut self, h: isize) {
        let Some(d) = &self.drag else { return };
        let Some(now) = visible_rect(h) else { return };
        if (now.w - d.start.w).abs() <= 4 && (now.h - d.start.h).abs() <= 4 {
            return; // a move, not a resize
        }
        let Some(&mon) = self.home.get(&h) else { return };
        let (area, gaps) = (self.area(mon), self.gaps(mon));
        let Some(tree) = self.trees.get_mut(&mon) else { return };
        tree.fit(h, now, area, gaps);
        for (o, r) in tree.layout(area, gaps) {
            if o == h || self.parked.contains(&o) {
                continue;
            }
            if self.target.get(&o) != Some(&r) {
                self.anims.remove(&o);
                place(o, r, margins(o));
                self.target.insert(o, r);
            }
        }
    }

    fn swap_windows(&mut self, a: isize, b: isize) {
        let (Some(&ma), Some(&mb)) = (self.home.get(&a), self.home.get(&b)) else { return };
        if ma == mb {
            if let Some(t) = self.trees.get_mut(&ma) {
                t.swap(a, b);
            }
        } else {
            if let Some(t) = self.trees.get_mut(&ma) {
                t.rename(a, b);
            }
            if let Some(t) = self.trees.get_mut(&mb) {
                t.rename(b, a);
            }
            self.home.insert(a, mb);
            self.home.insert(b, ma);
        }
    }

    fn focused(&self) -> isize {
        let fg = unsafe { GetForegroundWindow().0 as isize };
        if self.home.contains_key(&fg) || self.floating.contains(&fg) {
            fg
        } else {
            self.focus
        }
    }

    fn command(&mut self, c: Cmd) {
        let fg = self.focused();
        let warp = self.settings.as_ref().is_some_and(|s| s.warp_cursor);
        match c {
            Cmd::Focus(dir) => {
                let from = self.target.get(&fg).copied().or_else(|| visible_rect(fg));
                let Some(from) = from else { return };
                // Tiles plus floating windows on screen.
                let mut tiles: Vec<(isize, Rect)> = self.target.iter().map(|(h, r)| (*h, *r)).collect();
                for h in &self.floating {
                    if crate::apps::is_app_window(*h, self.me) && !unsafe { IsIconic(hwnd(*h)).as_bool() } {
                        if let Some(r) = visible_rect(*h) {
                            tiles.push((*h, r));
                        }
                    }
                }
                tiles.retain(|(h, _)| *h != fg);
                if let Some(n) = neighbour(from, dir, &tiles) {
                    crate::apps::activate(n);
                    self.focus = n;
                    if warp {
                        if let Some(r) = tiles.iter().find(|(h, _)| *h == n).map(|(_, r)| *r) {
                            unsafe {
                                let _ = SetCursorPos(r.cx(), r.cy());
                            }
                        }
                    }
                }
            }
            Cmd::Swap(dir) => {
                let Some(from) = self.target.get(&fg).copied() else { return };
                let tiles: Vec<(isize, Rect)> = self.target.iter().filter(|(h, _)| **h != fg).map(|(h, r)| (*h, *r)).collect();
                if let Some(n) = neighbour(from, dir, &tiles) {
                    self.swap_windows(fg, n);
                    if warp {
                        // The window lands where its neighbour was.
                        if let Some(r) = tiles.iter().find(|(h, _)| *h == n).map(|(_, r)| *r) {
                            unsafe {
                                let _ = SetCursorPos(r.cx(), r.cy());
                            }
                        }
                    }
                }
            }
            Cmd::Grow(dir) => {
                if let Some(t) = self.home.get(&fg).and_then(|m| self.trees.get_mut(m)) {
                    t.resize(fg, dir, GROW_STEP);
                }
            }
            Cmd::ToggleSplit => {
                if let Some(t) = self.home.get(&fg).and_then(|m| self.trees.get_mut(m)) {
                    t.toggle_split(fg);
                }
            }
            Cmd::ToggleFloat => {
                if self.floating.remove(&fg) {
                    self.focus = fg;
                    return; // reconcile tiles it again
                }
                let Some(mon) = self.home.remove(&fg) else { return };
                if let Some(t) = self.trees.get_mut(&mon) {
                    t.remove(fg);
                }
                self.target.remove(&fg);
                self.floating.insert(fg);
                // Float it in the middle of its screen, at a comfortable size.
                let a = self.area(mon);
                let to = Rect::new(a.x + a.w / 6, a.y + a.h / 8, a.w * 2 / 3, a.h * 3 / 4);
                self.animate(fg, to, false);
            }
            Cmd::ToggleMaximize => unsafe {
                let z = IsZoomed(hwnd(fg)).as_bool();
                let _ = ShowWindow(hwnd(fg), if z { SW_RESTORE } else { SW_MAXIMIZE });
            },
        }
    }

    /// Brings the trees in line with the windows on screen and sends every window to its tile.
    fn reconcile(&mut self) {
        self.monitors = monitors();
        // Each virtual desktop has its own layout: on a switch, put this one aside as it is
        // and pick up the one we left there.
        let desk = crate::desktops::current_id().map(|g| g.to_u128());
        if desk.is_some() && desk != self.desk {
            if let Some(old) = self.desk {
                let trees = std::mem::take(&mut self.trees);
                let home = std::mem::take(&mut self.home);
                self.away.insert(old, (trees, home));
            }
            if let Some((trees, home)) = desk.and_then(|d| self.away.remove(&d)) {
                self.trees = trees;
                self.home = home;
            }
            self.target.clear();
            self.anims.clear();
            self.pushes.clear();
            self.drag = None;
            self.desk = desk;
        }
        let mut tile: Vec<(isize, isize)> = Vec::new(); // (hwnd, monitor now)
        let mut parked = HashSet::new();
        // Back to front, so windows join in the order they were stacked.
        for h in crate::apps::top_level_windows().into_iter().rev() {
            // Mid-switch, the next desktop's windows show up before Explorer records the
            // switch: leave each window to its own desktop's layout.
            let other_desktop = |h| {
                crate::desktops::window_desktop(h).is_some_and(|d| desk.is_some_and(|c| c != d.to_u128()))
            };
            match self.classify(h) {
                Kind::Skip => continue,
                _ if other_desktop(h) => continue,
                Kind::Tile => {}
                Kind::Parked => {
                    parked.insert(h);
                }
            }
            tile.push((h, monitor_of(h)));
        }
        let live: HashSet<isize> = tile.iter().map(|(h, _)| *h).collect();
        // Forget windows that closed, minimized, floated or left this virtual desktop.
        let gone: Vec<isize> = self
            .home
            .iter()
            .filter(|(h, m)| {
                // A window hidden by a desktop switch that Explorer hasn't recorded yet is
                // still this desktop's: keep its tile.
                let away = unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindow(Some(hwnd(**h))).as_bool() } && crate::apps::shell_cloaked(**h);
                (!live.contains(h) && !away) || !self.monitors.contains_key(m)
            })
            .map(|(h, _)| *h)
            .collect();
        for h in gone {
            if let Some(m) = self.home.remove(&h) {
                if let Some(t) = self.trees.get_mut(&m) {
                    t.remove(h);
                }
            }
            self.target.remove(&h);
            self.anims.remove(&h);
            self.pushes.remove(&h);
        }
        self.trees.retain(|m, t| !t.is_empty() && self.monitors.contains_key(m));
        // New windows split the focused one (or the window that joined just before them).
        let mut fresh = HashSet::new();
        let mut last_new: HashMap<isize, isize> = HashMap::new();
        for (h, mon) in &tile {
            if self.home.contains_key(h) {
                continue;
            }
            let mon = if self.monitors.contains_key(mon) { *mon } else { continue };
            let next_to = last_new
                .get(&mon)
                .copied()
                .or_else(|| (self.home.get(&self.focus) == Some(&mon)).then_some(self.focus));
            let (area, gaps) = (self.area(mon), self.gaps(mon));
            self.trees.entry(mon).or_default().insert(*h, next_to, area, gaps);
            self.home.insert(*h, mon);
            last_new.insert(mon, *h);
            if self.started && !self.known.contains(h) {
                fresh.insert(*h);
            }
        }
        self.known.extend(live.iter().copied());
        self.parked = parked;
        self.started = true;
        // Send every tiled window to its tile.
        let mut moves = Vec::new();
        let mons: Vec<_> = self.trees.keys().copied().collect();
        for mon in mons {
            let (area, gaps) = (self.area(mon), self.gaps(mon));
            let tree = self.trees.get_mut(&mon).unwrap();
            tree.reflow(area, gaps);
            moves.extend(tree.layout(area, gaps));
        }
        for (h, r) in moves {
            if !live.contains(&h) {
                continue; // hidden for now (see above): leave it be
            }
            if self.parked.contains(&h) || self.drag.as_ref().is_some_and(|d| d.hwnd == h) {
                self.target.insert(h, r);
                continue;
            }
            if self.target.get(&h) != Some(&r) {
                self.target.insert(h, r);
                self.pushes.insert(h, 0);
                self.animate(h, r, fresh.contains(&h));
            } else if !self.anims.contains_key(&h) {
                // Same tile, but the window isn't in it (it moved itself, or just arrived).
                let off = visible_rect(h).is_some_and(|v| !near(v, r));
                let n = self.pushes.entry(h).or_insert(0);
                if off && *n < MAX_PUSHES {
                    *n += 1;
                    self.animate(h, r, false);
                }
            }
        }
    }

    fn animate(&mut self, h: isize, to: Rect, pop_in: bool) {
        let ms = self.settings.as_ref().map(|s| s.animation_ms).unwrap_or(0);
        let from = match self.anims.get(&h) {
            Some(a) => a.last, // retarget from wherever it is now
            None => match visible_rect(h) {
                Some(v) => v,
                None => return,
            },
        };
        let from = if pop_in { scaled_about_centre(to, 0.88) } else { from };
        let m = self.anims.get(&h).map(|a| a.margins).unwrap_or_else(|| margins(h));
        if ms == 0 {
            self.anims.remove(&h);
            place(h, to, m);
            return;
        }
        if near(from, to) && !pop_in {
            self.anims.remove(&h);
            if from != to {
                place(h, to, m);
            }
            return;
        }
        self.anims.insert(
            h,
            Anim {
                from,
                to,
                start: Instant::now(),
                dur: Duration::from_millis(ms as u64),
                last: from,
                margins: m,
                sent: None,
                waited: 0,
            },
        );
    }
}

/// One display frame of every running animation.
fn step(st: &mut State) {
    let now = Instant::now();
    let mut done = Vec::new();
    for (h, a) in st.anims.iter_mut() {
        let p = now.duration_since(a.start).as_secs_f32() / a.dur.as_secs_f32();
        let r = if p >= 1.0 { a.to } else { lerp_rect(a.from, a.to, ease(p)) };
        if r != a.last || p >= 1.0 {
            // Still busy with the last frame's move? Skip this one (the next is computed from
            // the clock, so the motion stays on time) unless it's the final spot.
            let landed = a.sent.is_none_or(|want| window_rect(*h).is_some_and(|now| near(now, want)));
            if landed || a.waited >= MAX_WAIT_FRAMES || p >= 1.0 {
                place(*h, r, a.margins);
                let m = a.margins;
                a.sent = Some(Rect::new(r.x - m.0, r.y - m.1, r.w + m.0 + m.2, r.h + m.1 + m.3));
                a.waited = 0;
                a.last = r;
            } else {
                a.waited += 1;
            }
        }
        if p >= 1.0 {
            done.push(*h);
        }
    }
    for h in done {
        st.anims.remove(&h);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ease_starts_fast_and_lands() {
        assert!(ease(0.0).abs() < 1e-3);
        assert!((ease(1.0) - 1.0).abs() < 1e-3);
        assert!(ease(0.2) > 0.6, "front-loaded: {}", ease(0.2));
        assert!((0..=100).map(|i| ease(i as f32 / 100.0)).fold(0.0f32, f32::max) < 1.03);
    }

    #[test]
    fn globs() {
        assert!(glob("calc*", "CalculatorApp.exe"));
        assert!(glob("*.exe", "spotify.exe"));
        assert!(glob("Spotify.exe", "spotify.exe"));
        assert!(glob("*team*", "steamwebhelper.exe"));
        assert!(!glob("calc*", "notepad.exe"));
    }
}
