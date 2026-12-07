use super::*;
use crate::commands::ManagedState;
use crate::github_releases::asset::StagedInstaller;
use crate::installer::identity;
use crate::safe_file;
use std::io::ErrorKind;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tauri::Emitter;
use uuid::Uuid;
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WOW64_64KEY};
use winreg::RegKey;

const PRODUCT: &str = "CopilotBYOKManager";
const REGISTERED_INSTALL: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Uninstall\CopilotBYOKManager";
const PREVIOUS_INSTALL_PATH: &str = r"Software\AvaloNero\CopilotBYOKManager";
const INSTALLER_PREFIX: &str = "CopilotBYOKManager-";
const CLEANUP_ARG: &str = "--cleanup-manager-update=";
const PLAN_TTL: Duration = Duration::from_secs(15 * 60);

#[derive(Default)]
pub(crate) struct UpdatePlans(Mutex<Option<Plan>>);

impl UpdatePlans {
    pub(super) fn lock(&self) -> Result<MutexGuard<'_, Option<Plan>>, UpdateError> {
        self.0.try_lock().map_err(|_| UpdateError::Busy)
    }
}

pub(super) struct Plan {
    id: String,
    issued: Instant,
    package: WindowsPackage,
    target: InstallTarget,
}

#[derive(Debug, PartialEq, Eq)]
enum InstallTarget {
    New,
    Existing { path: PathBuf, version: [u32; 3] },
}

fn install_target(version: [u32; 3]) -> Option<InstallTarget> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let previous = hkcu.open_subkey_with_flags(PREVIOUS_INSTALL_PATH, KEY_READ | KEY_WOW64_64KEY);
    let registration = hkcu.open_subkey_with_flags(REGISTERED_INSTALL, KEY_READ | KEY_WOW64_64KEY);
    match (registration, previous) {
        (Err(uninstall), Err(vendor))
            if uninstall.kind() == ErrorKind::NotFound && vendor.kind() == ErrorKind::NotFound =>
        {
            let path = dirs::data_local_dir()?
                .join(PRODUCT)
                .join("copilot-byok-manager.exe");
            safe_file::ensure_regular_or_missing(&path).ok()?;
            if path.is_file() {
                let installed = identity::product(&path).ok()?;
                if installed.product != PRODUCT || release_number(&installed.version)? >= version {
                    return None;
                }
            }
            Some(InstallTarget::New)
        }
        (Ok(registration), Ok(previous)) => {
            let display_name: String = registration.get_value("DisplayName").ok()?;
            let binary: String = registration.get_value("MainBinaryName").ok()?;
            let installed: String = registration.get_value("DisplayVersion").ok()?;
            let install_path: String = previous.get_value("").ok()?;
            let location: String = registration.get_value("InstallLocation").ok()?;
            let installed = release_number(&installed)?;
            if display_name != PRODUCT
                || binary != "copilot-byok-manager.exe"
                || installed >= version
                || install_path.is_empty()
                || install_path.len() > 1024
                || location.trim_matches('"') != install_path
            {
                return None;
            }
            let path = PathBuf::from(install_path).join(binary);
            safe_file::ensure_regular_or_missing(&path).ok()?;
            let identity = identity::product(&path).ok()?;
            (identity.product == PRODUCT && release_number(&identity.version) == Some(installed))
                .then_some(InstallTarget::Existing {
                    path,
                    version: installed,
                })
        }
        _ => None,
    }
}

pub(super) fn offer(release: &Release, pending: &mut Option<Plan>) -> Option<UpdateOffer> {
    #[cfg(feature = "local-e2e")]
    if crate::test_support::active() {
        return None;
    }
    let package = windows_package(release, release_number(CURRENT)?)?;
    let target = install_target(package.version)?;
    let plan_id = Uuid::new_v4().to_string();
    let offer = UpdateOffer {
        plan_id: plan_id.clone(),
        install: target == InstallTarget::New,
    };
    *pending = Some(Plan {
        id: plan_id,
        issued: Instant::now(),
        package,
        target,
    });
    Some(offer)
}

fn take_plan(pending: &mut Option<Plan>, plan_id: &str, now: Instant) -> Result<Plan, UpdateError> {
    pending
        .take_if(|plan| plan.id == plan_id)
        .filter(|plan| now.saturating_duration_since(plan.issued) < PLAN_TTL)
        .ok_or(UpdateError::Changed)
}

#[derive(Serialize)]
#[serde(tag = "phase", rename_all = "camelCase")]
enum Progress {
    Downloading { bytes: u64, total: u64 },
    Verifying,
    Installing,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProgressEvent<'a> {
    plan_id: &'a str,
    #[serde(flatten)]
    progress: Progress,
}

