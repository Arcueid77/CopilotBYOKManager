use super::format::{self, ExportSelection};
use super::import::{self, Action, Choice, ImportConfirmation};
use super::*;
use crate::deployment_presets::{DeploymentPreset, PresetConnection};
use crate::domain::{
    ApiProtocol, ClientKind, Connection, ConnectionInput, ModelSpec, ProviderKind,
};
use crate::state::StateStore;
use std::collections::BTreeMap;
use std::fs;
use uuid::Uuid;

const PASSPHRASE: &str = "synthetic migration test passphrase";

fn add(
    store: &mut StateStore,
    name: &str,
    base_url: &str,
    key: Option<&str>,
    headers: BTreeMap<String, String>,
) -> Connection {
    store
        .upsert_connection(ConnectionInput {
            id: None,
            name: name.into(),
            base_url: base_url.into(),
            provider_kind: ProviderKind::Openai,
            protocol: ApiProtocol::ChatCompletions,
            headers,
            models: vec![ModelSpec {
                id: "local-model-identity".into(),
                model_id: "work-model".into(),
                name: "Work model".into(),
                enabled: true,
                capabilities: Default::default(),
            }],
            api_key: key.map(str::to_owned),
            clear_secret: false,
        })
        .unwrap()
}

fn managed(store: StateStore) -> ManagedState {
    let root = store.path().parent().unwrap().to_path_buf();
    ManagedState::new(
        store,
        crate::account::LoginStore::open_at(root.join("login.json")),
        crate::github_auth::GithubAuthorizationStore::isolated(root.join("github.json")),
        None,
        None,
    )
}

fn selection(provider: &Connection, key: bool) -> ExportSelection {
    ExportSelection {
        connection_ids: vec![provider.id.clone()],
        key_connection_ids: if key {
            vec![provider.id.clone()]
        } else {
            Vec::new()
        },
        include_presets: true,
    }
}

fn confirm(action: Action, import_key: bool) -> ImportConfirmation {
    ImportConfirmation {
        confirmed: true,
        choices: vec![Choice {
            index: 0,
            action,
            import_key,
        }],
        include_presets: true,
    }
}

