use super::*;
use crate::deployment::tests::{connection, target};
use crate::{
    commands::{self, AppWriteConfirmations, ManagedState},
    domain::{ApiProtocol, ConnectionInput, DeploymentBlocker, DeploymentPlan, DeploymentStatus},
    error::AppError,
    secrets,
    state::StateStore,
};
use serde_json::{json, Value};
use std::fs;

fn observe(
    targets: &[ClientTarget],
    connections: &[Connection],
    owner: &str,
) -> Vec<ClientConfiguration> {
    super::observe(
        targets,
        &SyncCatalog {
            connections,
            owner,
            proofs: &[],
            credentials: &BTreeMap::new(),
        },
    )
}

fn seed(path: &Path) {
    let (write, _) = adapters::vscode::prepare_owned(
        &connection(),
        Some("synthetic-provider-secret"),
        path,
        "owner",
        &[],
        false,
    )
    .unwrap();
    fs::write(path, write.after.unwrap()).unwrap();
}

#[test]
fn live_catalog_accepts_reordering_manual_edits_and_unmanaged_groups_without_audit() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("models.json");
    seed(&path);
    let mut groups: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    groups[0]["name"] = json!("Edited provider");
    groups[0]["models"][0]["id"] = json!("user-model");
    let extra = groups[0]["models"][0].clone();
    groups[0]["models"].as_array_mut().unwrap().push(extra);
    let map = groups[0]
        .as_object()
        .unwrap()
        .iter()
        .rev()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect::<serde_json::Map<_, _>>();
    groups[0] = Value::Object(map);
    groups.as_array_mut().unwrap().push(json!({"vendor":"customendpoint","name":"Manual provider","apiKey":"foreign-secret","models":[]}));
    let bytes = serde_json::to_vec(&groups).unwrap();
    fs::write(&path, &bytes).unwrap();
    let current = observe(&[target(&path)], &[], "fixture-owner");
    assert_eq!(current[0].state, ConfigurationState::Available);
    assert_eq!(current[0].sources.len(), 2);
    assert_eq!(current[0].sources[0].name, "Edited provider");
    assert_eq!(current[0].sources[0].model_count, 2);
    assert!(current[0].sources[0].connection_id.is_none());
    let known = observe(&[target(&path)], &[connection()], "fixture-owner");
    assert_eq!(known[0].sources[0].connection_id.as_deref(), Some("one"));
    assert_eq!(current[0].sources[1].name, "Manual provider");
    assert_eq!(current[0].sources[1].model_count, 0);
    assert!(current[0].sources[1].connection_id.is_none());
    assert_eq!(fs::read(&path).unwrap(), bytes);
    let dto = serde_json::to_string(&current).unwrap();
    for forbidden in [
        "synthetic-provider-secret",
        "foreign-secret",
        "user-model",
        "apiKey",
        "requestHeaders",
    ] {
        assert!(!dto.contains(forbidden));
    }
}

#[test]
fn deletion_is_empty_configuration_but_read_failure_is_unknown() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("models.json");
    seed(&path);
    let target = target(&path);
    assert_eq!(
        observe(std::slice::from_ref(&target), &[], "fixture-owner")[0]
            .sources
            .len(),
        1
    );
    fs::write(&path, b"[]").unwrap();
    let empty = observe(std::slice::from_ref(&target), &[], "fixture-owner");
    assert_eq!(empty[0].state, ConfigurationState::Available);
    assert!(empty[0].sources.is_empty());
    fs::remove_file(&path).unwrap();
    assert_eq!(
        observe(std::slice::from_ref(&target), &[], "fixture-owner")[0].state,
        ConfigurationState::Available
    );
    for bytes in [
        b"invalid secret text".as_slice(),
        br#"[{"vendor":"customendpoint","models":"secret"}]"#,
    ] {
        fs::write(&path, bytes).unwrap();
        let current = observe(std::slice::from_ref(&target), &[], "fixture-owner");
        assert_eq!(current[0].state, ConfigurationState::Unavailable);
        assert!(current[0].sources.is_empty());
    }
}

