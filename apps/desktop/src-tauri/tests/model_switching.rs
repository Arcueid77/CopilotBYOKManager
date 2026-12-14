//! Model-switching and preview coverage for all supported Copilot surface kinds:
//!
//! - VS Code Copilot consumes `chatLanguageModels.json` (verified in a
//!   temporary directory),
//! - Copilot CLI consumes the `COPILOT_PROVIDER_*` user environment
//!   (verified through the pure projection, never the real environment),
//! - the GitHub Copilot app stays behind its intentional read-only/manual
//!   boundary.
//! - JetBrains Copilot exposes enabled models through a manual BYOK runbook.
//!
//! These tests touch no real profile, registry, environment, or shell file.

use chrono::Utc;
use copilot_byok_manager_lib::adapters::{self, copilot_cli};
use copilot_byok_manager_lib::deployment::{
    self, ownership::TargetOwnership, PlanContext, PlanStore,
};
use copilot_byok_manager_lib::domain::{
    ApiProtocol, ClientKind, ClientStatus, ClientTarget, Connection, ModelCapabilities, ModelSpec,
    ProviderKind,
};
use copilot_byok_manager_lib::error::AppError;
use copilot_byok_manager_lib::transaction::Transaction;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

fn model(model_id: &str, enabled: bool) -> ModelSpec {
    ModelSpec {
        id: format!("id-{model_id}"),
        model_id: model_id.to_string(),
        name: format!("Model {model_id}"),
        enabled,
        capabilities: ModelCapabilities::default(),
    }
}

fn connection(model_id: &str) -> Connection {
    Connection {
        id: "switch-test".to_string(),
        name: "Switch Test".to_string(),
        enabled: true,
        base_url: "https://example.invalid/v1".to_string(),
        provider_kind: ProviderKind::Openai,
        protocol: ApiProtocol::ChatCompletions,
        headers: BTreeMap::new(),
        models: vec![model(model_id, true)],
        secret_ref: "connection:switch-test".to_string(),
        has_secret: true,
        secret_revision: 0,
        header_revision: 0,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    }
}

fn vscode_target(path: &Path) -> ClientTarget {
    ClientTarget {
        environment: None,
        registry_path: None,
        version: None,
        id: "vscode:stable:default".to_string(),
        kind: ClientKind::VsCodeCopilot,
        name: "Visual Studio Code · Default".to_string(),
        detail: "integration test target".to_string(),
        path: Some(path.to_string_lossy().to_string()),
        detected: true,
        supports_write: true,
        status: ClientStatus::Available,
        diagnostic: None,
    }
}

fn read_config(path: &Path) -> Value {
    let text = fs::read_to_string(path).expect("VS Code config");
    serde_json::from_str(&text).expect("config must stay valid JSON")
}

// Exercise the same guarded native-held plan and journal path as production,
// not the obsolete single-target write shortcut.
fn apply_fixture(
    connection: &Connection,
    target: &ClientTarget,
    proofs: &mut Vec<TargetOwnership>,
) {
    let context = PlanContext::new(
        "9b50b398-1d85-4acb-9104-51990542c21e",
        "fixture-state".into(),
        Some("pw-key"),
    )
    .with_ownership(proofs);
    let targets = std::slice::from_ref(target);
    let plan =
        adapters::preview_resolved(connection, std::slice::from_ref(&target.id), targets).unwrap();
    let mut plans = PlanStore::default();
    let preview = plans
        .insert(connection, Some("pw-key"), plan, targets, context.clone())
        .unwrap();
    let stored = plans.consume(&preview.id).unwrap();
    deployment::validate_plan(&stored, connection, targets, &context).unwrap();
    let path = Path::new(target.path.as_ref().unwrap()).with_file_name("fixture-journal.json");
    let mut tx = Transaction::begin(path, &preview.id, stored.writes).unwrap();
    tx.apply().unwrap();
    *proofs = stored.ownership_after;
    tx.complete().unwrap();
}

