//! Launching things and a few session actions.

use std::path::{Path, PathBuf};

/// Splits what the user typed in the launcher into ShellExecute's file + parameters, the
/// way the Run dialog does: `cmd /k dir` -> (`cmd`, `/k dir`); quoted paths stay whole;
/// bare domains (`youtube.com`) become https URLs.
pub fn split_command(input: &str) -> (String, Option<String>) {
    let s = input.trim();
    if let Some(rest) = s.strip_prefix('"') {
        if let Some(end) = rest.find('"') {
            let args = rest[end + 1..].trim();
            return (rest[..end].to_string(), (!args.is_empty()).then(|| args.to_string()));
        }
    }
    // A whole existing path (may contain spaces) or a URI is taken as-is.
    if Path::new(s).exists() || s.contains("://") || s.ends_with(':') {
        return (s.to_string(), None);
    }
    let (file, args) = match s.split_once(char::is_whitespace) {
        Some((f, a)) => (f.to_string(), Some(a.trim().to_string())),
        None => (s.to_string(), None),
    };
    // `example.com` / `example.com/path`: a website, not a program.
    let host = file.split('/').next().unwrap_or("");
    let looks_web = args.is_none()
        && host.contains('.')
        && !host.to_ascii_lowercase().ends_with(".exe")
        && host.rsplit('.').next().is_some_and(|tld| tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic()));
    if looks_web {
        return (format!("https://{file}"), None);
    }
    (file, args)
}

#[cfg(test)]
mod tests {
    use super::split_command;

    #[test]
    fn splits_like_the_run_dialog() {
        assert_eq!(split_command("notepad"), ("notepad".into(), None));
        assert_eq!(split_command("cmd /k dir"), ("cmd".into(), Some("/k dir".into())));
        assert_eq!(split_command("\"C:\\My App\\a.exe\" -x"), ("C:\\My App\\a.exe".into(), Some("-x".into())));
        assert_eq!(split_command("youtube.com"), ("https://youtube.com".into(), None));
        assert_eq!(split_command("ms-settings:"), ("ms-settings:".into(), None));
        assert_eq!(split_command("https://a.b/c d"), ("https://a.b/c d".into(), None));
        assert_eq!(split_command("setup.exe"), ("setup.exe".into(), None));
    }
}
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::System::Shutdown::{ExitWindowsEx, LockWorkStation, EWX_LOGOFF, SHTDN_REASON_FLAG_PLANNED};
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

/// Signs the user out of Windows. Apps are asked to close first, as with Start's "Sign out".
pub fn sign_out() {
    if let Err(e) = unsafe { ExitWindowsEx(EWX_LOGOFF, SHTDN_REASON_FLAG_PLANNED) } {
        log::warn!("sign out failed: {e}");
    }
}

pub fn lock_workstation() {
    if let Err(e) = unsafe { LockWorkStation() } {
        log::warn!("LockWorkStation failed: {e}");
    }
}

#[derive(Debug, Clone)]
pub struct StartMenuEntry {
    pub name: String,
    /// What to hand to ShellExecute: `shell:AppsFolder\<id>` or a shortcut path.
    pub target: String,
}

/// Everything Start can launch: the shell's Apps folder (desktop programs, Store/MSIX apps
/// like Store Firefox, shortcuts) plus the Start Menu shortcut folders as a fallback.
/// Takes a moment; call off the UI thread (it initialises COM itself).
pub fn start_menu_entries() -> Vec<StartMenuEntry> {
    crate::com_init_sta();
    let mut out = apps_folder_entries().unwrap_or_else(|e| {
        log::warn!("could not list the Apps folder: {e}");
        Vec::new()
    });
    out.extend(shortcut_entries());
    out.retain(|e| {
        let l = e.name.to_lowercase();
        !(l.contains("uninstall") || l.contains("readme") || l.is_empty())
    });
    // Stable sort keeps the Apps folder entry when a shortcut has the same name.
    out.sort_by_key(|e| e.name.to_lowercase());
    out.dedup_by(|a, b| a.name.eq_ignore_ascii_case(&b.name));
    out
}

fn apps_folder_entries() -> windows::core::Result<Vec<StartMenuEntry>> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{
        BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, SHGetKnownFolderItem, KF_FLAG_DEFAULT,
        SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING, SIGDN,
    };
    unsafe fn text(item: &IShellItem, kind: SIGDN) -> Option<String> {
        unsafe {
            let p = item.GetDisplayName(kind).ok()?;
            let s = p.to_string().ok();
            CoTaskMemFree(Some(p.0 as *const _));
            s
        }
    }
    let mut out = Vec::new();
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        loop {
            let mut batch: [Option<IShellItem>; 32] = Default::default();
            let mut fetched = 0u32;
            let _ = items.Next(&mut batch, Some(&mut fetched));
            if fetched == 0 {
                break;
            }
            for item in batch.iter().take(fetched as usize).flatten() {
                let (Some(name), Some(id)) = (text(item, SIGDN_NORMALDISPLAY), text(item, SIGDN_PARENTRELATIVEPARSING)) else {
                    continue;
                };
                out.push(StartMenuEntry { name, target: format!(r"shell:AppsFolder\{id}") });
            }
        }
    }
    Ok(out)
}

/// Shortcuts from the per-user and all-users Start Menu folders.
fn shortcut_entries() -> Vec<StartMenuEntry> {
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
        out.push(StartMenuEntry { name, target: path.to_string_lossy().into_owned() });
    }
}
