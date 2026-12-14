use crate::domain::{ClientKind, ClientStatus, ClientTarget, Connection, DeploymentOperation};
use crate::error::{AppError, AppResult};
#[cfg(windows)]
use std::env;
use std::path::PathBuf;
use uuid::Uuid;

pub(crate) mod sqlite;

/// Inspect a public executable without opening the user's configuration.
pub fn verified_sync_build(binary: &std::path::Path) -> AppResult<String> {
    sqlite::build::verify(binary).map(|(version, _)| version)
}

pub fn discover_target() -> ClientTarget {
    let path = installation_path();
    let detected = path.is_some();
    ClientTarget {
        environment: None,
        registry_path: None,
        version: path.as_deref().and_then(observed_version),
        id: "github-copilot-app:local".to_string(),
        kind: ClientKind::GithubCopilotApp,
        name: "GitHub Copilot app".to_string(),
        detail: if detected {
            "Manual setup; experimental synchronization requires explicit enablement".to_string()
        } else {
            "No supported installation path was detected".to_string()
        },
        path: path.map(|path| path.to_string_lossy().to_string()),
        detected,
        supports_write: false,
        status: if detected {
            ClientStatus::ReadOnly
        } else {
            ClientStatus::NotInstalled
        },
        diagnostic: None,
    }
}

fn observed_version(path: &std::path::Path) -> Option<String> {
    #[cfg(windows)]
    {
        crate::installer::app_version(path).ok()
    }
    #[cfg(target_os = "macos")]
    {
        use std::{ffi::OsStr, path::Path, time::Duration};
        let plist = path.join("Contents/Info.plist");
        crate::safe_file::ensure_regular_or_missing(&plist).ok()?;
        if plist.metadata().ok()?.len() > 128 * 1024 {
            return None;
        }
        let output = crate::native_process::run_capture_bounded(
            Path::new("/usr/bin/plutil"),
            &[
                OsStr::new("-extract"),
                OsStr::new("CFBundleShortVersionString"),
                OsStr::new("raw"),
                OsStr::new("-o"),
                OsStr::new("-"),
                plist.as_os_str(),
            ],
            Duration::from_secs(2),
            1024,
        )
        .ok()?;
        let version = output.stdout.trim();
        (output.status.success()
            && !output.stdout_truncated
            && super::version::release_number(version).is_some())
        .then(|| version.to_owned())
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = path;
        None
    }
}

pub(crate) fn installation_path() -> Option<PathBuf> {
    #[cfg(feature = "local-e2e")]
    if crate::test_support::active() {
        return crate::test_support::executable("github-copilot.exe");
    }

    find_installed_candidate(installation_candidates())
}

fn find_installed_candidate(candidates: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    candidates.into_iter().find(|candidate| candidate.is_file())
}

pub fn preview(connection: &Connection, target: &ClientTarget) -> DeploymentOperation {
    if target.supports_write {
        return DeploymentOperation {
            id: Uuid::new_v4().to_string(),target_id:target.id.clone(),target_kind:ClientKind::GithubCopilotApp,
            title:format!("Synchronize {} to GitHub Copilot App",connection.name),
            description:"Update this installation's provider and enabled models in the reviewed App database".into(),
            changes:vec![format!("Provider: {}",connection.name),format!("Endpoint: {}",connection.base_url),format!("{} enabled model(s)",connection.models.iter().filter(|m|m.enabled).count()),"Restart App and choose a published model".into()],
            supported:target.detected,blocker:None,diff:None,overwrite_required:false,requires_restart:true,
        };
    }
    DeploymentOperation {
        id: Uuid::new_v4().to_string(),
        target_id: target.id.clone(),
        target_kind: ClientKind::GithubCopilotApp,
        title: format!("Configure {} in GitHub Copilot app", connection.name),
        description: "Add this provider in the App's Model providers settings, or review experimental synchronization for a supported App version".to_string(),
        changes: vec![
            format!("Provider name: {}", connection.name),
            format!("Endpoint: {}", connection.base_url),
            format!(
                "Preferred model (choose it in the app): {}",
                connection
                    .default_model()
                    .map(|model| model.model_id.as_str())
                    .unwrap_or("<none>")
            ),
            "Enter the provider key in App when using manual setup"
                .to_string(),
        ],
        supported: false,
        blocker: None,
        diff: None,
        overwrite_required: false,
        requires_restart: false,
    }
}

pub fn preview_revocation(connection: &Connection, target: &ClientTarget) -> DeploymentOperation {
    DeploymentOperation {id:Uuid::new_v4().to_string(),target_id:target.id.clone(),target_kind:ClientKind::GithubCopilotApp,
        title:format!("Remove {} from GitHub Copilot App",connection.name),
        description:"Remove only durably owned provider/model rows after checking their current fingerprints".into(),
        changes:vec!["Stop automatic synchronization for this provider".into(),"Keep other providers, defaults, accounts and sessions unchanged".into()],
        supported:target.detected,blocker:None,diff:None,overwrite_required:false,requires_restart:true}
}

pub fn apply(
    _connection: &Connection,
    _secret: Option<&str>,
    _target: &ClientTarget,
) -> AppResult<String> {
    Err(AppError::Unsupported(
        "Manual mode is read-only; use Model providers or review experimental synchronization"
            .to_string(),
    ))
}

