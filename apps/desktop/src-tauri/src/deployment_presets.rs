//! A saved recipe has no write authority. Only a native review can publish it.
#[cfg(test)]
mod tests;
mod writes;

use crate::commands::{command_error, native_job, ManagedState};
use crate::deployment::{self, ownership::TargetOwnership, PlanContext, PlanStore, StoredPlan};
use crate::domain::{
    ApplyResult, ClientKind, ClientTarget, Connection, DeploymentPlan, DeploymentStatus,
};
use crate::error::{AppError, AppResult};
use crate::state::StateStore;
use crate::transaction::{Resource, Transaction};
use crate::write_lock::WriteLock;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::time::Instant;
use tauri::State;
use uuid::Uuid;

pub(crate) const MAX_PRESETS: usize = 32;
const MAX_MEMBERS: usize = 8;
const MAX_TARGETS: usize = 16;
const MAX_REVIEWS: usize = 4;
const MAX_REVIEW_BYTES: usize = 24 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PresetConnection {
    pub connection_id: String,
    /// Empty follows all enabled models. Explicit IDs remain bound to the preset.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub model_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeploymentPreset {
    pub id: String,
    pub name: String,
    pub connections: Vec<PresetConnection>,
    pub target_ids: Vec<String>,
    /// Portable hints for an imported recipe awaiting local target selection.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub target_kinds: Vec<ClientKind>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PresetInput {
    id: Option<String>,
    name: String,
    connections: Vec<PresetConnection>,
    target_ids: Vec<String>,
}

pub(crate) fn validate_presets(presets: &[DeploymentPreset]) -> AppResult<()> {
    let mut ids = HashSet::new();
    let mut names = HashSet::new();
    if presets.len() > MAX_PRESETS {
        return Err(invalid("Too many deployment presets"));
    }
    for preset in presets {
        if Uuid::parse_str(&preset.id).is_err()
            || !ids.insert(&preset.id)
            || !bounded(&preset.name, 160)
            || !names.insert(preset.name.trim().to_lowercase())
            || preset.connections.is_empty()
            || preset.connections.len() > MAX_MEMBERS
            || !unique_text(&preset.target_ids, MAX_TARGETS, 512)
            || preset.target_kinds.len() > 4
            || preset
                .target_kinds
                .iter()
                .enumerate()
                .any(|(i, kind)| preset.target_kinds[..i].contains(kind))
        {
            return Err(invalid("Invalid or duplicate deployment preset"));
        }
        let mut connections = HashSet::new();
        for entry in &preset.connections {
            crate::validation::validate_connection_id(&entry.connection_id)?;
            if !connections.insert(&entry.connection_id) || !valid_model_ids(&entry.model_ids) {
                return Err(invalid("Invalid or duplicate preset provider or model"));
            }
        }
    }
    Ok(())
}

fn bounded(text: &str, limit: usize) -> bool {
    !text.trim().is_empty() && text.len() <= limit && !text.chars().any(char::is_control)
}

fn unique_text(values: &[String], limit: usize, bytes: usize) -> bool {
    let mut seen = HashSet::new();
    values.len() <= limit
        && values
            .iter()
            .all(|id| bounded(id, bytes) && seen.insert(id))
}

pub(crate) fn valid_model_ids(values: &[String]) -> bool {
    unique_text(values, 128, 320)
}

fn invalid(message: &str) -> AppError {
    AppError::InvalidInput(message.into())
}

fn resolve(store: &StateStore, member: &PresetConnection) -> AppResult<Connection> {
    let mut connection = store.connection(&member.connection_id)?;
    if !connection.enabled {
        return Err(invalid(
            "Enable every provider selected by the preset before publishing",
        ));
    }
    if !member.model_ids.is_empty() {
        connection
            .models
            .retain(|model| model.enabled && member.model_ids.contains(&model.model_id));
        if connection.models.len() != member.model_ids.len() {
            return Err(invalid("A selected preset model is missing or disabled"));
        }
    }
    if connection.default_model().is_none() {
        return Err(invalid("Every preset provider needs an enabled model"));
    }
    Ok(connection)
}