#[test]
fn shared_chat_and_agents_read_the_same_actual_catalog_without_historical_proofs() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("models.json");
    seed(&path);
    let mut chat = target(&path);
    chat.id = "vscode:stable:default".into();
    let mut agents = chat.clone();
    agents.id = "vscode:stable:profile:builtin/agents".into();
    let separate = target(&root.path().join("separate.json"));
    let mut unsupported = chat.clone();
    unsupported.supports_write = false;
    let result = observe(&[chat, agents, separate, unsupported], &[], "fixture-owner");
    assert_eq!(result[0].sources[0].model_count, 1);
    assert_eq!(result[1].sources[0].model_count, 1);
    assert!(result[2].sources.is_empty());
    assert_eq!(result[2].state, ConfigurationState::Available);
    assert_eq!(result[3].state, ConfigurationState::Unsupported);
    assert!(result[3].sources.is_empty());
}

#[test]
fn provider_display_metadata_is_bounded_and_known_keys_cannot_be_echoed_as_names() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("models.json");
    fs::write(&path, br#"[{"vendor":"customendpoint","name":"secret-value","apiKey":"secret-value","models":[]}]"#).unwrap();
    let current = observe(&[target(&path)], &[], "fixture-owner");
    assert_eq!(current[0].state, ConfigurationState::Available);
    assert!(!serde_json::to_string(&current)
        .unwrap()
        .contains("secret-value"));
    assert!(ConfiguredSource::new(&"x".repeat(513), None, 1).is_err());
    assert!(ConfiguredSource::new("provider", None, 257).is_err());
    assert!(
        ConfiguredSource::new("provider", Some("not a safe identifier"), 1)
            .unwrap()
            .connection_id
            .is_none()
    );
}

#[test]
fn successful_publication_notices_do_not_claim_client_selection_or_account_verification() {
    assert!(selection_notice(ClientKind::VsCodeCopilot).contains("请到客户端的模型选择器"));
    assert!(selection_notice(ClientKind::JetBrainsCopilot).contains("重启相关 IDE"));
    assert!(selection_notice(ClientKind::CopilotCli).contains("/model"));
    assert!(selection_notice(ClientKind::GithubCopilotApp).contains("重新启动 App"));
    for kind in [
        ClientKind::VsCodeCopilot,
        ClientKind::JetBrainsCopilot,
        ClientKind::CopilotCli,
    ] {
        assert!(!selection_notice(kind).contains("已选用"));
        assert!(!selection_notice(kind).contains("登录成功"));
    }
}

fn managed(root: &Path, targets: Vec<ClientTarget>) -> ManagedState {
    let mut state = ManagedState::new(
        StateStore::open_at(root.join("state.json")),
        crate::account::LoginStore::open_at(root.join("login.json")),
        crate::github_auth::GithubAuthorizationStore::isolated(root.join("auth.json")),
        None,
        None,
    );
    state.test_targets = Some(targets);
    state
}

fn input() -> ConnectionInput {
    let c = connection();
    ConnectionInput {
        id: None,
        name: c.name,
        base_url: c.base_url,
        provider_kind: c.provider_kind,
        protocol: c.protocol,
        headers: BTreeMap::from([("X-Private-Fixture".into(), "sensitive-header-value".into())]),
        models: c.models,
        api_key: Some("initial-fixture-key".into()),
        clear_secret: false,
    }
}

fn review(state: &ManagedState, connection: &Connection, targets: &[&str]) -> DeploymentPlan {
    commands::review_publication(
        state,
        &connection.id,
        &targets.iter().map(|id| id.to_string()).collect::<Vec<_>>(),
    )
    .unwrap()
}

fn observed_states(state: &ManagedState) -> Vec<SyncState> {
    let dashboard =
        secrets::without_password_reads(|| commands::dashboard_snapshot(state).unwrap());
    let public = serde_json::to_string(&dashboard.client_configurations).unwrap();
    for forbidden in [
        "initial-fixture-key",
        "rotated-fixture-key",
        "X-Private-Fixture",
        "sensitive-header-value",
        "Fingerprint",
    ] {
        assert!(!public.contains(forbidden));
    }
    dashboard
        .client_configurations
        .iter()
        .flat_map(|catalog| {
            catalog
                .sources
                .iter()
                .filter(|source| source.connection_id.is_some())
                .map(|source| source.sync_state)
        })
        .collect()
}

