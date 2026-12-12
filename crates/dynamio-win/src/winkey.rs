//! "Tap the Windows key to open the launcher."
//!
//! A low-level keyboard hook watches the Win keys. If Win is pressed and released with no
//! other key in between, we inject a harmless unassigned key just before the release —
//! Windows then treats it as a Win+key chord and does not open Start — and fire the
//! callback. Any real chord (Win+E, Win+Tab, ...) passes through untouched, except the
//! Win+... shortcuts Dynamio itself binds (see [`set_chords`]), which are handled here.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_CONTROL,
    VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, SetWindowsHookExW, KBDLLHOOKSTRUCT, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP,
    WM_SYSKEYDOWN, WM_SYSKEYUP,
};

/// Marks our own injected events so the hook ignores them.
pub const MAGIC: usize = 0x4459_4E41; // "DYNA"
/// Unassigned virtual key; pressing it does nothing but breaks the "Win alone" gesture.
const VK_DUMMY: u16 = 0xE8;

static ENABLED: AtomicBool = AtomicBool::new(false);
static WIN_DOWN: AtomicBool = AtomicBool::new(false);
static CHORD: AtomicBool = AtomicBool::new(false);
static CALLBACK: OnceLock<Mutex<Box<dyn Fn() + Send>>> = OnceLock::new();

/// A Win+... shortcut handled inside the hook, so it works even when another program has
/// already registered the same combination with `RegisterHotKey`.
struct Chord {
    id: i32,
    vk: u16,
    ctrl: bool,
    alt: bool,
    shift: bool,
}

struct Chords {
    list: Vec<Chord>,
    on_chord: Box<dyn Fn(i32) + Send>,
    /// Key whose key-up we must also swallow.
    swallowing: Option<u16>,
}

static CHORDS: Mutex<Option<Chords>> = Mutex::new(None);

/// Replaces the Win+... shortcuts the hook handles. `on_chord(id)` runs inside the hook.
pub fn set_chords(bindings: Vec<(i32, dynamio_core::hotkey::Hotkey)>, on_chord: impl Fn(i32) + Send + 'static) {
    let list = bindings
        .into_iter()
        .filter_map(|(id, hk)| {
            let vk = crate::hotkey::vk_code(&hk.key)? as u16;
            Some(Chord { id, vk, ctrl: hk.ctrl, alt: hk.alt, shift: hk.shift })
        })
        .collect();
    if let Ok(mut c) = CHORDS.lock() {
        *c = Some(Chords { list, on_chord: Box::new(on_chord), swallowing: None });
    }
}

fn held(vk: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(vk.0 as i32) < 0 }
}

/// Returns true if the event was one of our chords (and must be swallowed).
fn handle_chord(vk: u16, down: bool, up: bool) -> bool {
    let Ok(mut guard) = CHORDS.lock() else { return false };
    let Some(chords) = guard.as_mut() else { return false };
    if up && chords.swallowing == Some(vk) {
        chords.swallowing = None;
        return true;
    }
    if !down || !WIN_DOWN.load(Ordering::Relaxed) {
        return false;
    }
    let (ctrl, alt, shift) = (held(VK_CONTROL), held(VK_MENU), held(VK_SHIFT));
    let Some(id) = chords.list.iter().find(|c| c.vk == vk && c.ctrl == ctrl && c.alt == alt && c.shift == shift).map(|c| c.id)
    else {
        return false;
    };
    if chords.swallowing != Some(vk) {
        // First press (not auto-repeat): a harmless key keeps Start and the Alt menu from
        // opening when the modifiers are released, then run the action.
        chords.swallowing = Some(vk);
        send_dummy();
        (chords.on_chord)(id);
    }
    true
}

/// Installs the hook on the *calling* thread, which must run a message loop (the UI
/// thread). `on_tap` runs inside the hook: keep it quick.
pub fn start(on_tap: impl Fn() + Send + 'static) {
    if CALLBACK.set(Mutex::new(Box::new(on_tap))).is_err() {
        return; // already installed
    }
    unsafe {
        let module = GetModuleHandleW(None).ok();
        match SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), module.map(Into::into), 0) {
            Ok(_) => log::debug!("Win-key hook installed"),
            Err(e) => log::warn!("Win-key hook unavailable: {e}"),
        }
    }
}

/// winit registers for raw keyboard input with RIDEV_INPUTSINK; while that registration
/// exists, Windows stops calling this process's low-level keyboard hook. Slint only needs
/// ordinary key messages, so drop the raw keyboard registration (mouse is left alone).
pub fn drop_raw_keyboard() {
    use windows::Win32::UI::Input::{RegisterRawInputDevices, RAWINPUTDEVICE, RIDEV_REMOVE};
    let dev = RAWINPUTDEVICE { usUsagePage: 0x01, usUsage: 0x06, dwFlags: RIDEV_REMOVE, hwndTarget: Default::default() };
    match unsafe { RegisterRawInputDevices(&[dev], std::mem::size_of::<RAWINPUTDEVICE>() as u32) } {
        Ok(()) => log::debug!("raw keyboard input unregistered"),
        Err(e) => log::debug!("raw keyboard unregister: {e}"),
    }
}

/// Something other than a key was used with Win (a Win+drag): releasing Win must neither
/// open the launcher nor Start.
pub fn mark_chord() {
    if WIN_DOWN.load(Ordering::Relaxed) && !CHORD.swap(true, Ordering::Relaxed) {
        send_dummy();
    }
}

/// True while a Win key is physically held (as the keyboard hook saw it).
pub fn win_held() -> bool {
    WIN_DOWN.load(Ordering::Relaxed)
}

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

fn send_dummy() {
    let key = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: VIRTUAL_KEY(VK_DUMMY), wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: MAGIC },
        },
    };
    let inputs = [key(Default::default()), key(KEYEVENTF_KEYUP)];
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        if code >= 0 {
            let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
            if kb.dwExtraInfo != MAGIC {
                let vk = kb.vkCode as u16;
                let is_win = vk == VK_LWIN.0 || vk == VK_RWIN.0;
                let msg = wparam.0 as u32;
                let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
                let up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
                if !is_win && handle_chord(vk, down, up) {
                    CHORD.store(true, Ordering::Relaxed);
                    return LRESULT(1);
                }
                if is_win && down {
                    // Auto-repeat sends more downs; only the first starts a gesture.
                    if !WIN_DOWN.swap(true, Ordering::Relaxed) {
                        CHORD.store(false, Ordering::Relaxed);
                    }
                } else if is_win && up {
                    let tap = WIN_DOWN.swap(false, Ordering::Relaxed) && !CHORD.load(Ordering::Relaxed);
                    if tap && ENABLED.load(Ordering::Relaxed) {
                        send_dummy(); // cancels Start before the Win-up reaches the shell
                        if let Some(cb) = CALLBACK.get() {
                            if let Ok(cb) = cb.lock() {
                                cb();
                            }
                        }
                    }
                } else if down && WIN_DOWN.load(Ordering::Relaxed) {
                    CHORD.store(true, Ordering::Relaxed);
                }
            }
        }
        CallNextHookEx(None, code, wparam, lparam)
    }
}
