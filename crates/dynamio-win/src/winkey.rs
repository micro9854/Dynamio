//! "Tap the Windows key to open the launcher."
//!
//! A low-level keyboard hook watches the Win keys. If Win is pressed and released with no
//! other key in between, we inject a harmless unassigned key just before the release —
//! Windows then treats it as a Win+key chord and does not open Start — and fire the
//! callback. Any real chord (Win+E, Win+Tab, Win+Alt+Space, ...) passes through untouched.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_LWIN, VK_RWIN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, SetWindowsHookExW, KBDLLHOOKSTRUCT, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP,
    WM_SYSKEYDOWN, WM_SYSKEYUP,
};

/// Marks our own injected events so the hook ignores them.
const MAGIC: usize = 0x4459_4E41; // "DYNA"
/// Unassigned virtual key; pressing it does nothing but breaks the "Win alone" gesture.
const VK_DUMMY: u16 = 0xE8;

static ENABLED: AtomicBool = AtomicBool::new(false);
static WIN_DOWN: AtomicBool = AtomicBool::new(false);
static CHORD: AtomicBool = AtomicBool::new(false);
static CALLBACK: OnceLock<Mutex<Box<dyn Fn() + Send>>> = OnceLock::new();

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

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
    if !on {
        WIN_DOWN.store(false, Ordering::Relaxed);
    }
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
        if code >= 0 && ENABLED.load(Ordering::Relaxed) {
            let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
            if kb.dwExtraInfo != MAGIC {
                let vk = kb.vkCode as u16;
                let is_win = vk == VK_LWIN.0 || vk == VK_RWIN.0;
                let msg = wparam.0 as u32;
                let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
                let up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
                if is_win && down {
                    // Auto-repeat sends more downs; only the first starts a gesture.
                    if !WIN_DOWN.swap(true, Ordering::Relaxed) {
                        CHORD.store(false, Ordering::Relaxed);
                    }
                } else if is_win && up {
                    if WIN_DOWN.swap(false, Ordering::Relaxed) && !CHORD.load(Ordering::Relaxed) {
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
