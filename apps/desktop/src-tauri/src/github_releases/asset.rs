//! Verified executables from an exact, caller-reviewed GitHub release asset.
use crate::error::{AppError, AppResult};
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use url::Url;

fn untrusted() -> AppError {
    AppError::Unsupported("The installer did not match the reviewed release".into())
}

fn download_failed() -> AppError {
    AppError::Config("The reviewed installer could not be downloaded".into())
}

pub(crate) fn check_cancel(cancel: &AtomicBool) -> AppResult<()> {
    if cancel.load(Ordering::Acquire) {
        Err(AppError::Cancelled)
    } else {
        Ok(())
    }
}

pub(crate) fn redirect(location: &str) -> AppResult<Url> {
    if location.len() > 8192 {
        return Err(untrusted());
    }
    let url = Url::parse(location).map_err(|_| untrusted())?;
    if url.scheme() != "https"
        || url.host_str() != Some("release-assets.githubusercontent.com")
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(untrusted());
    }
    Ok(url)
}

pub(crate) fn copy_download(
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
            .map_err(|_| AppError::Config("Could not write the temporary installer".into()))?;
        progress(written);
    }
    if written != expected_size {
        return Err(untrusted());
    }
    check_cancel(cancel)
}

pub(crate) fn verify_bytes(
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
    // NSIS has a PE32 bootstrapper. The release digest binds the x64 payload.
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
pub(crate) use windows::StagedInstaller;
