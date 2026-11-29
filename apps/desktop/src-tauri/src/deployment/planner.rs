//! Immutable native-held reviewed intent. No caller can select a plan by targets.
use super::{fingerprint_target, fingerprint_target_with_writes, prepare_writes};
use crate::domain::{ClientTarget, Connection, DeploymentPlan};
use crate::error::{AppError, AppResult};
use crate::{fingerprint, validation};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{Duration, Instant};
use uuid::Uuid;

pub const PLAN_TTL: Duration = Duration::from_secs(15 * 60);
const MAX_PENDING_PLANS: usize = 32;
pub const MAX_PLAN_TARGETS: usize = 64;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PlanContext {
    pub(super) owner_id: String,
    state_revision: String,
    credential_revision: String,
    pub(crate) ownership: Vec<super::ownership::TargetOwnership>,
    pub(crate) app: Option<crate::app_sync::Approval>,
}

impl PlanContext {
    pub fn new(owner_id: &str, state_revision: String, secret: Option<&str>) -> Self {
        Self {
            owner_id: owner_id.to_string(),
            state_revision,
            credential_revision: fingerprint::bytes(
                "deployment-credential-v1",
                secret.map(str::as_bytes),
            ),
            ownership: Vec::new(),
            app: None,
        }
    }
    pub fn with_ownership(mut self, ownership: &[super::ownership::TargetOwnership]) -> Self {
        self.ownership = ownership.to_vec();
        self
    }
    pub fn with_app(mut self, approval: Option<crate::app_sync::Approval>) -> Self {
        self.app = approval;
        self
    }
}

#[derive(Clone)]
pub struct StoredPlan {
    pub plan: DeploymentPlan,
    pub writes: Vec<crate::transaction::PreparedWrite>,
    pub after_fingerprints: BTreeMap<String, String>,
    pub ownership_after: Vec<super::ownership::TargetOwnership>,
    context: PlanContext,
    connection_revision: String,
    operation_digest: String,
    expires_at: Instant,
    target_fingerprints: BTreeMap<String, String>,
}

#[derive(Default)]
pub struct PlanStore {
    plans: HashMap<String, StoredPlan>,
}

impl PlanStore {
    pub fn insert(
        &mut self,
        connection: &Connection,
        secret: Option<&str>,
        plan: DeploymentPlan,
        targets: &[ClientTarget],
        context: PlanContext,
    ) -> AppResult<DeploymentPlan> {
        self.insert_plan(connection, secret, plan, targets, context, false)
    }

    pub(crate) fn insert_review(
        &mut self,
        connection: &Connection,
        secret: Option<&str>,
        plan: DeploymentPlan,
        targets: &[ClientTarget],
        context: PlanContext,
    ) -> AppResult<DeploymentPlan> {
        self.insert_plan(connection, secret, plan, targets, context, true)
    }

    fn insert_plan(
        &mut self,
        connection: &Connection,
        secret: Option<&str>,
        mut plan: DeploymentPlan,
        targets: &[ClientTarget],
        mut context: PlanContext,
        isolate_blockers: bool,
    ) -> AppResult<DeploymentPlan> {
        let now = Instant::now();
        self.plans.retain(|_, stored| now < stored.expires_at);
        if self.plans.len() >= MAX_PENDING_PLANS {
            return Err(AppError::InvalidInput(
                "Too many pending previews; wait for expiry or apply a reviewed plan".into(),
            ));
        }
        validation::validate_connection(connection)?;
        if !connection.enabled && plan.purpose == crate::domain::DeploymentPurpose::Deploy {
            return Err(AppError::InvalidInput(
                "Enable this connection before publishing".into(),
            ));
        }
        validation::validate_api_key(secret)?;
        validate_shape(&plan, connection, targets)?;
        let mut fingerprints = BTreeMap::new();
        for operation in plan.operations.iter_mut().filter(|op| op.supported) {
            let target = targets
                .iter()
                .find(|target| target.id == operation.target_id)
                .ok_or(AppError::PlanChanged)?;
            match fingerprint_target(target) {
                Ok(value) => {
                    fingerprints.insert(target.id.clone(), value);
                }
                Err(error) if isolate_blockers => super::block(operation, &error, secret),
                Err(error) => return Err(error),
            }
        }
        let (writes, ownership_after) = prepare_writes(
            connection,
            secret,
            &mut plan,
            targets,
            &context,
            isolate_blockers,
        )?;
        if !plan
            .operations
            .iter()
            .any(|op| op.supported && op.target_kind == crate::domain::ClientKind::GithubCopilotApp)
        {
            context.app = None;
        }
        plan.app_scope_confirmation = context
            .app
            .as_ref()
            .is_some_and(|app| app.grant_epoch.is_some());
        plan.app_model_removals.clear();
        plan.app_storage_protection = None;
        for write in &writes {
            if let crate::transaction::Resource::AppSqlite(resource) = &write.resource {
                plan.app_storage_protection = resource.protection_scope();
                plan.app_model_removals.extend(
                    resource.removed_models(write.before.as_deref(), write.after.as_deref())?,
                );
            }
        }
        let mut after_fingerprints = BTreeMap::new();
        for operation in plan.operations.iter().filter(|op| op.supported) {
            let target = targets
                .iter()
                .find(|target| target.id == operation.target_id)
                .ok_or(AppError::PlanChanged)?;
            after_fingerprints.insert(
                target.id.clone(),
                fingerprint_target_with_writes(target, Some(&writes))?,
            );
        }
        let redact = |value: &str| crate::redact::redact_with_secret(value, secret);
        plan.connection_name = redact(&plan.connection_name);
        plan.app_model_removals
            .iter_mut()
            .for_each(|value| *value = redact(value));
        for operation in &mut plan.operations {
            operation.title = redact(&operation.title);
            operation.description = redact(&operation.description);
            operation
                .changes
                .iter_mut()
                .for_each(|value| *value = redact(value));
        }
        // IDs and timestamps are created here, never adopted from frontend data.
        plan.id = Uuid::new_v4().to_string();
        plan.created_at = chrono::Utc::now();
        let stored = StoredPlan {
            writes,
            after_fingerprints,
            ownership_after,
            connection_revision: fingerprint::json("deployment-connection-v1", connection)?,
            operation_digest: fingerprint::json("deployment-plan-v1", &plan)?,
            plan: plan.clone(),
            context,
            expires_at: now + PLAN_TTL,
            target_fingerprints: fingerprints,
        };
        self.plans.insert(plan.id.clone(), stored);
        Ok(plan)
    }