#[test]
fn switching_models_projects_every_supported_client() {
    let directory = tempfile::tempdir().expect("temp directory");
    let config = directory.path().join("chatLanguageModels.json");
    fs::write(
        &config,
        r#"[{"name":"Personal","vendor":"customendpoint","models":[{"id":"user/model"}]}]"#,
    )
    .expect("seed config");
    let target = vscode_target(&config);

    // Activate the connection with model-a on every surface.
    let mut connection = connection("upstream/model-a");
    let mut proofs = Vec::new();
    apply_fixture(&connection, &target, &mut proofs);
    let groups = read_config(&config);
    let rendered = serde_json::to_string(&groups).expect("serialize");
    assert!(rendered.contains("upstream/model-a"));
    assert!(rendered.contains("Personal"));

    let environment =
        copilot_cli::desired_environment(&connection, Some("pw-key")).expect("cli environment");
    assert_eq!(
        environment["COPILOT_MODEL"].as_deref(),
        Some("upstream/model-a")
    );

    // Switch the connection to model-b: every surface must follow.
    connection.models = vec![model("upstream/model-b", true)];

    apply_fixture(&connection, &target, &mut proofs);
    let groups = read_config(&config);
    let rendered = serde_json::to_string(&groups).expect("serialize");
    assert!(rendered.contains("upstream/model-b"));
    assert!(!rendered.contains("upstream/model-a"));
    // The user's own group survives every switch.
    assert!(rendered.contains("Personal"));

    // The rollback backup preserved the pre-CopilotBYOKManager configuration.
    let backup = fs::read_to_string(config.with_extension("json.copilot-byok-manager.bak"))
        .expect("rollback backup");
    assert!(backup.contains("Personal"));
    assert!(!backup.contains("upstream/model-b"));

    let environment =
        copilot_cli::desired_environment(&connection, Some("pw-key")).expect("cli environment");
    for name in [
        "COPILOT_MODEL",
        "COPILOT_PROVIDER_MODEL_ID",
        "COPILOT_PROVIDER_WIRE_MODEL",
    ] {
        assert_eq!(
            environment[name].as_deref(),
            Some("upstream/model-b"),
            "{name}"
        );
    }

    // The GitHub Copilot app refuses automated writes by design.
    let app_target = copilot_byok_manager_lib::adapters::github_app::discover_target();
    let error = adapters::github_app::apply(&connection, Some("pw-key"), &app_target)
        .expect_err("GitHub Copilot app must stay read-only");
    assert!(matches!(error, AppError::Unsupported(_)));
}

#[test]
fn a_plan_covers_every_client_kind_with_the_active_model() {
    let connection = connection("upstream/model-b");
    let root = tempfile::tempdir().unwrap();
    let vscode = vscode_target(&root.path().join("models.json"));
    let make = |id: &str, kind, writable| ClientTarget {
        environment: None,
        registry_path: None,
        version: None,
        id: id.into(),
        kind,
        name: id.into(),
        detail: "Synthetic preview target".into(),
        path: None,
        detected: true,
        supports_write: writable,
        status: if writable {
            ClientStatus::Available
        } else {
            ClientStatus::ReadOnly
        },
        diagnostic: None,
    };
    let targets = vec![
        vscode,
        make("copilot-cli:user-environment", ClientKind::CopilotCli, true),
        make(
            "github-copilot-app:local",
            ClientKind::GithubCopilotApp,
            false,
        ),
        make("jetbrains:fixture", ClientKind::JetBrainsCopilot, false),
    ];
    let plan = adapters::preview_resolved(
        &connection,
        &targets.iter().map(|t| t.id.clone()).collect::<Vec<_>>(),
        &targets,
    )
    .expect("deployment plan");

    assert_eq!(plan.connection_id, "switch-test");
    assert_eq!(plan.operations.len(), 4);
    assert!(plan
        .operations
        .iter()
        .any(|operation| operation.target_kind == ClientKind::CopilotCli));
    assert!(plan
        .operations
        .iter()
        .any(|operation| operation.target_kind == ClientKind::GithubCopilotApp));
    assert!(plan
        .operations
        .iter()
        .any(|operation| operation.target_kind == ClientKind::VsCodeCopilot));
    assert!(plan.operations.iter().any(|operation| operation.target_kind
        == ClientKind::JetBrainsCopilot
        && !operation.supported));
    for operation in &plan.operations {
        let rendered = format!("{} {}", operation.description, operation.changes.join(" "));
        if operation.target_kind == ClientKind::VsCodeCopilot {
            // VS Code previews the catalog count; the preceding integration
            // test verifies the exact active model in its native projection.
            assert!(rendered.contains("Publish 1 enabled model"));
            continue;
        }
        assert!(
            rendered.contains("upstream/model-b"),
            "operation must name the active model: {rendered}"
        );
    }
}
