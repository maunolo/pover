//! New versions of Pover: the latest release on GitHub and its exe.

use std::fmt;

use serde_json::Value;

use crate::tr;

/// The latest release, from GitHub's API (no login: 60 requests an hour per address, Pover checks every 6 hours).
pub const LATEST_API: &str = "https://api.github.com/repos/maunolo/pover/releases/latest";
/// Where people download Pover by hand.
pub const RELEASES_PAGE: &str = "https://github.com/maunolo/pover/releases";
/// The exe attached to every release.
pub const ASSET: &str = "pover.exe";
/// Larger than any Pover build: a bigger download is not ours.
pub const MAX_SIZE: u64 = 64 * 1024 * 1024;

/// A release number: "v0.1.1" → 0.1.1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version(pub u32, pub u32, pub u32);

impl Version {
    /// "0.1.1", "v0.1.1", "0.2" (0.2.0); a suffix ("-beta", "+build") is ignored.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let text = text.strip_prefix(['v', 'V']).unwrap_or(text);
        let core = text.split(['-', '+']).next()?;
        let mut parts = core.split('.').map(|p| p.parse::<u32>());
        let major = parts.next()?.ok()?;
        let minor = parts.next().unwrap_or(Ok(0)).ok()?;
        let patch = parts.next().unwrap_or(Ok(0)).ok()?;
        parts.next().is_none().then_some(Self(major, minor, patch))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// The exe of a release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Download {
    pub url: String,
    pub size: u64,
    /// SHA-256 GitHub computed for the file, lower-case hex.
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    /// The release's page (notes).
    pub page: String,
    /// None when the release has no exe: the player gets the page instead.
    pub download: Option<Download>,
}

/// Reads GitHub's answer for the latest release.
pub fn parse_latest(json: &str) -> Result<Release, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| tr!("release: {}", e))?;
    if let Some(msg) = v["message"].as_str() {
        return Err(format!("GitHub: {msg}"));
    }
    let tag = v["tag_name"].as_str().ok_or(tr!("release: no tag"))?;
    let version = Version::parse(tag).ok_or_else(|| tr!("release: odd tag {}", format!("{tag:?}")))?;
    let page = v["html_url"].as_str().filter(|u| u.starts_with("https://github.com/")).unwrap_or(RELEASES_PAGE);
    let download = v["assets"].as_array().into_iter().flatten().find_map(|a| {
        if !a["name"].as_str()?.eq_ignore_ascii_case(ASSET) {
            return None;
        }
        let url = a["browser_download_url"].as_str().filter(|u| u.starts_with("https://github.com/"))?;
        let size = a["size"].as_u64().filter(|s| (1..=MAX_SIZE).contains(s))?;
        let sha256 = a["digest"]
            .as_str()
            .and_then(|d| d.strip_prefix("sha256:"))
            .filter(|h| h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit()))
            .map(str::to_ascii_lowercase);
        Some(Download { url: url.to_string(), size, sha256 })
    });
    Ok(Release { version, page: page.to_string(), download })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert_eq!(Version::parse("v0.1.1"), Some(Version(0, 1, 1)));
        assert_eq!(Version::parse(" 1.2 "), Some(Version(1, 2, 0)));
        assert_eq!(Version::parse("0.3.0-beta.1"), Some(Version(0, 3, 0)));
        assert_eq!(Version::parse("1.2.3.4"), None);
        assert_eq!(Version::parse("latest"), None);
        assert!(Version(0, 1, 10) > Version(0, 1, 9));
        assert!(Version(0, 2, 0) > Version(0, 1, 99));
        assert!(Version(1, 0, 0) > Version(0, 9, 9));
        assert_eq!(Version(0, 1, 1).to_string(), "0.1.1");
    }

    #[test]
    fn latest_release() {
        let json = r#"{"tag_name":"v0.1.1","html_url":"https://github.com/maunolo/pover/releases/tag/v0.1.1",
            "draft":false,"prerelease":false,"assets":[
            {"name":"notes.txt","size":10,"browser_download_url":"https://github.com/maunolo/pover/releases/download/v0.1.1/notes.txt"},
            {"name":"pover.exe","size":15079936,
             "digest":"sha256:EEF4FF995AFDB920DCFC909C4643C8012C2ADCD1CEFF687DFDF28B208D20A5C8",
             "browser_download_url":"https://github.com/maunolo/pover/releases/download/v0.1.1/pover.exe"}]}"#;
        let r = parse_latest(json).unwrap();
        assert_eq!(r.version, Version(0, 1, 1));
        assert!(r.page.ends_with("/tag/v0.1.1"));
        let d = r.download.unwrap();
        assert_eq!(d.size, 15079936);
        assert!(d.url.ends_with("/pover.exe"));
        assert_eq!(d.sha256.as_deref(), Some("eef4ff995afdb920dcfc909c4643c8012c2adcd1ceff687dfdf28b208d20a5c8"));

        // No exe, or one from somewhere else: the page only.
        let json = r#"{"tag_name":"v0.2.0","html_url":"https://evil.example/x","assets":[
            {"name":"pover.exe","size":5,"browser_download_url":"https://evil.example/pover.exe"}]}"#;
        let r = parse_latest(json).unwrap();
        assert_eq!((r.download, r.page.as_str()), (None, RELEASES_PAGE));
        assert!(parse_latest(r#"{"message":"Not Found"}"#).unwrap_err().contains("Not Found"));
    }
}
