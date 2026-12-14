use crate::domain::{
    ClientKind, ClientTarget, Connection, DeploymentBlocker, DeploymentOperation, DeploymentPlan,
};
use crate::error::{AppError, AppResult};
use crate::{adapters, safe_io, transaction};
#[cfg(test)]
use chrono::Utc;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
pub fn recovery_resources(
    registered: &[PathBuf],
    environments: &[crate::target_registration::Environment],
) -> AppResult<Vec<transaction::Resource>> {
    let mut resources = adapters::copilot_cli::recovery_resources(registered);
    let remote = adapters::wsl::discover()
        .into_iter()
        .chain(environments.iter().filter_map(|entry| entry.target().ok()));
    for target in remote.filter(|target| target.supports_write) {
        if let Some(file) = target.wsl_file() {
            resources.push(transaction::Resource::WslFile(Box::new(file.clone())));
        } else if let Ok(path) = adapters::copilot_cli::registry_for(&target) {
            resources.push(transaction::Resource::File(path));
        }
    }
    // Recovery must work even after an IDE/plugin is removed; only the dedicated
    // native-owned BYOK path is allowed, never paths read from a journal.
    resources.extend(adapters::jetbrains::byok::observed_resources()?);
    for target in adapters::discover_all() {
        if target.kind == ClientKind::VsCodeCopilot && target.detected {
            if let Some(path) = target.path {
                let path = safe_io::resource_path(Path::new(&path))?;
                resources.push(transaction::Resource::File(safe_io::resource_path(
                    &path.with_extension("json.copilot-byok-manager.bak"),
                )?));
                resources.push(transaction::Resource::File(path));
            }
        }
    }
    Ok(resources)
}

#[cfg(test)]
use std::fs;

pub mod ownership;
mod planner;
pub(crate) mod projection;
pub mod publication;
pub use planner::{validate_plan, PlanContext, PlanStore, StoredPlan, PLAN_TTL};
#[cfg(test)]
mod ownership_tests;

