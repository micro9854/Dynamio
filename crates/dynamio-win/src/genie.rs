//! macOS-style "genie" minimize: when a window minimizes, its image bends and slides into
//! its dock icon.
//!
//! A thread owns a click-through overlay window drawn with DirectComposition and a WinEvent
//! hook for EVENT_SYSTEM_MINIMIZESTART. On each minimize it grabs the window's picture once
//! (its DWM thumbnail, the image Alt+Tab shows for minimized windows, shown in place for a
//! frame and copied off the screen), then draws every frame itself on the GPU: one Direct2D
//! pass of thin horizontal strips along the genie curve, presented in step with the display.
//! Windows' own minimize animation is switched off while this runs, for this session only,
//! and switched back on by [`stop`].

use crate::monitor::Rect;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::{Mutex, Once};
use std::time::{Duration, Instant};
use windows::core::w;
use windows::core::BOOL;
use windows::core::Interface;
use windows::Win32::Foundation::{HMODULE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1DeviceContext, ID2D1Factory1, ID2D1Image, D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
    D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1, D2D1_DEVICE_CONTEXT_OPTIONS_NONE,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_INTERPOLATION_MODE_LINEAR,
};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory2, IDXGIDevice, IDXGIFactory2, IDXGISurface, IDXGISwapChain1, DXGI_CREATE_FACTORY_FLAGS,
    DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
    DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::Graphics::Dwm::{
    DwmFlush, DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties, DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION,
    DWM_TNP_VISIBLE,
};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, GetMonitorInfoW, MonitorFromRect,
    ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, SRCCOPY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, GetSystemMetrics, GetWindowLongW,
    GetWindowPlacement, GetWindowThreadProcessId, PostThreadMessageW, RegisterClassW, SetWindowPos, ShowWindow,
    SystemParametersInfoW, TranslateMessage, ANIMATIONINFO, EVENT_SYSTEM_MINIMIZESTART, GWL_EXSTYLE, GWL_STYLE,
    HWND_TOPMOST, MSG, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
    SPI_GETANIMATION, SPI_SETANIMATION, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    WINDOWPLACEMENT, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_QUIT, WNDCLASSW, WPF_RESTORETOMAXIMIZED,
    WS_CHILD, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
    WS_POPUP,
};

/// Where each app window should fly to (screen px), keyed by HWND. Windows not listed fly
/// to [`set_fallback`]'s point.
static TARGETS: Mutex<Option<HashMap<isize, Rect>>> = Mutex::new(None);
static FALLBACK: Mutex<Option<Rect>> = Mutex::new(None);
/// Our dock: the overlay sits just below it, so windows disappear into the dock.
static DOCK: AtomicIsize = AtomicIsize::new(0);
static THREAD: AtomicU32 = AtomicU32::new(0);
static RUNNING: AtomicBool = AtomicBool::new(false);
static OVERLAY: AtomicIsize = AtomicIsize::new(0);
/// Windows' own minimize-animation setting before we turned it off.
static NATIVE_WAS_ON: AtomicBool = AtomicBool::new(false);

const DURATION: Duration = Duration::from_millis(500);

pub fn set_targets(map: HashMap<isize, Rect>) {
    *TARGETS.lock().unwrap() = Some(map);
}

/// Where windows that have no dock icon (or a hidden dock) go: usually the screen's bottom centre.
pub fn set_fallback(r: Rect) {
    *FALLBACK.lock().unwrap() = Some(r);
}

pub fn set_dock(hwnd: isize) {
    DOCK.store(hwnd, Ordering::Relaxed);
}

/// Starts the effect (idempotent).
pub fn start() {
    if RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    set_native_animation(false);
    std::thread::Builder::new()
        .name("dynamio-genie".into())
        .spawn(run)
        .ok();
}

