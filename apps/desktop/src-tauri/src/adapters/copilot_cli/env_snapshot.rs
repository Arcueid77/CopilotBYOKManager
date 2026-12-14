//! Raw, bounded registry observations. Never expand or stringify secret values.
use super::MANAGED_VARIABLES;
use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const MAX_VALUE_BYTES: usize = 128 * 1024;

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct RawValue {
    pub value_type: u32,
    pub bytes: Vec<u8>,
}

fn validate(value: &RawValue) -> AppResult<()> {
    // Preserve REG_SZ versus REG_EXPAND_SZ and even an absent terminator exactly.
    // Other registry types are not supported environment state, not missing data.
    if !matches!(value.value_type, 1 | 2) || value.bytes.len() > MAX_VALUE_BYTES {
        return Err(AppError::InvalidInput(
            "Managed environment value has an unsupported type or exceeds its size limit".into(),
        ));
    }
    Ok(())
}

fn snapshot_with(
    mut read: impl FnMut(&str) -> AppResult<Option<RawValue>>,
) -> AppResult<BTreeMap<String, Option<RawValue>>> {
    let mut result = BTreeMap::new();
    for name in MANAGED_VARIABLES {
        let value = read(name)?;
        if let Some(value) = &value {
            validate(value)?;
        }
        result.insert((*name).into(), value);
    }
    Ok(result)
}

#[cfg(windows)]
pub(super) fn native_snapshot() -> AppResult<BTreeMap<String, Option<RawValue>>> {
    #[cfg(feature = "local-e2e")]
    if crate::test_support::active() {
        return snapshot_with(|name| {
            crate::test_support::registry(name, None)?
                .map(|bytes| {
                    if bytes.len() < 4 {
                        return Err(AppError::Config("Invalid fixture registry value".into()));
                    }
                    Ok(RawValue {
                        value_type: u32::from_le_bytes(bytes[..4].try_into().unwrap()),
                        bytes: bytes[4..].to_vec(),
                    })
                })
                .transpose()
        });
    }

    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ};
    let key = match winreg::RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags("Environment", KEY_READ)
    {
        Ok(key) => Some(key),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => {
            return Err(AppError::Config(
                "Cannot read the user environment; its state is unknown".into(),
            ))
        }
    };
    snapshot_with(|name| match key.as_ref() {
        Some(key) => read_bounded(key, name),
        None => Ok(None),
    })
}

#[cfg(windows)]
fn read_bounded(key: &winreg::RegKey, name: &str) -> AppResult<Option<RawValue>> {
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::RegQueryValueExW;
    let name: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    // A fixed bounded buffer avoids allocating an attacker-controlled registry size.
    let mut bytes = vec![0; MAX_VALUE_BYTES];
    let mut size = bytes.len() as u32;
    let mut value_type = 0;
    let status = unsafe {
        RegQueryValueExW(
            key.raw_handle() as _,
            name.as_ptr(),
            std::ptr::null_mut(),
            &mut value_type,
            bytes.as_mut_ptr(),
            &mut size,
        )
    };
    match status {
        ERROR_FILE_NOT_FOUND => return Ok(None),
        ERROR_MORE_DATA => {
            return Err(AppError::InvalidInput(
                "Managed environment value exceeds its size limit".into(),
            ))
        }
        ERROR_SUCCESS => {}
        _ => {
            return Err(AppError::Config(
                "Cannot read a managed environment value; its state is unknown".into(),
            ))
        }
    }
    if size as usize > MAX_VALUE_BYTES {
        return Err(AppError::InvalidInput(
            "Managed environment value exceeds its size limit".into(),
        ));
    }
    bytes.truncate(size as usize);
    Ok(Some(RawValue { value_type, bytes }))
}

