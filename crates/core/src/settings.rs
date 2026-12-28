//! User settings. Few on purpose.

use crate::hotkey::Hotkey;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Starts a snip from any app.
    pub hotkey: Hotkey,
    /// Download and install new versions without asking.
    pub auto_update: bool,
    /// Show the icon in the menu bar. Without it, opening jshot again shows Settings.
    pub menu_bar: bool,
    /// Record the microphone along with the screen.
    pub voice: bool,
    /// Fade the recording bar out after two seconds. Otherwise it stays until the end.
    pub fade_bar: bool,
    /// Offer to draw on the screen during a recording.
    pub draw: bool,
    /// Move videos to the Trash after a week.
    pub trash_videos: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            hotkey: Hotkey::parse("cmd+shift+2").expect("valid"),
            auto_update: true,
            menu_bar: true,
            voice: true,
            fade_bar: false,
            draw: false,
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
    fn round_trips() {
        let hotkey = Hotkey::parse("ctrl+opt+s").unwrap();
        let s = Settings {
            hotkey,
            auto_update: false,
            menu_bar: false,
            voice: false,
            fade_bar: true,
            draw: true,
            trash_videos: false,
        };
        assert_eq!(Settings::from_json(&s.to_json()), s);
    }

    #[test]
    fn files_from_older_versions_get_the_new_defaults() {
        let s = Settings::from_json(r#"{"hotkey": "cmd+shift+2", "offer_edit": true, "auto_update": false}"#);
        assert!(s.menu_bar && s.voice && !s.fade_bar && !s.draw && s.trash_videos && !s.auto_update);
        assert!(!s.to_json().contains("offer_edit"), "settings that are gone do not come back");
    }

    #[test]
    fn bad_files_never_break_the_app() {
        assert_eq!(Settings::from_json("not json"), Settings::default());
        assert_eq!(Settings::from_json("{}"), Settings::default());
        let s = Settings::from_json(r#"{"hotkey": "a", "fade_bar": true}"#);
        assert_eq!(s, Settings { fade_bar: true, ..Settings::default() }, "a bare letter would swallow typing");
    }
}
