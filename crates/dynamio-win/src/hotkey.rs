//! Global hotkeys via `RegisterHotKey` on a dedicated message-loop thread.

use dynamio_core::hotkey::Hotkey;
use std::sync::mpsc;
use std::thread::JoinHandle;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, PeekMessageW, PostThreadMessageW, MSG, PM_NOREMOVE, WM_HOTKEY, WM_QUIT, WM_USER,
};

/// Owns the hotkey thread; dropping it unregisters everything.
pub struct HotkeyThread {
    thread_id: u32,
    join: Option<JoinHandle<()>>,
}

impl HotkeyThread {
    /// Registers `bindings` (id, hotkey) and calls `on_hotkey(id)` from the hotkey thread.
    pub fn spawn(bindings: Vec<(i32, Hotkey)>, on_hotkey: impl Fn(i32) + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel();
        let join = std::thread::Builder::new()
            .name("dynamio-hotkeys".into())
            .spawn(move || unsafe {
                // Force creation of this thread's message queue before publishing its id.
                let mut msg = MSG::default();
                let _ = PeekMessageW(&mut msg, None, WM_USER, WM_USER, PM_NOREMOVE);
                let _ = tx.send(GetCurrentThreadId());

                for (id, hk) in &bindings {
                    match vk_code(&hk.key) {
                        Some(vk) => {
                            if let Err(e) = RegisterHotKey(None, *id, modifiers(hk), vk) {
                                log::warn!("could not register hotkey {hk:?} (already taken?): {e}");
                            }
                        }
                        None => log::warn!("unknown key {:?} in hotkey", hk.key),
                    }
                }
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    if msg.message == WM_HOTKEY {
                        on_hotkey(msg.wParam.0 as i32);
                    }
                }
                for (id, _) in &bindings {
                    let _ = UnregisterHotKey(None, *id);
                }
            })
            .expect("spawn hotkey thread");
        let thread_id = rx.recv().unwrap_or(0);
        Self { thread_id, join: Some(join) }
    }
}

impl Drop for HotkeyThread {
    fn drop(&mut self) {
        unsafe {
            let _ = PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

fn modifiers(hk: &Hotkey) -> HOT_KEY_MODIFIERS {
    let mut m = MOD_NOREPEAT;
    if hk.ctrl {
        m |= MOD_CONTROL;
    }
    if hk.alt {
        m |= MOD_ALT;
    }
    if hk.shift {
        m |= MOD_SHIFT;
    }
    if hk.win {
        m |= MOD_WIN;
    }
    m
}

pub fn vk_code(key: &str) -> Option<u32> {
    let k = key.to_ascii_uppercase();
    if k.len() == 1 {
        let c = k.as_bytes()[0];
        if c.is_ascii_alphanumeric() {
            return Some(c as u32); // VK_A..VK_Z / VK_0..VK_9 equal their ASCII codes
        }
    }
    if let Some(n) = k.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()) {
        if (1..=24).contains(&n) {
            return Some(0x70 + n - 1);
        }
    }
    Some(match k.as_str() {
        "SPACE" => 0x20,
        "ENTER" | "RETURN" => 0x0D,
        "TAB" => 0x09,
        "ESC" | "ESCAPE" => 0x1B,
        "BACKQUOTE" | "`" | "GRAVE" => 0xC0,
        "SLASH" | "/" => 0xBF, // VK_OEM_2: the "/?" key on US layouts
        "HOME" => 0x24,
        "END" => 0x23,
        "PAUSE" => 0x13,
        "LEFT" => 0x25,
        "UP" => 0x26,
        "RIGHT" => 0x27,
        "DOWN" => 0x28,
        _ => return None,
    })
}
