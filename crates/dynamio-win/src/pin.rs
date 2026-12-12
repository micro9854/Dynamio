//! Keeps Dynamio's own windows (bar, dock, dashboard...) on every virtual desktop, and
//! one wallpaper across all desktops.
//!
//! Windows ties each window to the desktop it was made on, and hides (cloaks) it on the
//! others. The documented `IVirtualDesktopManager::MoveWindowToDesktop` may move a process's
//! own windows, so whenever the desktop changes we move ours to the new one. A WinEvent
//! hook on our own windows being cloaked catches the switch at once; a slow poll is the
//! safety net.
//!
//! Windows 11 gives each desktop its own wallpaper, and setting one only repaints the
//! current desktop. A change seen while staying on a desktop is the user choosing a new
//! wallpaper; on arriving at a desktop that hasn't shown it yet, we apply it there.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use windows::core::GUID;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED};
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::Shell::{IVirtualDesktopManager, VirtualDesktopManager};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, KillTimer, SetTimer, TranslateMessage, MSG, WINEVENT_OUTOFCONTEXT,
};

static STARTED: AtomicBool = AtomicBool::new(false);
const EVENT_OBJECT_CLOAKED: u32 = 0x8017;

/// Wallpaper bookkeeping, owned by the watcher thread.
struct Walls {
    /// The desktop we're on, and when we arrived (Explorer paints a desktop's own wallpaper
    /// a moment after the switch; we wait for that before looking).
    last: Option<GUID>,
    arrived: std::time::Instant,
    /// The wallpaper this desktop showed at the last look (None = not looked since arriving).
    seen: Option<String>,
    /// The wallpaper every desktop should show.
    chosen: Option<String>,
    /// A wallpaper we applied here: (applied, what was there before, when, tries).
    pending: Option<(String, String, std::time::Instant, u8)>,
}

impl Default for Walls {
    fn default() -> Self {
        Walls { last: None, arrived: std::time::Instant::now(), seen: None, chosen: None, pending: None }
    }
}

thread_local! {
    static MGR: std::cell::RefCell<Option<IVirtualDesktopManager>> = const { std::cell::RefCell::new(None) };
    static WALL: std::cell::RefCell<Walls> = std::cell::RefCell::new(Walls::default());
}

/// The wallpaper showing on this desktop now.
fn wallpaper_here(id: &GUID) -> Option<String> {
    crate::wallpaper::current_wallpaper()
        .map(|p| p.to_string_lossy().into_owned())
        .or_else(|| crate::desktops::wallpaper_of(id))
}

const SETTLE: Duration = Duration::from_millis(600);
const RETRY_AFTER: Duration = Duration::from_millis(1500);

fn sync_wallpaper() {
    let Some(cur) = crate::desktops::current_id() else { return };
    let apply = WALL.with(|w| {
        let mut w = w.borrow_mut();
        if w.last != Some(cur) {
            // Just arrived: look once Explorer has painted this desktop's own wallpaper.
            w.last = Some(cur);
            w.arrived = std::time::Instant::now();
            w.seen = None;
            w.pending = None;
            return None;
        }
        if w.arrived.elapsed() < SETTLE {
            return None;
        }
        let here = wallpaper_here(&cur)?;
        let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
        let Some(chosen) = w.chosen.clone() else {
            w.chosen = Some(here.clone());
            w.seen = Some(here);
            return None;
        };
        if let Some((applied, old, at, tries)) = w.pending.clone() {
            if same(&here, &applied) {
                w.pending = None;
                w.seen = Some(here);
            } else if !same(&here, &old) {
                // Something else entirely: the user picked a wallpaper.
                log::debug!("wallpaper picked: {here}");
                w.pending = None;
                w.chosen = Some(here.clone());
                w.seen = Some(here);
            } else if at.elapsed() >= RETRY_AFTER {
                if tries >= 3 {
                    log::warn!("this desktop keeps its own wallpaper; giving up on syncing it");
                    w.pending = None;
                    w.seen = Some(here);
                } else {
                    w.pending = Some((applied.clone(), old, std::time::Instant::now(), tries + 1));
                    return Some(applied);
                }
            }
            return None;
        }
        match w.seen.clone() {
            None => {
                // First look since arriving: show the chosen wallpaper here too.
                w.seen = Some(here.clone());
                if same(&here, &chosen) {
                    return None;
                }
                w.pending = Some((chosen.clone(), here, std::time::Instant::now(), 1));
                Some(chosen)
            }
            Some(seen) if !same(&seen, &here) => {
                log::debug!("wallpaper picked: {here}");
                w.chosen = Some(here.clone());
                w.seen = Some(here);
                None
            }
            _ => None,
        }
    });
    if let Some(path) = apply {
        let p = std::path::Path::new(&path);
        if p.is_file() {
            log::debug!("showing the shared wallpaper {path} on this desktop too");
            if let Err(e) = crate::wallpaper::set_wallpaper(p) {
                log::warn!("could not apply wallpaper on this desktop: {e}");
            }
        }
    }
}

/// Moves every top-level window of ours that isn't on the current desktop onto it.
/// Returns how many moved.
fn bring_ours() -> usize {
    let Some(cur) = crate::desktops::current_id() else { return 0 };
    let me = std::process::id();
    MGR.with(|m| {
        let m = m.borrow();
        let Some(mgr) = m.as_ref() else { return 0 };
        let mut moved = 0;
        for h in crate::apps::top_level_windows() {
            if crate::apps::pid_of(h) != me {
                continue;
            }
            let w = HWND(h as *mut c_void);
            let Ok(id) = (unsafe { mgr.GetWindowDesktopId(w) }) else { continue };
            if id == GUID::zeroed() || id == cur {
                continue; // not on any desktop yet (never shown), or already here
            }
            if unsafe { mgr.MoveWindowToDesktop(w, &cur) }.is_ok() {
                moved += 1;
            }
        }
        moved
    })
}

unsafe extern "system" fn on_cloaked(_: HWINEVENTHOOK, _: u32, _: HWND, id_object: i32, _: i32, _: u32, _: u32) {
    if id_object != 0 {
        return;
    }
    // Explorer records the new desktop a moment after it starts the switch.
    for _ in 0..10 {
        if bring_ours() > 0 {
            sync_wallpaper();
            return;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

/// Starts the watcher (once; it lives as long as the process).
pub fn start() {
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = std::thread::Builder::new().name("dynamio-pin".into()).spawn(|| unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        match CoCreateInstance::<_, IVirtualDesktopManager>(&VirtualDesktopManager, None, CLSCTX_ALL) {
            Ok(m) => MGR.with(|c| *c.borrow_mut() = Some(m)),
            Err(e) => {
                log::warn!("virtual desktop manager unavailable: {e}");
                return;
            }
        }
        let pid = std::process::id();
        let _hook =
            SetWinEventHook(EVENT_OBJECT_CLOAKED, EVENT_OBJECT_CLOAKED, None, Some(on_cloaked), pid, 0, WINEVENT_OUTOFCONTEXT);
        sync_wallpaper(); // remember the wallpaper we start with
        let timer = SetTimer(None, 0, 250, None);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.hwnd.is_invalid() && msg.message == windows::Win32::UI::WindowsAndMessaging::WM_TIMER {
                bring_ours();
                sync_wallpaper();
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let _ = KillTimer(None, timer);
    });
}
