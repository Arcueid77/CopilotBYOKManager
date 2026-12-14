//! Public Copilot CLI routing only. These variables do not authorize reading
//! credentials or other files beside a selected provider registry.
use crate::error::{AppError, AppResult};
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

#[cfg(not(test))]
pub(super) const VARIABLES: [&str; 2] = ["COPILOT_HOME", "COPILOT_PROVIDERS_CONFIG"];
pub(crate) const DEFAULT_ID: &str = "copilot-cli:user-environment";
pub(crate) const MAX_REGISTERED: usize = 16;

pub(super) fn default_path() -> AppResult<PathBuf> {
    if let Some(path) = super::provider_registry::test_path() {
        return Ok(path);
    }
    crate::platform::home_dir()
        .map(|home| home.join(".copilot").join("providers.json"))
        .ok_or_else(unavailable)
}

fn unavailable() -> AppError {
    AppError::Config("Cannot resolve a safe Copilot CLI provider registry".into())
}

#[derive(serde::Serialize)]
pub(super) struct Overrides {
    process: [Option<OsString>; 2],
    persisted: [Option<OsString>; 2],
}

pub(super) fn overrides() -> AppResult<Overrides> {
    #[cfg(test)]
    return Ok(Overrides {
        process: Default::default(),
        persisted: Default::default(),
    });
    #[cfg(not(test))]
    {
        #[cfg(feature = "local-e2e")]
        if crate::test_support::active() {
            return Ok(Overrides {
                process: Default::default(),
                persisted: Default::default(),
            });
        }
        Ok(Overrides {
            process: VARIABLES.map(std::env::var_os),
            #[cfg(windows)]
            persisted: super::env_snapshot::routing_values()?,
            #[cfg(not(windows))]
            persisted: Default::default(),
        })
    }
}

impl Overrides {
    fn value(&self, index: usize) -> Option<&std::ffi::OsStr> {
        self.process[index]
            .as_deref()
            .or(self.persisted[index].as_deref())
            .filter(|value| !value.is_empty())
    }

    pub(super) fn has_home(&self) -> bool {
        self.value(0).is_some()
    }

    fn resolve(&self, default: &Path) -> AppResult<PathBuf> {
        let path = match (self.value(1), self.value(0)) {
            (Some(file), _) => PathBuf::from(file),
            (None, Some(home)) => PathBuf::from(home).join("providers.json"),
            (None, None) => default.to_owned(),
        };
        lexical(&path)?;
        Ok(path)
    }
}

pub(super) fn effective() -> AppResult<PathBuf> {
    overrides()?.resolve(&default_path()?)
}

/// State loading validates syntax independently of mount or disk availability.
pub(crate) fn lexical(path: &Path) -> AppResult<()> {
    let text = path.to_str().ok_or_else(unavailable)?;
    if !path.is_absolute()
        || text.len() > 2048
        || text.chars().any(char::is_control)
        || path
            .components()
            .any(|part| matches!(part, Component::ParentDir))
    {
        return Err(unavailable());
    }
    #[cfg(windows)]
    if !matches!(path.components().next(), Some(Component::Prefix(prefix))
        if matches!(prefix.kind(), std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)))
    {
        return Err(unavailable());
    }
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(unavailable)?
        .to_ascii_lowercase();
    if !name.ends_with(".json")
        || name.contains(':')
        || name.ends_with(['.', ' '])
        || matches!(
            name.as_str(),
            "config.json"
                | "settings.json"
                | "state.json"
                | "auth.json"
                | "hosts.json"
                | "credentials.json"
                | "token.json"
                | "tokens.json"
                | "mcp.json"
                | "chatlanguagemodels.json"
                | "byok.json"
        )
    {
        return Err(unavailable());
    }
    Ok(())
}

pub(crate) fn checked(path: &Path) -> AppResult<PathBuf> {
    lexical(path)?;
    crate::safe_io::resource_path(path)
}

pub(super) fn id(path: &Path) -> AppResult<String> {
    if checked(&default_path()?).is_ok_and(|default| default == path) {
        return Ok(DEFAULT_ID.into());
    }
    let digest = crate::fingerprint::json("cli-registry-instance-v1", &path)?;
    Ok(format!("copilot-cli:registry:{}", &digest[..24]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_provider_file_precedes_home_and_default() {
        let root = tempfile::tempdir().unwrap();
        let default = root.path().join(".copilot/providers.json");
        let mut overrides = Overrides {
            process: Default::default(),
            persisted: Default::default(),
        };
        assert_eq!(overrides.resolve(&default).unwrap(), default);
        overrides.persisted[0] = Some(root.path().join("work").into_os_string());
        assert_eq!(
            overrides.resolve(&default).unwrap(),
            root.path().join("work/providers.json")
        );
        overrides.process[1] = Some(root.path().join("custom.json").into_os_string());
        assert_eq!(
            overrides.resolve(&default).unwrap(),
            root.path().join("custom.json")
        );
        overrides.process[1] = Some("relative.json".into());
        assert!(overrides.resolve(&default).is_err());
        overrides.process[1] = Some(root.path().join("config.json").into_os_string());
        assert!(overrides.resolve(&default).is_err());
    }

    #[test]
    fn registered_roots_refuse_a_linked_ancestor() {
        let root = tempfile::tempdir().unwrap();
        let real = root.path().join("regular");
        let alias = root.path().join("alias");
        std::fs::create_dir(&real).unwrap();
        #[cfg(unix)]
        let created = std::os::unix::fs::symlink(&real, &alias);
        #[cfg(windows)]
        let created = std::os::windows::fs::symlink_dir(&real, &alias);
        if created.is_err() && std::env::var_os("COPILOT_BYOK_MANAGER_TEST_REQUIRE_LINKS").is_none()
        {
            return;
        }
        created.unwrap();
        assert!(checked(&alias.join("providers.json")).is_err());
        assert!(checked(&real.join("providers.json")).is_ok());
    }
}