#[tauri::command]
pub fn get_deployment_presets(
    state: State<'_, ManagedState>,
) -> Result<Vec<DeploymentPreset>, String> {
    state
        .store()
        .map(|store| store.presets().to_vec())
        .map_err(command_error)
}

#[tauri::command]
pub async fn save_deployment_preset(
    state: State<'_, ManagedState>,
    input: PresetInput,
) -> Result<DeploymentPreset, String> {
    let state = state.inner().clone();
    native_job(move || save(&state, input).map_err(command_error)).await
}

fn save(state: &ManagedState, input: PresetInput) -> AppResult<DeploymentPreset> {
    if input.target_ids.is_empty() || !unique_text(&input.target_ids, MAX_TARGETS, 512) {
        return Err(invalid("Select the local app instances for this preset"));
    }
    let existing_id = input.id;
    let id = existing_id
        .clone()
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    let _write = state.writes.lock().map_err(|_| AppError::Lock)?;
    let targets = crate::app_sync::targets(state);
    let mut kinds = Vec::new();
    for target_id in &input.target_ids {
        let target = find_target(&targets, target_id)?;
        if !kinds.contains(&target.kind) {
            kinds.push(target.kind);
        }
    }
    let mut store = state.store()?;
    let _lease = WriteLock::acquire(store.path())?;
    deployment::ensure_no_pending_journal(store.path())?;
    let preset = DeploymentPreset {
        id,
        name: input.name.trim().to_owned(),
        connections: input.connections,
        target_ids: input.target_ids,
        target_kinds: kinds,
    };
    validate_presets(std::slice::from_ref(&preset))?;
    for entry in &preset.connections {
        resolve(&store, entry)?;
    }
    let mut presets = store.presets().to_vec();
    if let Some(id) = existing_id {
        let saved = presets
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or(AppError::PlanChanged)?;
        *saved = preset.clone();
    } else {
        presets.push(preset.clone());
    }
    store.save_presets(presets)?;
    Ok(preset)
}

#[tauri::command]
pub async fn delete_deployment_preset(
    state: State<'_, ManagedState>,
    preset_id: String,
    confirmed: bool,
) -> Result<(), String> {
    let state = state.inner().clone();
    native_job(move || -> Result<(), String> {
        let result = (|| {
            if !confirmed {
                return Err(invalid("Confirm removal of the preset"));
            }
            let _write = state.writes.lock().map_err(|_| AppError::Lock)?;
            let mut store = state.store()?;
            let _lease = WriteLock::acquire(store.path())?;
            deployment::ensure_no_pending_journal(store.path())?;
            let mut presets = store.presets().to_vec();
            let index = presets
                .iter()
                .position(|preset| preset.id == preset_id)
                .ok_or(AppError::PlanChanged)?;
            presets.remove(index);
            store.save_presets(presets)
        })();
        result.map_err(command_error)
    })
    .await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewView {
    pub(crate) id: Option<String>,
    name: String,
    plans: Vec<DeploymentPlan>,
}

struct Review {
    preset: DeploymentPreset,
    plans: Vec<StoredPlan>,
    writes: Vec<crate::transaction::PreparedWrite>,
    expires_at: Instant,
}

#[derive(Default)]
pub(crate) struct Reviews(BTreeMap<String, Review>);

fn find_target<'a>(targets: &'a [ClientTarget], id: &str) -> AppResult<&'a ClientTarget> {
    targets
        .iter()
        .find(|target| target.id == id)
        .ok_or_else(|| {
            invalid(
                "A preset app instance was not found. Edit the preset to select local instances.",
            )
        })
}

fn find_preset<'a>(store: &'a StateStore, id: &str) -> AppResult<&'a DeploymentPreset> {
    store
        .presets()
        .iter()
        .find(|preset| preset.id == id)
        .ok_or(AppError::PlanUnavailable)
}

#[tauri::command]
pub async fn preview_deployment_preset(
    state: State<'_, ManagedState>,
    preset_id: String,
) -> Result<ReviewView, String> {
    let state = state.inner().clone();
    native_job(move || preview(&state, &preset_id).map_err(command_error)).await
}

