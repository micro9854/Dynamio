// Release builds have no console window; debug builds keep one for logs.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod config_file;
mod launcher;

slint::include_modules!();

fn main() -> anyhow::Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    let cfg_path = config_file::resolve_path();
    let cfg = config_file::load_or_create(&cfg_path);
    log::info!("config: {}", cfg_path.display());

    // Creating the first component initialises the winit backend (and per-monitor DPI awareness),
    // so monitor geometry is only queried after this.
    let bar = BarWindow::new()?;
    let drawer = DrawerWindow::new()?;
    let dock = DockWindow::new()?;

    // Never leave the user without a taskbar, even if we crash.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        dynamio_win::taskbar::show();
        default_hook(info);
    }));

    app::App::install(cfg, cfg_path, bar, drawer, dock)?;
    slint::run_event_loop_until_quit()?;
    app::App::uninstall();
    Ok(())
}
