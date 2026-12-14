use super::*;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::PathBuf;

fn executable() -> AppResult<PathBuf> {
    use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY};
    let os = winreg::RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
            KEY_READ | KEY_WOW64_64KEY,
        )
        .map_err(|_| unavailable())?;
    let root: String = os.get_value("SystemRoot").map_err(|_| unavailable())?;
    crate::native_process::resolve_regular_file(PathBuf::from(root).join("System32/wsl.exe"))
        .ok_or_else(unavailable)
}

fn invoke(args: &[&str], bytes: Option<Vec<u8>>) -> AppResult<String> {
    if cfg!(test) {
        return Err(unavailable());
    }
    let args = args.iter().map(OsStr::new).collect::<Vec<_>>();
    let output =
        crate::native_process::run_wsl(&executable()?, &args, bytes).map_err(|_| unavailable())?;
    if !output.status.success() || output.stdout_truncated || output.stderr_truncated {
        return Err(unavailable());
    }
    Ok(output.stdout)
}

pub(super) fn request(
    distribution: &str,
    data: &serde_json::Value,
) -> AppResult<serde_json::Value> {
    if !valid_distribution(distribution) {
        return Err(unavailable());
    }
    let args = [
        "--distribution",
        distribution,
        "--exec",
        "/usr/bin/python3",
        "-I",
        "-S",
        "-c",
        include_str!("../wsl_file.py"),
    ];
    let bytes = serde_json::to_vec(data).map_err(|_| unavailable())?;
    let output = invoke(&args, Some(bytes))?;
    serde_json::from_str(&output).map_err(|_| unavailable())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Probe {
    uid: u32,
    home: String,
    routes: BTreeMap<String, String>,
    cli_version: Option<String>,
    jet_brains: Vec<Plugin>,
    server: Vec<String>,
}

#[derive(Deserialize)]
struct Plugin {
    profile: String,
    version: String,
}

fn file(distribution: &str, probe: &Probe, surface: Surface, route: &str) -> Option<WslFile> {
    let path = probe.routes.get(route)?;
    if probe.uid == 0
        || !valid_linux_path(&probe.home)
        || !valid_linux_path(path)
        || !path
            .strip_prefix(&probe.home)
            .is_some_and(|suffix| suffix.starts_with('/'))
    {
        return None;
    }
    Some(WslFile {
        distribution: distribution.into(),
        path: path.into(),
        uid: probe.uid,
        surface,
    })
}

fn probe(distribution: &str) -> AppResult<Probe> {
    let data = request(distribution, &serde_json::json!({"op":"probe"}))?;
    let probe: Probe = serde_json::from_value(data).map_err(|_| unavailable())?;
    if probe.jet_brains.len() > 16 || probe.routes.len() > 2 || probe.server.len() > 2 {
        return Err(unavailable());
    }
    Ok(probe)
}

pub(super) fn discover() -> Vec<ClientTarget> {
    #[cfg(feature = "local-e2e")]
    if crate::test_support::active() {
        return Vec::new();
    }
    let Ok(list) = invoke(&["--list", "--verbose"], None) else {
        return Vec::new();
    };
    let names = names_v2(&list);
    if names.is_empty() {
        return Vec::new();
    }
    // Listing stopped distros does not boot them. Probe running distros only.
    let running = invoke(&["--list", "--running", "--quiet"], None).unwrap_or_default();
    let mut targets = Vec::new();
    for distro in names {
        let result = running
            .lines()
            .any(|name| name.trim() == distro)
            .then(|| probe(&distro));
        let Some(Ok(info)) = result else {
            targets.push(target(
                &distro,
                ClientKind::CopilotCli,
                None,
                None,
                None,
                false,
            ));
            continue;
        };
        let version = info
            .cli_version
            .as_deref()
            .filter(|value| {
                crate::adapters::version::release_number(value)
                    .is_some_and(|version| version >= [1, 0, 83])
            })
            .map(str::to_owned);
        targets.push(target(
            &distro,
            ClientKind::CopilotCli,
            None,
            version,
            file(&distro, &info, Surface::Cli, "cli"),
            info.cli_version.is_some(),
        ));
        for plugin in &info.jet_brains {
            if plugin.profile.len() > 80
                || !plugin
                    .profile
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'.')
            {
                continue;
            }
            let version = crate::adapters::jetbrains::byok::supported_version(&plugin.version)
                .then(|| plugin.version.clone());
            targets.push(target(
                &distro,
                ClientKind::JetBrainsCopilot,
                Some(&plugin.profile),
                version,
                file(&distro, &info, Surface::JetBrains, "jetBrains"),
                true,
            ));
        }
        for server in &info.server {
            if matches!(
                server.as_str(),
                ".vscode-server" | ".vscode-server-insiders"
            ) {
                targets.push(target(
                    &distro,
                    ClientKind::VsCodeCopilot,
                    Some(server),
                    None,
                    None,
                    true,
                ));
            }
        }
    }
    targets
}

pub(super) fn mounted_registry(distribution: &str, path: &str) -> AppResult<WslFile> {
    let list = invoke(&["--list", "--verbose"], None)?;
    let running = invoke(&["--list", "--running", "--quiet"], None)?;
    if !names_v2(&list).iter().any(|value| value == distribution)
        || !running.lines().any(|value| value.trim() == distribution)
    {
        return Err(unavailable());
    }
    let info = probe(distribution)?;
    if info.uid == 0
        || !valid_linux_path(path)
        || !path.ends_with("/providers.json")
        || !path
            .strip_prefix(&info.home)
            .is_some_and(|suffix| suffix.starts_with('/'))
    {
        return Err(unavailable());
    }
    Ok(WslFile {
        distribution: distribution.into(),
        path: path.into(),
        uid: info.uid,
        surface: Surface::MountedCli,
    })
}
