//! Decides whether a GitHub release is newer than the running version.

use serde::Deserialize;

/// The file every release carries.
pub const ASSET: &str = "jshot.zip";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(u32, u32, u32);

impl Version {
    /// `1.2.3` or `v1.2.3`. Anything else, such as `1.2.3-beta`, is not a release.
    pub fn parse(s: &str) -> Option<Version> {
        let mut parts = s.strip_prefix('v').unwrap_or(s).split('.').map(|p| p.parse().ok());
        let v = Version(parts.next()??, parts.next()??, parts.next()??);
        parts.next().is_none().then_some(v)
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Update {
    pub version: Version,
    pub url: String,
}

/// Reads GitHub's "latest release" answer. `Ok(None)` means nothing newer.
pub fn newer(json: &str, current: &str) -> Result<Option<Update>, String> {
    #[derive(Deserialize)]
    struct Release {
        tag_name: String,
        assets: Vec<Asset>,
    }
    #[derive(Deserialize)]
    struct Asset {
        name: String,
        browser_download_url: String,
    }
    let r: Release = serde_json::from_str(json).map_err(|_| "Couldn’t read the release info from GitHub.")?;
    let (Some(version), Some(now)) = (Version::parse(&r.tag_name), Version::parse(current)) else {
        return Ok(None);
    };
    if version <= now {
        return Ok(None);
    }
    // A release without its file is still being uploaded. The next check gets it.
    let asset = r.assets.into_iter().find(|a| a.name == ASSET);
    Ok(asset.map(|a| Update { version, url: a.browser_download_url }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, asset: &str) -> String {
        format!(
            r#"{{"tag_name": "{tag}", "draft": false, "assets": [
                {{"name": "notes.txt", "browser_download_url": "https://x/notes"}},
                {{"name": "{asset}", "browser_download_url": "https://x/{tag}"}}]}}"#
        )
    }

    #[test]
    fn compares_numbers_not_text() {
        let found = newer(&release("v0.10.0", ASSET), "0.9.3").unwrap().unwrap();
        assert_eq!((found.version.to_string().as_str(), found.url.as_str()), ("0.10.0", "https://x/v0.10.0"));
    }

    #[test]
    fn never_goes_back_or_sideways() {
        for tag in ["v0.9.3", "v0.9.2", "v0.9.4-beta", "nightly"] {
            assert_eq!(newer(&release(tag, ASSET), "0.9.3"), Ok(None), "{tag}");
        }
    }

    #[test]
    fn waits_for_the_upload_and_reports_nonsense() {
        assert_eq!(newer(&release("v2.0.0", "other.zip"), "1.0.0"), Ok(None));
        assert!(newer("<html>", "1.0.0").is_err());
    }
}
