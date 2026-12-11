//! Primary display modes (resolution + refresh rate).

use windows::core::PCWSTR;
use windows::Win32::Graphics::Gdi::{
    ChangeDisplaySettingsExW, EnumDisplaySettingsW, CDS_TYPE, CDS_UPDATEREGISTRY, DEVMODEW, DISP_CHANGE_SUCCESSFUL,
    DM_DISPLAYFREQUENCY, DM_PELSHEIGHT, DM_PELSWIDTH, ENUM_CURRENT_SETTINGS, ENUM_DISPLAY_SETTINGS_MODE,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Mode {
    pub width: u32,
    pub height: u32,
    pub hz: u32,
}

impl std::fmt::Display for Mode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} × {}  ·  {} Hz", self.width, self.height, self.hz)
    }
}

fn devmode() -> DEVMODEW {
    DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() }
}

pub fn current() -> Option<Mode> {
    let mut dm = devmode();
    unsafe { EnumDisplaySettingsW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut dm).as_bool() }.then(|| Mode {
        width: dm.dmPelsWidth,
        height: dm.dmPelsHeight,
        hz: dm.dmDisplayFrequency,
    })
}

/// All 32-bit modes of the primary display, largest and fastest first.
pub fn modes() -> Vec<Mode> {
    let mut out = Vec::new();
    let mut i = 0u32;
    loop {
        let mut dm = devmode();
        if !unsafe { EnumDisplaySettingsW(PCWSTR::null(), ENUM_DISPLAY_SETTINGS_MODE(i), &mut dm) }.as_bool() {
            break;
        }
        i += 1;
        if dm.dmBitsPerPel == 32 && dm.dmPelsWidth >= 800 {
            out.push(Mode { width: dm.dmPelsWidth, height: dm.dmPelsHeight, hz: dm.dmDisplayFrequency });
        }
    }
    out.sort_by(|a, b| (b.width * b.height, b.hz).cmp(&(a.width * a.height, a.hz)));
    out.dedup();
    out
}

fn change(mode: Mode, flags: CDS_TYPE) -> Result<(), String> {
    let mut dm = devmode();
    dm.dmPelsWidth = mode.width;
    dm.dmPelsHeight = mode.height;
    dm.dmDisplayFrequency = mode.hz;
    dm.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY;
    let r = unsafe { ChangeDisplaySettingsExW(PCWSTR::null(), Some(&dm), None, flags, None) };
    if r == DISP_CHANGE_SUCCESSFUL { Ok(()) } else { Err(format!("display change failed ({})", r.0)) }
}

/// Switches to `mode` for this session only; `keep` makes it permanent, `revert` undoes it.
pub fn try_mode(mode: Mode) -> Result<(), String> {
    change(mode, CDS_TYPE(0))
}

pub fn keep(mode: Mode) -> Result<(), String> {
    change(mode, CDS_UPDATEREGISTRY)
}

/// Back to the mode stored in the registry.
pub fn revert() {
    unsafe {
        let _ = ChangeDisplaySettingsExW(PCWSTR::null(), None, None, CDS_TYPE(0), None);
    }
}
