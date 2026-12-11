//! Platform-neutral hotkey description, parsed from strings like `Ctrl+Alt+Space`.

use std::fmt;
use std::str::FromStr;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Hotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    /// Normalised key name, e.g. `SPACE`, `A`, `F5`, `BACKQUOTE`.
    pub key: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotkeyParseError(pub String);

impl fmt::Display for HotkeyParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid hotkey: {}", self.0)
    }
}

impl std::error::Error for HotkeyParseError {}

impl FromStr for Hotkey {
    type Err = HotkeyParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut hk = Hotkey::default();
        for part in s.split('+').map(str::trim).filter(|p| !p.is_empty()) {
            match part.to_ascii_uppercase().as_str() {
                "CTRL" | "CONTROL" => hk.ctrl = true,
                "ALT" => hk.alt = true,
                "SHIFT" => hk.shift = true,
                "WIN" | "SUPER" | "META" => hk.win = true,
                key if hk.key.is_empty() => hk.key = key.to_string(),
                _ => return Err(HotkeyParseError(format!("{s:?} has more than one key"))),
            }
        }
        if hk.key.is_empty() {
            return Err(HotkeyParseError(format!("{s:?} has no key")));
        }
        if !(hk.ctrl || hk.alt || hk.shift || hk.win) {
            return Err(HotkeyParseError(format!("{s:?} needs at least one modifier")));
        }
        Ok(hk)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_forms() {
        let h: Hotkey = "Ctrl+Alt+Space".parse().unwrap();
        assert!(h.ctrl && h.alt && !h.shift && !h.win);
        assert_eq!(h.key, "SPACE");
        let h: Hotkey = "win + shift + a".parse().unwrap();
        assert!(h.win && h.shift);
        assert_eq!(h.key, "A");
    }

    #[test]
    fn rejects_bad_input() {
        assert!("Space".parse::<Hotkey>().is_err());
        assert!("Ctrl+".parse::<Hotkey>().is_err());
        assert!("Ctrl+A+B".parse::<Hotkey>().is_err());
    }
}
