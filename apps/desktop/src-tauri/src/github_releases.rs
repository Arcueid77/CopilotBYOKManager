//! Unauthenticated, bounded reads from the public GitHub Releases API.
#[cfg(all(windows, target_arch = "x86_64"))]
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

#[cfg(all(windows, target_arch = "x86_64"))]
pub(crate) fn read<T: DeserializeOwned>(url: &str, max_bytes: u64) -> AppResult<T> {
    read_with_retry(url, max_bytes)
        .map_err(|_| AppError::Config("GitHub release information is unavailable".into()))
}

pub(crate) enum ReadError {
    Unavailable,
    RateLimited(u64),
}

// Keep response bodies and headers out of IPC. Only the public retry time is useful.
fn retry_at(status: u16, headers: &ureq::http::HeaderMap, now: u64) -> Option<u64> {
    let number = |name: &str| headers.get(name)?.to_str().ok()?.parse::<u64>().ok();
    let exhausted = number("x-ratelimit-remaining") == Some(0);
    let after = number("retry-after");
    if status != 429 && !(status == 403 && (exhausted || after.is_some())) {
        return None;
    }
    let reset = if exhausted {
        number("x-ratelimit-reset")
    } else {
        None
    };
    let deadline = after.map(|seconds| now.saturating_add(seconds)).max(reset);
    Some(
        deadline
            .filter(|at| *at > now)
            .unwrap_or(now + 60)
            .min(now + 86400),
    )
}

pub(crate) fn read_with_retry<T: DeserializeOwned>(
    url: &str,
    max_bytes: u64,
) -> Result<T, ReadError> {
    let agent: ureq::Agent = crate::platform::http_config()
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(12)))
        .user_agent("CopilotBYOKManager")
        .build()
        .into();
    let mut response = agent
        .get(crate::platform::endpoint(url))
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2026-03-10")
        .call()
        .map_err(|_| ReadError::Unavailable)?;
    if let Some(at) = retry_at(
        response.status().as_u16(),
        response.headers(),
        chrono::Utc::now().timestamp() as u64,
    ) {
        return Err(ReadError::RateLimited(at));
    }
    if response.status() != ureq::http::StatusCode::OK {
        return Err(ReadError::Unavailable);
    }
    let bytes = response
        .body_mut()
        .with_config()
        .limit(max_bytes)
        .read_to_vec()
        .map_err(|_| ReadError::Unavailable)?;
    serde_json::from_slice(&bytes).map_err(|_| ReadError::Unavailable)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguishes_rate_limits_from_permission_errors_and_respects_both_headers() {
        let mut headers = ureq::http::HeaderMap::new();
        assert_eq!(retry_at(403, &headers, 100), None);
        assert_eq!(retry_at(429, &headers, 100), Some(160));
        headers.insert("retry-after", "120".parse().unwrap());
        assert_eq!(retry_at(403, &headers, 100), Some(220));
        headers.insert("x-ratelimit-remaining", "0".parse().unwrap());
        headers.insert("x-ratelimit-reset", "300".parse().unwrap());
        assert_eq!(retry_at(429, &headers, 100), Some(300));
        assert_eq!(retry_at(200, &headers, 100), None);
    }
}