pub(super) fn apply(app: &AppHandle, plan_id: &str) -> Result<(), UpdateError> {
    #[cfg(feature = "local-e2e")]
    if crate::test_support::active() {
        return Err(UpdateError::Unavailable);
    }
    let updates = app.state::<UpdatePlans>();
    let mut pending = updates.lock()?;
    let plan = take_plan(&mut pending, plan_id, Instant::now())?;
    let app_state = app.state::<ManagedState>();
    // An update exits the manager. Keep configuration writes and installers
    // out of that handoff, including the background App sync worker.
    let _writes = app_state.writes.try_lock().map_err(|_| UpdateError::Busy)?;
    revalidate(&plan)?;
    let cancel = AtomicBool::new(false);
    let publish = |progress| {
        let _ = app.emit(
            "copilot-byok-manager:manager-update-progress",
            &ProgressEvent { plan_id, progress },
        );
    };
    let staged = StagedInstaller::download(
        &plan.package.url,
        plan.package.size,
        Duration::from_secs(3 * 60),
        &cancel,
        |bytes| {
            publish(Progress::Downloading {
                bytes,
                total: plan.package.size,
            });
        },
    )
    .map_err(|_| UpdateError::DownloadFailed)?;
    publish(Progress::Verifying);
    let _verified = staged
        .verify(plan.package.size, &plan.package.sha256, &cancel)
        .map_err(|_| UpdateError::VerificationFailed)?;
    let identity = identity::product(staged.path()).map_err(|_| UpdateError::VerificationFailed)?;
    if identity.product != PRODUCT
        || release_number(&identity.version) != Some(plan.package.version)
    {
        return Err(UpdateError::VerificationFailed);
    }
    revalidate(&plan)?;
    publish(Progress::Installing);
    launch(&staged, &plan.target)?;
    staged.hand_off();
    app.exit(0);
    Ok(())
}

fn revalidate(plan: &Plan) -> Result<(), UpdateError> {
    let [major, minor, patch] = plan.package.version;
    let url =
        format!("https://api.github.com/repos/{REPOSITORY}/releases/tags/v{major}.{minor}.{patch}");
    let release =
        github_releases::read::<Release>(&url, 256 * 1024).map_err(|_| UpdateError::Unavailable)?;
    let current = release_number(CURRENT).ok_or(UpdateError::Unavailable)?;
    if windows_package(&release, current).as_ref() != Some(&plan.package)
        || install_target(plan.package.version).as_ref() != Some(&plan.target)
    {
        return Err(UpdateError::Changed);
    }
    Ok(())
}

fn launch(installer: &StagedInstaller, target: &InstallTarget) -> Result<(), UpdateError> {
    let cleanup = installer
        .path()
        .file_stem()
        .and_then(|stem| stem.to_str())
        .and_then(|stem| stem.strip_prefix(INSTALLER_PREFIX))
        .and_then(|id| Uuid::parse_str(id).ok())
        .ok_or(UpdateError::LaunchFailed)?;
    let mut command = Command::new(installer.path());
    command.args(["/S", "/R"]);
    if matches!(target, InstallTarget::Existing { .. }) {
        command.arg("/UPDATE");
    }
    command.args(["/ARGS", &format!("{CLEANUP_ARG}{cleanup}")]);
    command
        .current_dir(installer.path().parent().ok_or(UpdateError::LaunchFailed)?)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|_| UpdateError::LaunchFailed)?;
    Ok(())
}

pub(crate) fn cleanup_setup() {
    #[cfg(feature = "local-e2e")]
    if crate::test_support::active() {
        return;
    }
    let Some(id) = std::env::args_os().skip(1).take(8).find_map(|arg| {
        let id = arg.to_str()?.strip_prefix(CLEANUP_ARG)?;
        (id.len() == 36).then(|| Uuid::parse_str(id).ok()).flatten()
    }) else {
        return;
    };
    let path = std::env::temp_dir().join(format!("{INSTALLER_PREFIX}{id}.exe"));
    tauri::async_runtime::spawn_blocking(move || {
        for _ in 0..12 {
            if safe_file::ensure_regular_or_missing(&path).is_err() {
                break;
            }
            match std::fs::remove_file(&path) {
                Ok(()) => break,
                Err(error) if error.kind() == ErrorKind::NotFound => break,
                Err(_) => std::thread::sleep(Duration::from_millis(250)),
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plan_retains_its_asset_and_expires_after_one_attempt() {
        let issued = Instant::now();
        let mut pending = Some(Plan {
            id: "fixture-plan".into(),
            issued,
            package: WindowsPackage {
                version: [0, 5, 0],
                asset_id: 17,
                size: 4096,
                sha256: "a".repeat(64),
                url: asset_url("v0.5.0", "CopilotBYOKManager-v0.5.0-windows-x64-setup.exe"),
            },
            target: InstallTarget::New,
        });
        assert!(matches!(
            take_plan(&mut pending, "wrong", issued),
            Err(UpdateError::Changed)
        ));
        let consumed = take_plan(&mut pending, "fixture-plan", issued).unwrap();
        assert_eq!(consumed.package.asset_id, 17);
        assert!(matches!(
            take_plan(&mut pending, "fixture-plan", issued),
            Err(UpdateError::Changed)
        ));
        pending = Some(consumed);
        assert!(matches!(
            take_plan(&mut pending, "fixture-plan", issued + PLAN_TTL),
            Err(UpdateError::Changed)
        ));
        assert!(pending.is_none());
    }
}
