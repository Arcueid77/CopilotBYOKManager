//! The Windows host never performs writes through WSL's 9P UNC share.
use crate::domain::ClientTarget;
#[cfg(any(windows, test))]
use crate::domain::{ClientKind, ClientStatus};
use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WslFile {
    pub distribution: String,
    pub path: String,
    pub uid: u32,
    surface: Surface,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Surface {
    Cli,
    JetBrains,
    MountedCli,
}

impl WslFile {
    pub fn key(&self) -> String {
        format!("wsl:{}:{}:{}", self.distribution, self.uid, self.path)
    }

    pub fn read(&self) -> AppResult<Option<Vec<u8>>> {
        #[cfg(windows)]
        {
            use base64::Engine;
            let value = self.request("read", None, None)?;
            match &value["bytes"] {
                serde_json::Value::Null if value.get("bytes").is_some() => Ok(None),
                serde_json::Value::String(value) => {
                    let bytes = base64::engine::general_purpose::STANDARD
                        .decode(value)
                        .map_err(|_| unavailable())?;
                    if bytes.len() > 4 * 1024 * 1024 {
                        return Err(unavailable());
                    }
                    Ok(Some(bytes))
                }
                _ => Err(unavailable()),
            }
        }
        #[cfg(not(windows))]
        Err(unavailable())
    }

    pub fn write(&self, expected: Option<&[u8]>, after: Option<&[u8]>) -> AppResult<()> {
        #[cfg(windows)]
        {
            let reply = self.request("write", expected, after)?;
            if reply["changed"] == true {
                return Err(AppError::PlanChanged);
            }
            if reply["ok"] != true {
                return Err(unavailable());
            }
            Ok(())
        }
        #[cfg(not(windows))]
        {
            let _ = (expected, after);
            Err(unavailable())
        }
    }

    #[cfg(windows)]
    fn request(
        &self,
        op: &str,
        expected: Option<&[u8]>,
        after: Option<&[u8]>,
    ) -> AppResult<serde_json::Value> {
        use base64::Engine;
        if !valid_distribution(&self.distribution)
            || !valid_linux_path(&self.path)
            || self.uid == 0
            || expected.is_some_and(|value| value.len() > 4 * 1024 * 1024)
            || after.is_some_and(|value| value.len() > 4 * 1024 * 1024)
        {
            return Err(unavailable());
        }
        let encode = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
        let input = serde_json::json!({
            "op": op, "path": self.path, "uid": self.uid, "surface": self.surface,
            "before": expected.map(encode), "after": after.map(encode)
        });
        windows::request(&self.distribution, &input)
    }
}

fn unavailable() -> AppError {
    AppError::Config("The isolated WSL provider registry is unavailable".into())
}

#[cfg(any(windows, test))]
pub(crate) fn valid_distribution(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 80
        && !name.starts_with('-')
        && name.trim() == name
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".-_ ".contains(&byte))
}

#[cfg(any(windows, test))]
pub(crate) fn valid_linux_path(path: &str) -> bool {
    path.starts_with('/')
        && path.len() <= 2048
        && !path.chars().any(char::is_control)
        && path[1..]
            .split('/')
            .all(|part| !part.is_empty() && !matches!(part, "." | ".."))
}

pub(crate) fn mounted_registry(distribution: &str, path: &str) -> AppResult<WslFile> {
    #[cfg(windows)]
    return windows::mounted_registry(distribution, path);
    #[cfg(not(windows))]
    {
        let _ = (distribution, path);
        Err(unavailable())
    }
}

#[cfg(windows)]
mod windows;

pub fn discover() -> Vec<ClientTarget> {
    #[cfg(windows)]
    return windows::discover();
    #[cfg(not(windows))]
    Vec::new()
}

#[cfg(any(windows, test))]
fn names_v2(text: &str) -> Vec<String> {
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let line = line.trim_start_matches([' ', '\t', '*']).trim_end();
            let name = line.split_once("  ")?.0.trim_end();
            (valid_distribution(name) && line.split_whitespace().last() == Some("2"))
                .then(|| name.to_owned())
        })
        .take(8)
        .collect()
}

#[cfg(any(windows, test))]
fn target(
    distribution: &str,
    kind: ClientKind,
    label: Option<&str>,
    version: Option<String>,
    file: Option<WslFile>,
    detected: bool,
) -> ClientTarget {
    let binding = (distribution, kind, label, file.as_ref().map(WslFile::key));
    let digest = crate::fingerprint::json("wsl-provider-target-v1", &binding).unwrap_or_default();
    let writable = file.is_some() && version.is_some();
    ClientTarget {
        id: format!("wsl2:{}", &digest[..digest.len().min(24)]),
        kind,
        name: label.unwrap_or(kind.as_str()).into(),
        detail: distribution.into(),
        path: None,
        registry_path: file.as_ref().map(|file| file.path.clone()),
        version,
        detected,
        supports_write: writable,
        status: if writable {
            ClientStatus::Available
        } else {
            ClientStatus::ReadOnly
        },
        diagnostic: None,
        environment: Some(crate::domain::ClientEnvironment::Wsl2 {
            distribution: distribution.into(),
            file,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enumeration_and_resource_identity_keep_distros_separate() {
        assert_eq!(names_v2("  NAME       STATE      VERSION\r\n* Ubuntu-24.04  Running  2\r\n  Debian  Stopped  1\r\n  Dev WSL  Running  2\n  --root  Running  2"), ["Ubuntu-24.04", "Dev WSL"]);
        assert!(!valid_linux_path("/home/../etc/config.json"));
        assert!(!valid_linux_path("/home//fixture"));
        let mut file = WslFile {
            distribution: "Ubuntu".into(),
            path: "/home/user/.copilot/providers.json".into(),
            uid: 1000,
            surface: Surface::Cli,
        };
        let first = file.key();
        file.distribution = "Debian".into();
        assert_ne!(first, file.key());
        assert_ne!(
            target("Ubuntu", ClientKind::CopilotCli, None, None, None, true).id,
            target("Debian", ClientKind::CopilotCli, None, None, None, true).id
        );
    }
}
