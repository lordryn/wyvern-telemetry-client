use serde::Deserialize;
use std::fmt;
use std::time::Duration;

pub const FEED_URL: &str = "https://api.github.com/repos/eggmastadev/wyvern-telemetry-client/releases?per_page=30";
pub const RELEASES_URL: &str = "https://github.com/eggmastadev/wyvern-telemetry-client/releases/";
pub const INSTALLER_NAME: &str = "Wyvern-Telemetry-Setup.exe";
pub const MAX_FEED_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ReleaseSemver {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl ReleaseSemver {
    pub const CURRENT: Self = Self {
        major: 0,
        minor: 2,
        patch: 3,
    };

    pub fn parse_strict_three_part(s: &str) -> Option<Self> {
        let parts: Vec<&str> = s.split('.').collect();
        if parts.len() != 3 {
            return None;
        }
        let major = parts[0].parse::<u32>().ok()?;
        let minor = parts[1].parse::<u32>().ok()?;
        let patch = parts[2].parse::<u32>().ok()?;
        let ver = Self {
            major,
            minor,
            patch,
        };
        if ver.to_string() != s {
            return None;
        }
        Some(ver)
    }
}

impl fmt::Display for ReleaseSemver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

pub fn download_url(version: ReleaseSemver) -> String {
    format!("{RELEASES_URL}download/v{version}/{INSTALLER_NAME}")
}

#[derive(Debug, Deserialize)]
struct AssetItem {
    name: Option<String>,
    state: Option<String>,
    browser_download_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ReleaseItem {
    tag_name: Option<String>,
    draft: Option<bool>,
    assets: Option<Vec<Option<AssetItem>>>,
}

/// Preview releases are eligible. Never use a server-supplied URL to launch the browser.
pub fn latest_from_json(json_text: &str) -> Result<ReleaseSemver, String> {
    let items: Vec<Option<ReleaseItem>> =
        serde_json::from_str(json_text).map_err(|e| format!("Invalid releases JSON: {e}"))?;
    let mut latest: Option<ReleaseSemver> = None;

    for maybe_item in items {
        let Some(item) = maybe_item else {
            continue;
        };
        if item.draft != Some(false) {
            continue;
        }
        let Some(ref assets) = item.assets else {
            continue;
        };
        let Some(ref tag) = item.tag_name else {
            continue;
        };
        let Some(ver_part) = tag.strip_prefix('v') else {
            continue;
        };
        let Some(version) = ReleaseSemver::parse_strict_three_part(ver_part) else {
            continue;
        };
        let expected_url = download_url(version);
        let has_valid_installer = assets.iter().flatten().any(|a| {
            a.name.as_deref() == Some(INSTALLER_NAME)
                && a.state.as_deref() == Some("uploaded")
                && a.browser_download_url.as_deref() == Some(expected_url.as_str())
        });
        if has_valid_installer && latest.is_none_or(|cur| version > cur) {
            latest = Some(version);
        }
    }

    latest.ok_or_else(|| "No eligible releases.".to_string())
}

pub async fn check_github_updates() -> Result<ReleaseSemver, String> {
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(12))
        .user_agent(format!("Wyvern-Telemetry/{}", ReleaseSemver::CURRENT))
        .build()
        .map_err(|e| e.to_string())?;

    let mut resp = client
        .get(FEED_URL)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("GitHub returned HTTP {}", resp.status()));
    }

    let mut body = Vec::new();
    while let Some(bytes) = resp.chunk().await.map_err(|e| e.to_string())? {
        if body.len() + bytes.len() > MAX_FEED_BYTES {
            return Err("GitHub release feed exceeded size limit.".to_string());
        }
        body.extend_from_slice(&bytes);
    }
    let text = String::from_utf8(body).map_err(|e| e.to_string())?;
    latest_from_json(&text)
}
