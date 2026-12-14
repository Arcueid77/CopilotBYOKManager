//! Local update policy and last observation. Never persist offers, URLs or launch authority.
use super::{release_number, UpdateError, CURRENT};
use crate::{safe_io, write_lock::WriteLock};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const INTERVAL: u64 = 6 * 60 * 60;
const RETRY: u64 = 15 * 60;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Preferences {
    version: u8,
    pub auto_check: bool,
    pub auto_install: bool,
    pub last: Option<Observation>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Observation {
    pub at: u64,
    pub running: String,
    pub available_version: Option<String>,
    pub failed: bool,
    pub retry_at: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Preference {
    AutoCheck,
    AutoInstall,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct View {
    auto_check: bool,
    auto_install: bool,
    can_auto_install: bool,
    windows_setup: bool,
    next_check_at: u64,
    last: Option<Observation>,
}

pub(super) fn now() -> u64 {
    chrono::Utc::now().timestamp().max(0) as u64
}

pub(super) fn path() -> Result<PathBuf, UpdateError> {
    crate::platform::config_dir()
        .map(|root| root.join("CopilotBYOKManager/manager-update.json"))
        .ok_or(UpdateError::Unavailable)
}

fn installed() -> bool {
    #[cfg(all(windows, target_arch = "x86_64"))]
    return super::windows::running_installation();
    #[cfg(not(all(windows, target_arch = "x86_64")))]
    false
}

impl Preferences {
    pub(super) fn load(path: &Path) -> Result<Self, UpdateError> {
        let Some(bytes) =
            safe_io::read_optional(path, 4096).map_err(|_| UpdateError::Unavailable)?
        else {
            return Ok(Self {
                version: 1,
                auto_check: false,
                auto_install: false,
                last: None,
            });
        };
        let settings: Self =
            serde_json::from_slice(&bytes).map_err(|_| UpdateError::Unavailable)?;
        if settings.version != 1
            || settings.last.as_ref().is_some_and(|last| {
                release_number(&last.running).is_none()
                    || last.at > 253402300799
                    || last
                        .retry_at
                        .is_some_and(|at| !last.failed || at > last.at + 86400)
                    || last.available_version.as_deref().is_some_and(|version| {
                        last.failed || release_number(version) <= release_number(&last.running)
                    })
            })
        {
            return Err(UpdateError::Unavailable);
        }
        Ok(settings)
    }

    // Re-read under the shared lock so a finishing request cannot undo a later opt-out.
    pub(super) fn edit(path: &Path, change: impl FnOnce(&mut Self)) -> Result<Self, UpdateError> {
        let _lease = WriteLock::acquire(path).map_err(|_| UpdateError::Busy)?;
        let mut value = Self::load(path)?;
        change(&mut value);
        let bytes = serde_json::to_vec(&value).map_err(|_| UpdateError::Unavailable)?;
        safe_io::write_private(path, &bytes).map_err(|_| UpdateError::Unavailable)?;
        Ok(value)
    }

    fn next_check_at(&self, now: u64) -> u64 {
        let Some(last) = &self.last else { return 0 };
        if last.at > now {
            return 0; // Clock moved backwards.
        }
        if let Some(retry) = last.retry_at {
            return retry;
        }
        if last.running != CURRENT {
            return 0;
        }
        last.at + if last.failed { RETRY } else { INTERVAL }
    }

    pub(super) fn due(&self, now: u64) -> bool {
        self.auto_check && now >= self.next_check_at(now)
    }

    pub(super) fn retry_at(&self, now: u64) -> Option<u64> {
        self.last
            .as_ref()
            .filter(|last| last.at <= now)?
            .retry_at
            .filter(|at| *at > now)
    }

    fn view(self, can_install: bool) -> View {
        View {
            auto_check: self.auto_check,
            auto_install: self.auto_install && can_install,
            can_auto_install: can_install,
            windows_setup: cfg!(all(windows, target_arch = "x86_64")),
            next_check_at: self.next_check_at(now()),
            last: self
                .last
                .filter(|last| last.running == CURRENT && last.at <= now()),
        }
    }
}

#[tauri::command]
pub(crate) async fn get_manager_update_preferences() -> Result<View, UpdateError> {
    tauri::async_runtime::spawn_blocking(|| Ok(Preferences::load(&path()?)?.view(installed())))
        .await
        .map_err(|_| UpdateError::Unavailable)?
}

#[tauri::command]
pub(crate) async fn set_manager_update_preference(
    preference: Preference,
    enabled: bool,
) -> Result<View, UpdateError> {
    tauri::async_runtime::spawn_blocking(move || {
        let can_install = installed();
        if matches!(preference, Preference::AutoInstall) && enabled && !can_install {
            return Err(UpdateError::Unavailable);
        }
        let value = Preferences::edit(&path()?, |settings| match preference {
            Preference::AutoCheck => settings.auto_check = enabled,
            Preference::AutoInstall => settings.auto_install = enabled,
        })?;
        Ok(value.view(can_install))
    })
    .await
    .map_err(|_| UpdateError::Unavailable)?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opt_in_is_independent_and_six_hour_schedule_survives_restart_and_opt_out() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("manager-update.json");
        let fresh = Preferences::load(&path).unwrap();
        assert!(!fresh.auto_install && !fresh.due(100) && !path.exists());
        let opted = Preferences::edit(&path, |p| p.auto_check = true).unwrap();
        assert!(opted.due(100) && !opted.auto_install);
        let last = Observation {
            at: 100,
            running: CURRENT.into(),
            available_version: Some("99.1.0".into()),
            failed: false,
            retry_at: None,
        };
        Preferences::edit(&path, |p| p.last = Some(last.clone())).unwrap();
        let reopened = Preferences::load(&path).unwrap();
        assert!(!reopened.due(100 + INTERVAL - 1));
        assert!(reopened.due(100 + INTERVAL));
        assert!(reopened.due(99));
        Preferences::edit(&path, |p| {
            p.auto_check = false;
            p.auto_install = true;
        })
        .unwrap();
        let after = Preferences::edit(&path, |p| p.last = Some(last)).unwrap();
        assert!(!after.due(100 + INTERVAL));
        assert!(!after.clone().view(false).auto_install);
        assert!(after.view(true).auto_install);
        assert!(!root.path().join("state.json").exists());
    }

    #[test]
    fn retries_failed_checks_and_rate_limits_without_spinning() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("manager-update.json");
        let mut value = Preferences::edit(&path, |p| {
            p.auto_check = true;
            p.last = Some(Observation {
                at: 500,
                running: CURRENT.into(),
                available_version: None,
                failed: true,
                retry_at: None,
            });
        })
        .unwrap();
        assert!(!value.due(500 + RETRY - 1));
        assert!(value.due(500 + RETRY));
        value.last.as_mut().unwrap().retry_at = Some(620);
        assert_eq!(value.retry_at(619), Some(620));
        assert!(!value.due(619));
        assert!(value.due(620));
        assert_eq!(value.retry_at(620), None);
    }

    #[test]
    fn invalid_or_locked_preferences_never_enable_or_overwrite_anything() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("manager-update.json");
        let lock = WriteLock::acquire(&path).unwrap();
        assert_eq!(
            Preferences::edit(&path, |p| p.auto_install = true),
            Err(UpdateError::Busy)
        );
        drop(lock);
        for bytes in [
            br#"{"version":2,"autoCheck":true,"autoInstall":true}"#.to_vec(),
            br#"{"version":1,"autoCheck":true,"autoInstall":true,"command":"x"}"#.to_vec(),
            vec![0; 4097],
        ] {
            std::fs::write(&path, &bytes).unwrap();
            assert!(Preferences::edit(&path, |p| p.auto_check = true).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
        }
    }
}
