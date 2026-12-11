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

    app::App::install(cfg, cfg_path, bar, drawer)?;
    slint::run_event_loop_until_quit()?;
    app::App::uninstall();
    Ok(())
}