pub(crate) fn preview(state: &ManagedState, id: &str) -> AppResult<ReviewView> {
    let _write = state.writes.lock().map_err(|_| AppError::Lock)?;
    let (preset, owner, revision, ownership, members) = {
        let store = state.store()?;
        deployment::ensure_no_pending_journal(store.path())?;
        let preset = find_preset(&store, id)?.clone();
        if preset.target_ids.is_empty() {
            return Err(invalid("Select local app instances for this preset"));
        }
        let members = preset
            .connections
            .iter()
            .map(|member| {
                let connection = resolve(&store, member)?;
                let secret = store.secret_for(&connection)?;
                Ok((connection, secret))
            })
            .collect::<AppResult<Vec<_>>>()?;
        (
            preset,
            store.installation_owner_id().to_owned(),
            store.revision()?,
            store.ownership().to_vec(),
            members,
        )
    };
    let targets = crate::app_sync::publication_targets(state, &preset.target_ids);
    for target_id in &preset.target_ids {
        find_target(&targets, target_id)?;
    }
    let mut plans = Vec::new();
    let mut prepared_bytes = 0;
    let mut planner = PlanStore::default();
    for ((connection, secret), entry) in members.into_iter().zip(&preset.connections) {
        let mut displayed = connection.clone();
        displayed.has_secret = secret.is_some();
        let mut plan = crate::adapters::preview_resolved(&displayed, &preset.target_ids, &targets)?;
        let app = crate::app_sync::commands::review_publication_approval(
            state,
            &connection,
            &mut plan,
            secret.as_deref(),
        )?;
        let app = if !entry.model_ids.is_empty()
            && app
                .as_ref()
                .is_some_and(|approval| approval.grant_epoch.is_none())
        {
            for op in plan
                .operations
                .iter_mut()
                .filter(|op| op.target_kind == ClientKind::GithubCopilotApp)
            {
                deployment::block(op, &AppError::Unsupported(
                    "Select all enabled models for an App provider with active background sync, or remove its sync scope first".into(),
                ), secret.as_deref());
            }
            None
        } else {
            app
        };
        let context = PlanContext::new(&owner, revision.clone(), secret.as_deref())
            .with_ownership(&ownership)
            .with_app(app);
        let view =
            planner.insert_review(&connection, secret.as_deref(), plan, &targets, context)?;
        let plan = planner.consume(&view.id)?;
        prepared_bytes += plan
            .writes
            .iter()
            .map(|write| {
                write.before.as_ref().map_or(0, Vec::len) + write.after.as_ref().map_or(0, Vec::len)
            })
            .sum::<usize>();
        if prepared_bytes > MAX_REVIEW_BYTES {
            return Err(invalid(
                "Preset rollback data is too large. Select fewer targets.",
            ));
        }
        plans.push(plan);
    }
    let mut view = ReviewView {
        id: None,
        name: crate::redact::redact_text(&preset.name),
        plans: plans.iter().map(|plan| plan.plan.clone()).collect(),
    };
    if plans
        .iter()
        .any(|plan| plan.plan.operations.iter().any(|op| !op.supported))
    {
        return Ok(view);
    }
    let writes = writes::combine(&plans, &owner)?;
    let mut reviews = state.preset_reviews.lock().map_err(|_| AppError::Lock)?;
    let now = Instant::now();
    reviews.0.retain(|_, entry| entry.expires_at > now);
    if reviews.0.len() >= MAX_REVIEWS {
        return Err(invalid("Too many pending preset previews"));
    }
    let plan_id = Uuid::new_v4().to_string();
    reviews.0.insert(
        plan_id.clone(),
        Review {
            preset,
            plans,
            writes,
            expires_at: now + deployment::PLAN_TTL,
        },
    );
    view.id = Some(plan_id);
    Ok(view)
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Confirmations {
    pub(crate) confirmed: bool,
    pub(crate) cli: bool,
    pub(crate) overwrite: bool,
    pub(crate) app_scope: bool,
    pub(crate) app_models: bool,
    pub(crate) app_recreation: bool,
    pub(crate) app_protection: bool,
}

fn check_confirmations(plans: &[StoredPlan], confirmed: &Confirmations) -> AppResult<()> {
    if !confirmed.confirmed {
        return Err(invalid("Confirm the reviewed publication"));
    }
    for member in plans {
        let plan = &member.plan;
        if (!confirmed.cli
            && plan
                .operations
                .iter()
                .any(|op| op.target_kind == ClientKind::CopilotCli))
            || (!confirmed.overwrite && plan.operations.iter().any(|op| op.overwrite_required))
            || (!confirmed.app_scope && plan.app_scope_confirmation)
            || (!confirmed.app_models && !plan.app_model_removals.is_empty())
            || (!confirmed.app_recreation && plan.app_recreates_provider)
            || (!confirmed.app_protection && plan.app_storage_protection.is_some())
        {
            return Err(invalid("Confirm each required change in the preset review"));
        }
    }
    Ok(())
}

#[tauri::command]
pub fn discard_deployment_preset(
    state: State<'_, ManagedState>,
    plan_id: String,
) -> Result<(), String> {
    state
        .preset_reviews
        .lock()
        .map_err(|_| command_error(AppError::Lock))?
        .0
        .remove(&plan_id);
    Ok(())
}

#[tauri::command]
pub async fn apply_deployment_preset(
    state: State<'_, ManagedState>,
    plan_id: String,
    confirmations: Confirmations,
) -> Result<ApplyResult, String> {
    let state = state.inner().clone();
    native_job(move || apply(&state, &plan_id, confirmations).map_err(command_error)).await
}

pub(crate) fn apply(
    state: &ManagedState,
    id: &str,
    confirmations: Confirmations,
) -> AppResult<ApplyResult> {
    let review = state
        .preset_reviews
        .lock()
        .map_err(|_| AppError::Lock)?
        .0
        .remove(id)
        .filter(|entry| entry.expires_at > Instant::now())
        .ok_or(AppError::PlanUnavailable)?;
    check_confirmations(&review.plans, &confirmations)?;
    let app_resources = review
        .writes
        .iter()
        .filter_map(|write| match &write.resource {
            Resource::AppSqlite(app) => Some(app),
            _ => None,
        })
        .collect::<Vec<_>>();
    let _activity = (!app_resources.is_empty()).then(|| state.app_sync.activity());
    let _write = state.writes.lock().map_err(|_| AppError::Lock)?;
    let path = state.store()?.path().to_path_buf();
    let _lease = WriteLock::acquire(&path)?;
    deployment::ensure_no_pending_journal(&path)?;
    let targets = crate::app_sync::publication_targets(state, &review.preset.target_ids);
    let (revision, owner, mut ownership, members) = {
        let store = state.store()?;
        if *find_preset(&store, &review.preset.id)? != review.preset {
            return Err(AppError::PlanChanged);
        }
        let members = review
            .preset
            .connections
            .iter()
            .map(|entry| {
                let connection = resolve(&store, entry)?;
                let secret = store.secret_for(&connection)?;
                Ok((connection, secret))
            })
            .collect::<AppResult<Vec<_>>>()?;
        (
            store.revision()?,
            store.installation_owner_id().to_owned(),
            store.ownership().to_vec(),
            members,
        )
    };
    let mut approvals = Vec::new();
    for ((connection, secret), plan) in members.iter().zip(&review.plans) {
        let approval = crate::app_sync::commands::approval_for_plan(
            state,
            connection,
            &plan.plan,
            plan.plan.app_scope_confirmation,
        )?;
        let context = PlanContext::new(&owner, revision.clone(), secret.as_deref())
            .with_ownership(&ownership)
            .with_app(approval.clone());
        deployment::validate_plan(plan, connection, &targets, &context)?;
        if let Some(approval) = approval {
            approvals.push((connection, approval));
        }
    }
    let expected = review
        .preset
        .target_ids
        .iter()
        .map(|target_id| {
            let target = find_target(&targets, target_id)?;
            Ok((
                target_id,
                deployment::fingerprint_target_with_writes(target, Some(&review.writes))?,
            ))
        })
        .collect::<AppResult<BTreeMap<_, _>>>()?;
    let grant = state.app_sync.reserve_preset_publication(
        &approvals
            .iter()
            .map(|(connection, approval)| (*connection, approval))
            .collect::<Vec<_>>(),
    )?;
    let authorize = |resource: &Resource| {
        state
            .app_sync
            .authorize_preset_publication(resource, grant.as_ref())
    };
    for write in &review.writes {
        authorize(&write.resource)?;
    }

    let mut tx = Transaction::begin(deployment::journal_path(&path), id, review.writes.clone())?;
    let writes = (|| {
        let mut protected = HashSet::new();
        for resource in &app_resources {
            if resource.protection_scope().is_some() && protected.insert(&resource.target.database)
            {
                resource
                    .protect_storage(|| authorize(&Resource::AppSqlite((*resource).clone())))?;
            }
        }
        tx.apply_checked(confirmations.app_models, &authorize)?;
        for write in &review.writes {
            if write.resource.read()? != write.after {
                return Err(AppError::PlanChanged);
            }
        }
        for (target_id, fingerprint) in &expected {
            if deployment::fingerprint_target(find_target(&targets, target_id)?)? != *fingerprint {
                return Err(AppError::PlanChanged);
            }
        }
        Ok(())
    })();

    let failed = writes.is_err();
    if failed {
        tx.rollback()?;
    }
    let detail = if failed {
        "Preset publication failed; attempted configuration changes were restored"
    } else {
        "Preset configuration was applied and verified"
    };
    let mut records = Vec::new();
    for (plan, member) in review.plans.iter().zip(&review.preset.connections) {
        let connection_id = &plan.plan.connection_id;
        if !failed {
            let replacements = plan
                .ownership_after
                .iter()
                .filter(|proof| &proof.connection_id == connection_id);
            let written = plan
                .writes
                .iter()
                .map(|write| deployment::ownership::resource_id(&write.resource))
                .collect::<HashSet<_>>();
            ownership.retain(|proof| &proof.connection_id != connection_id);
            ownership.extend(replacements.cloned().map(|mut proof: TargetOwnership| {
                if written.contains(&proof.resource_id) {
                    proof.preset_model_ids.clone_from(&member.model_ids);
                }
                if let Some(fingerprint) = expected.get(&proof.target_id) {
                    proof.target_fingerprint.clone_from(fingerprint);
                }
                proof
            }));
        }
        for operation in &plan.plan.operations {
            let status = if failed {
                DeploymentStatus::Failed
            } else {
                DeploymentStatus::Applied
            };
            let mut record = crate::commands::record(&plan.plan, operation, status, detail.into());
            record.plan_id = id.into();
            if !failed {
                record.target_fingerprint = expected.get(&operation.target_id).cloned();
                record.detail.push_str("; ");
                record
                    .detail
                    .push_str(deployment::publication::selection_notice(
                        operation.target_kind,
                    ));
            }
            records.push(record);
        }
    }
    let recorded = (|| {
        #[cfg(feature = "local-e2e")]
        crate::test_support::fault("audit")?;
        state
            .store()?
            .commit_deployment(records.clone(), ownership, None)
    })();
    if let Err(error) = recorded {
        tx.rollback()?;
        return Err(error);
    }
    if failed {
        tx.clear()?;
    } else {
        tx.complete()?;
    }
    if !failed && !app_resources.is_empty() {
        state.app_sync.resume_after_publication();
    }
    if !failed
        && targets.iter().any(|target| {
            target.kind == ClientKind::CopilotCli && expected.contains_key(&target.id)
        })
    {
        if let Some(warning) = crate::adapters::copilot_cli::notify_environment() {
            log::warn!("{warning}");
        }
    }
    Ok(ApplyResult {
        plan_id: id.into(),
        records,
        connection_deleted: false,
        credential_cleanup_warning: None,
    })
}
