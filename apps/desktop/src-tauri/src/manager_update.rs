//! Releases are opened in the user's browser after an explicit check.
use crate::adapters::version::release_number;
use crate::github_releases::{self, Release};
use serde::Serialize;

const REPOSITORY: &str = "Arcueid77/CopilotBYOKManager";
const API: &str = "https://api.github.com/repos/Arcueid77/CopilotBYOKManager/releases?per_page=30";
const CURRENT: &str = env!("CARGO_PKG_VERSION");
const MAX_ASSET_BYTES: u64 = 1024 * 1024 * 1024;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UpdateCheck {
    current_version: &'static str,
    available_version: Option<String>,
}

#[tauri::command]
pub(crate) async fn check_manager_update() -> Result<UpdateCheck, &'static str> {
    tauri::async_runtime::spawn_blocking(|| {
        let current = release_number(CURRENT).ok_or("updateUnavailable")?;
        let releases = github_releases::read::<Vec<Release>>(API, 2 * 1024 * 1024)
            .map_err(|_| "updateUnavailable")?;
        let suffix = if cfg!(all(windows, target_arch = "x86_64")) {
            Some("windows-x64-setup.exe")
        } else if cfg!(target_os = "macos") {
            Some("macos-universal.dmg")
        } else {
            None
        };
        let available = newer_version(&releases, current, suffix)?;
        Ok(UpdateCheck {
            current_version: CURRENT,
            available_version: available,
        })
    })
    .await
    .map_err(|_| "updateUnavailable")?
}

fn newer_version(
    releases: &[Release],
    current: [u32; 3],
    suffix: Option<&str>,
) -> Result<Option<String>, &'static str> {
    let mut newest = None;
    for release in releases.iter().take(30).filter(|entry| !entry.draft) {
        let Some(version) = release.tag_name.strip_prefix('v') else {
            continue;
        };
        let Some(parts) = release_number(version) else {
            continue;
        };
        let downloadable = suffix.is_none_or(|suffix| {
            let name = format!("CopilotBYOKManager-{}-{suffix}", release.tag_name);
            let url = format!(
                "https://github.com/{REPOSITORY}/releases/download/{}/{name}",
                release.tag_name
            );
            release.assets.iter().any(|asset| {
                asset.id > 0
                    && asset.name == name
                    && asset.state == "uploaded"
                    && (1..=MAX_ASSET_BYTES).contains(&asset.size)
                    && asset.browser_download_url == url
            })
        });
        if downloadable && newest.is_none_or(|(seen, _)| parts > seen) {
            newest = Some((parts, version));
        }
    }
    let (parts, version) = newest.ok_or("updateUnavailable")?;
    Ok((parts > current).then(|| version.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(tag: &str, draft: bool, suffix: &str) -> Release {
        let name = format!("CopilotBYOKManager-{tag}-{suffix}");
        serde_json::from_value(serde_json::json!({
            "tag_name": tag, "draft": draft, "prerelease": true,
            "assets": [{
                "id": 1, "size": 1024, "state": "uploaded", "name": name,
                "browser_download_url": format!("https://github.com/{REPOSITORY}/releases/download/{tag}/{name}")
            }]
        }))
        .unwrap()
    }

    #[test]
    fn selects_newest_public_downloadable_version_including_prereleases() {
        let windows = "windows-x64-setup.exe";
        let entries = [
            fixture("v0.4.10", false, windows),
            fixture("v0.10.0", false, windows),
            fixture("v1.0.0", true, windows),
            fixture("v2.0.0", false, "macos-universal.dmg"),
            fixture("v3.0.0-rc.1", false, windows),
        ];
        assert_eq!(
            newer_version(&entries, [0, 4, 0], Some(windows)).unwrap(),
            Some("0.10.0".into())
        );
        assert_eq!(
            newer_version(&entries, [0, 10, 0], Some(windows)).unwrap(),
            None
        );
    }

    #[test]
    fn missing_or_untrusted_platform_assets_do_not_claim_a_known_latest_version() {
        let windows = "windows-x64-setup.exe";
        let mut entry = fixture("v0.5.0", false, windows);
        entry.assets[0].browser_download_url = "https://example.invalid/payload.exe".into();
        assert!(newer_version(&[entry], [0, 4, 0], Some(windows)).is_err());
        assert!(newer_version(&[], [0, 4, 0], Some(windows)).is_err());
    }
}