/// Stops the effect and gives Windows its own minimize animation back.
pub fn stop() {
    if !RUNNING.swap(false, Ordering::SeqCst) {
        return;
    }
    let t = THREAD.load(Ordering::SeqCst);
    if t != 0 {
        unsafe {
            let _ = PostThreadMessageW(t, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
    set_native_animation(true);
}

fn native_animation() -> bool {
    let mut ai = ANIMATIONINFO { cbSize: std::mem::size_of::<ANIMATIONINFO>() as u32, iMinAnimate: 0 };
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETANIMATION, ai.cbSize, Some(&mut ai as *mut _ as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
    }
    ai.iMinAnimate != 0
}

/// `on = false` remembers the current setting; `on = true` restores it. Applied to the
/// session only (not saved), so a crash can't leave it off past sign-out.
fn set_native_animation(on: bool) {
    let target = if on {
        NATIVE_WAS_ON.load(Ordering::SeqCst)
    } else {
        NATIVE_WAS_ON.store(native_animation(), Ordering::SeqCst);
        false
    };
    let mut ai = ANIMATIONINFO { cbSize: std::mem::size_of::<ANIMATIONINFO>() as u32, iMinAnimate: target as i32 };
    unsafe {
        let _ = SystemParametersInfoW(SPI_SETANIMATION, ai.cbSize, Some(&mut ai as *mut _ as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
    }
}

unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, w, l) }
}

fn virtual_screen() -> Rect {
    unsafe {
        Rect {
            x: GetSystemMetrics(SM_XVIRTUALSCREEN),
            y: GetSystemMetrics(SM_YVIRTUALSCREEN),
            w: GetSystemMetrics(SM_CXVIRTUALSCREEN),
            h: GetSystemMetrics(SM_CYVIRTUALSCREEN),
        }
    }
}

fn run() {
    unsafe {
        THREAD.store(windows::Win32::System::Threading::GetCurrentThreadId(), Ordering::SeqCst);
        let inst = GetModuleHandleW(None).unwrap_or_default();
        static REG: Once = Once::new();
        REG.call_once(|| {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: inst.into(),
                lpszClassName: w!("DynamioGenie"),
                ..Default::default()
            };
            RegisterClassW(&wc);
        });
        let v = virtual_screen();
        let Ok(overlay) = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
            w!("DynamioGenie"),
            w!("Dynamio Genie"),
            WS_POPUP,
            v.x,
            v.y,
            v.w,
            v.h,
            None,
            None,
            Some(inst.into()),
            None,
        ) else {
            log::warn!("genie: no overlay window");
            return;
        };
        OVERLAY.store(overlay.0 as isize, Ordering::SeqCst);
        let hook = SetWinEventHook(
            EVENT_SYSTEM_MINIMIZESTART,
            EVENT_SYSTEM_MINIMIZESTART,
            None,
            Some(on_event),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let _ = UnhookWinEvent(hook);
        let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(overlay);
        OVERLAY.store(0, Ordering::SeqCst);
        THREAD.store(0, Ordering::SeqCst);
    }
}

unsafe extern "system" fn on_event(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if id_object != 0 || id_child != 0 || hwnd.is_invalid() {
        return;
    }
    unsafe {
        // Only real top-level app windows (not tool windows or children).
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if style & WS_CHILD.0 != 0 || ex & WS_EX_TOOLWINDOW.0 != 0 {
            return;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == std::process::id() {
            return;
        }
    }
    let Some(from) = normal_rect(hwnd) else { return };
    let to = TARGETS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&(hwnd.0 as isize)).copied())
        .or(*FALLBACK.lock().unwrap());
    let Some(to) = to else { return };
    play(hwnd, from, to);
}

/// Where the window was on screen before it minimized (its restored, or maximized, rect).
fn normal_rect(hwnd: HWND) -> Option<Rect> {
    unsafe {
        let mut wp = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        GetWindowPlacement(hwnd, &mut wp).ok()?;
        let n = wp.rcNormalPosition;
        let mon = MonitorFromRect(&n, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(mon, &mut mi).as_bool() {
            return None;
        }
        let (work, full) = (mi.rcWork, mi.rcMonitor);
        if wp.flags.0 & WPF_RESTORETOMAXIMIZED.0 != 0 {
            // A maximized window's visible part is the work area.
            return Some(Rect { x: work.left, y: work.top, w: work.right - work.left, h: work.bottom - work.top });
        }
        // Placement is in workspace coordinates: relative to the work area.
        let (dx, dy) = (work.left - full.left, work.top - full.top);
        Some(Rect { x: n.left + dx, y: n.top + dy, w: n.right - n.left, h: n.bottom - n.top })
    }
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 }
}

