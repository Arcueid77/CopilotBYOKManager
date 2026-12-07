use super::*;
use crate::github_releases::asset::{check_cancel, StagedInstaller};
use crate::installer::progress::{InstallPhase, InstallProgress};
use crate::native_process::CapturedOutput;
use std::ffi::OsStr;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

pub(in crate::installer) fn install(
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(InstallProgress),
) -> AppResult<CapturedOutput> {
    #[cfg(feature = "local-e2e")]
    if crate::test_support::active() {
        return crate::test_support::official_app_installer_process(cancel, progress);
    }

    let started = Instant::now();
    let url = expected_url()?;
    let staged =
        StagedInstaller::download(url, SIZE, Duration::from_secs(15 * 60), cancel, |bytes| {
            progress(InstallProgress {
                phase: InstallPhase::Downloading,
                downloaded_bytes: Some(bytes),
                total_bytes: Some(SIZE),
                elapsed_seconds: started.elapsed().as_secs(),
            });
        })?;
    progress(InstallProgress::new(InstallPhase::Installing));
    let _verified = staged.verify(SIZE, SHA256, cancel)?;
    let publisher = super::super::identity::trusted_publisher(staged.path());
    verify_publisher(publisher.as_deref().ok())?;
    check_cancel(cancel)?;
    if crate::adapters::github_app::installation_path().is_some() {
        return Err(AppError::PlanChanged);
    }
    super::super::terminal::run(
        staged.path(),
        &[OsStr::new("/S")],
        url,
        Duration::from_secs(20 * 60),
        cancel,
        &mut |_| {},
    )
}

pub(in crate::installer) fn verified_installed() -> bool {
    let Some(path) = crate::adapters::github_app::installation_path() else {
        return false;
    };
    #[cfg(feature = "local-e2e")]
    if crate::test_support::active() {
        return super::super::app_version(&path).ok().as_deref() == TAG.strip_prefix('v');
    }
    crate::adapters::github_app::verified_sync_build(&path)
        .ok()
        .as_deref()
        == TAG.strip_prefix('v')
}
