//! Current desktop wallpaper path.

use std::ffi::{c_void, OsString};
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

/// Sets the desktop wallpaper (all monitors) and saves it to the user profile.
/// Can take a moment while Windows transcodes the image; call off the UI thread.
pub fn set_wallpaper(path: &std::path::Path) -> windows::core::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::UI::WindowsAndMessaging::{SPI_SETDESKWALLPAPER, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE};
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);
    unsafe {
        SystemParametersInfoW(
            SPI_SETDESKWALLPAPER,
            0,
            Some(wide.as_mut_ptr() as *mut c_void),
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
        )
    }
}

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