#[test]
fn shared_configuration_uses_the_published_projection_and_secret_revision_without_password_reads() {
    secrets::with_fake_credentials(|| {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("chatLanguageModels.json");
        let mut chat = target(&path);
        chat.id = "vscode:stable:default".into();
        let mut inherited = chat.clone();
        inherited.id = "vscode:stable:profile:other".into();
        let state = managed(root.path(), vec![chat.clone(), inherited.clone()]);
        let mut draft = input();
        let saved = state
            .store()
            .unwrap()
            .upsert_connection(draft.clone())
            .unwrap();
        assert_eq!(saved.secret_revision, 1);
        let plan = review(&state, &saved, &[&chat.id, &inherited.id]);
        assert_eq!(plan.operations.len(), 2);
        assert_eq!(
            state
                .plans()
                .unwrap()
                .consume(&plan.id)
                .unwrap()
                .writes
                .len(),
            1
        );
        let plan = review(&state, &saved, &[&chat.id, &inherited.id]);
        commands::apply_reviewed_publication(&state, &plan.id, true, Default::default()).unwrap();
        assert_eq!(observed_states(&state), [SyncState::Current; 2]);

        let mut file: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        file.as_array_mut().unwrap().push(json!({"vendor":"customendpoint", "name":"Other", "models":[], "apiKey":"independent-key"}));
        fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
        assert_eq!(observed_states(&state), [SyncState::Current; 2]);
        let noop = review(&state, &saved, &[&inherited.id]);
        assert_eq!(noop.operations[0].diff, Some(Default::default()));
        let stored = state.plans().unwrap().consume(&noop.id).unwrap();
        assert!(!stored.writes[0].changed()); // Preserve group order and formatting.

        draft.id = Some(saved.id.clone());
        draft.api_key = Some("rotated-fixture-key".into());
        let rotated = state
            .store()
            .unwrap()
            .upsert_connection(draft.clone())
            .unwrap();
        assert_eq!(observed_states(&state), [SyncState::NeedsUpdate; 2]);
        let plan = review(&state, &rotated, &[&inherited.id]);
        let diff = plan.operations[0].diff.as_ref().unwrap();
        assert!(diff.credential_changed);
        assert!(!diff.endpoint_changed);
        assert!(!diff.settings_changed);
        assert!(!plan.operations[0].overwrite_required);
        commands::apply_reviewed_publication(&state, &plan.id, true, Default::default()).unwrap();
        assert_eq!(observed_states(&state), [SyncState::Current; 2]);

        draft.api_key = None;
        draft
            .headers
            .insert("X-Private-Fixture".into(), "next-private-header".into());
        let updated = state.store().unwrap().upsert_connection(draft).unwrap();
        assert_eq!(updated.secret_revision, rotated.secret_revision);
        assert_eq!(observed_states(&state), [SyncState::NeedsUpdate; 2]);
        let plan = review(&state, &updated, &[&chat.id]);
        let diff = plan.operations[0].diff.as_ref().unwrap();
        assert!(diff.settings_changed);
        assert!(!diff.credential_changed);
        assert!(!serde_json::to_string(&plan)
            .unwrap()
            .contains("next-private-header"));
    });
}

