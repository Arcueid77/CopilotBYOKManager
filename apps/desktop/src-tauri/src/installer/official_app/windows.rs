use super::*;
use crate::installer::progress::{InstallPhase, InstallProgress};
use crate::native_process::CapturedOutput;
use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use ureq::unversioned::resolver::DefaultResolver;
use ureq::unversioned::transport::{
    time, Buffers, ConnectionDetails, Connector, DefaultConnector, NextTimeout, Transport,
};
use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ};

pub(in crate::installer) fn install(
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(InstallProgress),
) -> AppResult<CapturedOutput> {
    #[cfg(feature = "local-e2e")]
    if crate::test_support::active() {
        return crate::test_support::official_app_installer_process(cancel, progress);
    }

    let mut response = download_response(cancel)?;
    if let Some(value) = response.headers().get("Content-Length") {
        if value
            .to_str()
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
            != Some(SIZE)
        {
            return Err(untrusted());
        }
    }
    let path =
        std::env::temp_dir().join(format!("CopilotBYOKManager-{}.exe", uuid::Uuid::new_v4()));
    crate::safe_file::ensure_regular_or_missing(&path)?;
    let mut file = crate::safe_file::create_private(&path)
        .map_err(|_| AppError::Config("Could not create a private temporary installer".into()))?;
    let staged = StagedInstaller(path);
    let started = Instant::now();
    let mut last_event = started;
    let download_progress = |bytes| InstallProgress {
        phase: InstallPhase::Downloading,
        downloaded_bytes: Some(bytes),
        total_bytes: Some(SIZE),
        elapsed_seconds: started.elapsed().as_secs(),
    };
    progress(download_progress(0));
    let result = copy_download(
        response.body_mut().with_config().limit(SIZE + 1).reader(),
        &mut file,
        SIZE,
        cancel,
        |bytes| {
            if bytes == SIZE || last_event.elapsed() >= Duration::from_millis(250) {
                progress(download_progress(bytes));
                last_event = Instant::now();
            }
        },
    );
    drop(file);
    result?;
    progress(InstallProgress::new(InstallPhase::Installing));
    let _verified = verify_installer(&staged.0, cancel)?;
    // A different installer could have completed while the network request ran.
    if crate::adapters::github_app::installation_path().is_some() {
        return Err(AppError::PlanChanged);
    }
    super::super::terminal::run(
        &staged.0,
        &[OsStr::new("/S")],
        expected_url()?,
        Duration::from_secs(20 * 60),
        cancel,
        &mut |_| {},
    )
}

fn download_response(cancel: &AtomicBool) -> AppResult<ureq::http::Response<ureq::Body>> {
    let config = crate::platform::http_config()
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(15 * 60)))
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_recv_response(Some(Duration::from_secs(20)))
        .timeout_recv_body(Some(Duration::from_secs(15 * 60)))
        .user_agent("CopilotBYOKManager")
        .build();
    let agent = ureq::Agent::with_parts(
        config,
        IdleReadConnector::default(),
        DefaultResolver::default(),
    );
    let mut url = Url::parse(expected_url()?).map_err(|_| untrusted())?;
    for remaining in (0..=3).rev() {
        check_cancel(cancel)?;
        let response = agent
            .get(url.as_str())
            .header("Accept-Encoding", "identity")
            .call()
            .map_err(|error| match error {
                ureq::Error::Timeout(_) => AppError::TimedOut,
                _ => download_failed(),
            })?;
        match response.status().as_u16() {
            200 => return Ok(response),
            301 | 302 | 303 | 307 | 308 if remaining > 0 => {
                let location = response
                    .headers()
                    .get("Location")
                    .and_then(|value| value.to_str().ok())
                    .ok_or_else(untrusted)?;
                url = redirect(location)?;
            }
            _ => return Err(download_failed()),
        }
    }
    Err(download_failed())
}

fn verify_installer(path: &Path, cancel: &AtomicBool) -> AppResult<File> {
    crate::safe_file::ensure_regular_or_missing(path)?;
    // Neither the signing check nor the exact executable launch may race a replacement.
    let file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|_| untrusted())?;
    let metadata = file.metadata().map_err(|_| untrusted())?;
    if !metadata.is_file() || crate::safe_file::is_link(&metadata) || metadata.len() != SIZE {
        return Err(untrusted());
    }
    verify_bytes(&file, SIZE, SHA256, cancel)?;
    let publisher = super::super::identity::trusted_publisher(path);
    verify_publisher(publisher.as_deref().ok())?;
    check_cancel(cancel)?;
    Ok(file)
}

// Limit a stalled socket read while still allowing a slow, progressing download.
// This preserves the standard proxy/TLS transport and the request's overall deadline.
#[derive(Debug, Default)]
struct IdleReadConnector(DefaultConnector);

impl Connector for IdleReadConnector {
    type Out = IdleReadTransport;

    fn connect(
        &self,
        details: &ConnectionDetails,
        chained: Option<()>,
    ) -> Result<Option<Self::Out>, ureq::Error> {
        self.0
            .connect(details, chained)
            .map(|next| next.map(IdleReadTransport))
    }
}

#[derive(Debug)]
struct IdleReadTransport(Box<dyn Transport>);

impl Transport for IdleReadTransport {
    fn buffers(&mut self) -> &mut dyn Buffers {
        self.0.buffers()
    }
    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), ureq::Error> {
        self.0.transmit_output(amount, timeout)
    }
    fn await_input(&mut self, mut timeout: NextTimeout) -> Result<bool, ureq::Error> {
        let idle = time::Duration::from_secs(8);
        if timeout.after > idle {
            timeout.after = idle;
        }
        self.0.await_input(timeout)
    }
    fn is_open(&mut self) -> bool {
        self.0.is_open()
    }
    fn is_tls(&self) -> bool {
        self.0.is_tls()
    }
}

struct StagedInstaller(PathBuf);

impl Drop for StagedInstaller {
    fn drop(&mut self) {
        if crate::safe_file::ensure_regular_or_missing(&self.0).is_ok() {
            let _ = fs::remove_file(&self.0);
        }
    }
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
