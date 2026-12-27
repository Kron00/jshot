//! Global shortcuts: parsing, printing and the macOS key codes behind them.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

/// A key with modifiers. Written as `cmd+shift+2` in the settings file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Hotkey {
    pub command: bool,
    pub shift: bool,
    pub option: bool,
    pub control: bool,
    /// macOS virtual key code (kVK_*).
    pub code: u16,
}

/// Name in the settings file, label on screen, virtual key code.
const KEYS: &[(&str, &str, u16)] = &[
    ("a", "A", 0),
    ("s", "S", 1),
    ("d", "D", 2),
    ("f", "F", 3),
    ("h", "H", 4),
    ("g", "G", 5),
    ("z", "Z", 6),
    ("x", "X", 7),
    ("c", "C", 8),
    ("v", "V", 9),
    ("b", "B", 11),
    ("q", "Q", 12),
    ("w", "W", 13),
    ("e", "E", 14),
    ("r", "R", 15),
    ("y", "Y", 16),
    ("t", "T", 17),
    ("o", "O", 31),
    ("u", "U", 32),
    ("i", "I", 34),
    ("p", "P", 35),
    ("l", "L", 37),
    ("j", "J", 38),
    ("k", "K", 40),
    ("n", "N", 45),
    ("m", "M", 46),
    ("1", "1", 18),
    ("2", "2", 19),
    ("3", "3", 20),
    ("4", "4", 21),
    ("6", "6", 22),
    ("5", "5", 23),
    ("9", "9", 25),
    ("7", "7", 26),
    ("8", "8", 28),
    ("0", "0", 29),
    ("=", "=", 24),
    ("-", "-", 27),
    ("]", "]", 30),
    ("[", "[", 33),
    ("'", "'", 39),
    (";", ";", 41),
    ("\\", "\\", 42),
    (",", ",", 43),
    ("/", "/", 44),
    (".", ".", 47),
    ("`", "`", 50),
    ("return", "↩", 36),
    ("tab", "⇥", 48),
    ("space", "Space", 49),
    ("delete", "⌫", 51),
    ("escape", "⎋", 53),
    ("left", "←", 123),
    ("right", "→", 124),
    ("down", "↓", 125),
    ("up", "↑", 126),
    ("home", "↖", 115),
    ("pageup", "⇞", 116),
    ("end", "↘", 119),
    ("pagedown", "⇟", 121),
    ("f1", "F1", 122),
    ("f2", "F2", 120),
    ("f3", "F3", 99),
    ("f4", "F4", 118),
    ("f5", "F5", 96),
    ("f6", "F6", 97),
    ("f7", "F7", 98),
    ("f8", "F8", 100),
    ("f9", "F9", 101),
    ("f10", "F10", 109),
    ("f11", "F11", 103),
    ("f12", "F12", 111),
    ("f13", "F13", 105),
    ("f14", "F14", 107),
    ("f15", "F15", 113),
    ("f16", "F16", 106),
    ("f17", "F17", 64),
    ("f18", "F18", 79),
    ("f19", "F19", 80),
];

impl Hotkey {
    pub fn parse(s: &str) -> Option<Hotkey> {
        let mut h = Hotkey { command: false, shift: false, option: false, control: false, code: u16::MAX };
        for part in s.split('+').map(|p| p.trim().to_ascii_lowercase()) {
            match part.as_str() {
                "cmd" | "command" => h.command = true,
                "shift" => h.shift = true,
                "opt" | "option" | "alt" => h.option = true,
                "ctrl" | "control" => h.control = true,
                key if h.code == u16::MAX => h.code = KEYS.iter().find(|k| k.0 == key)?.2,
                _ => return None,
            }
        }
        (h.code != u16::MAX).then_some(h)
    }

    /// Whether macOS should be asked to register this. A bare letter would take
    /// that letter away from every app, so only function keys may stand alone.
    pub fn is_safe(&self) -> bool {
        self.command || self.control || self.option || self.name().starts_with('f') && self.name().len() > 1
    }

    fn name(&self) -> &'static str {
        KEYS.iter().find(|k| k.2 == self.code).map_or("?", |k| k.0)
    }

    /// The modifier mask that Carbon's RegisterEventHotKey expects.
    pub fn carbon_modifiers(&self) -> u32 {
        (self.command as u32) << 8 | (self.shift as u32) << 9 | (self.option as u32) << 11 | (self.control as u32) << 12
    }

    /// One label per key cap, in the order macOS prints them: ⌃ ⌥ ⇧ ⌘ key.
    pub fn caps(&self) -> Vec<&'static str> {
        let mut v = Vec::new();
        for (on, cap) in [(self.control, "⌃"), (self.option, "⌥"), (self.shift, "⇧"), (self.command, "⌘")] {
            if on {
                v.push(cap);
            }
        }
        v.push(KEYS.iter().find(|k| k.2 == self.code).map_or("?", |k| k.1));
        v
    }
}

/// `⇧⌘2`
impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.caps().concat())
    }
}

impl Serialize for Hotkey {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut parts = Vec::new();
        for (on, n) in [(self.control, "ctrl"), (self.option, "opt"), (self.shift, "shift"), (self.command, "cmd")] {
            if on {
                parts.push(n);
            }
        }
        parts.push(self.name());
        s.serialize_str(&parts.join("+"))
    }
}

impl<'de> Deserialize<'de> for Hotkey {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Hotkey, D::Error> {
        let s = String::deserialize(d)?;
        Hotkey::parse(&s).ok_or_else(|| serde::de::Error::custom(format!("bad shortcut {s:?}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_prints() {
        let h = Hotkey::parse("Cmd+Shift+2").unwrap();
        assert_eq!(h.to_string(), "⇧⌘2");
        assert_eq!((h.code, h.carbon_modifiers()), (19, 0x300));
        assert_eq!(serde_json::to_string(&h).unwrap(), "\"shift+cmd+2\"");
        assert_eq!(serde_json::from_str::<Hotkey>("\"ctrl+opt+f5\"").unwrap().to_string(), "⌃⌥F5");
        for bad in ["", "cmd", "cmd+shift", "cmd+a+b", "cmd+nope"] {
            assert_eq!(Hotkey::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn every_key_code_and_name_is_unique() {
        for (i, k) in KEYS.iter().enumerate() {
            assert!(KEYS[i + 1..].iter().all(|o| o.0 != k.0 && o.2 != k.2), "{k:?}");
        }
    }

    #[test]
    fn bare_letters_are_not_safe() {
        assert!(!Hotkey::parse("f").unwrap().is_safe());
        assert!(!Hotkey::parse("shift+a").unwrap().is_safe());
        assert!(Hotkey::parse("f5").unwrap().is_safe());
        assert!(Hotkey::parse("cmd+a").unwrap().is_safe());
    }
}
