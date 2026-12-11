//! Extracting application icons as RGBA, for the dock.

use dynamio_core::ArtImage;
use std::ffi::c_void;
use windows::core::HSTRING;
use windows::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HGDIOBJ,
};
use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
use windows::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, PrivateExtractIconsW, HICON, ICONINFO};

/// Best-quality icon for `path` (exe, dll, lnk, any file) at roughly `size` px.
pub fn icon_for_path(path: &str, size: u32) -> Option<ArtImage> {
    if path.is_empty() {
        return None;
    }
    // PrivateExtractIcons gives a properly sized icon straight from the PE resources.
    if path.to_ascii_lowercase().ends_with(".exe") || path.to_ascii_lowercase().ends_with(".dll") {
        let mut name = [0u16; 260];
        let wide: Vec<u16> = path.encode_utf16().take(259).collect();
        name[..wide.len()].copy_from_slice(&wide);
        let mut icons = [HICON::default()];
        let n = unsafe { PrivateExtractIconsW(&name, 0, size as i32, size as i32, Some(&mut icons), None, 0) };
        if n > 0 && n != u32::MAX && !icons[0].is_invalid() {
            let img = hicon_to_rgba(icons[0]);
            unsafe {
                let _ = DestroyIcon(icons[0]);
            }
            if img.is_some() {
                return img;
            }
        }
    }
    // Fallback: the shell's association icon (works for .lnk, documents, folders).
    let mut info = SHFILEINFOW::default();
    let ok = unsafe {
        SHGetFileInfoW(
            &HSTRING::from(path),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        )
    };
    if ok == 0 || info.hIcon.is_invalid() {
        return None;
    }
    let img = hicon_to_rgba(info.hIcon);
    unsafe {
        let _ = DestroyIcon(info.hIcon);
    }
    img
}

pub(crate) fn hicon_to_rgba(icon: HICON) -> Option<ArtImage> {
    unsafe {
        let mut ii = ICONINFO::default();
        GetIconInfo(icon, &mut ii).ok()?;
        let result = (|| {
            if ii.hbmColor.is_invalid() {
                return None;
            }
            let mut bm = BITMAP::default();
            if GetObjectW(HGDIOBJ(ii.hbmColor.0), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut c_void)) == 0 {
                return None;
            }
            let (w, h) = (bm.bmWidth, bm.bmHeight);
            if w <= 0 || h <= 0 {
                return None;
            }
            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut px = vec![0u8; (w * h * 4) as usize];
            let dc = GetDC(None);
            let lines = GetDIBits(dc, ii.hbmColor, 0, h as u32, Some(px.as_mut_ptr() as *mut c_void), &mut bmi, DIB_RGB_COLORS);
            ReleaseDC(None, dc);
            if lines == 0 {
                return None;
            }
            let has_alpha = px.chunks_exact(4).any(|p| p[3] != 0);
            for p in px.chunks_exact_mut(4) {
                p.swap(0, 2); // BGRA -> RGBA
                if !has_alpha {
                    p[3] = 255;
                }
            }
            Some(ArtImage { width: w as u32, height: h as u32, rgba: px })
        })();
        let _ = DeleteObject(HGDIOBJ(ii.hbmColor.0));
        let _ = DeleteObject(HGDIOBJ(ii.hbmMask.0));
        result
    }
}