#[test]
fn semantic_diff_is_redacted_and_overwrite_confirmation_is_bound_to_one_live_preview() {
    secrets::with_fake_credentials(|| {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("models.json");
        let target = target(&path);
        let state = managed(root.path(), vec![target.clone()]);
        let mut draft = input();
        let mut edited_model = draft.models[0].clone();
        edited_model.id = "mutable".into();
        edited_model.model_id = "mutable-model".into();
        draft.models.push(edited_model);
        let saved = state
            .store()
            .unwrap()
            .upsert_connection(draft.clone())
            .unwrap();
        let plan = review(&state, &saved, &[&target.id]);
        commands::apply_reviewed_publication(&state, &plan.id, true, Default::default()).unwrap();

        draft.id = Some(saved.id.clone());
        draft.base_url = "https://new.example.invalid/v2".into();
        draft.protocol = ApiProtocol::Responses;
        draft.name = "Renamed provider".into();
        draft.models[0].model_id = "replacement-model".into();
        draft.models[1].capabilities.vision = Some(true);
        draft.api_key = Some("rotated-fixture-key".into());
        let saved = state.store().unwrap().upsert_connection(draft).unwrap();
        assert_eq!(observed_states(&state), [SyncState::NeedsUpdate]);

        let mut file: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        file[0]["name"] = json!("Edited outside the manager");
        file[0]["apiKey"] = json!("external-fixture-key");
        let before = serde_json::to_vec(&file).unwrap();
        fs::write(&path, &before).unwrap();
        assert_eq!(observed_states(&state), [SyncState::LocallyModified]);

        let reviewed = review(&state, &saved, &[&target.id]);
        let operation = &reviewed.operations[0];
        let diff = operation.diff.as_ref().unwrap();
        assert!(operation.overwrite_required);
        assert!(
            diff.endpoint_changed
                && diff.protocol_changed
                && diff.name_changed
                && diff.credential_changed
        );
        assert_eq!(
            (diff.models_added, diff.models_removed, diff.models_changed),
            (1, 1, 1)
        );
        let public = serde_json::to_string(&reviewed).unwrap();
        for forbidden in [
            "initial-fixture-key",
            "external-fixture-key",
            "rotated-fixture-key",
            "sensitive-header-value",
            "X-Private-Fixture",
            "replacement-model",
            "new.example.invalid",
        ] {
            assert!(
                !public.contains(forbidden),
                "unexpected reviewed payload {forbidden}"
            );
        }
        assert!(commands::apply_reviewed_publication(
            &state,
            &reviewed.id,
            true,
            Default::default()
        )
        .is_err());
        let confirmed = || AppWriteConfirmations {
            overwrite_locally_modified: true,
            ..Default::default()
        };
        assert!(matches!(
            commands::apply_reviewed_publication(&state, &reviewed.id, true, confirmed()),
            Err(AppError::PlanUnavailable)
        ));
        assert_eq!(fs::read(&path).unwrap(), before);
        let stale = review(&state, &saved, &[&target.id]);
        file[0]["name"] = json!("Later external edit");
        let latest = serde_json::to_vec(&file).unwrap();
        fs::write(&path, &latest).unwrap();
        assert!(matches!(
            commands::apply_reviewed_publication(&state, &stale.id, true, confirmed()),
            Err(AppError::PlanChanged)
        ));
        assert_eq!(fs::read(&path).unwrap(), latest);
        let retry = review(&state, &saved, &[&target.id]);
        assert_ne!(retry.id, stale.id);
        commands::apply_reviewed_publication(&state, &retry.id, true, confirmed()).unwrap();
        assert_eq!(observed_states(&state), [SyncState::Current]);
    });
}

#[test]
fn malformed_target_is_skippable_and_retry_prepares_only_that_target() {
    secrets::with_fake_credentials(|| {
        let root = tempfile::tempdir().unwrap();
        let a = target(&root.path().join("a.json"));
        let path_b = root.path().join("b.json");
        let mut b = target(&path_b);
        b.id = "vscode:blocked".into();
        let state = managed(root.path(), vec![a.clone(), b.clone()]);
        let saved = state.store().unwrap().upsert_connection(input()).unwrap();
        let invalid = b"[broken document with external private text";
        fs::write(&path_b, invalid).unwrap();
        let batch = review(&state, &saved, &[&a.id, &b.id]);
        assert!(batch.operations[0].supported);
        assert!(!batch.operations[1].supported);
        assert!(!serde_json::to_string(&batch)
            .unwrap()
            .contains("external private text"));
        let disappeared = commands::review_publication_with_exclusions(
            &state,
            &saved.id,
            std::slice::from_ref(&a.id),
            &["vscode:disappeared".into()],
        )
        .unwrap();
        assert_eq!(
            disappeared.target_ids.as_slice(),
            std::slice::from_ref(&a.id)
        );
        let selected = commands::review_publication_with_exclusions(
            &state,
            &saved.id,
            std::slice::from_ref(&a.id),
            std::slice::from_ref(&b.id),
        )
        .unwrap();
        assert_eq!(
            selected.operations[1].blocker,
            Some(DeploymentBlocker::NotSelected)
        );
        let result =
            commands::apply_reviewed_publication(&state, &selected.id, true, Default::default())
                .unwrap();
        assert_eq!(result.records[0].status, DeploymentStatus::Applied);
        assert_eq!(result.records[1].status, DeploymentStatus::Skipped);
        assert_eq!(fs::read(&path_b).unwrap(), invalid);
        let path_a = Path::new(a.path.as_ref().unwrap());
        let untouched = fs::read(path_a).unwrap();

        fs::write(&path_b, b"[]").unwrap();
        let retry = review(&state, &saved, &[&b.id]);
        assert_ne!(retry.id, selected.id);
        assert_eq!(retry.target_ids, [b.id]);
        let result =
            commands::apply_reviewed_publication(&state, &retry.id, true, Default::default())
                .unwrap();
        assert_eq!(result.records.len(), 1);
        assert_eq!(result.records[0].status, DeploymentStatus::Applied);
        assert_eq!(fs::read(path_a).unwrap(), untouched);
        assert_eq!(observed_states(&state), [SyncState::Current; 2]);
    });
}

