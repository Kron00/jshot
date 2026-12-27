//! User settings. Few on purpose.

use crate::hotkey::Hotkey;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Starts a snip from any app.
    pub hotkey: Hotkey,
    /// After a snip, show a small popup with an Edit button.
    pub offer_edit: bool,
    /// Download and install new versions without asking.
    pub auto_update: bool,
    /// Show the icon in the menu bar. Without it, opening jshot again shows Settings.
    pub menu_bar: bool,
    /// Record the microphone along with the screen.
    pub voice: bool,
    /// Fade the recording bar out after two seconds. Otherwise it stays until the end.
    pub fade_bar: bool,
    /// Move videos to the Trash after a week.
    pub trash_videos: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            hotkey: Hotkey::parse("cmd+shift+2").expect("valid"),
            offer_edit: false,
            auto_update: true,
            menu_bar: true,
            voice: true,
            fade_bar: false,
            trash_videos: true,
        }
    }
}

impl Settings {
    /// Reads saved settings. Anything unreadable falls back to the defaults.
    pub fn from_json(text: &str) -> Settings {
        let s: Settings = serde_json::from_str(text).unwrap_or_default();
        if s.hotkey.is_safe() { s } else { Settings { hotkey: Settings::default().hotkey, ..s } }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("settings are plain data")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snip_only_copies_unless_asked() {
        assert!(!Settings::default().offer_edit);
    }

    #[test]
    fn round_trips() {
        let hotkey = Hotkey::parse("ctrl+opt+s").unwrap();
        let s = Settings {
            hotkey,
            offer_edit: true,
            auto_update: false,
            menu_bar: false,
            voice: false,
            fade_bar: true,
            trash_videos: false,
        };
        assert_eq!(Settings::from_json(&s.to_json()), s);
    }

    #[test]
    fn files_from_older_versions_get_the_new_defaults() {
        let s = Settings::from_json(r#"{"hotkey": "cmd+shift+2", "offer_edit": true, "auto_update": false}"#);
        assert!(s.menu_bar && s.voice && !s.fade_bar && s.trash_videos && s.offer_edit && !s.auto_update);
    }

    #[test]
    fn bad_files_never_break_the_app() {
        assert_eq!(Settings::from_json("not json"), Settings::default());
        assert_eq!(Settings::from_json("{}"), Settings::default());
        let s = Settings::from_json(r#"{"hotkey": "a", "offer_edit": true}"#);
        assert_eq!(s, Settings { offer_edit: true, ..Settings::default() }, "a bare letter would swallow typing");
    }
}
