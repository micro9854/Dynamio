//! Drives tiling and focus-follows-mouse without the rest of Dynamio, for testing.
//!
//!   set DYNAMIO_ONLY_TITLE=TileTest   (only windows titled "TileTest..." are touched)
//!   cargo run --release -p dynamio-win --example tiling_demo -- 1500:dump 2000:"focus right" ...
//!
//! Each argument is `<ms after start>:<action>`. Actions: dump, fg, quit, split, float, max,
//! focus|swap|grow left|right|up|down, cursor <x> <y>.

use dynamio_core::tiling::Dir;
use dynamio_win::tiling::{self, Cmd};
use std::time::{Duration, Instant};

fn dir(s: &str) -> Dir {
    match s {
        "left" => Dir::Left,
        "right" => Dir::Right,
        "up" => Dir::Up,
        _ => Dir::Down,
    }
}

fn dump() {
    let me = std::process::id();
    let mut ws: Vec<_> = dynamio_win::apps::app_windows(me)
        .into_iter()
        .filter(|w| dynamio_win::apps::passes_test_filter(w.hwnd))
        .collect();
    ws.sort_by(|a, b| a.title.cmp(&b.title));
    for w in ws {
        let mut r = windows::Win32::Foundation::RECT::default();
        unsafe {
            let _ = windows::Win32::Graphics::Dwm::DwmGetWindowAttribute(
                windows::Win32::Foundation::HWND(w.hwnd as *mut _),
                windows::Win32::Graphics::Dwm::DWMWA_EXTENDED_FRAME_BOUNDS,
                &mut r as *mut _ as *mut _,
                16,
            );
        }
        println!("  {:<12} x={:5} y={:5} w={:5} h={:5}", w.title, r.left, r.top, r.right - r.left, r.bottom - r.top);
    }
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("debug")).init();
    unsafe {
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        );
    }
    let mut steps: Vec<(u64, String)> = std::env::args()
        .skip(1)
        .filter_map(|a| a.split_once(':').map(|(t, s)| (t.parse().unwrap_or(0), s.to_string())))
        .collect();
    steps.sort_by_key(|s| s.0);
    tiling::start(tiling::Settings {
        gaps_out: 10,
        gaps_in: 8,
        animation_ms: 260,
        float_apps: vec![],
        warp_cursor: true,
    });
    dynamio_win::focus::start(true, 50, true);
    dynamio_win::focus::set_border_color(255, 120, 60);
    let home = dynamio_win::apps::cursor_pos();
    let t0 = Instant::now();
    for (at, step) in steps {
        let wait = Duration::from_millis(at).saturating_sub(t0.elapsed());
        std::thread::sleep(wait);
        let parts: Vec<&str> = step.split_whitespace().collect();
        println!("[{:5} ms] {step}", t0.elapsed().as_millis());
        match parts.as_slice() {
            ["dump"] => dump(),
            ["fg"] => println!("  foreground: {}", dynamio_win::apps::title_of(dynamio_win::apps::foreground())),
            ["quit"] => break,
            ["desktop", n] => dynamio_win::desktops::go_to(n.parse().unwrap_or(0)),
            ["border"] => {
                for w in dynamio_win::apps::app_windows(std::process::id()) {
                    if !dynamio_win::apps::passes_test_filter(w.hwnd) {
                        continue;
                    }
                    let mut c: u32 = 0;
                    let r = unsafe {
                        windows::Win32::Graphics::Dwm::DwmGetWindowAttribute(
                            windows::Win32::Foundation::HWND(w.hwnd as *mut _),
                            windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE(34),
                            &mut c as *mut u32 as *mut _,
                            4,
                        )
                    };
                    println!("  {:<12} border {:?} {:08x}", w.title, r.is_ok(), c);
                }
            }
            ["desktops"] => {
                let d = dynamio_win::desktops::current();
                println!("  desktop {} of {}, id {:?}", d.current + 1, d.count, dynamio_win::desktops::current_id());
            }
            ["split"] => tiling::command(Cmd::ToggleSplit),
            ["float"] => tiling::command(Cmd::ToggleFloat),
            ["max"] => tiling::command(Cmd::ToggleMaximize),
            ["focus", d] => tiling::command(Cmd::Focus(dir(d))),
            ["swap", d] => tiling::command(Cmd::Swap(dir(d))),
            ["grow", d] => tiling::command(Cmd::Grow(dir(d))),
            ["cursor", x, y] => unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::SetCursorPos(x.parse().unwrap_or(0), y.parse().unwrap_or(0));
            },
            _ => println!("  ?"),
        }
    }
    tiling::stop();
    dynamio_win::focus::stop();
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::SetCursorPos(home.0, home.1);
    }
    std::thread::sleep(Duration::from_millis(100));
}