#[test]
fn encrypted_round_trip_checks_authentication_and_preserves_only_portable_fields() {
    crate::secrets::with_fake_credentials(|| {
        let root = tempfile::tempdir().unwrap();
        let mut source = StateStore::open_at(root.path().join("source/state.json"));
        let provider = add(
            &mut source,
            "Fixture provider",
            "https://provider.invalid/v1?access_token=private-fixture-query",
            Some("fixture-only-provider-key"),
            BTreeMap::from([
                ("Authorization".into(), "Bearer ${apiKey}".into()),
                ("Cookie".into(), "fixture-only-cookie".into()),
                ("X-Forwarded-Detail".into(), "private-fixture-header".into()),
                ("api-version".into(), "2024-10-01-preview".into()),
            ]),
        );
        source
            .save_presets(vec![DeploymentPreset {
                id: Uuid::new_v4().to_string(),
                name: "Portable fixture".into(),
                connections: vec![PresetConnection {
                    connection_id: provider.id.clone(),
                    model_ids: vec!["work-model".into()],
                }],
                target_ids: vec!["never-migrate-local-target-fingerprint".into()],
                target_kinds: vec![ClientKind::CopilotCli],
            }])
            .unwrap();
        let (bundle, export) = format::collect(&source, &selection(&provider, true)).unwrap();
        assert_eq!(
            (
                export.providers,
                export.keys,
                export.presets,
                export.omitted_headers,
                export.omitted_queries
            ),
            (1, 1, 1, 2, 1)
        );
        let packet = format::seal(&bundle, PASSPHRASE).unwrap();
        assert_ne!(format::seal(&bundle, PASSPHRASE).unwrap(), packet);
        assert!(!String::from_utf8_lossy(&packet).contains("fixture-only-provider-key"));
        let saved = root.path().join("portable.cbmb");
        crate::safe_io::write_new_private(&saved, &packet).unwrap();
        assert!(crate::safe_io::write_new_private(&saved, b"different").is_err());
        assert_eq!(fs::read(&saved).unwrap(), packet);
        assert!(matches!(
            read_bundle(&saved, "incorrect synthetic passphrase"),
            Err(TransferError::Authentication)
        ));
        let mut tampered = packet.clone();
        *tampered.last_mut().unwrap() ^= 1;
        assert!(matches!(
            format::open(tampered, PASSPHRASE),
            Err(TransferError::Authentication)
        ));
        let decrypted = read_bundle(&saved, PASSPHRASE).unwrap();
        let plaintext = Zeroizing::new(serde_json::to_string(&decrypted).unwrap());
        for unrelated in [
            "fixture-only-cookie",
            "private-fixture-query",
            "private-fixture-header",
            "local-model-identity",
            "never-migrate-local-target-fingerprint",
            &provider.id,
            source.installation_owner_id(),
        ] {
            assert!(!plaintext.contains(unrelated));
        }
        assert_eq!(
            decrypted.providers[0].base_url,
            "https://provider.invalid/v1"
        );
        assert_eq!(
            decrypted.providers[0].headers.get("api-version").unwrap(),
            "2024-10-01-preview"
        );

        let destination = managed(StateStore::open_at(root.path().join("target/state.json")));
        let view = import::review(&destination, decrypted).unwrap();
        let public = serde_json::to_string(&view).unwrap();
        assert!(!public.contains("fixture-only-provider-key"));
        assert!(destination.store().unwrap().connections().is_empty());
        let imported = import::apply(&destination, &view.id, confirm(Action::Add, true)).unwrap();
        assert_eq!((imported.added, imported.presets, imported.keys), (1, 1, 1));
        assert!(matches!(
            import::apply(&destination, &view.id, confirm(Action::Add, true)),
            Err(TransferError::ReviewChanged)
        ));
        let store = destination.store().unwrap();
        assert_eq!(
            store
                .secret_for(&store.connections()[0])
                .unwrap()
                .as_deref(),
            Some("fixture-only-provider-key")
        );
        assert_eq!(
            store.presets()[0].connections[0].connection_id,
            store.connections()[0].id
        );
        assert_eq!(store.presets()[0].target_kinds, [ClientKind::CopilotCli]);
        assert!(store.presets()[0].target_ids.is_empty());
        let text = fs::read_to_string(store.path()).unwrap();
        assert!(!text.contains("fixture-only-provider-key"));
    });
}

#[test]
fn selected_keys_only_and_replacement_requires_an_explicit_compatible_choice() {
    crate::secrets::with_fake_credentials(|| {
        let root = tempfile::tempdir().unwrap();
        let mut source = StateStore::open_at(root.path().join("source/state.json"));
        let provider = add(
            &mut source,
            "work",
            "https://changed.invalid/v1",
            Some("new-fixture-key"),
            BTreeMap::new(),
        );
        let (without_key, _) = crate::secrets::without_password_reads(|| {
            format::collect(&source, &selection(&provider, false)).unwrap()
        });
        assert!(without_key.providers[0].key.is_none());
        let mut target_store = StateStore::open_at(root.path().join("target/state.json"));
        let old = add(
            &mut target_store,
            "Work",
            "https://original.invalid/v1",
            Some("old-fixture-key"),
            BTreeMap::new(),
        );
        let target = managed(target_store);
        let preview = |with_key| {
            import::review(
                &target,
                format::collect(&source, &selection(&provider, with_key))
                    .unwrap()
                    .0,
            )
            .unwrap()
        };
        let view = preview(false);
        assert!(matches!(
            import::apply(&target, &view.id, confirm(Action::Add, false)),
            Err(TransferError::InvalidSelection)
        ));
        let view = preview(false);
        assert!(matches!(
            import::apply(&target, &view.id, confirm(Action::Replace, false)),
            Err(TransferError::InvalidSelection)
        ));
        assert_eq!(
            target
                .store()
                .unwrap()
                .connection(&old.id)
                .unwrap()
                .base_url,
            old.base_url
        );
        let view = preview(true);
        assert!(!serde_json::to_string(&view)
            .unwrap()
            .contains("new-fixture-key"));
        let result = import::apply(&target, &view.id, confirm(Action::Replace, true)).unwrap();
        assert_eq!(
            (result.replaced, result.keys, result.previous_keys_retained),
            (1, 1, 0)
        );
        let store = target.store().unwrap();
        let new = store.connection(&old.id).unwrap();
        assert_ne!(new.secret_ref, old.secret_ref);
        assert_eq!(new.secret_revision, old.secret_revision + 1);
        assert_eq!(
            store.secret_for(&new).unwrap().as_deref(),
            Some("new-fixture-key")
        );
        assert!(crate::secrets::get(&old.secret_ref).unwrap().is_none());
    });
}

