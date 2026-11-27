//! Looking for a newer Dualion release on GitHub (the latest published
//! release; drafts and pre-releases are not offered).

use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use std::time::Duration;

const LATEST: &str = "https://api.github.com/repos/Halusak/dualion/releases/latest";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    /// The version running now.
    pub current: String,
    /// The latest released version.
    pub latest: String,
    /// Newer than the running one.
    pub available: bool,
    /// Release page with the downloads.
    pub url: String,
    /// Release notes (Markdown).
    pub notes: String,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    body: Option<String>,
}

pub fn check(current: &str) -> AppResult<UpdateInfo> {
    // The system TLS (the only one built in).
    let tls = ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).build();
    let agent: ureq::Agent = ureq::Agent::config_builder().tls_config(tls).timeout_global(Some(Duration::from_secs(15))).build().into();
    let mut res = agent
        .get(LATEST)
        .header("Accept", "application/vnd.github+json")
        // GitHub requires a User-Agent; only the app name and version.
        .header("User-Agent", &format!("Dualion/{current}"))
        .call()
        .map_err(|e| AppError::other(format!("Cannot reach GitHub: {e}")))?;
    let r: Release = res.body_mut().read_json().map_err(|e| AppError::other(format!("Unexpected answer from GitHub: {e}")))?;
    let latest = r.tag_name.trim_start_matches(['v', 'V']).to_string();
    Ok(UpdateInfo {
        available: newer(&latest, current),
        current: current.to_string(),
        latest,
        url: r.html_url,
        notes: r.body.unwrap_or_default(),
    })
}

/// "0.1.10" > "0.1.9"; anything after `-` or `+` is ignored.
fn newer(latest: &str, current: &str) -> bool {
    fn parts(v: &str) -> Vec<u64> {
        v.split(['-', '+']).next().unwrap_or("").split('.').map(|p| p.trim().parse().unwrap_or(0)).collect()
    }
    let (a, b) = (parts(latest), parts(current));
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return x > y;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert!(newer("0.1.10", "0.1.9"));
        assert!(newer("0.2.0", "0.1.99"));
        assert!(newer("1.0", "0.9.9"));
        assert!(!newer("0.1.9", "0.1.9"));
        assert!(!newer("0.1.8", "0.1.9"));
        assert!(!newer("0.1.9-beta", "0.1.9"));
    }
}
