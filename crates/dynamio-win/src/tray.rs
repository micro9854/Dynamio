//! System tray host: shows background apps' notification-area icons in Dynamio.
//!
//! `Shell_NotifyIcon` finds the tray with `FindWindow("Shell_TrayWnd")` and sends it a
//! `WM_COPYDATA`. We create our own (invisible, topmost) window with that class, so it is
//! found first, read the icon data, and forward every message to Explorer's real tray so
//! the Windows taskbar keeps working. `SHAppBarMessage` uses the same window and is
//! forwarded untouched. On start we broadcast `TaskbarCreated` so apps re-add their icons.

use dynamio_core::{ArtImage, TrayIcon};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use windows::core::{w, BOOL};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, CopyIcon, CreateWindowExW, DefWindowProcW, DestroyIcon, DispatchMessageW, EnumWindows,
    GetClassNameW, GetMessageW, GetWindowThreadProcessId, IsWindow, PostMessageW, RegisterClassW,
    RegisterWindowMessageW, SendMessageTimeoutW, SetTimer, SetWindowPos, TranslateMessage, HICON, HWND_BROADCAST,
    HWND_BOTTOM, HWND_TOPMOST, MSG, SMTO_ABORTIFHUNG, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, WINDOW_EX_STYLE, WM_CONTEXTMENU,
    WM_COPYDATA, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_RBUTTONDOWN,
    WM_RBUTTONUP, WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const SIGNATURE: u32 = 0x3475_3423;
const NIM_ADD: u32 = 0;
const NIM_MODIFY: u32 = 1;
const NIM_DELETE: u32 = 2;
const NIM_SETVERSION: u32 = 4;
const NIF_MESSAGE: u32 = 0x01;
const NIF_ICON: u32 = 0x02;
const NIF_TIP: u32 = 0x04;
const NIF_STATE: u32 = 0x08;
const NIF_GUID: u32 = 0x20;
const NIS_HIDDEN: u32 = 0x01;
const NIN_SELECT: u32 = 0x400;

// Byte offsets inside the 32-bit NOTIFYICONDATAW that follows the 8-byte header.
const OFF_HWND: usize = 4;
const OFF_UID: usize = 8;
const OFF_FLAGS: usize = 12;
const OFF_CALLBACK: usize = 16;
const OFF_HICON: usize = 20;
const OFF_TIP: usize = 24; // [u16; 128]
const OFF_STATE: usize = 280;
const OFF_STATE_MASK: usize = 284;
const OFF_VERSION: usize = 800;
const OFF_GUID: usize = 936; // 16 bytes

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
    Double,
}

struct Icon {
    key: String,
    owner: isize,
    uid: u32,
    has_guid: bool,
    callback: u32,
    /// `None` until the app tells us (NIM_SETVERSION).
    version: Option<u32>,
    tip: String,
    image: Option<Arc<ArtImage>>,
    hidden: bool,
}

struct State {
    icons: Vec<Icon>,
    on_change: Box<dyn Fn(Vec<TrayIcon>) + Send>,
    last_sent: Option<Vec<TrayIcon>>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static STARTED: OnceLock<()> = OnceLock::new();
/// Our `Shell_TrayWnd` window (0 until it exists).
static HOST: AtomicIsize = AtomicIsize::new(0);
/// True while we are out of `FindWindow`'s way (see [`StepAside`]).
static ASIDE: AtomicBool = AtomicBool::new(false);

/// While alive, our tray window sits at the bottom of the z-order so `FindWindow` (and so
/// `SHAppBarMessage`) reaches Explorer's real tray directly. Explorer accepts an app bar
/// registered through our forwarding, but then doesn't reserve its space.
pub struct StepAside(HWND);

impl StepAside {
    pub fn new() -> Self {
        let h = HWND(HOST.load(Ordering::SeqCst) as *mut c_void);
        if !h.is_invalid() {
            ASIDE.store(true, Ordering::SeqCst);
            unsafe {
                let _ = SetWindowPos(h, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
        }
        Self(h)
    }
}

impl Default for StepAside {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for StepAside {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            raise(self.0);
            ASIDE.store(false, Ordering::SeqCst);
        }
    }
}

/// Starts the tray host thread. `on_change` gets the visible icons whenever they change.
pub fn start(on_change: impl Fn(Vec<TrayIcon>) + Send + 'static) {
    if STARTED.set(()).is_err() {
        return;
    }
    *STATE.lock().unwrap() = Some(State { icons: Vec::new(), on_change: Box::new(on_change), last_sent: None });
    let _ = std::thread::Builder::new().name("dynamio-tray".into()).spawn(|| unsafe { run() });
}

/// Explorer's own taskbar window (not ours), if it is running.
pub fn real_tray() -> Option<HWND> {
    struct Find {
        me: u32,
        found: Option<HWND>,
    }
    unsafe extern "system" fn each(h: HWND, lp: LPARAM) -> BOOL {
        unsafe {
            let f = &mut *(lp.0 as *mut Find);
            let mut buf = [0u16; 32];
            let n = GetClassNameW(h, &mut buf) as usize;
            if String::from_utf16_lossy(&buf[..n]) == "Shell_TrayWnd" {
                let mut pid = 0;
                GetWindowThreadProcessId(h, Some(&mut pid));
                if pid != f.me {
                    f.found = Some(h);
                    return false.into();
                }
            }
            true.into()
        }
    }
    let mut f = Find { me: std::process::id(), found: None };
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut f as *mut Find as isize));
    }
    f.found
}

