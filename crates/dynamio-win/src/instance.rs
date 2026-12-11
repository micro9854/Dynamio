//! One Dynamio per user session, and a way to ask the running one to quit cleanly.
//!
//! The installer runs `dynamio.exe --quit` before upgrading or uninstalling: killing the
//! process would leave the Windows taskbar hidden and the bar's screen space reserved, while a
//! clean quit gives both back.

use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, OpenEventW, OpenMutexW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE, INFINITE,
    SYNCHRONIZATION_SYNCHRONIZE,
};

const MUTEX: windows::core::PCWSTR = w!(r"Local\Dynamio.Instance");
const QUIT: windows::core::PCWSTR = w!(r"Local\Dynamio.Quit");

/// Held for the life of the process; the session sees Dynamio as running while it exists.
pub struct Instance(HANDLE);

impl Drop for Instance {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// Claims the instance. `None` when another Dynamio is already running in this session.
pub fn claim() -> Option<Instance> {
    unsafe {
        let h = CreateMutexW(None, false, MUTEX).ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(h);
            return None;
        }
        Some(Instance(h))
    }
}

/// Calls `on_quit` (on a background thread) when another process asks this one to quit.
pub fn on_quit_request(on_quit: impl FnOnce() + Send + 'static) {
    let Ok(event) = (unsafe { CreateEventW(None, false, false, QUIT) }) else {
        log::warn!("quit requests unavailable");
        return;
    };
    let event = event.0 as isize;
    std::thread::Builder::new()
        .name("quit-request".into())
        .spawn(move || {
            if unsafe { WaitForSingleObject(HANDLE(event as _), INFINITE) } == WAIT_OBJECT_0 {
                on_quit();
            }
        })
        .ok();
}

fn running() -> bool {
    match unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, MUTEX) } {
        Ok(h) => {
            unsafe {
                let _ = CloseHandle(h);
            }
            true
        }
        Err(_) => false,
    }
}

/// Asks the running Dynamio to quit and waits for it to exit. True when none is left running.
pub fn request_quit(timeout: Duration) -> bool {
    if !running() {
        return true;
    }
    match unsafe { OpenEventW(EVENT_MODIFY_STATE, false, QUIT) } {
        Ok(h) => unsafe {
            let _ = SetEvent(h);
            let _ = CloseHandle(h);
        },
        Err(_) => return false,
    }
    let start = Instant::now();
    while start.elapsed() < timeout {
        if !running() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    !running()
}
