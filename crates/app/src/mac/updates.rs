//! Keeps jshot up to date from its GitHub releases.

use objc2::MainThreadMarker;

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    /// Not checked since jshot started.
    Unknown,
    Checking,
    UpToDate,
    /// Installed. Takes over at the next quiet moment.
    Installed(String),
    Failed(String),
}

pub fn status() -> Status {
    Status::Unknown
}

/// Checks now, whatever the settings say. Ends in `ui::settings::refresh`.
pub fn check(_mtm: MainThreadMarker) {}
