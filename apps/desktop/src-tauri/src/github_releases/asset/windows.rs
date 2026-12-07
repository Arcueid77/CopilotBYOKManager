use super::*;
use crate::safe_file;
use std::fs::{self, File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use ureq::unversioned::resolver::DefaultResolver;
use ureq::unversioned::transport::{
    time, Buffers, ConnectionDetails, Connector, DefaultConnector, NextTimeout, Transport,
};
use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ};

pub(crate) struct StagedInstaller {
    path: PathBuf,
    remove_on_drop: bool,
}

impl StagedInstaller {
    pub(crate) fn download(
        asset_url: &str,
        size: u64,
        timeout: Duration,
        cancel: &AtomicBool,
        mut progress: impl FnMut(u64),
    ) -> AppResult<Self> {
        let path =
            std::env::temp_dir().join(format!("CopilotBYOKManager-{}.exe", uuid::Uuid::new_v4()));
        safe_file::ensure_regular_or_missing(&path)?;
        let mut response = download_response(asset_url, timeout, cancel)?;
        if let Some(value) = response.headers().get("Content-Length") {
            if value
                .to_str()
                .ok()
                .and_then(|text| text.parse::<u64>().ok())
                != Some(size)
            {
                return Err(untrusted());
            }
        }
        let mut file = safe_file::create_private(&path).map_err(|_| {
            AppError::Config("Could not create a private temporary installer".into())
        })?;
        let staged = Self {
            path,
            remove_on_drop: true,
        };
        progress(0);
        let mut last_event = Instant::now();
        let result = copy_download(
            response.body_mut().with_config().limit(size + 1).reader(),
            &mut file,
            size,
            cancel,
            |bytes| {
                if bytes == size || last_event.elapsed() >= Duration::from_millis(250) {
                    progress(bytes);
                    last_event = Instant::now();
                }
            },
        );
        drop(file);
        result?;
        Ok(staged)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    // Hold this handle until the verified executable has been launched.
    pub(crate) fn verify(&self, size: u64, sha256: &str, cancel: &AtomicBool) -> AppResult<File> {
        safe_file::ensure_regular_or_missing(&self.path)?;
        let file = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&self.path)
            .map_err(|_| untrusted())?;
        let metadata = file.metadata().map_err(|_| untrusted())?;
        if !metadata.is_file() || safe_file::is_link(&metadata) || metadata.len() != size {
            return Err(untrusted());
        }
        verify_bytes(&file, size, sha256, cancel)?;
        Ok(file)
    }

    pub(crate) fn hand_off(mut self) {
        // NSIS may still need its executable after this application's exit.
        self.remove_on_drop = false;
    }
}

impl Drop for StagedInstaller {
    fn drop(&mut self) {
        if self.remove_on_drop && safe_file::ensure_regular_or_missing(&self.path).is_ok() {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn download_response(
    asset_url: &str,
    timeout: Duration,
    cancel: &AtomicBool,
) -> AppResult<ureq::http::Response<ureq::Body>> {
    let config = crate::platform::http_config()
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(timeout))
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_recv_response(Some(Duration::from_secs(20)))
        .timeout_recv_body(Some(timeout))
        .user_agent("CopilotBYOKManager")
        .build();
    let agent = ureq::Agent::with_parts(
        config,
        IdleReadConnector::default(),
        DefaultResolver::default(),
    );
    let mut url = Url::parse(asset_url).map_err(|_| untrusted())?;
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

// Bound a stalled read without cancelling a slow but progressing download.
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
        timeout.after = timeout.after.min(time::Duration::from_secs(8));
        self.0.await_input(timeout)
    }
    fn is_open(&mut self) -> bool {
        self.0.is_open()
    }
    fn is_tls(&self) -> bool {
        self.0.is_tls()
    }
}