unsafe fn run() {
    unsafe {
        let module = GetModuleHandleW(None).unwrap_or_default();
        let class = WNDCLASSW { lpfnWndProc: Some(wnd_proc), hInstance: module.into(), lpszClassName: w!("Shell_TrayWnd"), ..Default::default() };
        RegisterClassW(&class);
        let hwnd = match CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WINDOW_EX_STYLE(0),
            w!("Shell_TrayWnd"),
            w!(""),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(module.into()),
            None,
        ) {
            Ok(h) => h,
            Err(e) => {
                log::warn!("tray host unavailable: {e}");
                return;
            }
        };
        raise(hwnd);
        HOST.store(hwnd.0 as isize, Ordering::SeqCst);
        // Ask every app to re-add its icons (they now land here first).
        let msg = RegisterWindowMessageW(w!("TaskbarCreated"));
        let _ = PostMessageW(Some(HWND_BROADCAST), msg, WPARAM(0), LPARAM(0));
        // Keep ahead of Explorer's taskbar in z-order, and drop icons whose app has gone.
        SetTimer(Some(hwnd), 1, 1000, None);
        log::debug!("tray host running");

        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}

fn raise(hwnd: HWND) {
    unsafe {
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_COPYDATA => {
                let cds = &*(lparam.0 as *const COPYDATASTRUCT);
                // Forward first so Explorer's tray (and app bars) behave exactly as before.
                let mut result = 1usize; // "success" if there's no real tray to ask
                if let Some(real) = real_tray() {
                    let mut r = 0usize;
                    if SendMessageTimeoutW(real, WM_COPYDATA, wparam, lparam, SMTO_ABORTIFHUNG, 1500, Some(&mut r)).0 != 0 {
                        result = r;
                    }
                }
                if cds.dwData == 1 && !cds.lpData.is_null() {
                    let data = std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize);
                    notify(data);
                }
                LRESULT(result as isize)
            }
            WM_TIMER => {
                if !ASIDE.load(Ordering::SeqCst) {
                    raise(hwnd);
                }
                prune();
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

fn u32_at(d: &[u8], off: usize) -> Option<u32> {
    d.get(off..off + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn wide_at(d: &[u8], off: usize, chars: usize) -> String {
    let Some(b) = d.get(off..(off + chars * 2).min(d.len())) else { return String::new() };
    let w: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
    String::from_utf16_lossy(&w)
}

fn handle32(v: u32) -> isize {
    v as i32 as isize // 32-bit handles are sign-extended
}

/// Handles one Shell_NotifyIcon message (header + 32-bit NOTIFYICONDATAW).
fn notify(data: &[u8]) {
    if u32_at(data, 0) != Some(SIGNATURE) {
        return;
    }
    let Some(op) = u32_at(data, 4) else { return };
    let nid = &data[8..];
    let (Some(owner), Some(uid), Some(flags)) = (u32_at(nid, OFF_HWND), u32_at(nid, OFF_UID), u32_at(nid, OFF_FLAGS)) else {
        return;
    };
    let owner = handle32(owner);
    let guid: Option<[u8; 16]> = (flags & NIF_GUID != 0).then(|| nid.get(OFF_GUID..OFF_GUID + 16)).flatten().map(|g| g.try_into().unwrap());
    let key = match guid {
        Some(g) => g.iter().map(|b| format!("{b:02x}")).collect(),
        None => format!("{owner:x}:{uid}"),
    };

    let mut guard = STATE.lock().unwrap();
    let Some(state) = guard.as_mut() else { return };
    match op {
        NIM_DELETE => state.icons.retain(|i| i.key != key),
        NIM_ADD | NIM_MODIFY | NIM_SETVERSION => {
            // Some apps identify an icon by GUID in NIM_ADD but send NIM_SETVERSION (or
            // updates) without it: fall back to the owner window + id.
            let pos = match state.icons.iter().position(|i| i.key == key).or_else(|| {
                (guid.is_none()).then(|| state.icons.iter().position(|i| i.owner == owner && i.uid == uid)).flatten()
            }) {
                Some(p) => p,
                None => {
                    if op == NIM_SETVERSION {
                        return;
                    }
                    state.icons.push(Icon {
                        key: key.clone(),
                        owner,
                        uid,
                        has_guid: guid.is_some(),
                        callback: 0,
                        version: None,
                        tip: String::new(),
                        image: None,
                        hidden: false,
                    });
                    state.icons.len() - 1
                }
            };
            let icon = &mut state.icons[pos];
            icon.owner = owner;
            icon.uid = uid;
            if op == NIM_SETVERSION {
                icon.version = Some(u32_at(nid, OFF_VERSION).unwrap_or(0));
            } else {
                if flags & NIF_MESSAGE != 0 {
                    icon.callback = u32_at(nid, OFF_CALLBACK).unwrap_or(0);
                }
                if flags & NIF_TIP != 0 {
                    icon.tip = wide_at(nid, OFF_TIP, 128);
                }
                if flags & NIF_STATE != 0 {
                    let (s, mask) = (u32_at(nid, OFF_STATE).unwrap_or(0), u32_at(nid, OFF_STATE_MASK).unwrap_or(0));
                    if mask & NIS_HIDDEN != 0 {
                        icon.hidden = s & NIS_HIDDEN != 0;
                    }
                }
                if flags & NIF_ICON != 0 {
                    let h = handle32(u32_at(nid, OFF_HICON).unwrap_or(0));
                    let fresh = if h == 0 { None } else { capture(h) };
                    let same = match (&fresh, &icon.image) {
                        (Some(a), Some(b)) => a.width == b.width && a.height == b.height && a.rgba == b.rgba,
                        (None, None) => true,
                        _ => false,
                    };
                    if !same {
                        icon.image = fresh.map(Arc::new);
                    }
                }
            }
        }
        _ => return,
    }
    publish(state);
}

/// Copies another process's icon handle into RGBA before the app can destroy it.
fn capture(h: isize) -> Option<ArtImage> {
    unsafe {
        let copy = CopyIcon(HICON(h as *mut c_void)).ok()?;
        let img = crate::icons::hicon_to_rgba(copy);
        let _ = DestroyIcon(copy);
        img
    }
}

fn prune() {
    let mut guard = STATE.lock().unwrap();
    let Some(state) = guard.as_mut() else { return };
    let before = state.icons.len();
    state.icons.retain(|i| unsafe { IsWindow(Some(HWND(i.owner as *mut c_void))).as_bool() });
    if state.icons.len() != before {
        publish(state);
    }
}

fn publish(state: &mut State) {
    let list: Vec<TrayIcon> = state
        .icons
        .iter()
        .filter(|i| !i.hidden && i.image.is_some())
        .map(|i| TrayIcon { key: i.key.clone(), tip: i.tip.clone(), icon: i.image.clone() })
        .collect();
    let same = state.last_sent.as_ref().is_some_and(|old| {
        old.len() == list.len()
            && old.iter().zip(&list).all(|(a, b)| {
                a.key == b.key
                    && a.tip == b.tip
                    && match (&a.icon, &b.icon) {
                        (Some(x), Some(y)) => Arc::ptr_eq(x, y),
                        (None, None) => true,
                        _ => false,
                    }
            })
    });
    if !same {
        state.last_sent = Some(list.clone());
        (state.on_change)(list);
    }
}

/// Sends a click to the app that owns the icon, the way Explorer's tray does.
/// `(x, y)` is the anchor point in screen pixels (used by version-4 icons).
pub fn click(key: &str, button: Button, x: i32, y: i32) {
    let (owner, uid, callback, version) = {
        let guard = STATE.lock().unwrap();
        let Some(i) = guard.as_ref().and_then(|s| s.icons.iter().find(|i| i.key == key)) else { return };
        // Unknown version: GUID icons come from the modern API, which pairs with version 4.
        (i.owner, i.uid, i.callback, i.version.unwrap_or(if i.has_guid { 4 } else { 0 }))
    };
    if callback == 0 {
        return;
    }
    let hwnd = HWND(owner as *mut c_void);
    unsafe {
        // Let the app bring its window or menu to the front.
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let _ = AllowSetForegroundWindow(pid);
        let send = |event: u32| {
            let (wp, lp) = if version >= 4 {
                let anchor = ((y as u32 & 0xFFFF) << 16) | (x as u32 & 0xFFFF);
                (anchor as usize, ((uid & 0xFFFF) << 16 | (event & 0xFFFF)) as isize)
            } else {
                (uid as usize, event as isize)
            };
            let _ = PostMessageW(Some(hwnd), callback, WPARAM(wp), LPARAM(lp));
        };
        match button {
            Button::Left => {
                send(WM_LBUTTONDOWN);
                send(WM_LBUTTONUP);
                if version >= 4 {
                    send(NIN_SELECT);
                }
            }
            Button::Double => {
                send(WM_LBUTTONDBLCLK);
                send(WM_LBUTTONUP);
            }
            Button::Right => {
                send(WM_RBUTTONDOWN);
                send(WM_RBUTTONUP);
                if version >= 4 {
                    send(WM_CONTEXTMENU);
                }
            }
            Button::Middle => {
                send(WM_MBUTTONDOWN);
                send(WM_MBUTTONUP);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(op: u32, owner: u32, uid: u32, flags: u32, tip: &str) -> Vec<u8> {
        let mut d = vec![0u8; 8 + 956];
        d[0..4].copy_from_slice(&SIGNATURE.to_le_bytes());
        d[4..8].copy_from_slice(&op.to_le_bytes());
        let n = &mut d[8..];
        n[0..4].copy_from_slice(&956u32.to_le_bytes());
        n[OFF_HWND..OFF_HWND + 4].copy_from_slice(&owner.to_le_bytes());
        n[OFF_UID..OFF_UID + 4].copy_from_slice(&uid.to_le_bytes());
        n[OFF_FLAGS..OFF_FLAGS + 4].copy_from_slice(&flags.to_le_bytes());
        n[OFF_CALLBACK..OFF_CALLBACK + 4].copy_from_slice(&0x8001u32.to_le_bytes());
        for (i, c) in tip.encode_utf16().enumerate() {
            n[OFF_TIP + i * 2..OFF_TIP + i * 2 + 2].copy_from_slice(&c.to_le_bytes());
        }
        d
    }

    #[test]
    fn parses_add_modify_delete() {
        *STATE.lock().unwrap() = Some(State { icons: Vec::new(), on_change: Box::new(|_| {}), last_sent: None });
        notify(&message(NIM_ADD, 0x1234, 7, NIF_MESSAGE | NIF_TIP, "Hello"));
        notify(&message(NIM_MODIFY, 0x1234, 7, NIF_TIP, "Updated"));
        {
            let g = STATE.lock().unwrap();
            let icons = &g.as_ref().unwrap().icons;
            assert_eq!(icons.len(), 1);
            assert_eq!(icons[0].tip, "Updated");
            assert_eq!(icons[0].callback, 0x8001);
            assert_eq!(icons[0].uid, 7);
        }
        notify(&message(NIM_DELETE, 0x1234, 7, 0, ""));
        assert!(STATE.lock().unwrap().as_ref().unwrap().icons.is_empty());
        assert_eq!(wide_at(&[b'h', 0, b'i', 0, 0, 0, b'x', 0], 0, 4), "hi");
        assert_eq!(handle32(0xFFFF_FFFE), -2);
    }
}
