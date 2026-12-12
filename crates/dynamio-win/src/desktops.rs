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

/// Goes to desktop `n` (0-based) the way Linux workspaces work: desktops that don't exist
/// yet are made. Meant for Win+number (and the bar's desktop pills), so it runs after the
/// shortcut's key event is done and leaves the Win key (still held by the user) alone. With
/// the slide on, the windows slide out and in around the switch (see `deskslide`).
pub fn go_to(n: usize) {
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(15));
        let d = current();
        if n == d.current {
            return;
        }
        if crate::deskslide::enabled() {
            crate::deskslide::run(d.current, n, move || send_go_to(n, d));
        } else {
            send_go_to(n, d);
        }
    });
}

/// The Ctrl+Win+Arrow (and Ctrl+Win+D) presses that take Windows from `d` to desktop `n`.
/// Whether Win is still held is read now, as the keys are sent.
fn send_go_to(n: usize, d: Desktops) {
    let win_held = crate::winkey::win_held();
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
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: crate::winkey::MAGIC },
            },
        }
    };
    let tap = |inputs: &mut Vec<INPUT>, vk: VIRTUAL_KEY, ext: bool| {
        inputs.push(key(vk, false, ext));
        inputs.push(key(vk, true, ext));
    };
    let mut inputs = vec![key(VK_CONTROL, false, false)];
    if !win_held {
        inputs.push(key(VK_LWIN, false, true));
    }
    if n < d.count {
        let arrow = if n > d.current { VK_RIGHT } else { VK_LEFT };
        for _ in 0..n.abs_diff(d.current) {
            tap(&mut inputs, arrow, true);
        }
    } else {
        // To the last desktop, then make new ones (each new desktop opens as it's made).
        for _ in 0..(d.count - 1).saturating_sub(d.current) {
            tap(&mut inputs, VK_RIGHT, true);
        }
        for _ in 0..(n + 1 - d.count) {
            tap(&mut inputs, VIRTUAL_KEY(b'D' as u16), false);
        }
    }
    if !win_held {
        inputs.push(key(VK_LWIN, true, true));
    }
    inputs.push(key(VK_CONTROL, true, false));
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

/// Every desktop's id, in order.
pub fn ids() -> Vec<windows::core::GUID> {
    read_binary(w!("VirtualDesktopIDs")).unwrap_or_default().chunks_exact(16).map(guid_of).collect()
}

fn guid_of(b: &[u8]) -> windows::core::GUID {
    windows::core::GUID {
        data1: u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        data2: u16::from_le_bytes([b[4], b[5]]),
        data3: u16::from_le_bytes([b[6], b[7]]),
        data4: [b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]],
    }
}

/// The current desktop's id, as Explorer records it.
pub fn current_id() -> Option<windows::core::GUID> {
    let b = read_binary(w!("CurrentVirtualDesktop"))?;
    if b.len() < 16 {
        return None;
    }
    Some(guid_of(&b[..16]))
}

/// The wallpaper Windows 11 keeps for one virtual desktop, if it has its own.
pub fn wallpaper_of(id: &windows::core::GUID) -> Option<String> {
    use windows::Win32::System::Registry::RRF_RT_REG_SZ;
    let key: Vec<u16> = format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops\Desktops\{{{id:?}}}")
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let key = PCWSTR(key.as_ptr());
    unsafe {
        let mut size = 0u32;
        if RegGetValueW(HKEY_CURRENT_USER, key, w!("Wallpaper"), RRF_RT_REG_SZ, None, None, Some(&mut size)) != ERROR_SUCCESS
            || size < 4
        {
            return None;
        }
        let mut buf = vec![0u16; size as usize / 2];
        let st = RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            w!("Wallpaper"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut c_void),
            Some(&mut size),
        );
        if st != ERROR_SUCCESS {
            return None;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let s = String::from_utf16_lossy(&buf[..len]);
        (!s.is_empty()).then_some(s)
    }
}

thread_local! {
    static VDM: Option<windows::Win32::UI::Shell::IVirtualDesktopManager> = unsafe {
        use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_APARTMENTTHREADED};
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        CoCreateInstance(&windows::Win32::UI::Shell::VirtualDesktopManager, None, CLSCTX_ALL).ok()
    };
}

/// The virtual desktop a window belongs to (None if unknown, e.g. not shown yet).
pub fn window_desktop(h: isize) -> Option<windows::core::GUID> {
    VDM.with(|m| {
        let id = unsafe { m.as_ref()?.GetWindowDesktopId(windows::Win32::Foundation::HWND(h as *mut c_void)).ok()? };
        (id != windows::core::GUID::zeroed()).then_some(id)
    })
}
