//! Windows virtual desktops — our equivalent of Linux workspaces.
//!
//! There's no public API for enumerating desktops, but Explorer mirrors the list and the
//! current desktop into the registry, which is stable across Windows 10 and 11. Switching
//! uses the documented Ctrl+Win+Left/Right shortcut.

use dynamio_core::Desktops;
use std::ffi::c_void;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_BINARY};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP,
    VIRTUAL_KEY, VK_CONTROL, VK_LEFT, VK_LWIN, VK_RIGHT,
};

const KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops");

fn read_binary(name: PCWSTR) -> Option<Vec<u8>> {
    unsafe {
        let mut size = 0u32;
        if RegGetValueW(HKEY_CURRENT_USER, KEY, name, RRF_RT_REG_BINARY, None, None, Some(&mut size)) != ERROR_SUCCESS {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        let st = RegGetValueW(
            HKEY_CURRENT_USER,
            KEY,
            name,
            RRF_RT_REG_BINARY,
            None,
            Some(buf.as_mut_ptr() as *mut c_void),
            Some(&mut size),
        );
        (st == ERROR_SUCCESS).then(|| {
            buf.truncate(size as usize);
            buf
        })
    }
}

pub fn current() -> Desktops {
    let ids = read_binary(w!("VirtualDesktopIDs")).unwrap_or_default();
    let count = (ids.len() / 16).max(1);
    let current = read_binary(w!("CurrentVirtualDesktop"))
        .and_then(|cur| ids.chunks_exact(16).position(|id| id == cur.as_slice()))
        .unwrap_or(0);
    Desktops { count, current }
}

/// Moves from `from` to `to` by replaying Ctrl+Win+Arrow.
pub fn switch(from: usize, to: usize) {
    if from == to {
        return;
    }
    let arrow = if to > from { VK_RIGHT } else { VK_LEFT };
    let key = |vk: VIRTUAL_KEY, up: bool, ext: bool| {
        let mut flags = KEYBD_EVENT_FLAGS(0);
        if up {
            flags |= KEYEVENTF_KEYUP;
        }
        if ext {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
        }
    };
    let mut inputs = vec![key(VK_CONTROL, false, false), key(VK_LWIN, false, true)];
    for _ in 0..from.abs_diff(to) {
        inputs.push(key(arrow, false, true));
        inputs.push(key(arrow, true, true));
    }
    inputs.push(key(VK_LWIN, true, true));
    inputs.push(key(VK_CONTROL, true, false));
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}
