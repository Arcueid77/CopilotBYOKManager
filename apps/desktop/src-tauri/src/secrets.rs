use crate::domain::{CredentialObservation, CredentialState};
use crate::error::{AppError, AppResult};
use keyring::{Entry, Error as KeyringError};

#[cfg(not(test))]
const SERVICE: &str = "io.github.avalonero.copilotbyokmanager.connections";

#[cfg(test)]
thread_local! {static TEST_CREDENTIALS:std::cell::RefCell<Option<std::collections::BTreeMap<String,String>>>=const{std::cell::RefCell::new(None)};}

#[cfg(test)]
thread_local! {static DENY_TEST_READS:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};}

#[cfg(test)]
pub(crate) fn without_password_reads<T>(task: impl FnOnce() -> T) -> T {
    struct Reset(bool);
    impl Drop for Reset {
        fn drop(&mut self) {
            DENY_TEST_READS.set(self.0);
        }
    }
    let _reset = Reset(DENY_TEST_READS.replace(true));
    task()
}

#[cfg(test)]
pub(crate) fn with_fake_credentials<T>(task: impl FnOnce() -> T) -> T {
    struct Reset(Option<std::collections::BTreeMap<String, String>>);
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_CREDENTIALS.with(|value| {
                value.replace(self.0.take());
            });
        }
    }
    let previous =
        TEST_CREDENTIALS.with(|value| value.replace(Some(std::collections::BTreeMap::new())));
    let _reset = Reset(previous);
    task()
}

#[cfg(not(test))]
fn entry(secret_ref: &str) -> AppResult<Entry> {
    Entry::new(SERVICE, secret_ref).map_err(|error| AppError::Secret(error.to_string()))
}

#[cfg(test)]
fn entry(_: &str) -> AppResult<Entry> {
    Err(AppError::Secret(
        "Unit tests must use the in-memory credential store".into(),
    ))
}

pub fn set(secret_ref: &str, value: &str) -> AppResult<()> {
    #[cfg(test)]
    if TEST_CREDENTIALS
        .with(|values| {
            values
                .borrow_mut()
                .as_mut()
                .map(|values| values.insert(secret_ref.into(), value.into()))
        })
        .is_some()
    {
        return Ok(());
    }
    #[cfg(feature = "local-e2e")]
    if crate::test_support::active() {
        return crate::test_support::credential(secret_ref, Some(Some(value))).map(|_| ());
    }

    if value.contains(['\r', '\n']) {
        return Err(AppError::InvalidInput(
            "API keys must not contain newlines".to_string(),
        ));
    }
    entry(secret_ref)?
        .set_password(value)
        .map_err(|error| AppError::Secret(error.to_string()))
}

pub fn get(secret_ref: &str) -> AppResult<Option<String>> {
    #[cfg(test)]
    assert!(
        !DENY_TEST_READS.get(),
        "Password access in a metadata-only operation"
    );
    #[cfg(test)]
    if let Some(value) = TEST_CREDENTIALS.with(|values| {
        values
            .borrow()
            .as_ref()
            .map(|values| values.get(secret_ref).cloned())
    }) {
        return Ok(value);
    }
    #[cfg(feature = "local-e2e")]
    if crate::test_support::active() {
        return crate::test_support::credential(secret_ref, None);
    }

    match entry(secret_ref)?.get_password() {
        Ok(value) => Ok(Some(value)),
        Err(KeyringError::NoEntry) => Ok(None),
        Err(error) => Err(AppError::Secret(error.to_string())),
    }
}

pub(crate) fn observe_reference(reference: &str) -> crate::domain::CredentialObservation {
    #[cfg(test)]
    if let Some(present) =
        TEST_CREDENTIALS.with(|values| values.borrow().as_ref().map(|v| v.contains_key(reference)))
    {
        return CredentialObservation {
            state: presence(present),
        };
    }
    #[cfg(feature = "local-e2e")]
    if crate::test_support::active() {
        return CredentialObservation {
            state: crate::test_support::credential_present(reference)
                .map(presence)
                .unwrap_or(CredentialState::Unavailable),
        };
    }
    CredentialObservation {
        state: observe_entry(reference),
    }
}

#[cfg(any(
    test,
    feature = "local-e2e",
    windows,
    target_os = "macos",
    target_os = "freebsd",
    target_os = "openbsd"
))]
fn presence(present: bool) -> CredentialState {
    if present {
        CredentialState::Stored
    } else {
        CredentialState::Missing
    }
}

#[cfg(any(test, windows, target_os = "freebsd", target_os = "openbsd"))]
fn observe_entry(reference: &str) -> CredentialState {
    // These keyring backends implement an attribute lookup. The default trait
    // implementation on macOS reads the password and must not be used.
    let Ok(entry) = entry(reference) else {
        return CredentialState::Unavailable;
    };
    match entry.get_attributes() {
        Ok(_) => presence(true),
        Err(KeyringError::NoEntry) => presence(false),
        Err(_) => CredentialState::Unavailable,
    }
}

