//! Notices the moment a fullscreen app (video, game, F11 browser) takes or leaves the screen.
//!
//! Event-driven: a WinEvent hook on foreground changes and on the foreground window moving or
//! resizing (which is what going fullscreen in place looks like), plus a slow poll as a safety
//! net for apps that change state without either event.

use std::cell::RefCell;
use std::time::Duration;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetForegroundWindow, GetMessageW, KillTimer, SetTimer, TranslateMessage,
    EVENT_OBJECT_LOCATIONCHANGE, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND, MSG, WINEVENT_OUTOFCONTEXT,
    WM_TIMER,
};

struct State {
    me: u32,
    last: bool,
    on_change: Box<dyn Fn(bool)>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn check() {
    STATE.with(|s| {
        if let Some(st) = s.borrow_mut().as_mut() {
            let fs = crate::apps::foreground_is_fullscreen(st.me);
            if fs != st.last {
                st.last = fs;
                (st.on_change)(fs);
            }
        }
    });
}

unsafe extern "system" fn on_event(_: HWINEVENTHOOK, event: u32, hwnd: HWND, id_object: i32, _: i32, _: u32, _: u32) {
    // Location changes fire for every caret and cursor move in every app: only the
    // foreground window's own frame matters.
    if event == EVENT_OBJECT_LOCATIONCHANGE && (id_object != 0 || hwnd != unsafe { GetForegroundWindow() }) {
        return;
    }
    check();
}

/// Calls `on_change(true/false)` (on the watcher's own thread) when fullscreen starts or ends.
pub fn watch(on_change: impl Fn(bool) + Send + 'static) {
    std::thread::Builder::new()
        .name("dynamio-fullscreen".into())
        .spawn(move || unsafe {
            STATE.with(|s| {
                *s.borrow_mut() = Some(State { me: std::process::id(), last: false, on_change: Box::new(on_change) })
            });
            let flags = WINEVENT_OUTOFCONTEXT;
            let _fg = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(on_event), 0, 0, flags);
            let _restore = SetWinEventHook(EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZEEND, None, Some(on_event), 0, 0, flags);
            let _loc = SetWinEventHook(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, None, Some(on_event), 0, 0, flags);
            let timer = SetTimer(None, 0, Duration::from_millis(1000).as_millis() as u32, None);
            check();
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                if msg.message == WM_TIMER {
                    check();
                    continue;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let _ = KillTimer(None, timer);
        })
        .ok();
}