    pub fn consume(&mut self, plan_id: &str) -> AppResult<StoredPlan> {
        self.consume_at(plan_id, Instant::now())
    }

    pub(crate) fn discard_review(&mut self, plan_id: &str) {
        if plan_id.len() == 36
            && self.plans.get(plan_id).is_some_and(|review| {
                review.plan.purpose == crate::domain::DeploymentPurpose::Deploy
            })
        {
            self.plans.remove(plan_id);
        }
    }

    fn consume_at(&mut self, plan_id: &str, now: Instant) -> AppResult<StoredPlan> {
        if plan_id.len() != 36 || Uuid::parse_str(plan_id).is_err() {
            return Err(AppError::PlanUnavailable);
        }
        // Remove before expiry validation, authorization checks or any side effect.
        let stored = self
            .plans
            .remove(plan_id)
            .ok_or(AppError::PlanUnavailable)?;
        if now >= stored.expires_at {
            return Err(AppError::PlanUnavailable);
        }
        Ok(stored)
    }
}

fn validate_shape(
    plan: &DeploymentPlan,
    connection: &Connection,
    targets: &[ClientTarget],
) -> AppResult<()> {
    if plan.connection_id != connection.id
        || (plan.target_ids.is_empty()
            && plan.purpose != crate::domain::DeploymentPurpose::RevokeAndDelete)
        || plan.target_ids.len() > MAX_PLAN_TARGETS
        || plan.operations.len() != plan.target_ids.len()
    {
        return Err(AppError::PlanChanged);
    }
    let requested: HashSet<_> = plan.target_ids.iter().collect();
    let operations: HashSet<_> = plan
        .operations
        .iter()
        .map(|operation| &operation.target_id)
        .collect();
    if requested.len() != plan.target_ids.len() || requested != operations {
        return Err(AppError::PlanChanged);
    }
    for operation in plan.operations.iter().filter(|op| op.supported) {
        if !targets
            .iter()
            .any(|target| target.id == operation.target_id && target.kind == operation.target_kind)
        {
            return Err(AppError::PlanChanged);
        }
    }
    Ok(())
}

