//! Raccourcis clavier écrits dans la configuration, ex. `"Alt+F8"` ou `"Ctrl+Shift+K"`.
//! Indépendant de l'OS : l'écoute elle-même est dans `windows::hotkey`.

use std::fmt;
use std::str::FromStr;

use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Modifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// F1 à F24.
    F(u8),
    /// A à Z (majuscule).
    Letter(char),
    /// 0 à 9.
    Digit(u8),
    Insert,
    Delete,
    Home,
    End,
    PageUp,
    PageDown,
    Pause,
    ScrollLock,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hotkey {
    pub modifiers: Modifiers,
    pub key: Key,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum HotkeyError {
    #[error("raccourci vide")]
    Empty,
    #[error("touche inconnue : « {0} »")]
    UnknownKey(String),
    #[error("une seule touche (hors Ctrl, Alt, Shift, Win) par raccourci")]
    SeveralKeys,
    #[error("il manque la touche, ex. « Alt+F8 »")]
    NoKey,
    #[error("une lettre ou un chiffre doit être combiné avec Ctrl, Alt ou Win : sinon la touche n'arrive plus au jeu")]
    WouldStealTyping,
}

fn parse_key(s: &str) -> Option<Key> {
    let upper = s.to_ascii_uppercase();
    if let Some(n) = upper.strip_prefix('F').and_then(|n| n.parse::<u8>().ok()) {
        return (1..=24).contains(&n).then_some(Key::F(n));
    }
    let mut chars = upper.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        if c.is_ascii_uppercase() {
            return Some(Key::Letter(c));
        }
        if let Some(d) = c.to_digit(10) {
            return u8::try_from(d).ok().map(Key::Digit);
        }
    }
    Some(match upper.as_str() {
        "INSERT" | "INS" => Key::Insert,
        "DELETE" | "DEL" | "SUPPR" => Key::Delete,
        "HOME" => Key::Home,
        "END" => Key::End,
        "PAGEUP" | "PGUP" => Key::PageUp,
        "PAGEDOWN" | "PGDN" => Key::PageDown,
        "PAUSE" => Key::Pause,
        "SCROLLLOCK" => Key::ScrollLock,
        _ => return None,
    })
}

impl FromStr for Hotkey {
    type Err = HotkeyError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.trim().is_empty() {
            return Err(HotkeyError::Empty);
        }
        let mut modifiers = Modifiers::default();
        let mut key = None;
        for part in s.split('+').map(str::trim) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" | "ctl" => modifiers.ctrl = true,
                "alt" => modifiers.alt = true,
                "shift" | "maj" => modifiers.shift = true,
                "win" | "windows" | "super" => modifiers.win = true,
                _ => {
                    let k = parse_key(part).ok_or_else(|| HotkeyError::UnknownKey(part.into()))?;
                    if key.replace(k).is_some() {
                        return Err(HotkeyError::SeveralKeys);
                    }
                }
            }
        }
        let key = key.ok_or(HotkeyError::NoKey)?;
        let typing = matches!(key, Key::Letter(_) | Key::Digit(_));
        if typing && !(modifiers.ctrl || modifiers.alt || modifiers.win) {
            return Err(HotkeyError::WouldStealTyping);
        }
        Ok(Self { modifiers, key })
    }
}

impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let m = self.modifiers;
        for (on, name) in [
            (m.ctrl, "Ctrl"),
            (m.alt, "Alt"),
            (m.shift, "Shift"),
            (m.win, "Win"),
        ] {
            if on {
                write!(f, "{name}+")?;
            }
        }
        match self.key {
            Key::F(n) => write!(f, "F{n}"),
            Key::Letter(c) => write!(f, "{c}"),
            Key::Digit(d) => write!(f, "{d}"),
            other => write!(f, "{other:?}"),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn parse(s: &str) -> Result<Hotkey, HotkeyError> {
        s.parse()
    }

    #[test]
    fn parses_common_shortcuts_case_insensitively() {
        let k = parse("alt + f8").unwrap();
        assert!(k.modifiers.alt && !k.modifiers.ctrl);
        assert_eq!(k.key, Key::F(8));
        assert_eq!(k.to_string(), "Alt+F8");
        assert_eq!(parse("Ctrl+Maj+k").unwrap().to_string(), "Ctrl+Shift+K");
        assert_eq!(parse("F9").unwrap().key, Key::F(9));
        assert_eq!(
            parse("Win+Alt+PageUp").unwrap().to_string(),
            "Alt+Win+PageUp"
        );
    }

    #[test]
    fn rejects_shortcuts_that_would_break_typing_or_make_no_sense() {
        assert_eq!(parse("K"), Err(HotkeyError::WouldStealTyping));
        assert_eq!(parse("Shift+5"), Err(HotkeyError::WouldStealTyping));
        assert_eq!(parse("Ctrl+Alt"), Err(HotkeyError::NoKey));
        assert_eq!(parse("Alt+F8+F9"), Err(HotkeyError::SeveralKeys));
        assert_eq!(parse("Alt+F25"), Err(HotkeyError::UnknownKey("F25".into())));
        assert_eq!(parse(" "), Err(HotkeyError::Empty));
    }
}
