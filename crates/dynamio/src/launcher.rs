//! Launcher entries: built-in actions, configured apps, Start Menu shortcuts.

use dynamio_core::config::Config;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Builtin {
    ReloadConfig,
    OpenConfig,
    RefreshPalette,
    Lock,
    SignOut,
    Settings,
    Wallpapers,
    Quit,
}

#[derive(Debug, Clone)]
pub enum Action {
    Shell { target: String, args: Option<String> },
    Builtin(Builtin),
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub subtitle: String,
    pub glyph: String,
    pub action: Action,
}

const G_APP: &str = "\u{E71D}";

/// `apps` is the Start index (built in the background, may be empty at first).
pub fn build_entries(cfg: &Config, apps: &[dynamio_win::shell::StartMenuEntry]) -> Vec<Entry> {
    let builtin = |name: &str, sub: &str, glyph: &str, b: Builtin| Entry {
        name: name.into(),
        subtitle: sub.into(),
        glyph: glyph.into(),
        action: Action::Builtin(b),
    };
    let mut out = Vec::new();

    for app in &cfg.launcher.apps {
        out.push(Entry {
            name: app.name.clone(),
            subtitle: app.command.clone(),
            glyph: app.glyph.clone().unwrap_or_else(|| G_APP.into()),
            action: Action::Shell { target: app.command.clone(), args: app.args.clone() },
        });
    }

    for b in [
        builtin("Wallpapers", "Pick a wallpaper", "\u{E91B}", Builtin::Wallpapers),
        builtin("Lock", "Lock this PC", "\u{E72E}", Builtin::Lock),
        builtin("Sign out", "Sign out of Windows (closes your apps)", "\u{E748}", Builtin::SignOut),
        builtin("Windows Settings", "ms-settings:", "\u{E713}", Builtin::Settings),
        builtin("Reload Dynamio config", "Re-read config.toml", "\u{E72C}", Builtin::ReloadConfig),
        builtin("Edit Dynamio config", "Open config.toml", "\u{E70F}", Builtin::OpenConfig),
        builtin("Regenerate palette", "Re-analyse the wallpaper", "\u{E790}", Builtin::RefreshPalette),
        builtin("Quit Dynamio", "Close the shell", "\u{E7E8}", Builtin::Quit),
    ] {
        // A user-configured entry with the same name wins over the built-in.
        if !out.iter().any(|e| e.name.eq_ignore_ascii_case(&b.name)) {
            out.push(b);
        }
    }

    if cfg.launcher.index_start_menu {
        let configured: Vec<String> = out.iter().map(|e| e.name.to_lowercase()).collect();
        for s in apps {
            if configured.contains(&s.name.to_lowercase()) {
                continue;
            }
            out.push(Entry {
                subtitle: "App".into(),
                glyph: G_APP.into(),
                action: Action::Shell { target: s.target.clone(), args: None },
                name: s.name.clone(),
            });
        }
    }
    out
}
