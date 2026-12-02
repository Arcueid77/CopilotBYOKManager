//! User-scope x64 NSIS asset pinned to the reviewed WinGet catalog entry.
use crate::error::{AppError, AppResult};
use crate::github_releases::Release;
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use url::Url;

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

fn download_failed() -> AppError {
    AppError::Config("The official Copilot App installer could not be downloaded".into())
}

fn check_cancel(cancel: &AtomicBool) -> AppResult<()> {
    if cancel.load(Ordering::Acquire) {
        Err(AppError::Cancelled)
    } else {
        Ok(())
    }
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

fn redirect(location: &str) -> AppResult<Url> {
    if location.len() > 8192 {
        return Err(untrusted());
    }
    let destination = Url::parse(location).map_err(|_| untrusted())?;
    if destination.scheme() != "https"
        || destination.host_str() != Some("release-assets.githubusercontent.com")
        || destination.port().is_some()
        || !destination.username().is_empty()
        || destination.password().is_some()
        || destination.fragment().is_some()
    {
        return Err(untrusted());
    }
    Ok(destination)
}

fn copy_download(
    mut reader: impl Read,
    mut file: impl Write,
    expected_size: u64,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64),
) -> AppResult<()> {
    let mut buffer = [0u8; 64 * 1024];
    let mut written = 0u64;
    loop {
        check_cancel(cancel)?;
        let count = reader.read(&mut buffer).map_err(|error| {
            if cancel.load(Ordering::Acquire) {
                AppError::Cancelled
            } else if error.kind() == std::io::ErrorKind::TimedOut {
                AppError::TimedOut
            } else {
                download_failed()
            }
        })?;
        if count == 0 {
            break;
        }
        written += count as u64;
        if written > expected_size {
            return Err(untrusted());
        }
        file.write_all(&buffer[..count])
            .map_err(|_| AppError::Config("Could not write the temporary App installer".into()))?;
        progress(written);
    }
    if written != expected_size {
        return Err(untrusted());
    }
    check_cancel(cancel)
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

fn verify_bytes(
    mut file: impl Read + Seek,
    size: u64,
    expected_sha256: &str,
    cancel: &AtomicBool,
) -> AppResult<()> {
    let mut dos = [0u8; 64];
    file.read_exact(&mut dos).map_err(|_| untrusted())?;
    let offset = u32::from_le_bytes(dos[60..64].try_into().unwrap()) as u64;
    if &dos[..2] != b"MZ" || offset < 64 || offset + 26 > size {
        return Err(untrusted());
    }
    file.seek(SeekFrom::Start(offset))
        .map_err(|_| untrusted())?;
    let mut pe = [0u8; 26];
    file.read_exact(&mut pe).map_err(|_| untrusted())?;
    let machine = u16::from_le_bytes([pe[4], pe[5]]);
    let format = u16::from_le_bytes([pe[24], pe[25]]);
    // NSIS may use a PE32 bootstrapper. The fixed hash binds the Windows x64
    // payload to the Architecture: x64 entry in the reviewed WinGet manifest.
    if &pe[..4] != b"PE\0\0" || !matches!((machine, format), (0x014c, 0x010b) | (0x8664, 0x020b)) {
        return Err(untrusted());
    }
    file.seek(SeekFrom::Start(0)).map_err(|_| untrusted())?;
    let mut sha = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    let mut bytes = 0u64;
    loop {
        check_cancel(cancel)?;
        let count = file.read(&mut buffer).map_err(|_| untrusted())?;
        if count == 0 {
            break;
        }
        bytes += count as u64;
        if bytes > size {
            return Err(untrusted());
        }
        sha.update(&buffer[..count]);
    }
    if bytes != size || format!("{:x}", sha.finalize()) != expected_sha256 {
        return Err(untrusted());
    }
    Ok(())
}

#[cfg(all(windows, target_arch = "x86_64"))]
mod windows;
#[cfg(all(windows, target_arch = "x86_64"))]
pub(super) use windows::{install, verified_installed};

#[cfg(test)]
mod tests;
