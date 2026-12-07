use super::*;
use std::io::Cursor;
use std::sync::atomic::{AtomicBool, Ordering};

fn release() -> serde_json::Value {
    serde_json::json!({
        "tag_name": "v1.1.25",
        "draft": false,
        "prerelease": false,
        "assets": [{
            "id": 601918245,
            "name": "GitHub-Copilot-windows-x64-setup.exe",
            "size": 264655088,
            "digest": "sha256:6ca31b9003dceefd434a62d5b58b59e44a07b6083d1628ef5a137039e64b130e",
            "state": "uploaded",
            "browser_download_url": "https://github.com/github/app/releases/download/v1.1.25/GitHub-Copilot-windows-x64-setup.exe"
        }]
    })
}

#[test]
fn only_the_reviewed_release_asset_can_bind_a_plan() {
    let mut fixture = release();
    let validate = |value| validate_release(&serde_json::from_value(value).unwrap());
    let binding = validate(fixture.clone()).unwrap();
    fixture["assets"][0]["digest"] = serde_json::Value::Null;
    assert_eq!(validate(fixture.clone()).unwrap(), binding);
    fixture["assets"][0]["id"] = 42.into();
    assert_ne!(validate(fixture).unwrap(), binding);
    for (key, replacement) in [
        ("name", "GitHub-Copilot-windows-arm64-setup.exe".into()),
        (
            "browser_download_url",
            "https://example.invalid/setup.exe".into(),
        ),
        ("size", 264655089.into()),
        ("digest", "sha256:unknown".into()),
        ("state", "new".into()),
    ] {
        let mut changed = release();
        changed["assets"][0][key] = replacement;
        assert!(validate(changed).is_err(), "{key}");
    }
    let mut duplicated = release();
    duplicated["assets"] = serde_json::json!([release()["assets"][0], release()["assets"][0]]);
    assert!(validate(duplicated).is_err());
    let mut pre = release();
    pre["prerelease"] = true.into();
    assert!(validate(pre).is_err());
}

#[test]
fn only_absolute_https_redirects_to_the_reviewed_cdn_are_allowed() {
    assert!(redirect("https://release-assets.githubusercontent.com/github-production-release-asset/example?signature=synthetic").is_ok());
    for location in [
        "/relative",
        "http://release-assets.githubusercontent.com/asset",
        "https://a@release-assets.githubusercontent.com/asset",
        "https://release-assets.githubusercontent.com:8443/asset",
        "https://release-assets.githubusercontent.com.example.invalid/asset",
        "https://github.com/other/release",
        "https://release-assets.githubusercontent.com/asset#fragment",
    ] {
        assert!(redirect(location).is_err());
    }
}

#[test]
fn stream_requires_exact_length_and_never_writes_after_cancel() {
    let cancel = AtomicBool::new(false);
    let mut bytes = Vec::new();
    let mut last = 0;
    copy_download(&b"abc"[..], &mut bytes, 3, &cancel, |count| last = count).unwrap();
    assert_eq!(bytes, b"abc");
    assert_eq!(last, 3);
    assert!(copy_download(&b"abc"[..], Vec::new(), 2, &cancel, |_| {}).is_err());
    assert!(copy_download(&b"abc"[..], Vec::new(), 4, &cancel, |_| {}).is_err());
    cancel.store(true, Ordering::Release);
    assert!(matches!(
        copy_download(&b"def"[..], &mut bytes, 3, &cancel, |_| {}),
        Err(AppError::Cancelled)
    ));
    assert_eq!(bytes, b"abc");
}

#[test]
fn requires_a_reviewed_pe_header_matching_bytes_and_trusted_publisher() {
    let mut fixture = [0u8; 100];
    fixture[..2].copy_from_slice(b"MZ");
    fixture[60] = 64;
    fixture[64..70].copy_from_slice(b"PE\0\0\x4c\x01");
    fixture[88..90].copy_from_slice(&0x010bu16.to_le_bytes());
    let digest = format!("{:x}", Sha256::digest(fixture));
    let cancel = AtomicBool::new(false);
    let validate = |bytes| verify_bytes(Cursor::new(bytes), 100, &digest, &cancel);
    assert!(validate(fixture).is_ok());
    fixture[99] = 1;
    assert!(validate(fixture).is_err());
    fixture[68..70].copy_from_slice(&0xaa64u16.to_le_bytes());
    let arm_digest = format!("{:x}", Sha256::digest(fixture));
    assert!(verify_bytes(Cursor::new(fixture), 100, &arm_digest, &cancel).is_err());
    assert!(verify_publisher(Some("GitHub, Inc.")).is_ok());
    assert!(verify_publisher(Some("GitHub, Inc. example")).is_err());
    assert!(verify_publisher(None).is_err());
}
