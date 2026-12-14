//! Manual and opt-in scheduled checks against the project's public releases.
use crate::adapters::version::release_number;
use crate::github_releases::{self, Asset, Release};
use preferences::{Observation, Preferences};
use serde::Serialize;
use tauri::AppHandle;

pub(crate) mod preferences;

const REPOSITORY: &str = "Arcueid77/CopilotBYOKManager";
const API: &str = "https://api.github.com/repos/Arcueid77/CopilotBYOKManager/releases?per_page=30";
const CURRENT: &str = env!("CARGO_PKG_VERSION");
const MAX_ASSET_BYTES: u64 = 1024 * 1024 * 1024;
const WINDOWS_SETUP: &str = "windows-x64-setup.exe";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum UpdateError {
    Unavailable,
    RateLimited,
    Busy,
    #[cfg(all(windows, target_arch = "x86_64"))]
    Changed,
    #[cfg(all(windows, target_arch = "x86_64"))]
    DownloadFailed,
    #[cfg(all(windows, target_arch = "x86_64"))]
    VerificationFailed,
    #[cfg(all(windows, target_arch = "x86_64"))]
    LaunchFailed,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateOffer {
    plan_id: String,
    install: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UpdateCheck {
    current_version: &'static str,
    available_version: Option<String>,
    offer: Option<UpdateOffer>,
}

#[cfg(all(windows, target_arch = "x86_64"))]
mod windows;
#[cfg(all(windows, target_arch = "x86_64"))]
pub(crate) use windows::{cleanup_setup, UpdatePlans};

static CHECK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[tauri::command]
pub(crate) async fn check_manager_update(
    app: AppHandle,
    automatic: Option<bool>,
) -> Result<Option<UpdateCheck>, UpdateError> {
    tauri::async_runtime::spawn_blocking(move || {
        let _check = CHECK.try_lock().map_err(|_| UpdateError::Busy)?;
        let automatic = automatic.unwrap_or(false);
        let path = preferences::path();
        let settings = path
            .as_deref()
            .ok()
            .and_then(|path| Preferences::load(path).ok());
        let now = preferences::now();
        #[cfg(all(windows, target_arch = "x86_64"))]
        let state = app.state::<UpdatePlans>();
        #[cfg(all(windows, target_arch = "x86_64"))]
        let mut pending = state.lock()?;
        #[cfg(not(all(windows, target_arch = "x86_64")))]
        let _ = app;

        if automatic {
            let Some(prefs) = settings.as_ref().filter(|prefs| prefs.auto_check) else {
                return Ok(None);
            };
            // A long edit can outlive the offer. With both switches still on,
            // replace that expired plan by checking the public release again.
            #[cfg(all(windows, target_arch = "x86_64"))]
            let renew = prefs.auto_install
                && pending
                    .as_ref()
                    .is_some_and(|plan| plan.expired_upgrade(std::time::Instant::now()));
            #[cfg(not(all(windows, target_arch = "x86_64")))]
            let renew = false;
            if !prefs.due(now) && !renew {
                return Ok(None);
            }
        }
        if settings.as_ref().and_then(|p| p.retry_at(now)).is_some() {
            return Err(UpdateError::RateLimited);
        }
        #[cfg(all(windows, target_arch = "x86_64"))]
        {
            *pending = None;
        }

        let current = release_number(CURRENT).ok_or(UpdateError::Unavailable)?;
        let suffix = if cfg!(all(windows, target_arch = "x86_64")) {
            Some(WINDOWS_SETUP)
        } else if cfg!(target_os = "macos") {
            Some("macos-universal.dmg")
        } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            Some("linux-x64.deb")
        } else {
            None
        };
        let mut retry_at = None;
        let releases = github_releases::read_with_retry::<Vec<Release>>(API, 2 * 1024 * 1024);
        let result = releases
            .as_ref()
            .map_err(|error| match error {
                github_releases::ReadError::RateLimited(at) => {
                    retry_at = Some(*at);
                    UpdateError::RateLimited
                }
                github_releases::ReadError::Unavailable => UpdateError::Unavailable,
            })
            .and_then(|releases| newer_release(releases, current, suffix));
        let available_version = result
            .as_ref()
            .ok()
            .and_then(|release| release.map(|release| release.tag_name[1..].to_owned()));
        let last = Observation {
            at: preferences::now(),
            running: CURRENT.into(),
            available_version: available_version.clone(),
            failed: result.is_err(),
            retry_at,
        };
        let saved = path.and_then(|path| Preferences::edit(&path, |p| p.last = Some(last)));
        // Manual checks remain usable when local preferences cannot be saved.
        if automatic && !saved?.auto_check {
            return Ok(None);
        }
        #[cfg(all(windows, target_arch = "x86_64"))]
        let offer = result?.and_then(|release| windows::offer(release, &mut pending, automatic));
        #[cfg(not(all(windows, target_arch = "x86_64")))]
        let offer = {
            result?;
            None
        };
        Ok(Some(UpdateCheck {
            current_version: CURRENT,
            available_version,
            offer,
        }))
    })
    .await
    .map_err(|_| UpdateError::Unavailable)?
}

#[tauri::command]
pub(crate) async fn apply_manager_update(
    app: AppHandle,
    plan_id: String,
) -> Result<(), UpdateError> {
    apply(app, plan_id, false).await
}

#[tauri::command]
pub(crate) async fn apply_automatic_manager_update(
    app: AppHandle,
    plan_id: String,
) -> Result<(), UpdateError> {
    apply(app, plan_id, true).await
}

async fn apply(app: AppHandle, plan_id: String, automatic: bool) -> Result<(), UpdateError> {
    #[cfg(all(windows, target_arch = "x86_64"))]
    return tauri::async_runtime::spawn_blocking(move || windows::apply(&app, &plan_id, automatic))
        .await
        .map_err(|_| UpdateError::Unavailable)?;
    #[cfg(not(all(windows, target_arch = "x86_64")))]
    {
        let _ = (app, plan_id, automatic);
        Err(UpdateError::Unavailable)
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
use tauri::Manager;

fn asset_url(tag: &str, name: &str) -> String {
    format!("https://github.com/{REPOSITORY}/releases/download/{tag}/{name}")
}

fn release_asset<'a>(release: &'a Release, suffix: &str) -> Option<&'a Asset> {
    let name = format!("CopilotBYOKManager-{}-{suffix}", release.tag_name);
    let mut candidates = release.assets.iter().filter(|asset| asset.name == name);
    let asset = candidates.next()?;
    (candidates.next().is_none()
        && asset.id > 0
        && asset.state == "uploaded"
        && (1..=MAX_ASSET_BYTES).contains(&asset.size)
        && asset.browser_download_url == asset_url(&release.tag_name, &name))
    .then_some(asset)
}

fn newer_release<'a>(
    releases: &'a [Release],
    current: [u32; 3],
    suffix: Option<&str>,
) -> Result<Option<&'a Release>, UpdateError> {
    let mut newest = None;
    for release in releases.iter().take(30).filter(|entry| !entry.draft) {
        let Some(parts) = release.tag_name.strip_prefix('v').and_then(release_number) else {
            continue;
        };
        if suffix.is_none_or(|suffix| release_asset(release, suffix).is_some())
            && newest.is_none_or(|(seen, _)| parts > seen)
        {
            newest = Some((parts, release));
        }
    }
    let (parts, release) = newest.ok_or(UpdateError::Unavailable)?;
    Ok((parts > current).then_some(release))
}

#[cfg(any(all(windows, target_arch = "x86_64"), test))]
#[derive(Clone, Debug, PartialEq, Eq)]
struct WindowsPackage {
    version: [u32; 3],
    asset_id: u64,
    size: u64,
    sha256: String,
    url: String,
}

#[cfg(any(all(windows, target_arch = "x86_64"), test))]
fn windows_package(release: &Release, current: [u32; 3]) -> Option<WindowsPackage> {
    let version = release_number(release.tag_name.strip_prefix('v')?)?;
    let asset = release_asset(release, WINDOWS_SETUP)?;
    let sha256 = asset.digest.as_deref()?.strip_prefix("sha256:")?;
    if release.draft
        || version <= current
        || asset.size > 128 * 1024 * 1024
        || sha256.len() != 64
        || !sha256
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        return None;
    }
    Some(WindowsPackage {
        version,
        asset_id: asset.id,
        size: asset.size,
        sha256: sha256.into(),
        url: asset.browser_download_url.clone(),
    })
}

#[cfg(test)]
mod tests;
