use super::*;
use crate::domain::{ApiProtocol, ClientStatus, ConnectionInput, ModelSpec, ProviderKind};
use crate::state::StateStore;
use serde_json::Value;
use std::fs;

fn add(store: &mut StateStore, name: &str) -> Connection {
    store
        .upsert_connection(ConnectionInput {
            id: None,
            name: name.into(),
            base_url: "https://fixture.invalid/v1".into(),
            provider_kind: ProviderKind::Openai,
            protocol: ApiProtocol::ChatCompletions,
            headers: BTreeMap::new(),
            models: ["chat", "code"]
                .iter()
                .map(|id| ModelSpec {
                    id: Uuid::new_v4().to_string(),
                    model_id: (*id).into(),
                    name: (*id).into(),
                    enabled: true,
                    capabilities: Default::default(),
                })
                .collect(),
            api_key: None,
            clear_secret: false,
        })
        .unwrap()
}

fn fixture() -> (tempfile::TempDir, ManagedState, DeploymentPreset) {
    let root = tempfile::tempdir().unwrap();
    let mut store = StateStore::open_at(root.path().join("state.json"));
    let first = add(&mut store, "Work");
    let second = add(&mut store, "Personal");
    let mut state = ManagedState::new(
        store,
        crate::account::LoginStore::open_at(root.path().join("login.json")),
        crate::github_auth::GithubAuthorizationStore::isolated(root.path().join("github.json")),
        None,
        None,
    );
    state.test_targets = Some(
        ["work", "default"]
            .iter()
            .map(|id| ClientTarget {
                id: (*id).into(),
                name: (*id).into(),
                kind: ClientKind::VsCodeCopilot,
                detected: true,
                supports_write: true,
                status: ClientStatus::Available,
                path: Some(
                    root.path()
                        .join(format!("{id}.json"))
                        .to_string_lossy()
                        .into(),
                ),
                detail: "Fixture".into(),
                diagnostic: None,
                version: None,
                registry_path: None,
                environment: None,
            })
            .collect(),
    );
    let preset = save(
        &state,
        PresetInput {
            id: None,
            name: "Workspace".into(),
            connections: vec![
                PresetConnection {
                    connection_id: first.id,
                    model_ids: vec!["code".into()],
                },
                PresetConnection {
                    connection_id: second.id,
                    model_ids: vec![],
                },
            ],
            target_ids: vec!["work".into(), "default".into()],
        },
    )
    .unwrap();
    (root, state, preset)
}

#[test]
fn v2_without_presets_opens_and_last_good_retains_previous_recipe() {
    crate::secrets::with_fake_credentials(|| {
        let (root, state, preset) = fixture();
        let path = root.path().join("state.json");
        let original = StateStore::open_at(path.clone());
        assert_eq!(original.presets(), std::slice::from_ref(&preset));
        assert_eq!(original.connections().len(), 2);
        let no_presets = fs::read(path.with_extension("json.last-good")).unwrap();
        assert!(serde_json::from_slice::<Value>(&no_presets)
            .unwrap()
            .get("deploymentPresets")
            .is_none());
        let previous_path = root.path().join("old-state.json");
        fs::write(&previous_path, no_presets).unwrap();
        let old = StateStore::open_at(previous_path);
        assert!(old.recovery().is_none());
        assert!(old.presets().is_empty());
        assert_eq!(old.connections().len(), 2);
        let mut edited = preset.clone();
        edited.name = "Renamed".into();
        state.store().unwrap().save_presets(vec![edited]).unwrap();
        fs::write(&path, b"{invalid").unwrap();
        let recovered = StateStore::open_at(path);
        assert!(recovered.recovery().is_some());
        assert_eq!(recovered.presets(), &[preset]);
        assert_eq!(recovered.connections().len(), 2);
    });
}

#[test]
fn same_target_is_merged_once_and_subset_is_retained_across_restart() {
    crate::secrets::with_fake_credentials(|| {
        let (root, state, preset) = fixture();
        let path = root.path().join("work.json");
        let foreign = serde_json::json!({"vendor":"manual","settings":{"value":21}});
        fs::write(&path, serde_json::to_vec(&vec![foreign.clone()]).unwrap()).unwrap();
        let view = preview(&state, &preset.id).unwrap();
        let id = view.id.unwrap();
        assert_eq!(state.preset_reviews.lock().unwrap().0[&id].writes.len(), 3);
        let result = apply(
            &state,
            &id,
            Confirmations {
                confirmed: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(result.records.len(), 4);
        assert!(result
            .records
            .iter()
            .all(|record| record.status == DeploymentStatus::Applied));
        let groups: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(groups[0], foreign);
        assert_eq!(groups[1]["models"].as_array().unwrap().len(), 1);
        assert_eq!(groups[1]["models"][0]["id"], "code");
        assert_eq!(groups[2]["models"].as_array().unwrap().len(), 2);
        let reopened = StateStore::open_at(root.path().join("state.json"));
        assert_eq!(reopened.connections()[0].models.len(), 2);
        assert!(reopened
            .ownership()
            .iter()
            .any(|proof| proof.preset_model_ids == ["code"]));
        assert!(matches!(
            apply(&state, &id, Confirmations::default()),
            Err(AppError::PlanUnavailable)
        ));
    });
}

#[test]
fn changed_target_invalidates_the_whole_review_before_first_write() {
    crate::secrets::with_fake_credentials(|| {
        let (root, state, preset) = fixture();
        let id = preview(&state, &preset.id).unwrap().id.unwrap();
        fs::write(root.path().join("default.json"), b"[]").unwrap();
        assert!(matches!(
            apply(
                &state,
                &id,
                Confirmations {
                    confirmed: true,
                    ..Default::default()
                }
            ),
            Err(AppError::PlanChanged)
        ));
        assert!(!root.path().join("work.json").exists());
        assert!(!deployment::journal_path(&root.path().join("state.json")).exists());
        assert!(state.store().unwrap().ownership().is_empty());
    });
}