#[test]
fn cli_only_compares_the_scoped_provider_and_keeps_legacy_baselines_unknown() {
    secrets::with_fake_credentials(|| {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("providers.json");
        adapters::copilot_cli::provider_registry::with_test_path(&path, || {
            let cli = ClientTarget {
                environment: None,
                registry_path: None,
                version: None,
                id: "copilot-cli:user-environment".into(),
                kind: ClientKind::CopilotCli,
                ..target(&path)
            };
            let state = managed(root.path(), vec![cli.clone()]);
            let saved = state.store().unwrap().upsert_connection(input()).unwrap();
            let publish = || review(&state, &saved, &[&cli.id]);
            commands::apply_reviewed_publication(&state, &publish().id, true, Default::default())
                .unwrap();
            assert_eq!(observed_states(&state), [SyncState::Current]);
            {
                let mut store = state.store().unwrap();
                let mut proofs = store.ownership().to_vec();
                proofs[0].structure_fingerprint = None;
                proofs[0].secret_revision = None;
                proofs[0].header_revision = None;
                store.commit_deployment(Vec::new(), proofs, None).unwrap();
            }
            assert_eq!(observed_states(&state), [SyncState::Unknown]);
            let legacy = || {
                secrets::without_password_reads(|| commands::dashboard_snapshot(&state).unwrap())
                    .client_configurations[0]
                    .sources
                    .iter()
                    .find(|source| source.connection_id.as_deref() == Some(&saved.id))
                    .unwrap()
                    .legacy_comparison
            };
            assert_eq!(legacy(), Some(LegacyComparison::MatchesSaved));
            let original = fs::read(&path).unwrap();
            let mut changed: Value = serde_json::from_slice(&original).unwrap();
            changed["providers"][0]["baseUrl"] = json!("https://changed.example.invalid/v1");
            fs::write(&path, serde_json::to_vec(&changed).unwrap()).unwrap();
            assert_eq!(legacy(), Some(LegacyComparison::DiffersFromSaved));
            fs::write(&path, original).unwrap();
            let mut rotated = input();
            rotated.id = Some(saved.id.clone());
            rotated.api_key = Some("rotated-fixture-key".into());
            state.store().unwrap().upsert_connection(rotated).unwrap();
            assert_eq!(legacy(), Some(LegacyComparison::SavedSettingsChanged));
            commands::apply_reviewed_publication(&state, &publish().id, true, Default::default())
                .unwrap();
            assert_eq!(observed_states(&state), [SyncState::Current]);
            let mut raw: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            raw["providers"]
                .as_array_mut()
                .unwrap()
                .push(json!({"name":"manual", "baseUrl":"https://manual.invalid"}));
            fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();
            assert_eq!(observed_states(&state), [SyncState::Current]);
            raw["providers"][0]["apiKey"] = json!("client-rotated-fixture-key");
            fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();
            assert_eq!(observed_states(&state), [SyncState::Current]); // The dashboard compares structure and saved revisions only.
            let reviewed = publish();
            assert!(reviewed.operations[0].overwrite_required);
            assert!(
                reviewed.operations[0]
                    .diff
                    .as_ref()
                    .unwrap()
                    .credential_changed
            );
            assert!(!serde_json::to_string(&reviewed)
                .unwrap()
                .contains("client-rotated-fixture-key"));
            raw["providers"][0]["baseUrl"] = json!("https://client-changed.invalid/v1");
            fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();
            assert_eq!(observed_states(&state), [SyncState::LocallyModified]);
        });
    });
}
