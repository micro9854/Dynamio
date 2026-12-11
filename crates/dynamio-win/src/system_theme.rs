//! Windows light/dark preference and accent colour.

use dynamio_core::Rgb;
use std::ffi::c_void;
use windows::core::w;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::Graphics::Dwm::DwmGetColorizationColor;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};

/// `true` if Windows is set to light mode for apps; `None` if the value is unavailable.
pub fn apps_use_light_theme() -> Option<bool> {
    let mut data: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut data as *mut u32 as *mut c_void),
            Some(&mut size),
        )
    };
    (status == ERROR_SUCCESS).then_some(data != 0)
}

/// The DWM colourisation (accent) colour.
pub fn accent_color() -> Option<Rgb> {
    let mut argb: u32 = 0;
    let mut opaque = Default::default();
    unsafe { DwmGetColorizationColor(&mut argb, &mut opaque) }.ok()?;
    Some(Rgb::new((argb >> 16) as u8, (argb >> 8) as u8, argb as u8))
}
