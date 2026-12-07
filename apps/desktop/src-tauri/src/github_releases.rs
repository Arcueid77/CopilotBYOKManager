//! Unauthenticated, bounded reads from the public GitHub Releases API.
use crate::error::{AppError, AppResult};
use serde::{de::DeserializeOwned, Deserialize};
use std::time::Duration;

#[cfg(any(all(windows, target_arch = "x86_64"), test))]
pub(crate) mod asset;

#[derive(Deserialize)]
pub(crate) struct Release {
    pub tag_name: String,
    pub draft: bool,
    #[cfg(any(all(windows, target_arch = "x86_64"), test))]
    pub prerelease: bool,
    pub assets: Vec<Asset>,
}

#[derive(Deserialize)]
pub(crate) struct Asset {
    pub id: u64,
    pub name: String,
    pub size: u64,
    pub state: String,
    pub browser_download_url: String,
    #[cfg(any(all(windows, target_arch = "x86_64"), test))]
    pub digest: Option<String>,
}

pub(crate) fn read<T: DeserializeOwned>(url: &str, max_bytes: u64) -> AppResult<T> {
    let agent: ureq::Agent = crate::platform::http_config()
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(12)))
        .user_agent("CopilotBYOKManager")
        .build()
        .into();
    let mut response = agent
        .get(crate::platform::endpoint(url))
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2026-03-10")
        .call()
        .map_err(|_| unavailable())?;
    if response.status() != ureq::http::StatusCode::OK {
        return Err(unavailable());
    }
    let bytes = response
        .body_mut()
        .with_config()
        .limit(max_bytes)
        .read_to_vec()
        .map_err(|_| unavailable())?;
    serde_json::from_slice(&bytes).map_err(|_| unavailable())
}

fn unavailable() -> AppError {
    AppError::Config("GitHub release information is unavailable".into())
}