pub(super) fn prepare_writes(
    connection: &Connection,
    secret: Option<&str>,
    plan: &mut DeploymentPlan,
    targets: &[ClientTarget],
    context: &PlanContext,
    isolate_blockers: bool,
) -> AppResult<(
    Vec<transaction::PreparedWrite>,
    Vec<ownership::TargetOwnership>,
)> {
    let mut writes = Vec::new();
    let mut ownership_after = context.ownership.clone();
    let revoke = plan.purpose.is_revocation();
    plan.app_recreates_provider = false;
    for operation in &mut plan.operations {
        let target = targets
            .iter()
            .find(|value| value.id == operation.target_id)
            .ok_or_else(|| AppError::InvalidInput("Deployment target disappeared".into()))?;
        if !operation.supported {
            continue;
        }
        let prepared = prepare_target(
            connection,
            secret,
            target,
            context,
            revoke,
            isolate_blockers,
        );
        let (prepared, resource_id, projection, change) = match prepared {
            Ok(value) => value,
            Err(error) if isolate_blockers => {
                block(operation, &error, secret);
                continue;
            }
            Err(error) => return Err(error),
        };
        let proof = context.ownership.iter().find(|proof| {
            proof.target_kind == target.kind
                && proof.owner_id == context.owner_id
                && proof.resource_id == resource_id
                && proof.connection_id == connection.id
        });
        let structure_fingerprint = change
            .as_ref()
            .and_then(|change| change.after.as_ref())
            .map(projection::Projection::fingerprint)
            .transpose()?;
        if let Some(change) = change {
            let mut diff =
                projection::Projection::diff(change.before.as_ref(), change.after.as_ref());
            diff.credential_changed |= change.credential_changed
                || (!revoke
                    && proof
                        .and_then(|p| p.secret_revision)
                        .is_some_and(|revision| revision != connection.secret_revision));
            diff.settings_changed |= change.headers_changed;
            if diff == Default::default() && change.before_claim != projection {
                diff.settings_changed = true;
            }
            // Native-only full claims also protect credential-only or opaque
            // edits the dashboard intentionally cannot compare.
            operation.overwrite_required = !revoke
                && proof.is_some_and(|proof| {
                    !change.matches_claim(&proof.projection_fingerprint)
                        && change.before_claim != projection
                });
            if !revoke
                && target.kind == ClientKind::GithubCopilotApp
                && diff.provider_added
                && proof.is_some()
            {
                plan.app_recreates_provider = true;
                // The existing recreation confirmation covers the absent row.
                operation.overwrite_required = false;
            }
            operation.diff = Some(diff);
        }
        ownership_after.retain(|proof| {
            if target.kind == ClientKind::CopilotCli {
                return !(proof.target_kind == ClientKind::CopilotCli
                    && proof.connection_id == connection.id
                    && (proof.resource_id == resource_id
                        || (prepared.len() > 1
                            && proof.resource_id == ownership::cli_resource_id())));
            }
            !(proof.resource_id == resource_id
                && proof.connection_id == connection.id
                && (target.kind != ClientKind::JetBrainsCopilot || proof.target_id == target.id))
        });
        if let Some(projection_fingerprint) = projection {
            let deployed_at = chrono::Utc::now();
            // Update the baseline on existing consumers of the shared catalog
            // even when the user reviewed only one of its instances.
            for proof in ownership_after.iter_mut().filter(|proof| {
                proof.resource_id == resource_id && proof.connection_id == connection.id
            }) {
                proof.projection_fingerprint = projection_fingerprint.clone();
                proof.structure_fingerprint = structure_fingerprint.clone();
                proof.secret_revision = Some(connection.secret_revision);
                proof.header_revision = Some(connection.header_revision);
                proof.preset_model_ids.clear();
                proof.deployed_at = deployed_at;
            }
            ownership_after.push(ownership::TargetOwnership {
                owner_id: context.owner_id.clone(),
                connection_id: connection.id.clone(),
                target_id: target.id.clone(),
                target_kind: target.kind,
                resource_id,
                projection_fingerprint,
                structure_fingerprint,
                secret_revision: Some(connection.secret_revision),
                header_revision: Some(connection.header_revision),
                preset_model_ids: Vec::new(),
                target_fingerprint: fingerprint_target_with_writes(target, Some(&prepared))?,
                deployed_at,
            });
        }
        let changed = prepared.iter().filter(|write| write.changed()).count();
        if !revoke && target.kind == ClientKind::CopilotCli {
            if let Some(id) =
                adapters::copilot_cli::model_selection_id(connection, &context.owner_id)?
            {
                operation
                    .changes
                    .push(format!("CLI model selection ID: {id}"));
            }
            if prepared
                .iter()
                .any(|w| w.resource.key() != prepared[0].resource.key())
            {
                operation.changes.push("Remove this Connection's durably owned legacy environment route in the same transaction; open a new terminal afterward".into());
            }
        }
        operation.changes.push(format!(
            "{changed} physical resource(s) require changes; identical data is not rewritten"
        ));
        writes.extend(prepared);
    }
    Ok((transaction::deduplicate(writes)?, ownership_after))
}

pub(crate) fn block(operation: &mut DeploymentOperation, error: &AppError, secret: Option<&str>) {
    operation.supported = false;
    operation.requires_restart = false;
    operation.changes.clear();
    operation.description = crate::redact::redact_with_secret(&error.to_string(), secret);
    operation.blocker = Some(match error {
        AppError::AppRunning | AppError::AppExitUnverified => DeploymentBlocker::ClientRunning,
        AppError::OwnershipConflict | AppError::AppProviderReferenced => {
            DeploymentBlocker::ConfigurationConflict
        }
        AppError::UnsafeAppPermissions => DeploymentBlocker::UnsafeClientPermissions,
        AppError::AppCompatibility(_) | AppError::Unsupported(_) => {
            DeploymentBlocker::UnsupportedClientFormat
        }
        _ => DeploymentBlocker::ConfigurationUnavailable,
    });
}

type PreparedTarget = (
    Vec<transaction::PreparedWrite>,
    String,
    Option<String>,
    Option<projection::Change>,
);

