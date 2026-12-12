//! Enumerating the windows a taskbar would show, and acting on them.

use std::ffi::c_void;
use windows::core::BOOL;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetForegroundWindow, GetWindow, GetWindowLongPtrW, GetWindowRect,
    GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, ShowWindow,
    SwitchToThisWindow, GWL_EXSTYLE, GW_OWNER, SW_MINIMIZE, SW_RESTORE, WS_EX_APPWINDOW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW,
};

#[derive(Debug, Clone)]
pub struct AppWindow {
    pub hwnd: isize,
    pub title: String,
    /// Full path of the owning process' executable (may be empty if access is denied).
    pub exe: String,
    pub pid: u32,
}

fn hwnd(h: isize) -> HWND {
    HWND(h as *mut c_void)
}

fn class_name(h: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetClassNameW(h, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..n])
}

pub fn exe_of_pid(pid: u32) -> String {
    unsafe {
        let Ok(proc) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(proc, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(proc);
        if ok { String::from_utf16_lossy(&buf[..len as usize]) } else { String::new() }
    }
}

unsafe extern "system" fn collect(h: HWND, lparam: LPARAM) -> BOOL {
    unsafe {
        let out = &mut *(lparam.0 as *mut Vec<HWND>);
        out.push(h);
    }
    true.into()
}

/// True for a top-level window that belongs on a taskbar (not owned by `skip_pid`).
pub fn is_app_window(h: isize, skip_pid: u32) -> bool {
    app_window(h, skip_pid, false)
}

/// Like [`is_app_window`], but also counts windows hidden because they're on another
/// virtual desktop.
pub fn is_app_window_any_desktop(h: isize, skip_pid: u32) -> bool {
    app_window(h, skip_pid, true)
}

fn app_window(h: isize, skip_pid: u32, other_desktops: bool) -> bool {
    let cloak = {
        let mut c: u32 = 0;
        unsafe {
            let _ = DwmGetWindowAttribute(hwnd(h), DWMWA_CLOAKED, &mut c as *mut u32 as *mut c_void, 4);
        }
        c
    };
    let hidden = if other_desktops { cloak & !2 != 0 } else { cloak != 0 }; // 2 = DWM_CLOAKED_SHELL
    let h = hwnd(h);
    unsafe {
        if !IsWindowVisible(h).as_bool() {
            return false;
        }
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        let app_window = ex & WS_EX_APPWINDOW.0 != 0;
        let owned = GetWindow(h, GW_OWNER).is_ok_and(|o| !o.is_invalid());
        if !app_window && (owned || ex & WS_EX_TOOLWINDOW.0 != 0 || ex & WS_EX_NOACTIVATE.0 != 0) {
            return false;
        }
        if hidden || GetWindowTextLengthW(h) == 0 {
            return false;
        }
        if matches!(class_name(h).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));
        pid != skip_pid
    }
}

/// Hidden by the shell: in practice, on another virtual desktop.
pub fn shell_cloaked(h: isize) -> bool {
    let mut cloaked: u32 = 0;
    unsafe {
        let _ = DwmGetWindowAttribute(hwnd(h), DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut c_void, 4);
    }
    cloaked & 2 != 0 // DWM_CLOAKED_SHELL
}

/// UWP / other-virtual-desktop windows that exist but are hidden by DWM.
pub fn is_cloaked(h: isize) -> bool {
    let mut cloaked: u32 = 0;
    unsafe {
        let _ = DwmGetWindowAttribute(hwnd(h), DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut c_void, 4);
    }
    cloaked != 0
}

pub fn class_of(h: isize) -> String {
    class_name(hwnd(h))
}

pub fn title_of(h: isize) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd(h));
        let mut buf = vec![0u16; len as usize + 1];
        let n = GetWindowTextW(hwnd(h), &mut buf) as usize;
        String::from_utf16_lossy(&buf[..n])
    }
}

