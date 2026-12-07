//! User-scope x64 NSIS asset pinned to the reviewed WinGet catalog entry.
use crate::error::{AppError, AppResult};
#[cfg(test)]
use crate::github_releases::asset::{copy_download, redirect, verify_bytes};
use crate::github_releases::Release;
#[cfg(test)]
use sha2::{Digest, Sha256};

const TAG: &str = "v1.1.25";
const ASSET: &str = "GitHub-Copilot-windows-x64-setup.exe";
#[cfg(all(windows, target_arch = "x86_64"))]
const RELEASE_API: &str = "https://api.github.com/repos/github/app/releases/tags/v1.1.25";
pub(super) const SIZE: u64 = 264_655_088;
const SHA256: &str = "6ca31b9003dceefd434a62d5b58b59e44a07b6083d1628ef5a137039e64b130e";

fn untrusted() -> AppError {
    AppError::Unsupported(
        "The official Copilot App installer did not match its reviewed release".into(),
    )
}

fn expected_url() -> AppResult<&'static str> {
    let package = super::catalog::package(super::COMPONENT_COPILOT_APP)?;
    if TAG.strip_prefix('v') != Some(package.version) {
        return Err(untrusted());
    }
    Ok(package.download_url)
}

fn validate_release(release: &Release) -> AppResult<String> {
    if release.tag_name != TAG || release.draft || release.prerelease {
        return Err(untrusted());
    }
    let mut matches = release.assets.iter().filter(|asset| asset.name == ASSET);
    let asset = matches.next().ok_or_else(untrusted)?;
    let digest = format!("sha256:{SHA256}");
    if matches.next().is_some()
        || asset.id == 0
        || asset.state != "uploaded"
        || asset.size != SIZE
        || asset.browser_download_url != expected_url()?
        || asset.digest.as_ref().is_some_and(|value| value != &digest)
    {
        return Err(untrusted());
    }
    // The WinGet manifest remains the authoritative checksum if the API omits digest.
    Ok(format!("{TAG}:{}:{SIZE}:{SHA256}", asset.id))
}

#[cfg(all(windows, target_arch = "x86_64"))]
pub(super) fn review() -> AppResult<String> {
    validate_release(&crate::github_releases::read(RELEASE_API, 256 * 1024)?)
}

fn verify_publisher(publisher: Option<&str>) -> AppResult<()> {
    if publisher == Some("GitHub, Inc.") {
        Ok(())
    } else {
        Err(AppError::Unsupported(
            "The Copilot App installer publisher could not be verified".into(),
        ))
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
mod windows;
#[cfg(all(windows, target_arch = "x86_64"))]
pub(super) use windows::{install, verified_installed};

#[cfg(test)]
mod tests;