#[cfg(all(not(test), target_os = "linux"))]
fn observe_entry(reference: &str) -> CredentialState {
    use dbus::blocking::Connection;
    use std::{collections::HashMap, time::Duration};
    let bus = match Connection::new_session() {
        Ok(bus) => bus,
        Err(error) => return bus_error(error.name()),
    };
    let proxy = bus.with_proxy(
        "org.freedesktop.secrets",
        "/org/freedesktop/secrets",
        Duration::from_millis(1250),
    );
    let attributes = HashMap::from([
        ("service", SERVICE),
        ("username", reference),
        ("target", "default"),
    ]);
    let result: Result<(Vec<dbus::Path<'static>>, Vec<dbus::Path<'static>>), dbus::Error> = proxy
        .method_call(
            "org.freedesktop.Secret.Service",
            "SearchItems",
            (attributes,),
        );
    match result {
        Ok((unlocked, locked)) => secret_service_presence(unlocked.len(), locked.len()),
        Err(error) => bus_error(error.name()),
    }
}

#[cfg(any(test, target_os = "linux"))]
fn secret_service_presence(unlocked: usize, locked: usize) -> CredentialState {
    match (unlocked, locked) {
        (1, 0) => CredentialState::Stored,
        (0, 0) => CredentialState::Missing,
        (0, 1) => CredentialState::Locked,
        _ => CredentialState::Unavailable,
    }
}

#[cfg(any(test, target_os = "linux"))]
fn bus_error(name: Option<&str>) -> CredentialState {
    match name {
        Some(
            "org.freedesktop.DBus.Error.AccessDenied"
            | "org.freedesktop.Secret.Error.PermissionDenied",
        ) => CredentialState::PermissionDenied,
        Some("org.freedesktop.Secret.Error.IsLocked") => CredentialState::Locked,
        _ => CredentialState::Unavailable,
    }
}

#[cfg(test)]
#[test]
fn secret_service_distinguishes_unavailable_locked_denied_and_missing() {
    assert_eq!(secret_service_presence(0, 0), CredentialState::Missing);
    assert_eq!(secret_service_presence(0, 1), CredentialState::Locked);
    assert_eq!(secret_service_presence(1, 0), CredentialState::Stored);
    assert_eq!(secret_service_presence(1, 1), CredentialState::Unavailable);
    assert_eq!(
        bus_error(Some("org.freedesktop.DBus.Error.AccessDenied")),
        CredentialState::PermissionDenied
    );
    assert_eq!(
        bus_error(Some("org.freedesktop.DBus.Error.ServiceUnknown")),
        CredentialState::Unavailable
    );
}

#[cfg(all(not(test), target_os = "macos"))]
fn observe_entry(reference: &str) -> CredentialState {
    use core_foundation::{
        array::CFArray,
        base::{CFType, TCFType},
        boolean::CFBoolean,
        dictionary::CFDictionary,
        string::{CFString, CFStringRef},
    };
    use security_framework_sys::{
        base::errSecItemNotFound as ITEM_NOT_FOUND,
        item::{
            kSecAttrAccount, kSecAttrService, kSecClass, kSecClassGenericPassword,
            kSecMatchSearchList, kSecReturnAttributes, kSecUseAuthenticationUI,
        },
        keychain::{SecKeychainCopyDomainDefault, SecPreferencesDomain},
        keychain_item::SecItemCopyMatching,
    };

    extern "C" {
        static kSecUseAuthenticationUIFail: CFStringRef;
    }

    let mut keychain = std::ptr::null_mut();
    // Match keyring's user-domain keychain and generic password identity.
    // The copied references are owned by the corresponding CF wrappers.
    unsafe {
        if SecKeychainCopyDomainDefault(SecPreferencesDomain::User, &mut keychain) != 0
            || keychain.is_null()
        {
            return CredentialState::Unavailable;
        }
        let keychain = CFType::wrap_under_create_rule(keychain.cast());
        let search_list = CFArray::from_CFTypes(&[keychain]);
        let key = |value| CFString::wrap_under_get_rule(value);
        let query = CFDictionary::from_CFType_pairs(&[
            (key(kSecClass), key(kSecClassGenericPassword).as_CFType()),
            (key(kSecAttrService), CFString::new(SERVICE).as_CFType()),
            (key(kSecAttrAccount), CFString::new(reference).as_CFType()),
            (key(kSecMatchSearchList), search_list.as_CFType()),
            (
                key(kSecReturnAttributes),
                CFBoolean::true_value().as_CFType(),
            ),
            (
                key(kSecUseAuthenticationUI),
                key(kSecUseAuthenticationUIFail).as_CFType(),
            ),
        ]);
        let mut result = std::ptr::null();
        let status = SecItemCopyMatching(query.as_concrete_TypeRef(), &mut result);
        if !result.is_null() {
            drop(CFType::wrap_under_create_rule(result));
        }
        match status {
            0 => presence(true),
            ITEM_NOT_FOUND => presence(false),
            _ => CredentialState::Unavailable,
        }
    }
}

#[cfg(not(any(
    test,
    windows,
    target_os = "macos",
    target_os = "linux",
    target_os = "freebsd",
    target_os = "openbsd"
)))]
fn observe_entry(_: &str) -> CredentialState {
    CredentialState::Unavailable
}

pub fn delete(secret_ref: &str) -> AppResult<()> {
    #[cfg(test)]
    if TEST_CREDENTIALS
        .with(|values| {
            values
                .borrow_mut()
                .as_mut()
                .map(|values| values.remove(secret_ref))
        })
        .is_some()
    {
        return Ok(());
    }
    #[cfg(feature = "local-e2e")]
    if crate::test_support::active() {
        return crate::test_support::credential(secret_ref, Some(None)).map(|_| ());
    }

    match entry(secret_ref)?.delete_credential() {
        Ok(()) | Err(KeyringError::NoEntry) => Ok(()),
        Err(error) => Err(AppError::Secret(error.to_string())),
    }
}