fn prepare_target(
    connection: &Connection,
    secret: Option<&str>,
    target: &ClientTarget,
    context: &PlanContext,
    revoke: bool,
    review_app_drift: bool,
) -> AppResult<PreparedTarget> {
    let writable = target.supports_write || (revoke && target.kind == ClientKind::GithubCopilotApp);
    if !target.detected || !writable {
        return Err(AppError::Unsupported("Target is not writable".into()));
    }
    let prepared = match target.kind {
        ClientKind::VsCodeCopilot => {
            let path =
                Path::new(target.path.as_deref().ok_or_else(|| {
                    AppError::Config("Missing VS Code configuration path".into())
                })?);
            let (write, projection) = adapters::vscode::prepare_owned(
                connection,
                secret,
                path,
                &context.owner_id,
                &context.ownership,
                revoke,
            )?;
            let resource_id = ownership::resource_id(&write.resource);
            let mut prepared = Vec::new();
            if write.changed() {
                if let Some(before) = &write.before {
                    if let Some(backup) = adapters::vscode::original_backup(path, before)? {
                        prepared.push(backup);
                    }
                }
            }
            let change = adapters::vscode::publication_change(&write, path, connection)?;
            prepared.push(write);
            (prepared, resource_id, projection, Some(change))
        }
        ClientKind::CopilotCli => {
            let (writes, resource, projection) = adapters::copilot_cli::prepare_owned(
                target,
                connection,
                secret,
                &context.owner_id,
                &context.ownership,
                revoke,
            )?;
            let change = (resource != ownership::cli_resource_id())
                .then(|| {
                    adapters::copilot_cli::provider_registry::publication_change(
                        &writes[0],
                        &context.owner_id,
                        connection,
                    )
                })
                .transpose()?;
            (writes, resource, projection, change)
        }
        ClientKind::JetBrainsCopilot => {
            // Native metadata must still match the reviewed schema/target.
            let (write, projection) = if let Some(file) = target.wsl_file() {
                adapters::jetbrains::byok::prepare_resource(
                    transaction::Resource::WslFile(Box::new(file.clone())),
                    connection,
                    secret,
                    &context.owner_id,
                    &context.ownership,
                    revoke,
                )?
            } else {
                adapters::jetbrains::ensure_writable(target)?;
                adapters::jetbrains::byok::prepare_owned(
                    connection,
                    secret,
                    &context.owner_id,
                    &context.ownership,
                    revoke,
                )?
            };
            let resource_id = ownership::resource_id(&write.resource);
            let change = adapters::jetbrains::byok::publication_change(
                &write,
                &context.owner_id,
                connection,
            )?;
            (vec![write], resource_id, projection, Some(change))
        }
        ClientKind::GithubCopilotApp => {
            let approval = context.app.as_ref().ok_or(AppError::PlanChanged)?;
            if approval.revoke != revoke {
                return Err(AppError::PlanChanged);
            }
            let (write, projection) = if review_app_drift && !revoke {
                adapters::github_app::sqlite::prepare_reviewed(
                    connection,
                    secret,
                    &context.owner_id,
                    &context.ownership,
                    &approval.target,
                    approval.consent_revision.clone(),
                )?
            } else {
                adapters::github_app::sqlite::prepare(
                    connection,
                    secret,
                    &context.owner_id,
                    &context.ownership,
                    &approval.target,
                    approval.consent_revision.clone(),
                    revoke,
                )?
            };
            let resource_id = ownership::resource_id(&write.resource);
            let change = adapters::github_app::sqlite::publication_change(&write)?;
            (vec![write], resource_id, projection, Some(change))
        }
    };
    Ok(prepared)
}

pub fn fingerprint_target(target: &ClientTarget) -> AppResult<String> {
    fingerprint_target_with_writes(target, None)
}

