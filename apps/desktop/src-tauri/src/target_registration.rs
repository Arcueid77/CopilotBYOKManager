//! A renderer can request a native picker, but cannot provide a file path.
use crate::commands::ManagedState;
use crate::domain::{ClientEnvironment, ClientKind, ClientStatus, ClientTarget};
use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Environment {
    pub(crate) source: Source,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum Source {
    DevContainer {
        registry: PathBuf,
    },
    WslMount {
        distribution: String,
        registry: String,
    },
    RemoteSsh {
        alias: String,
    },
}

impl Environment {
    pub(crate) fn validate(&self) -> AppResult<()> {
        match &self.source {
            Source::DevContainer { registry } => {
                crate::adapters::copilot_cli::routing::lexical(registry)
            }
            Source::WslMount {
                distribution,
                registry,
            } => {
                #[cfg(any(windows, test))]
                if crate::adapters::wsl::valid_distribution(distribution)
                    && crate::adapters::wsl::valid_linux_path(registry)
                    && registry.ends_with("/providers.json")
                {
                    return Ok(());
                }
                // Preserve Windows records when a state backup is viewed on Linux;
                // availability is checked by the platform adapter.
                #[cfg(not(any(windows, test)))]
                if valid_alias(distribution)
                    && registry.starts_with('/')
                    && registry.len() <= 2048
                    && registry.ends_with("/providers.json")
                    && !registry.chars().any(char::is_control)
                {
                    return Ok(());
                }
                Err(AppError::InvalidInput("Invalid WSL mount".into()))
            }
            Source::RemoteSsh { alias } if valid_alias(alias) => Ok(()),
            Source::RemoteSsh { .. } => {
                Err(AppError::InvalidInput("Invalid SSH host alias".into()))
            }
        }
    }

    pub(crate) fn target(&self) -> AppResult<ClientTarget> {
        self.validate()?;
        let (name, registry_path, environment, writable) = match &self.source {
            Source::DevContainer { registry } => {
                let writable = crate::adapters::copilot_cli::routing::checked(registry).is_ok();
                (
                    "Dev Container".to_owned(),
                    Some(registry.to_string_lossy().into_owned()),
                    ClientEnvironment::DevContainer { file: None },
                    writable,
                )
            }
            Source::WslMount {
                distribution,
                registry,
            } => {
                let file = crate::adapters::wsl::mounted_registry(distribution, registry).ok();
                let writable = file.is_some();
                (
                    distribution.clone(),
                    Some(registry.clone()),
                    ClientEnvironment::DevContainer { file },
                    writable,
                )
            }
            Source::RemoteSsh { alias } => {
                (alias.clone(), None, ClientEnvironment::RemoteSsh, false)
            }
        };
        let digest = crate::fingerprint::json("registered-runtime-environment-v1", self)?;
        Ok(ClientTarget {
            id: format!("remote:{}", &digest[..24]),
            kind: ClientKind::CopilotCli,
            name,
            detail: String::new(),
            version: None,
            registry_path,
            environment: Some(environment),
            path: None,
            diagnostic: None,
            detected: true,
            supports_write: writable,
            status: if writable {
                ClientStatus::Available
            } else {
                ClientStatus::ReadOnly
            },
        })
    }
}

fn valid_alias(alias: &str) -> bool {
    alias.len() <= 80
        && alias
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && alias
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
}

fn selected_mount(directory: &Path) -> AppResult<Environment> {
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        let mut parts = directory.components();
        if let Some(Component::Prefix(prefix)) = parts.next() {
            if let Prefix::UNC(host, distribution) | Prefix::VerbatimUNC(host, distribution) =
                prefix.kind()
            {
                if host != "wsl.localhost" && host != "wsl$" {
                    return Err(AppError::InvalidInput(
                        "Only local and WSL2 mounts can be registered".into(),
                    ));
                }
                let distribution = distribution.to_str().ok_or(AppError::PlanChanged)?;
                let mut names = Vec::new();
                for component in parts {
                    match component {
                        Component::RootDir => {}
                        Component::Normal(name) => {
                            names.push(name.to_str().ok_or(AppError::PlanChanged)?)
                        }
                        _ => return Err(AppError::PlanChanged),
                    }
                }
                let registry = format!("/{}/providers.json", names.join("/"));
                let environment = Environment {
                    source: Source::WslMount {
                        distribution: distribution.into(),
                        registry,
                    },
                };
                environment.validate()?;
                return Ok(environment);
            }
        }
    }
    let registry =
        crate::adapters::copilot_cli::routing::checked(&directory.join("providers.json"))?;
    Ok(Environment {
        source: Source::DevContainer { registry },
    })
}

