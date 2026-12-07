use super::*;

fn fixture(tag: &str, draft: bool, suffix: &str) -> Release {
    let name = format!("CopilotBYOKManager-{tag}-{suffix}");
    serde_json::from_value(serde_json::json!({
        "tag_name": tag, "draft": draft, "prerelease": true,
        "assets": [{
            "id": 1, "size": 1024, "state": "uploaded", "name": name,
            "digest": format!("sha256:{}", "a".repeat(64)),
            "browser_download_url": asset_url(tag, &name)
        }]
    }))
    .unwrap()
}

#[test]
fn selects_newest_public_downloadable_version_including_prereleases() {
    let entries = [
        fixture("v0.4.10", false, WINDOWS_SETUP),
        fixture("v0.10.0", false, WINDOWS_SETUP),
        fixture("v1.0.0", true, WINDOWS_SETUP),
        fixture("v2.0.0", false, "macos-universal.dmg"),
        fixture("v3.0.0-rc.1", false, WINDOWS_SETUP),
    ];
    assert_eq!(
        newer_release(&entries, [0, 4, 0], Some(WINDOWS_SETUP))
            .unwrap()
            .map(|release| release.tag_name.as_str()),
        Some("v0.10.0")
    );
    assert!(newer_release(&entries, [0, 10, 0], Some(WINDOWS_SETUP))
        .unwrap()
        .is_none());
}

#[test]
fn missing_or_untrusted_platform_assets_do_not_claim_a_known_latest_version() {
    let mut entry = fixture("v0.5.0", false, WINDOWS_SETUP);
    entry.assets[0].browser_download_url = "https://example.invalid/payload.exe".into();
    assert!(newer_release(&[entry], [0, 4, 0], Some(WINDOWS_SETUP)).is_err());
    assert!(newer_release(&[], [0, 4, 0], Some(WINDOWS_SETUP)).is_err());
}

#[test]
fn installation_requires_an_exact_newer_public_setup_asset_and_authentic_digest() {
    let version = [0, 4, 1];
    let mut release = fixture("v0.5.0", false, WINDOWS_SETUP);
    let package = windows_package(&release, version).unwrap();
    assert_eq!(package.version, [0, 5, 0]);
    assert!(windows_package(&release, [0, 5, 0]).is_none());
    release.assets[0].id = 2;
    assert_ne!(windows_package(&release, version).unwrap(), package);
    release.assets[0].digest = None;
    assert_eq!(windows_package(&release, version), None);
    assert!(newer_release(&[release], version, Some(WINDOWS_SETUP))
        .unwrap()
        .is_some());

    for digest in ["sha256:123".into(), format!("sha256:{}", "g".repeat(64))] {
        let mut untrusted = fixture("v0.5.0", false, WINDOWS_SETUP);
        untrusted.assets[0].digest = Some(digest);
        assert!(windows_package(&untrusted, version).is_none());
    }
    let mut oversized = fixture("v0.5.0", false, WINDOWS_SETUP);
    oversized.assets[0].size = 128 * 1024 * 1024 + 1;
    assert!(windows_package(&oversized, version).is_none());
    let mut duplicate = fixture("v0.5.0", false, WINDOWS_SETUP);
    duplicate
        .assets
        .extend(fixture("v0.5.0", false, WINDOWS_SETUP).assets);
    assert!(windows_package(&duplicate, version).is_none());
    assert!(windows_package(&fixture("v0.5.0", true, WINDOWS_SETUP), version).is_none());
}
