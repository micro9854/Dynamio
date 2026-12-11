//! Current desktop wallpaper path.

use std::ffi::{c_void, OsString};
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

/// Path of the primary wallpaper image, if there is one we can read.
///
/// Falls back to Windows' cached `TranscodedWallpaper` (no extension; callers must sniff the
/// format) when the configured path is missing, e.g. after the source file was deleted.
pub fn current_wallpaper() -> Option<PathBuf> {
    let mut buf = [0u16; 1024];
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf.len() as u32,
            Some(buf.as_mut_ptr() as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .is_ok();
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    if ok && len > 0 {
        let p = PathBuf::from(OsString::from_wide(&buf[..len]));
        if p.is_file() {
            return Some(p);
        }
    }
    let cached = PathBuf::from(std::env::var_os("APPDATA")?).join(r"Microsoft\Windows\Themes\TranscodedWallpaper");
    // An empty path from SPI means "solid colour": don't resurrect a stale cached image then.
    (len > 0 && cached.is_file()).then_some(cached)
}
