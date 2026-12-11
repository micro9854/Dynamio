//! "Start with Windows": the per-user Run key (HKCU\...\CurrentVersion\Run), the same
//! place Task Manager's Startup apps page reads. No admin rights needed.

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
};

const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const VALUE: PCWSTR = w!("Dynamio");

/// The command Windows runs at sign-in: this executable, quoted.
fn command() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!("\"{}\"", exe.display()))
}

fn registered() -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let ok = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, VALUE, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size))
    };
    if ok.is_err() {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
}

/// True when Dynamio is set to start at sign-in (from any location).
pub fn is_enabled() -> bool {
    registered().is_some()
}

/// Adds or removes the startup entry.
pub fn set(on: bool) -> windows::core::Result<()> {
    unsafe {
        if on {
            let cmd = command().ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
            let wide = HSTRING::from(cmd);
            let bytes = (wide.len() + 1) * 2;
            RegSetKeyValueW(HKEY_CURRENT_USER, RUN_KEY, VALUE, REG_SZ.0, Some(wide.as_ptr().cast()), bytes as u32).ok()
        } else {
            match RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, VALUE).ok() {
                Err(e) if e.code() == windows::Win32::Foundation::ERROR_FILE_NOT_FOUND.to_hresult() => Ok(()),
                r => r,
            }
        }
    }
}

/// If the entry points at an older copy of Dynamio, point it at this one.
pub fn refresh_path() {
    if let (Some(old), Some(new)) = (registered(), command()) {
        if !old.eq_ignore_ascii_case(&new) {
            if let Err(e) = set(true) {
                log::warn!("could not update the startup entry: {e}");
            }
        }
    }
}