/// One frame of the genie: for each strip of the source (top to bottom), where it is drawn
/// as (left, top, right, bottom). `p` runs 0..1.
///
/// The window's sides follow a neck: an S-curve from the window's own edges down to the
/// icon's edges. First the neck forms (the bottom of the window bends in toward the icon);
/// then the content pours down through it, bottom rows first, each row taking the neck's
/// width at the height it has reached, and piles into the icon.
pub fn layout(from: Rect, to: Rect, p: f32, strips: usize) -> Vec<(f32, f32, f32, f32)> {
    let bend = ease_in_out(p / 0.4);
    // Pouring accelerates into the icon and lands right at the end (no hang at the bottom).
    let pour = ((p - 0.12) / 0.88).clamp(0.0, 1.0).powf(1.7);
    let (ft, fh) = (from.y as f32, from.h as f32);
    let (tt, th) = (to.y as f32, to.h as f32);
    let (fl, fr) = (from.x as f32, (from.x + from.w) as f32);
    let (tl, tr) = (to.x as f32, (to.x + to.w) as f32);
    // The neck runs from the window's top edge to the icon's top edge.
    let neck = (tt - ft).max(1.0);
    let lead = 0.6; // how far the bottom rows run ahead of the top ones
    let y_of = |s: f32| {
        let r = (pour * (1.0 + lead) - (1.0 - s) * lead).clamp(0.0, 1.0);
        (ft + s * fh) + ((tt + s * th) - (ft + s * fh)) * r
    };
    let edges = |y: f32| {
        let u = ((y - ft) / neck).clamp(0.0, 1.0);
        let k = smooth(0.0, 1.0, u) * bend.max(if y >= tt { 1.0 } else { 0.0 });
        (fl + (tl - fl) * k, fr + (tr - fr) * k)
    };
    (0..strips)
        .map(|k| {
            let y0 = y_of(k as f32 / strips as f32);
            let y1 = y_of((k + 1) as f32 / strips as f32);
            let (l, r) = edges((y0 + y1) / 2.0);
            (l, y0, r, y1)
        })
        .collect()
}

/// The GPU side: one device for the thread's lifetime, a composition target on the overlay.
struct Gpu {
    d3d: ID3D11Device,
    dxgi_factory: IDXGIFactory2,
    d2d: ID2D1DeviceContext,
    dcomp: IDCompositionDevice,
    _target: IDCompositionTarget,
    visual: IDCompositionVisual,
    /// Covers the whole virtual screen, kept between animations.
    sc: Option<(Rect, IDXGISwapChain1)>,
}

impl Gpu {
    fn new(overlay: HWND) -> windows::core::Result<Self> {
        unsafe {
            let mut d3d = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut d3d),
                None,
                None,
            )?;
            let d3d: ID3D11Device = d3d.ok_or_else(windows::core::Error::empty)?;
            let dxgi: IDXGIDevice = d3d.cast()?;
            let dxgi_factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let d2d = factory.CreateDevice(&dxgi)?.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let dcomp: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
            let target = dcomp.CreateTargetForHwnd(overlay, true)?;
            let visual = dcomp.CreateVisual()?;
            target.SetRoot(&visual)?;
            Ok(Self { d3d, dxgi_factory, d2d, dcomp, _target: target, visual, sc: None })
        }
    }

    /// The overlay's swap chain for the virtual screen `v`, made (or remade) as needed.
    fn swap_chain(&mut self, v: Rect) -> windows::core::Result<IDXGISwapChain1> {
        if let Some((r, sc)) = &self.sc {
            if *r == v {
                return Ok(sc.clone());
            }
        }
        let (w, h) = (v.w as u32, v.h as u32);
        unsafe {
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w,
                Height: h,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                ..Default::default()
            };
            let sc = self.dxgi_factory.CreateSwapChainForComposition(&self.d3d, &desc, None)?;
            self.visual.SetContent(&sc)?;
            self.dcomp.Commit()?;
            self.sc = Some((v, sc.clone()));
            Ok(sc)
        }
    }

    /// Points the Direct2D context at the swap chain's current back buffer.
    fn bind(&self, sc: &IDXGISwapChain1) -> windows::core::Result<()> {
        unsafe {
            let surface: IDXGISurface = sc.GetBuffer(0)?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                ..Default::default()
            };
            let bmp = self.d2d.CreateBitmapFromDxgiSurface(&surface, Some(&props))?;
            self.d2d.SetTarget(&bmp);
            Ok(())
        }
    }

    fn unbind(&self) {
        unsafe { self.d2d.SetTarget(None::<&ID2D1Image>) };
    }
}

thread_local! {
    static GPU: std::cell::RefCell<Option<Gpu>> = const { std::cell::RefCell::new(None) };
}