pub fn validate_plan(
    stored: &StoredPlan,
    connection: &Connection,
    targets: &[ClientTarget],
    context: &PlanContext,
) -> AppResult<()> {
    if Instant::now() >= stored.expires_at {
        return Err(AppError::PlanUnavailable);
    }
    if &stored.context != context
        || stored.connection_revision != fingerprint::json("deployment-connection-v1", connection)?
        || stored.operation_digest != fingerprint::json("deployment-plan-v1", &stored.plan)?
    {
        return Err(AppError::PlanChanged);
    }
    validate_shape(&stored.plan, connection, targets)?;
    for operation in stored.plan.operations.iter().filter(|op| op.supported) {
        let target = targets
            .iter()
            .find(|target| target.id == operation.target_id)
            .ok_or(AppError::PlanChanged)?;
        if stored.target_fingerprints.get(&target.id) != Some(&fingerprint_target(target)?) {
            return Err(AppError::PlanChanged);
        }
    }
    for write in &stored.writes {
        if write.resource.read()? != write.before {
            return Err(AppError::PlanChanged);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deployment::tests::{connection, plan, target};

    fn context() -> PlanContext {
        PlanContext::new("test-owner", "state-1".into(), Some("fixture-secret"))
    }

    #[test]
    fn expiry_is_fifteen_minutes_and_consumes_the_plan_at_the_boundary() {
        assert_eq!(PLAN_TTL.as_secs(), 900);
        let root = tempfile::tempdir().unwrap();
        let connection = connection();
        let target = target(&root.path().join("config.json"));
        let mut store = PlanStore::default();
        let plan = store
            .insert(
                &connection,
                None,
                plan(&connection, &target),
                &[target],
                context(),
            )
            .unwrap();
        let expiry = store.plans[&plan.id].expires_at;
        assert!(matches!(
            store.consume_at(&plan.id, expiry),
            Err(AppError::PlanUnavailable)
        ));
        assert!(store.plans.is_empty());
    }

    #[test]
    fn connection_content_credentials_owner_state_and_operation_changes_are_stale() {
        let root = tempfile::tempdir().unwrap();
        let connection = connection();
        let targets = [target(&root.path().join("config.json"))];
        let mut store = PlanStore::default();
        let plan = store
            .insert(
                &connection,
                None,
                plan(&connection, &targets[0]),
                &targets,
                context(),
            )
            .unwrap();
        let stored = store.consume(&plan.id).unwrap();
        validate_plan(&stored, &connection, &targets, &context()).unwrap();
        for changed in [
            PlanContext::new("different-owner", "state-1".into(), Some("fixture-secret")),
            PlanContext::new("test-owner", "state-2".into(), Some("fixture-secret")),
            PlanContext::new("test-owner", "state-1".into(), Some("rotated-secret")),
            PlanContext::new("test-owner", "state-1".into(), None),
        ] {
            assert!(matches!(
                validate_plan(&stored, &connection, &targets, &changed),
                Err(AppError::PlanChanged)
            ));
        }
        let mut changed = connection.clone();
        changed.base_url = "https://changed.invalid/v1".into();
        // A forged timestamp equality must not bypass full connection validation.
        assert!(matches!(
            validate_plan(&stored, &changed, &targets, &context()),
            Err(AppError::PlanChanged)
        ));
        let mut tampered = stored.clone();
        tampered.plan.operations[0].supported = false;
        assert!(matches!(
            validate_plan(&tampered, &connection, &targets, &context()),
            Err(AppError::PlanChanged)
        ));
        assert!(store.consume(&plan.id).is_err());
    }

    #[test]
    fn pending_plans_are_bounded_and_instances_do_not_share_ids() {
        let root = tempfile::tempdir().unwrap();
        let connection = connection();
        let targets = [target(&root.path().join("config.json"))];
        let mut store = PlanStore::default();
        for _ in 0..MAX_PENDING_PLANS {
            store
                .insert(
                    &connection,
                    None,
                    plan(&connection, &targets[0]),
                    &targets,
                    context(),
                )
                .unwrap();
        }
        assert!(store
            .insert(
                &connection,
                None,
                plan(&connection, &targets[0]),
                &targets,
                context()
            )
            .is_err());
        let id = store.plans.keys().next().unwrap().clone();
        assert!(PlanStore::default().consume(&id).is_err());
        store.discard_review(&id);
        assert!(store.consume(&id).is_err());
        assert!(store
            .insert(
                &connection,
                None,
                plan(&connection, &targets[0]),
                &targets,
                context()
            )
            .is_ok());
    }

    #[test]
    fn disabled_connections_cannot_publish_or_reuse_preview_but_can_revoke() {
        let root = tempfile::tempdir().unwrap();
        let mut connection = connection();
        let targets = [target(&root.path().join("config.json"))];
        let mut store = PlanStore::default();
        let preview = store
            .insert(
                &connection,
                None,
                plan(&connection, &targets[0]),
                &targets,
                context(),
            )
            .unwrap();
        let stored = store.consume(&preview.id).unwrap();
        connection.enabled = false;
        assert!(matches!(
            validate_plan(&stored, &connection, &targets, &context()),
            Err(AppError::PlanChanged)
        ));
        assert!(store
            .insert(
                &connection,
                None,
                plan(&connection, &targets[0]),
                &targets,
                context()
            )
            .is_err());
        assert!(!root.path().join("config.json").exists());
        let mut revoke = plan(&connection, &targets[0]);
        revoke.purpose = crate::domain::DeploymentPurpose::RevokeAndDelete;
        revoke.target_ids.clear();
        revoke.operations.clear();
        store
            .insert(&connection, None, revoke, &[], context())
            .unwrap();
    }
}