fn installation_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();

    #[cfg(windows)]
    {
        let local_app_data = env::var_os("LOCALAPPDATA").map(PathBuf::from);
        let program_files = ["PROGRAMFILES", "PROGRAMFILES(X86)"]
            .into_iter()
            .filter_map(env::var_os)
            .map(PathBuf::from);
        candidates.extend(windows_installation_candidates(
            local_app_data,
            program_files,
        ));
    }

    #[cfg(target_os = "macos")]
    {
        candidates.push(PathBuf::from("/Applications/GitHub Copilot.app"));
        if let Some(home) = crate::platform::home_dir() {
            candidates.push(home.join("Applications").join("GitHub Copilot.app"));
        }
    }

    #[cfg(target_os = "linux")]
    {
        candidates.push(PathBuf::from("/opt/GitHub Copilot/github-copilot"));
        candidates.push(PathBuf::from("/usr/bin/github-copilot"));
        if let Some(home) = crate::platform::home_dir() {
            candidates.push(home.join(".local").join("bin").join("github-copilot"));
            candidates.push(home.join("Applications").join("GitHub-Copilot.AppImage"));
        }
    }

    candidates
}

#[cfg(windows)]
fn windows_installation_candidates(
    local_app_data: Option<PathBuf>,
    program_files: impl IntoIterator<Item = PathBuf>,
) -> Vec<PathBuf> {
    const EXECUTABLE_NAMES: [&str; 2] = ["github.exe", "GitHub Copilot.exe"];

    let mut candidates = Vec::new();
    if let Some(local) = local_app_data {
        for directory in [
            local.join("Programs").join("GitHub Copilot"),
            local.join("GitHubCopilot"),
        ] {
            for executable_name in EXECUTABLE_NAMES {
                candidates.push(directory.join(executable_name));
            }
        }
    }
    for root in program_files {
        let directory = root.join("GitHub Copilot");
        for executable_name in EXECUTABLE_NAMES {
            candidates.push(directory.join(executable_name));
        }
    }
    candidates
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{ApiProtocol, ModelCapabilities, ModelSpec, ProviderKind};
    use chrono::Utc;
    use std::collections::BTreeMap;
    #[cfg(windows)]
    use std::fs;

    fn connection() -> Connection {
        Connection {
            id: "one".to_string(),
            name: "One".to_string(),
            enabled: true,
            base_url: "https://example.invalid/v1".to_string(),
            provider_kind: ProviderKind::Openai,
            protocol: ApiProtocol::ChatCompletions,
            headers: BTreeMap::new(),
            models: vec![ModelSpec {
                id: "model".to_string(),
                model_id: "gpt-example".to_string(),
                name: "GPT Example".to_string(),
                enabled: true,
                capabilities: ModelCapabilities::default(),
            }],
            secret_ref: "connection:one".to_string(),
            has_secret: true,
            secret_revision: 0,
            header_revision: 0,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }
    }

    #[test]
    fn discovered_target_is_never_writable() {
        let target = discover_target();
        assert_eq!(target.id, "github-copilot-app:local");
        assert_eq!(target.kind, ClientKind::GithubCopilotApp);
        assert!(!target.supports_write);
        match target.status {
            ClientStatus::ReadOnly | ClientStatus::NotInstalled => {}
            other => panic!("unexpected GitHub Copilot app status: {other:?}"),
        }
    }

    #[test]
    fn preview_is_a_manual_runbook_with_connection_details() {
        let target = discover_target();
        let operation = preview(&connection(), &target);

        assert!(!operation.supported);
        assert_eq!(operation.target_kind, ClientKind::GithubCopilotApp);
        let runbook = operation.changes.join("\n");
        assert!(runbook.contains("https://example.invalid/v1"));
        assert!(runbook.contains("gpt-example"));
        assert!(runbook.contains("One"));
    }

    #[test]
    fn apply_is_intentionally_unsupported() {
        let target = discover_target();
        let error = apply(&connection(), Some("secret"), &target)
            .expect_err("GitHub Copilot app writes are out of scope");
        assert!(matches!(error, AppError::Unsupported(_)));
        assert!(error.to_string().contains("read-only"));
    }

    #[cfg(windows)]
    #[test]
    fn current_winget_entrypoint_is_detected_from_a_supported_root() {
        let temp = tempfile::tempdir().expect("temp directory");
        let local_app_data = temp.path().join("LocalAppData");
        let current_entrypoint = local_app_data
            .join("Programs")
            .join("GitHub Copilot")
            .join("github.exe");
        fs::create_dir_all(current_entrypoint.parent().expect("app directory"))
            .expect("create app directory");
        fs::write(&current_entrypoint, b"fixture").expect("create executable fixture");

        let candidates =
            windows_installation_candidates(Some(local_app_data), std::iter::empty::<PathBuf>());

        assert_eq!(
            find_installed_candidate(candidates),
            Some(current_entrypoint)
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_candidates_keep_legacy_entrypoint_compatibility() {
        let local_app_data = PathBuf::from(r"C:\Users\example\AppData\Local");
        let program_files = PathBuf::from(r"C:\Program Files");

        let candidates =
            windows_installation_candidates(Some(local_app_data.clone()), [program_files.clone()]);

        assert_eq!(
            candidates.first(),
            Some(
                &local_app_data
                    .join("Programs")
                    .join("GitHub Copilot")
                    .join("github.exe")
            )
        );
        assert!(candidates.contains(
            &local_app_data
                .join("Programs")
                .join("GitHub Copilot")
                .join("GitHub Copilot.exe")
        ));
        assert!(candidates.contains(
            &program_files
                .join("GitHub Copilot")
                .join("GitHub Copilot.exe")
        ));
    }
}