/// Copies `r` (screen px) off the screen as premultiplied BGRA, opaque, with the window's
/// rounded corners cut out.
fn grab_screen(r: Rect, corner: i32) -> Option<Vec<u8>> {
    unsafe {
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: r.w,
                biHeight: -r.h, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let dib = CreateDIBSection(Some(mem), &bmi, DIB_RGB_COLORS, &mut bits, None, 0).ok();
        let mut out = None;
        if let Some(dib) = dib {
            let old = SelectObject(mem, dib.into());
            if BitBlt(mem, 0, 0, r.w, r.h, Some(screen), r.x, r.y, SRCCOPY | CAPTUREBLT).is_ok() {
                let n = (r.w * r.h) as usize;
                // Opaque everywhere (BitBlt leaves alpha at 0)...
                let words = std::slice::from_raw_parts_mut(bits as *mut u32, n);
                words.iter_mut().for_each(|p| *p |= 0xFF00_0000);
                let px = std::slice::from_raw_parts_mut(bits as *mut u8, n * 4);
                // ...except outside the rounded corners (premultiplied, so colour scales too).
                let c = corner.min(r.w / 2).min(r.h / 2);
                for (y0, x0) in [(0, 0), (0, r.w - c), (r.h - c, 0), (r.h - c, r.w - c)] {
                    for y in y0..y0 + c {
                        for x in x0..x0 + c {
                            let cx = if x < c { c - x } else { x - (r.w - c - 1) };
                            let cy = if y < c { c - y } else { y - (r.h - c - 1) };
                            let d = ((cx * cx + cy * cy) as f32).sqrt();
                            let a = ((c as f32 + 0.5 - d).clamp(0.0, 1.0) * 255.0) as u32;
                            if a < 255 {
                                let i = ((y * r.w + x) * 4) as usize;
                                for k in 0..3 {
                                    px[i + k] = (px[i + k] as u32 * a / 255) as u8;
                                }
                                px[i + 3] = a as u8;
                            }
                        }
                    }
                }
                out = Some(px.to_vec());
            }
            SelectObject(mem, old);
            let _ = DeleteObject(dib.into());
        }
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        out
    }
}

fn play(src: HWND, from: Rect, to: Rect) {
    let overlay = HWND(OVERLAY.load(Ordering::SeqCst) as _);
    if overlay.is_invalid() || from.w <= 0 || from.h <= 0 {
        return;
    }
    let ok = GPU.with(|g| {
        let mut g = g.borrow_mut();
        if g.is_none() {
            match Gpu::new(overlay) {
                Ok(gpu) => *g = Some(gpu),
                Err(e) => {
                    log::warn!("genie: no GPU renderer: {e}");
                    return false;
                }
            }
        }
        let gpu = g.as_mut().unwrap();
        match unsafe { animate(gpu, overlay, src, from, to) } {
            Ok(()) => true,
            Err(e) => {
                log::warn!("genie: {e}");
                false
            }
        }
    });
    if !ok {
        // A lost device or similar: start fresh next time.
        GPU.with(|g| *g.borrow_mut() = None);
        unsafe {
            let _ = ShowWindow(overlay, SW_HIDE);
        }
    }
}