/// For tests: `DYNAMIO_ONLY_TITLE=prefix` limits tiling and focus-follows-mouse to windows
/// whose title starts with it, so a test run leaves the real desktop alone.
pub fn passes_test_filter(h: isize) -> bool {
    static FILTER: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    match FILTER.get_or_init(|| std::env::var("DYNAMIO_ONLY_TITLE").ok().filter(|v| !v.is_empty())) {
        Some(prefix) => title_of(h).starts_with(prefix.as_str()),
        None => true,
    }
}

pub fn pid_of(h: isize) -> u32 {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd(h), Some(&mut pid)) };
    pid
}

/// Top-level windows that belong on a taskbar, front-most first, excluding `skip_pid`.
pub fn app_windows(skip_pid: u32) -> Vec<AppWindow> {
    let mut all: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut all as *mut _ as isize));
    }
    let mut out = Vec::new();
    for h in all {
        if !is_app_window(h.0 as isize, skip_pid) {
            continue;
        }
        unsafe {
            let len = GetWindowTextLengthW(h);
            let pid = pid_of(h.0 as isize);
            let mut buf = vec![0u16; len as usize + 1];
            let n = GetWindowTextW(h, &mut buf) as usize;
            out.push(AppWindow { hwnd: h.0 as isize, title: String::from_utf16_lossy(&buf[..n]), exe: exe_of_pid(pid), pid });
        }
    }
    out
}

/// Every top-level window, front-most first.
pub fn top_level_windows() -> Vec<isize> {
    let mut all: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut all as *mut _ as isize));
    }
    all.into_iter().map(|h| h.0 as isize).collect()
}

pub fn foreground() -> isize {
    unsafe { GetForegroundWindow().0 as isize }
}

/// Restores (if minimized), raises and focuses a window, even from a background thread.
pub fn activate(h: isize) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_MOUSE};
    use windows::Win32::UI::WindowsAndMessaging::{BringWindowToTop, SetForegroundWindow};
    unsafe {
        let w = hwnd(h);
        if IsIconic(w).as_bool() {
            let _ = ShowWindow(w, SW_RESTORE);
        }
        // Windows only lets the process that produced the last input change the foreground
        // window. A mouse "move" of zero pixels makes that us, and moves nothing.
        let nudge = INPUT { r#type: INPUT_MOUSE, ..Default::default() };
        SendInput(&[nudge], std::mem::size_of::<INPUT>() as i32);
        if SetForegroundWindow(w).as_bool() {
            let _ = BringWindowToTop(w);
        } else {
            SwitchToThisWindow(w, true);
        }
    }
}

/// Cursor position in physical screen pixels.
pub fn cursor_pos() -> (i32, i32) {
    let mut p = windows::Win32::Foundation::POINT::default();
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

pub fn is_minimized(h: isize) -> bool {
    unsafe { IsIconic(hwnd(h)).as_bool() }
}

pub fn minimize(h: isize) {
    unsafe {
        let _ = ShowWindow(hwnd(h), SW_MINIMIZE);
    }
}

/// True if `h` covers its whole monitor (a game or video in fullscreen).
pub fn is_fullscreen_window(h: isize) -> bool {
    unsafe {
        let w = hwnd(h);
        let mut r = RECT::default();
        if GetWindowRect(w, &mut r).is_err() {
            return false;
        }
        let mon = MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(mon, &mut mi).as_bool() {
            return false;
        }
        let m = mi.rcMonitor;
        r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom
    }
}

/// True if the foreground window covers its whole monitor (games, fullscreen video).
pub fn foreground_is_fullscreen(skip_pid: u32) -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_invalid() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == skip_pid || matches!(class_name(fg).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd") {
            return false;
        }
        let mut r = RECT::default();
        if GetWindowRect(fg, &mut r).is_err() {
            return false;
        }
        let mon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(mon, &mut mi).as_bool() {
            return false;
        }
        let m = mi.rcMonitor;
        r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom
    }
}

/// Politely asks a window to close (as if its X button was clicked).
pub fn close(h: isize) {
    use windows::Win32::Foundation::WPARAM;
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
    unsafe {
        let _ = PostMessageW(Some(hwnd(h)), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}
