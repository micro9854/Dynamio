// Release builds have no console window; debug builds keep one for logs.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod config_file;
mod launcher;
mod wipe;

slint::include_modules!();

fn main() -> anyhow::Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    // Used by the installer: quit the running copy cleanly (gives the taskbar back), or put the
    // taskbar back after a copy that could not be asked nicely.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--quit") {
        let gone = dynamio_win::instance::request_quit(std::time::Duration::from_secs(10));
        std::process::exit(if gone { 0 } else { 1 });
    }
    if args.iter().any(|a| a == "--restore-taskbar") {
        if let Some(dir) = config_file::resolve_path().parent() {
            dynamio_win::taskbar::init(&dir.join(".taskbar-hidden"));
        }
        dynamio_win::taskbar::restore_if_needed();
        return Ok(());
    }
    let Some(_instance) = dynamio_win::instance::claim() else {
        log::info!("Dynamio is already running");
        return Ok(());
    };

    let cfg_path = config_file::resolve_path();
    let cfg = config_file::load_or_create(&cfg_path);
    log::info!("config: {}", cfg_path.display());

    // Creating the first component initialises the winit backend (and per-monitor DPI awareness),
    // so monitor geometry is only queried after this.
    let bar = BarWindow::new()?;
    let drawer = DrawerWindow::new()?;
    let dock = DockWindow::new()?;
    let walls = WallpaperWindow::new()?;
    let menu = MenuWindow::new()?;
    let transition = TransitionWindow::new()?;
    let keys = KeybindsWindow::new()?;

    // Never leave the user without a taskbar, even if we crash.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        dynamio_win::taskbar::show();
        default_hook(info);
    }));

    app::App::install(cfg, cfg_path, bar, drawer, dock, walls, menu, transition, keys)?;
    dynamio_win::instance::on_quit_request(|| {
        let _ = slint::invoke_from_event_loop(app::quit);
    });
    // The hook is called on this (UI) thread's message loop. winit registers raw keyboard
    // input once the loop is running, which silences the hook, so undo that shortly after.
    dynamio_win::winkey::start(app::on_win_tap);
    slint::Timer::single_shot(std::time::Duration::from_millis(300), dynamio_win::winkey::drop_raw_keyboard);
    slint::run_event_loop_until_quit()?;
    app::App::uninstall();
    Ok(())
}
