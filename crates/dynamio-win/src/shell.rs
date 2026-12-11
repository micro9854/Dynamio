//! Launching things and a few session actions.

use std::path::{Path, PathBuf};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Opens anything ShellExecute understands (exe, document, .lnk, URI) on a short-lived
/// STA thread so a slow handler never stalls the UI.
pub fn launch(target: impl Into<String>, args: Option<String>) {
    let target = target.into();
    std::thread::spawn(move || {
        crate::com_init_sta();
        let file = HSTRING::from(target.as_str());
        let params = args.as_deref().map(HSTRING::from);
        let res = unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                &file,
                params.as_ref().map_or(PCWSTR::null(), |p| PCWSTR(p.as_ptr())),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        // ShellExecute returns a pseudo-HINSTANCE; values <= 32 are error codes.
        if res.0 as isize <= 32 {
            log::warn!("failed to launch {target:?} (code {})", res.0 as isize);
        }
    });
}

pub fn lock_workstation() {
    if let Err(e) = unsafe { LockWorkStation() } {
        log::warn!("LockWorkStation failed: {e}");
    }
}

#[derive(Debug, Clone)]
pub struct StartMenuEntry {
    pub name: String,
    pub path: PathBuf,
}

/// Shortcuts from the per-user and all-users Start Menu, de-duplicated by name.
pub fn start_menu_entries() -> Vec<StartMenuEntry> {
    let mut roots = Vec::new();
    if let Some(p) = std::env::var_os("ProgramData") {
        roots.push(PathBuf::from(p).join(r"Microsoft\Windows\Start Menu\Programs"));
    }
    if let Some(p) = std::env::var_os("APPDATA") {
        roots.push(PathBuf::from(p).join(r"Microsoft\Windows\Start Menu\Programs"));
    }
    let mut out: Vec<StartMenuEntry> = Vec::new();
    for root in roots {
        walk(&root, 0, &mut out);
    }
    out.sort_by_key(|e| e.name.to_lowercase());
    out.dedup_by(|a, b| a.name.eq_ignore_ascii_case(&b.name));
    out
}

fn walk(dir: &Path, depth: u32, out: &mut Vec<StartMenuEntry>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if depth < 4 {
                walk(&path, depth + 1, out);
            }
            continue;
        }
        let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
        if !matches!(ext.as_deref(), Some("lnk" | "url" | "appref-ms")) {
            continue;
        }
        let Some(name) = path.file_stem().and_then(|s| s.to_str()).map(str::to_owned) else { continue };
        let lower = name.to_lowercase();
        if lower.contains("uninstall") || lower.contains("readme") {
            continue;
        }
        out.push(StartMenuEntry { name, path });
    }
}