#[cfg(all(windows, not(test)))]
pub(super) fn routing_values() -> AppResult<[Option<std::ffi::OsString>; 2]> {
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ};
    let mut keys = Vec::new();
    for (hive, path) in [
        (HKEY_CURRENT_USER, "Environment"),
        (
            HKEY_LOCAL_MACHINE,
            "SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Environment",
        ),
    ] {
        match winreg::RegKey::predef(hive).open_subkey_with_flags(path, KEY_READ) {
            Ok(key) => keys.push(key),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => {
                return Err(AppError::Config(
                    "Cannot inspect the public CLI routing variables".into(),
                ))
            }
        }
    }
    let mut values = [None, None];
    for (slot, name) in values.iter_mut().zip(super::routing::VARIABLES) {
        for key in &keys {
            if let Some(raw) = read_bounded(key, name)? {
                *slot = Some(routing_text(&raw)?.into());
                break;
            }
        }
    }
    Ok(values)
}

#[cfg(any(all(windows, not(test)), test))]
fn routing_text(value: &RawValue) -> AppResult<String> {
    let invalid =
        || AppError::Config("A public CLI routing variable has an unsupported value".into());
    validate(value)?;
    if value.bytes.len() > 4096 || value.bytes.len() % 2 != 0 {
        return Err(invalid());
    }
    let units = value
        .bytes
        .chunks_exact(2)
        .map(|part| u16::from_le_bytes([part[0], part[1]]))
        .collect::<Vec<_>>();
    let text =
        String::from_utf16(units.strip_suffix(&[0]).unwrap_or(&units)).map_err(|_| invalid())?;
    if text.chars().any(char::is_control) {
        return Err(invalid());
    }
    if value.value_type == 2 && text.contains('%') {
        for (prefix, base) in [
            ("%USERPROFILE%", crate::platform::home_dir()),
            ("%APPDATA%", crate::platform::config_dir()),
            ("%LOCALAPPDATA%", dirs::data_local_dir()),
        ] {
            if text
                .get(..prefix.len())
                .is_some_and(|part| part.eq_ignore_ascii_case(prefix))
            {
                let rest = &text[prefix.len()..];
                if rest.contains('%') || (!rest.is_empty() && !rest.starts_with(['\\', '/'])) {
                    break;
                }
                return Ok(format!(
                    "{}{rest}",
                    base.as_ref()
                        .and_then(|path| path.to_str())
                        .ok_or_else(invalid)?
                ));
            }
        }
        return Err(invalid());
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_routing_registry_values_reject_invalid_types_and_secret_expansion() {
        let raw = |value_type, text: &str| RawValue {
            value_type,
            bytes: text
                .encode_utf16()
                .chain([0])
                .flat_map(u16::to_le_bytes)
                .collect(),
        };
        assert_eq!(
            routing_text(&raw(1, "C:/fixture/providers.json")).unwrap(),
            "C:/fixture/providers.json"
        );
        assert!(routing_text(&raw(4, "not-text")).is_err());
        assert!(routing_text(&raw(2, "%GH_TOKEN%/providers.json")).is_err());
        assert!(routing_text(&raw(1, "unsafe\0value")).is_err());
    }

    #[test]
    fn raw_registry_type_presence_and_secret_changes_affect_the_fingerprint() {
        let observed = |value_type, value: Option<&[u8]>| {
            snapshot_with(|name| {
                Ok(if name == "COPILOT_PROVIDER_API_KEY" {
                    value.map(|bytes| RawValue {
                        value_type,
                        bytes: bytes.into(),
                    })
                } else {
                    None
                })
            })
            .unwrap()
        };
        let digest = |value| crate::fingerprint::json("environment", &value).unwrap();
        let before = digest(observed(1, Some(b"fixture")));
        assert_ne!(before, digest(observed(2, Some(b"fixture"))));
        assert_ne!(before, digest(observed(1, Some(b"rotated"))));
        assert_ne!(digest(observed(1, None)), digest(observed(1, Some(b""))));
    }

    #[test]
    fn access_failure_oversize_and_unknown_type_are_not_missing_values() {
        assert!(snapshot_with(|_| Err(AppError::Config("access denied".into()))).is_err());
        assert!(snapshot_with(|_| Ok(Some(RawValue {
            value_type: 1,
            bytes: vec![0; MAX_VALUE_BYTES + 1]
        })))
        .is_err());
        assert!(snapshot_with(|_| Ok(Some(RawValue {
            value_type: 3,
            bytes: vec![]
        })))
        .is_err());
    }
}