#[test]
fn same_destination_keeps_active_key_and_a_stale_review_never_replaces_it() {
    crate::secrets::with_fake_credentials(|| {
        let root = tempfile::tempdir().unwrap();
        let mut source = StateStore::open_at(root.path().join("source/state.json"));
        let provider = add(
            &mut source,
            "fixture",
            "https://fixture.invalid/v1",
            Some("bundled-fixture"),
            BTreeMap::new(),
        );
        let mut target_store = StateStore::open_at(root.path().join("target/state.json"));
        let old = add(
            &mut target_store,
            "Fixture",
            &provider.base_url,
            Some("keep-local-fixture"),
            BTreeMap::new(),
        );
        let target = managed(target_store);
        let preview = || {
            import::review(
                &target,
                format::collect(&source, &selection(&provider, true))
                    .unwrap()
                    .0,
            )
            .unwrap()
        };
        let view = preview();
        crate::secrets::without_password_reads(|| {
            let result = import::apply(&target, &view.id, confirm(Action::Replace, false)).unwrap();
            assert_eq!((result.replaced, result.keys), (1, 0));
        });
        let view = preview();
        target
            .store()
            .unwrap()
            .set_connection_enabled(&old.id, false)
            .unwrap();
        assert!(matches!(
            import::apply(&target, &view.id, confirm(Action::Replace, true)),
            Err(TransferError::ReviewChanged)
        ));
        let store = target.store().unwrap();
        let unchanged = store.connection(&old.id).unwrap();
        assert!(!unchanged.enabled);
        assert_eq!(unchanged.secret_ref, old.secret_ref);
        assert_eq!(
            store.secret_for(&unchanged).unwrap().as_deref(),
            Some("keep-local-fixture")
        );
    });
}

#[test]
fn a_failed_state_commit_keeps_the_previously_active_credential() {
    crate::secrets::with_fake_credentials(|| {
        let root = tempfile::tempdir().unwrap();
        let mut source = StateStore::open_at(root.path().join("source/state.json"));
        let provider = add(
            &mut source,
            "Work",
            "https://new.invalid/v1",
            Some("candidate-fixture-key"),
            BTreeMap::new(),
        );
        let target_path = root.path().join("target/state.json");
        let mut target_store = StateStore::open_at(target_path.clone());
        let previous = add(
            &mut target_store,
            "work",
            "https://old.invalid/v1",
            Some("previous-fixture-key"),
            BTreeMap::new(),
        );
        let target = managed(target_store);
        let bundle = format::collect(&source, &selection(&provider, true))
            .unwrap()
            .0;
        let review = import::review(&target, bundle).unwrap();
        let original = fs::read(&target_path).unwrap();
        let last_good = target_path.with_extension("json.last-good");
        fs::remove_file(&last_good).unwrap();
        fs::create_dir(&last_good).unwrap();
        assert!(import::apply(&target, &review.id, confirm(Action::Replace, true)).is_err());
        assert_eq!(fs::read(&target_path).unwrap(), original);
        let store = target.store().unwrap();
        assert_eq!(store.connections()[0].secret_ref, previous.secret_ref);
        assert_eq!(
            store.secret_for(&previous).unwrap().as_deref(),
            Some("previous-fixture-key")
        );
    });
}