fn save_environment(state: &ManagedState, entry: Environment) -> AppResult<bool> {
    let _write = state.writes.try_lock().map_err(|_| AppError::Busy)?;
    let mut store = state.store()?;
    let _lease = crate::write_lock::WriteLock::acquire(store.path())?;
    crate::deployment::ensure_no_pending_journal(store.path())?;
    store.register_environment(entry)
}

fn public_error(error: AppError) -> String {
    crate::redact::redact_text(&error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_registration_is_a_manual_target_not_a_command() {
        let entry = Environment {
            source: Source::RemoteSsh {
                alias: "work-box.example".into(),
            },
        };
        let target = entry.target().unwrap();
        assert!(!target.supports_write);
        assert!(target.path.is_none() && target.registry_path.is_none());
        assert_eq!(target.id, entry.target().unwrap().id);
        for alias in ["-oProxyCommand", "name; id", "login@host", "one\ntwo"] {
            assert!(!valid_alias(alias));
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_dev_container_unc_picker_result_is_translated_only_for_wsl() {
        let entry = selected_mount(Path::new(
            r"\\wsl.localhost\Ubuntu\home\dev\containers\copilot",
        ))
        .unwrap();
        assert_eq!(
            entry.source,
            Source::WslMount {
                distribution: "Ubuntu".into(),
                registry: "/home/dev/containers/copilot/providers.json".into()
            }
        );
        assert!(selected_mount(Path::new(r"\\server\share\config")).is_err());
        assert!(selected_mount(Path::new(r"\\wsl.localhost\Ubuntu\home\..\config")).is_err());
    }
}

#[tauri::command]
pub(crate) async fn register_dev_container(
    state: tauri::State<'_, ManagedState>,
) -> Result<bool, String> {
    #[cfg(feature = "local-e2e")]
    if crate::test_support::active() {
        return Err("Native directory selection is disabled during isolated validation".into());
    }
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let Some(directory) = rfd::FileDialog::new().pick_folder() else {
            return Ok(false);
        };
        save_environment(&state, selected_mount(&directory).map_err(public_error)?)
            .map_err(public_error)
    })
    .await
    .map_err(|_| "Could not open the native directory picker".to_string())?
}

#[tauri::command]
pub(crate) async fn register_remote_ssh(
    state: tauri::State<'_, ManagedState>,
    alias: String,
) -> Result<bool, String> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        save_environment(
            &state,
            Environment {
                source: Source::RemoteSsh { alias },
            },
        )
        .map_err(public_error)
    })
    .await
    .map_err(|_| "Could not register the remote target".to_string())?
}

#[tauri::command]
pub(crate) async fn register_cli_directory(
    state: tauri::State<'_, ManagedState>,
) -> Result<bool, String> {
    #[cfg(feature = "local-e2e")]
    if crate::test_support::active() {
        return Err("Native directory selection is disabled during isolated validation".into());
    }
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let Some(directory) = rfd::FileDialog::new().pick_folder() else {
            return Ok(false);
        };
        let result = (|| {
            let _write = state.writes.try_lock().map_err(|_| AppError::Busy)?;
            let mut store = state.store()?;
            let _lease = crate::write_lock::WriteLock::acquire(store.path())?;
            crate::deployment::ensure_no_pending_journal(store.path())?;
            store.register_cli_directory(&directory)
        })();
        result.map_err(|error| crate::redact::redact_text(&error.to_string()))
    })
    .await
    .map_err(|_| "Could not open the native directory picker".to_string())?
}
