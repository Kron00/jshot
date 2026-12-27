//! Decides which copy of jshot should run.

use crate::update::Version;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// Run from where it is.
    Here,
    /// The Applications folder already has this version or a newer one. Open that.
    Installed,
    /// Offer to move to the Applications folder, over an older copy if there is one.
    Move,
}

/// `installed` is the version in the Applications folder, if jshot is there.
pub fn start(in_applications: bool, mine: &str, installed: Option<&str>) -> Start {
    if in_applications {
        return Start::Here;
    }
    match (Version::parse(mine), installed.and_then(Version::parse)) {
        (Some(mine), Some(there)) if there >= mine => Start::Installed,
        _ => Start::Move,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_installed_copy_just_runs() {
        assert_eq!(start(true, "0.1.0", Some("0.2.0")), Start::Here);
    }

    #[test]
    fn a_download_replaces_only_older_copies() {
        assert_eq!(start(false, "0.10.0", None), Start::Move);
        assert_eq!(start(false, "0.10.0", Some("0.9.0")), Start::Move);
        assert_eq!(start(false, "0.10.0", Some("0.10.0")), Start::Installed);
        assert_eq!(start(false, "0.10.0", Some("0.11.0")), Start::Installed);
        assert_eq!(start(false, "0.10.0", Some("broken")), Start::Move);
    }
}