pub(super) fn fingerprint_target_with_writes(
    target: &ClientTarget,
    writes: Option<&[transaction::PreparedWrite]>,
) -> AppResult<String> {
    let mut hash = Sha256::new();
    hash.update(
        serde_json::to_vec(target)
            .map_err(|_| AppError::Config("Cannot fingerprint target".into()))?,
    );
    if target.kind == ClientKind::CopilotCli
        && target.detected
        && target.supports_write
        && target.environment.is_none()
    {
        hash.update(adapters::copilot_cli::routing_fingerprint(target)?.as_bytes());
    }
    if target.kind == ClientKind::JetBrainsCopilot && target.environment.is_none() {
        hash.update(adapters::jetbrains::target_fingerprint(target)?.as_bytes());
    }
    let resources = if let Some(file) = target.wsl_file().filter(|_| target.supports_write) {
        vec![transaction::Resource::WslFile(Box::new(file.clone()))]
    } else {
        match target.kind {
            ClientKind::CopilotCli if target.detected && target.supports_write => {
                adapters::copilot_cli::observed_resources(target)?
            }
            ClientKind::VsCodeCopilot if target.detected && target.environment.is_none() => {
                vec![transaction::Resource::File(safe_io::resource_path(
                    Path::new(
                        target
                            .path
                            .as_deref()
                            .ok_or_else(|| AppError::Config("Missing target path".into()))?,
                    ),
                )?)]
            }
            ClientKind::JetBrainsCopilot if target.detected && target.supports_write => {
                adapters::jetbrains::byok::observed_resources()?
            }
            _ => Vec::new(),
        }
    };
    for resource in resources {
        hash.update(resource.key().as_bytes());
        let bytes = match writes.and_then(|writes| {
            writes
                .iter()
                .find(|write| write.resource.key() == resource.key())
        }) {
            Some(write) => write.after.clone(),
            None => resource.read()?,
        };
        match bytes {
            Some(bytes) => {
                hash.update([1]);
                hash.update(bytes);
            }
            None => hash.update([0]),
        }
    }
    Ok(format!("{:x}", hash.finalize()))
}

pub fn journal_path(state_path: &Path) -> PathBuf {
    state_path.with_file_name("deployment-journal.json")
}

pub fn recovery_required(state_path: &Path) -> bool {
    // Broken links and unreadable journal paths also block writes.
    std::fs::symlink_metadata(journal_path(state_path))
        .map(|_| true)
        .unwrap_or_else(|error| error.kind() != std::io::ErrorKind::NotFound)
}