unsafe fn animate(gpu: &mut Gpu, overlay: HWND, src: HWND, from: Rect, to: Rect) -> windows::core::Result<()> {
    unsafe {
        let t0 = Instant::now();
        // 1. Show the window's image in place for a frame and copy it off the screen.
        let thumb = DwmRegisterThumbnail(overlay, src)?;
        let size = DwmQueryThumbnailSourceSize(thumb).unwrap_or_default();
        // The window's rect includes invisible resize borders (left, right, bottom) that its
        // image doesn't: start exactly where the visible window was.
        let from = if from.w > size.cx && size.cx > 0 {
            Rect { x: from.x + (from.w - size.cx) / 2, y: from.y, w: size.cx, h: size.cy.min(from.h) }
        } else {
            from
        };
        // The overlay covers the virtual screen (its swap chain is kept between animations).
        let bx = virtual_screen();
        let props = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
            rcDestination: RECT { left: from.x - bx.x, top: from.y - bx.y, right: from.x - bx.x + from.w, bottom: from.y - bx.y + from.h },
            opacity: 255,
            fVisible: BOOL::from(true),
            ..Default::default()
        };
        let _ = DwmUpdateThumbnailProperties(thumb, &props);
        // Left transparent by the last animation, so only the thumbnail shows.
        let sc = gpu.swap_chain(bx)?;
        let dock = DOCK.load(Ordering::Relaxed);
        let after = if dock != 0 { HWND(dock as _) } else { HWND_TOPMOST };
        SetWindowPos(overlay, Some(after), bx.x, bx.y, bx.w, bx.h, SWP_NOACTIVATE | SWP_SHOWWINDOW)?;
        // One composition pass puts the thumbnail on screen.
        let _ = DwmFlush();
        let scale = crate::monitor::primary_monitor().scale;
        let pixels = grab_screen(from, (8.0 * scale).round() as i32);
        let Some(pixels) = pixels else {
            let _ = DwmUnregisterThumbnail(thumb);
            let _ = ShowWindow(overlay, SW_HIDE);
            return Ok(());
        };
        let image = gpu.d2d.CreateBitmap(
            D2D_SIZE_U { width: from.w as u32, height: from.h as u32 },
            Some(pixels.as_ptr() as _),
            (from.w * 4) as u32,
            &D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            },
        )?;
        let grab_ms = t0.elapsed().as_secs_f32() * 1000.0;

        // 2. Draw the genie, one Direct2D pass per display frame.
        let strips = (from.h as usize / 3).clamp(48, 360);
        let (sw, sh) = (from.w as f32, from.h as f32);
        let (ox, oy) = (bx.x as f32, bx.y as f32);
        let mut frames = 0u32;
        let mut worst = 0f32;
        let mut last = Instant::now();
        let start = Instant::now();
        loop {
            let p = (start.elapsed().as_secs_f32() / DURATION.as_secs_f32()).min(1.0);
            let rows = layout(from, to, p, strips);
            let fade = 1.0 - smooth(0.94, 1.0, p);
            gpu.bind(&sc)?;
            gpu.d2d.BeginDraw();
            gpu.d2d.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
            for (k, &(l, y0, r, y1)) in rows.iter().enumerate() {
                if r - l < 0.25 || y1 - y0 < 0.01 {
                    continue;
                }
                let src_r = D2D_RECT_F {
                    left: 0.0,
                    top: sh * k as f32 / strips as f32,
                    right: sw,
                    bottom: sh * (k + 1) as f32 / strips as f32,
                };
                let dst = D2D_RECT_F { left: l - ox, top: y0 - oy, right: r - ox, bottom: y1 - oy };
                gpu.d2d.DrawBitmap(&image, Some(&dst), fade, D2D1_INTERPOLATION_MODE_LINEAR, Some(&src_r), None);
            }
            gpu.d2d.EndDraw(None, None)?;
            gpu.unbind();
            // Waits for the display's next refresh: motion is paced to the screen.
            sc.Present(1, DXGI_PRESENT(0)).ok()?;
            if frames == 0 {
                // Our first frame now covers the thumbnail's spot: let the thumbnail go.
                let _ = DwmUnregisterThumbnail(thumb);
            }
            frames += 1;
            worst = worst.max(last.elapsed().as_secs_f32() * 1000.0);
            last = Instant::now();
            if p >= 1.0 {
                break;
            }
        }
        // Clear before hiding, so the next show never flashes this frame.
        gpu.bind(&sc)?;
        gpu.d2d.BeginDraw();
        gpu.d2d.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
        gpu.d2d.EndDraw(None, None)?;
        gpu.unbind();
        sc.Present(1, DXGI_PRESENT(0)).ok()?;
        let _ = ShowWindow(overlay, SW_HIDE);
        log::debug!(
            "genie: grab {grab_ms:.1} ms, {frames} frames in {:.0} ms, worst frame {worst:.1} ms, {strips} strips",
            start.elapsed().as_secs_f32() * 1000.0
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `GENIE_DUMP=path cargo test -p dynamio-win dump_frames -- --ignored` writes frames as JSON
    /// for looking at the motion offline.
    #[test]
    #[ignore]
    fn dump_frames() {
        let from = Rect { x: 360, y: 160, w: 1000, h: 640 };
        let to = Rect { x: 1100, y: 1010, w: 44, h: 44 };
        let frames: Vec<String> = (0..=30)
            .map(|i| {
                let rows = layout(from, to, i as f32 / 30.0, 128);
                let r: Vec<String> = rows.iter().map(|(l, t, r, b)| format!("[{l:.1},{t:.1},{r:.1},{b:.1}]")).collect();
                format!("[{}]", r.join(","))
            })
            .collect();
        std::fs::write(std::env::var("GENIE_DUMP").unwrap(), format!("[{}]", frames.join(","))).unwrap();
    }

    #[test]
    fn genie_starts_on_the_window_and_ends_in_the_icon() {
        let from = Rect { x: 100, y: 100, w: 800, h: 600 };
        let to = Rect { x: 900, y: 1000, w: 48, h: 48 };
        let a = layout(from, to, 0.0, 10);
        assert!((a[0].0 - 100.0).abs() < 0.5 && (a[0].1 - 100.0).abs() < 0.5);
        assert!((a[9].2 - 900.0).abs() < 0.5 && (a[9].3 - 700.0).abs() < 0.5);
        let z = layout(from, to, 1.0, 10);
        for (l, y0, r, y1) in z {
            assert!(l >= 899.5 && r <= 948.5 && y0 >= 999.5 && y1 <= 1048.5, "{l} {y0} {r} {y1}");
        }
    }
}