pub fn ensure_no_pending_journal(state_path: &Path) -> AppResult<()> {
    if recovery_required(state_path) {
        return Err(AppError::Config(
            "An interrupted deployment requires recovery; managed writes are disabled".into(),
        ));
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::domain::{ApiProtocol, ClientStatus, ModelCapabilities, ModelSpec, ProviderKind};
    use std::collections::BTreeMap;

    pub(crate) fn connection() -> Connection {
        let now = Utc::now();
        Connection {
            id: "one".to_string(),
            name: "One".to_string(),
            enabled: true,
            base_url: "https://example.invalid/v1".to_string(),
            provider_kind: ProviderKind::Openai,
            protocol: ApiProtocol::ChatCompletions,
            headers: BTreeMap::new(),
            models: vec![ModelSpec {
                id: "model".to_string(),
                model_id: "model-a".to_string(),
                name: "Model A".to_string(),
                enabled: true,
                capabilities: ModelCapabilities::default(),
            }],
            secret_ref: "connection:one".to_string(),
            has_secret: true,
            secret_revision: 0,
            header_revision: 0,
            created_at: now,
            updated_at: now,
        }
    }

    pub(crate) fn target(path: &Path) -> ClientTarget {
        ClientTarget {
            environment: None,
            registry_path: None,
            version: None,
            id: "vscode:test".to_string(),
            kind: ClientKind::VsCodeCopilot,
            name: "VS Code test".to_string(),
            detail: "test".to_string(),
            path: Some(path.to_string_lossy().to_string()),
            detected: true,
            supports_write: true,
            status: ClientStatus::Available,
            diagnostic: None,
        }
    }

    pub(super) fn plan(connection: &Connection, target: &ClientTarget) -> DeploymentPlan {
        DeploymentPlan {
            id: "plan".to_string(),
            purpose: crate::domain::DeploymentPurpose::Deploy,
            connection_id: connection.id.clone(),
            connection_name: connection.name.clone(),
            target_ids: vec![target.id.clone()],
            operations: vec![crate::domain::DeploymentOperation {
                id: "op".to_string(),
                target_id: target.id.clone(),
                target_kind: target.kind,
                title: "test".to_string(),
                description: "test".to_string(),
                changes: vec![],
                supported: true,
                blocker: None,
                diff: None,
                overwrite_required: false,
                requires_restart: false,
            }],
            created_at: Utc::now(),
            app_model_removals: Vec::new(),
            app_scope_confirmation: false,
            app_recreates_provider: false,
            app_storage_protection: None,
        }
    }

    #[test]
    fn stored_plan_is_one_shot() {
        let directory = tempfile::tempdir().expect("temp");
        let path = directory.path().join("config.json");
        fs::write(&path, b"[]").expect("seed");
        let connection = connection();
        let target = target(&path);
        let plan = plan(&connection, &target);
        let mut store = PlanStore::default();
        let reviewed = store
            .insert(
                &connection,
                None,
                plan.clone(),
                std::slice::from_ref(&target),
                PlanContext::new("test-owner", "state".into(), None),
            )
            .expect("insert");
        assert_eq!(
            store.consume(&reviewed.id).expect("consume").plan.id,
            reviewed.id
        );
        assert!(store.consume(&reviewed.id).is_err());
    }

    #[test]
    fn json5_preview_errors_never_echo_own_or_foreign_config_secrets() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("models.json");
        let connection = connection();
        let target = target(&path);
        for source in [
            "[{apiKey:'SYNTHETIC-OWN-SECRET',broken:}]",
            "[{unusualCredential:'SYNTHETIC-FOREIGN-SECRET',broken:}]",
            "[{apiKey:'SYNTHETIC-MULTILINE-\\\nSECRET',broken:}]",
            "[{name:'SYNTHETIC-PRIVATE-TEXT',broken:}]",
        ] {
            fs::write(&path, source).unwrap();
            let error = PlanStore::default()
                .insert(
                    &connection,
                    Some("SYNTHETIC-OWN-SECRET"),
                    plan(&connection, &target),
                    std::slice::from_ref(&target),
                    PlanContext::new("test-owner", "state".into(), Some("SYNTHETIC-OWN-SECRET")),
                )
                .unwrap_err();
            let frontend_error = crate::redact::redact_text(&error.to_string());
            assert!(!frontend_error.contains("SYNTHETIC"), "{frontend_error}");
            assert!(frontend_error.contains("preview again"));
            assert_eq!(fs::read_to_string(&path).unwrap(), source);
        }
    }

    #[cfg(any(windows, unix))]
    fn directory_alias(destination: &Path, alias: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(destination, alias).unwrap();
        #[cfg(windows)]
        {
            // A test-only junction needs no symlink privilege. Arguments are
            // separate, bounded temporary paths; no real profile is involved.
            assert!(std::process::Command::new("cmd.exe")
                .args(["/C", "mklink", "/J"])
                .arg(alias)
                .arg(destination)
                .output()
                .unwrap()
                .status
                .success());
        }
    }

    #[cfg(any(windows, unix))]
    fn unlink_directory_alias(alias: &Path) {
        #[cfg(windows)]
        fs::remove_dir(alias).unwrap();
        #[cfg(unix)]
        fs::remove_file(alias).unwrap();
    }

    #[cfg(any(windows, unix))]
    #[test]
    fn production_preview_rejects_linked_parents_before_canonicalization() {
        let root = tempfile::tempdir().unwrap();
        let outside = root.path().join("outside");
        fs::create_dir(&outside).unwrap();
        let alias = root.path().join("alias");
        directory_alias(&outside, &alias);
        let path = alias.join("models.json");
        let connection = connection();
        let target = target(&path);
        let preview = PlanStore::default().insert(
            &connection,
            None,
            plan(&connection, &target),
            std::slice::from_ref(&target),
            PlanContext::new("test-owner", "state".into(), None),
        );
        let read = safe_io::read_optional(&path, 1024);
        let write = safe_io::write_private(&path, b"must not escape");
        let lease = safe_io::Lease::acquire(&alias.join("write.lock"));
        unlink_directory_alias(&alias);
        assert!(preview.is_err());
        assert!(read.is_err());
        assert!(write.is_err());
        assert!(lease.is_err());
        assert_eq!(fs::read_dir(outside).unwrap().count(), 0);
    }

    #[cfg(any(windows, unix))]
    #[test]
    fn production_apply_rejects_parent_substitution_after_preview_and_journal() {
        let root = tempfile::tempdir().unwrap();
        let managed = root.path().join("managed");
        let outside = root.path().join("outside");
        fs::create_dir(&managed).unwrap();
        fs::create_dir(&outside).unwrap();
        let path = managed.join("models.json");
        fs::write(&path, b"[]").unwrap();
        fs::write(outside.join("models.json"), b"[]").unwrap();
        let connection = connection();
        let target = target(&path);
        let mut plans = PlanStore::default();
        let context = PlanContext::new("test-owner", "state".into(), None);
        let reviewed = plans
            .insert(
                &connection,
                None,
                plan(&connection, &target),
                std::slice::from_ref(&target),
                context.clone(),
            )
            .unwrap();
        let stored = plans.consume(&reviewed.id).unwrap();
        let mut transaction = transaction::Transaction::begin(
            root.path().join("journal.json"),
            &reviewed.id,
            stored.writes.clone(),
        )
        .unwrap();
        fs::rename(&managed, root.path().join("original")).unwrap();
        directory_alias(&outside, &managed);
        let validate = validate_plan(&stored, &connection, &[target], &context);
        let begin = transaction::Transaction::begin(
            root.path().join("other-journal.json"),
            &reviewed.id,
            stored.writes,
        );
        let apply = transaction.apply();
        unlink_directory_alias(&managed);
        assert!(validate.is_err());
        assert!(begin.is_err());
        assert!(apply.is_err());
        assert_eq!(fs::read(outside.join("models.json")).unwrap(), b"[]");
        assert_eq!(fs::read_dir(outside).unwrap().count(), 1);
        assert_eq!(
            fs::read(root.path().join("original/models.json")).unwrap(),
            b"[]"
        );
    }

    #[test]
    fn target_change_after_preview_is_rejected() {
        let directory = tempfile::tempdir().expect("temp");
        let path = directory.path().join("config.json");
        fs::write(&path, b"[]").expect("seed");
        let connection = connection();
        let target = target(&path);
        let plan = plan(&connection, &target);
        let mut store = PlanStore::default();
        let reviewed = store
            .insert(
                &connection,
                None,
                plan.clone(),
                std::slice::from_ref(&target),
                PlanContext::new("test-owner", "state".into(), None),
            )
            .expect("insert");
        fs::write(&path, b"[1]").expect("external change");
        let stored = store.consume(&reviewed.id).expect("consume");
        assert!(validate_plan(
            &stored,
            &connection,
            &[target],
            &PlanContext::new("test-owner", "state".into(), None)
        )
        .is_err());
    }

    #[test]
    fn prepared_output_fingerprint_never_adopts_a_later_external_edit() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("config.json");
        fs::write(&path, b"[]").unwrap();
        let connection = connection();
        let target = target(&path);
        let mut plans = PlanStore::default();
        let reviewed = plans
            .insert(
                &connection,
                None,
                plan(&connection, &target),
                std::slice::from_ref(&target),
                PlanContext::new("test-owner", "state".into(), None),
            )
            .unwrap();
        let stored = plans.consume(&reviewed.id).unwrap();
        let expected = stored.after_fingerprints[&target.id].clone();
        let mut transaction = transaction::Transaction::begin(
            root.path().join("journal.json"),
            &reviewed.id,
            stored.writes,
        )
        .unwrap();
        transaction.apply().unwrap();
        assert_eq!(fingerprint_target(&target).unwrap(), expected);
        fs::write(&path, b"[{\"external\":true}]").unwrap();
        assert_ne!(fingerprint_target(&target).unwrap(), expected);
        assert!(transaction.rollback().is_err());
        assert_eq!(fs::read(&path).unwrap(), b"[{\"external\":true}]");
    }
}
