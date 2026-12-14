//! Scoped App configuration writes and native-only rollback snapshots.
pub(super) mod build;
pub(crate) mod import;
pub(crate) mod manual;
mod provider_settings;
mod rows;
mod schema;
mod security;
pub(crate) mod target;
#[cfg(all(test, windows))]
mod test_permissions;

use crate::{
    deployment::ownership::{self, TargetOwnership},
    domain::Connection as Provider,
    error::{AppError, AppResult},
};
use rusqlite::{limits::Limit, Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use target::Target;
#[cfg(test)]
thread_local! {static FAIL_ACK:std::cell::Cell<bool>=const {std::cell::Cell::new(false)};}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AppResource {
    pub target: Target,
    pub provider_id: String,
    pub owner_id: String,
    pub connection_id: String,
    pub consent_revision: String,
    pub revoke: bool,
    #[serde(skip)]
    protection: Option<security::Protection>,
}

pub(crate) fn open_readonly(path: &std::path::Path) -> AppResult<Connection> {
    target::no_pending_wal(path)?;
    let mut uri = url::Url::from_file_path(path).map_err(|_| AppError::PlanChanged)?;
    uri.set_query(Some("mode=ro&immutable=1"));
    let db = Connection::open_with_flags(
        uri.as_str(),
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(schema::sql_error)?;
    configure(&db)?;
    Ok(db)
}
fn configure(db: &Connection) -> AppResult<()> {
    db.busy_timeout(std::time::Duration::from_millis(750))
        .map_err(schema::sql_error)?;
    db.set_limit(Limit::SQLITE_LIMIT_LENGTH, 1024 * 1024)
        .map_err(schema::sql_error)?;
    db.set_limit(Limit::SQLITE_LIMIT_SQL_LENGTH, 65536)
        .map_err(schema::sql_error)?;
    db.set_limit(Limit::SQLITE_LIMIT_ATTACHED, 0)
        .map_err(schema::sql_error)?;
    db.set_limit(Limit::SQLITE_LIMIT_VARIABLE_NUMBER, 32)
        .map_err(schema::sql_error)?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA foreign_keys=ON;")
        .map_err(schema::sql_error)?;
    Ok(())
}

impl AppResource {
    pub(crate) fn protection_scope(&self) -> Option<crate::domain::AppStorageProtection> {
        self.protection.as_ref().map(|plan| plan.scope)
    }

    pub(crate) fn protect_storage(&self, authorize: impl Fn() -> AppResult<()>) -> AppResult<()> {
        if let Some(plan) = &self.protection {
            self.target.verify_for_review()?;
            authorize()?;
            plan.apply(&self.target.database, authorize)?;
        }
        Ok(())
    }

    pub fn key(&self) -> String {
        let value = format!(
            "app-sqlite:{}:{}:{}:{}:{}:{}",
            self.target.database.display(),
            self.target.identity,
            self.target.schema,
            // Keep the v0.2.3 physical key for existing durable ownership.
            "1.1.25", // historical resource-key component, independent of executable version
            self.target.binary.display(),
            self.provider_id
        );
        #[cfg(windows)]
        {
            value.to_lowercase()
        }
        #[cfg(not(windows))]
        {
            value
        }
    }
    pub fn read(&self) -> AppResult<Option<Vec<u8>>> {
        if !rows::valid_provider_id(&self.provider_id)
            || self.provider_id != rows::provider_id(&self.owner_id, &self.connection_id)?
        {
            return Err(AppError::PlanChanged);
        }
        let _guard = self.target.verify_for_review()?;
        let db = open_readonly(&self.target.database)?;
        self.target.check_schema(&db)?;
        rows::read(&db, &self.provider_id, self.target.format)?
            .map(|p| p.bytes())
            .transpose()
    }
    pub fn removed_models(
        &self,
        before: Option<&[u8]>,
        after: Option<&[u8]>,
    ) -> AppResult<Vec<String>> {
        let before = before.map(rows::Projection::decode).transpose()?;
        let after = after.map(rows::Projection::decode).transpose()?;
        let mut removed = rows::removed(before.as_ref(), after.as_ref());
        if let Some(before) = &before {
            let (_, headers) = before.setting_fields()?;
            for model in &mut removed {
                *model = crate::redact::redact_text(model);
                for value in headers.values() {
                    *model = crate::redact::redact_with_secret(model, Some(value));
                    if let Some(key) = crate::provider_import::bearer_key(value) {
                        *model = crate::redact::redact_with_secret(model, Some(key));
                    }
                }
            }
        }
        Ok(removed)
    }
    pub fn write(
        &self,
        expected: Option<&[u8]>,
        after: Option<&[u8]>,
        allow_removal: bool,
        authorize: impl Fn() -> AppResult<()>,
    ) -> AppResult<()> {
        if self.provider_id != rows::provider_id(&self.owner_id, &self.connection_id)? {
            return Err(AppError::PlanChanged);
        }
        let before = expected.map(rows::Projection::decode).transpose()?;
        let desired = after.map(rows::Projection::decode).transpose()?;
        if !allow_removal && !rows::removed(before.as_ref(), desired.as_ref()).is_empty() {
            return Err(AppError::Unsupported(
                "Review removed models after selecting another model in Copilot App".into(),
            ));
        }
        write_transaction(&self.target, authorize, |transaction, format| {
            let current = rows::read(transaction, &self.provider_id, format)?
                .map(|p| p.bytes())
                .transpose()?;
            if current.as_deref() != expected {
                return Err(AppError::PlanChanged);
            }
            rows::write(
                transaction,
                &self.provider_id,
                before.as_ref(),
                desired.as_ref(),
                format,
            )?;
            let written = rows::read(transaction, &self.provider_id, format)?
                .map(|p| p.bytes())
                .transpose()?;
            if written.as_deref() != after {
                return Err(AppError::Config(
                    "Copilot App owned-row verification failed".into(),
                ));
            }
            Ok(())
        })
    }
}

fn write_transaction(
    target: &Target,
    authorize: impl Fn() -> AppResult<()>,
    update: impl FnOnce(&rusqlite::Transaction<'_>, schema::Format) -> AppResult<()>,
) -> AppResult<()> {
    let _guard = target.verify()?;
    target::no_pending_wal(&target.database)?;
    let mut db = Connection::open_with_flags(
        &target.database,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(schema::sql_error)?;
    configure(&db)?;
    let transaction = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(schema::sql_error)?;
    let schema = target.check_schema(&transaction)?;
    schema::guard_references(&transaction, &schema.references)?;
    authorize()?;
    update(&transaction, schema.format)?;
    target::ensure_closed(&target.binary)?;
    if security::path_identity(&target.database)? != target.identity {
        return Err(AppError::PlanChanged);
    }
    // Recheck sidecar ACLs and consent immediately before the transaction commits.
    let _final_guard = security::open_guard(&target.database)?;
    authorize()?;
    transaction.commit().map_err(|_| {
        AppError::Config("Copilot App commit outcome requires read-only reconciliation".into())
    })?;
    #[cfg(test)]
    if FAIL_ACK.with(|flag| flag.replace(false)) {
        return Err(AppError::Config(
            "Injected interruption after App commit".into(),
        ));
    }
    Ok(())
}

pub fn resource(
    target: &Target,
    owner: &str,
    connection: &str,
    consent_revision: String,
    revoke: bool,
) -> AppResult<AppResource> {
    Ok(AppResource {
        target: target.clone(),
        provider_id: rows::provider_id(owner, connection)?,
        owner_id: owner.into(),
        connection_id: connection.into(),
        consent_revision,
        revoke,
        protection: None,
    })
}

pub(crate) fn bound_proof<'a>(
    records: &'a [TargetOwnership],
    owner: &str,
    connection: &str,
    resource_id: &str,
) -> Option<&'a TargetOwnership> {
    records.iter().find(|proof| {
        proof.target_kind == crate::domain::ClientKind::GithubCopilotApp
            && proof.target_id == crate::app_sync::TARGET_ID
            && proof.owner_id == owner
            && proof.connection_id == connection
            && proof.resource_id == resource_id
    })
}

pub fn prepare(
    connection: &Provider,
    secret: Option<&str>,
    owner: &str,
    records: &[TargetOwnership],
    target: &Target,
    consent_revision: String,
    revoke: bool,
) -> AppResult<(crate::transaction::PreparedWrite, Option<String>)> {
    prepare_inner(
        connection,
        secret,
        owner,
        records,
        target,
        consent_revision,
        if revoke {
            WriteMode::Revoke
        } else {
            WriteMode::Sync
        },
    )
}

pub(crate) fn prepare_reviewed(
    connection: &Provider,
    secret: Option<&str>,
    owner: &str,
    records: &[TargetOwnership],
    target: &Target,
    consent_revision: String,
) -> AppResult<(crate::transaction::PreparedWrite, Option<String>)> {
    prepare_inner(
        connection,
        secret,
        owner,
        records,
        target,
        consent_revision,
        WriteMode::Publish,
    )
}

#[derive(Clone, Copy)]
enum WriteMode {
    Revoke,
    Sync,
    Publish,
}

fn prepare_inner(
    connection: &Provider,
    secret: Option<&str>,
    owner: &str,
    records: &[TargetOwnership],
    target: &Target,
    consent_revision: String,
    mode: WriteMode,
) -> AppResult<(crate::transaction::PreparedWrite, Option<String>)> {
    let revoke = matches!(mode, WriteMode::Revoke);
    if !revoke && connection.has_secret && secret.is_none() {
        return Err(AppError::Secret(
            "The selected provider key is unavailable in the manager credential store".into(),
        ));
    }
    let mut app_resource = resource(target, owner, &connection.id, consent_revision, revoke)?;
    let _guard = if matches!(mode, WriteMode::Publish) {
        let guard = target.verify_for_review()?;
        app_resource.protection = security::review_protection(&target.database)?;
        guard
    } else {
        target.verify()?
    };
    let physical = crate::transaction::Resource::AppSqlite(Box::new(app_resource.clone()));
    let resource_id = ownership::resource_id(&physical);
    let db = open_readonly(&target.database)?;
    target.check_schema(&db)?;
    let has_row = rows::provider_present(&db, &app_resource.provider_id)?;
    let proof = bound_proof(records, owner, &connection.id, &resource_id);
    if has_row && proof.is_none() {
        return Err(ownership::conflict());
    }
    if revoke && proof.is_none() {
        return Err(ownership::conflict());
    }
    let before_rows = rows::read(&db, &app_resource.provider_id, target.format)?;
    let before = before_rows
        .as_ref()
        .map(rows::Projection::bytes)
        .transpose()?;
    if let (Some(proof), Some(bytes)) = (proof, before.as_deref()) {
        if crate::fingerprint::bytes("app-owned-rows-v1", Some(bytes))
            != proof.projection_fingerprint
            && (!matches!(mode, WriteMode::Publish)
                || proof.structure_fingerprint.is_none()
                || rows::foreign_models(&db, &app_resource.provider_id)? != 0)
        {
            return Err(ownership::conflict());
        }
    }
    let after = if revoke {
        None
    } else {
        Some(
            rows::desired(
                connection,
                secret,
                &app_resource.provider_id,
                before_rows.as_ref(),
                target.format,
            )?
            .bytes()?,
        )
    };
    if let Some(bytes) = &after {
        rows::check_collisions(&db, &rows::Projection::decode(bytes)?)?;
    }
    let projection = after
        .as_deref()
        .map(|bytes| crate::fingerprint::bytes("app-owned-rows-v1", Some(bytes)));
    Ok((
        crate::transaction::PreparedWrite {
            resource: physical,
            before,
            after,
            restore_mode: None,
            write_mode: None,
        },
        projection,
    ))
}

pub(crate) fn publication_change(
    write: &crate::transaction::PreparedWrite,
) -> AppResult<crate::deployment::projection::Change> {
    let before = write
        .before
        .as_deref()
        .map(rows::Projection::decode)
        .transpose()?;
    let after = write
        .after
        .as_deref()
        .map(rows::Projection::decode)
        .transpose()?;
    let headers = |projection: Option<&rows::Projection>| -> AppResult<_> {
        let mut headers = projection
            .map(rows::Projection::setting_fields)
            .transpose()?
            .map_or_else(std::collections::BTreeMap::new, |(_, headers)| headers);
        let key_name = headers
            .keys()
            .find(|key| key.eq_ignore_ascii_case("authorization"))
            .cloned();
        let credential = key_name.and_then(|key| headers.remove(&key));
        Ok((headers, credential))
    };
    let (old_headers, old_key) = headers(before.as_ref())?;
    let (new_headers, new_key) = headers(after.as_ref())?;
    Ok(crate::deployment::projection::Change {
        before: before
            .as_ref()
            .map(rows::Projection::structure)
            .transpose()?,
        after: after
            .as_ref()
            .map(rows::Projection::structure)
            .transpose()?,
        before_claim: write
            .before
            .as_deref()
            .map(|bytes| crate::fingerprint::bytes("app-owned-rows-v1", Some(bytes))),
        legacy_before_claim: None,
        credential_changed: old_key != new_key,
        headers_changed: before.is_some() && after.is_some() && old_headers != new_headers,
    })
}

pub(crate) struct ObservedConfiguration {
    pub target: Target,
    pub sources: Vec<crate::deployment::publication::ConfiguredSource>,
    pub write_blocker: Option<crate::domain::DeploymentBlocker>,
}

pub(crate) fn observe_configuration(
    catalog: &crate::deployment::publication::SyncCatalog<'_>,
    saved_target: Option<&Target>,
    sync_enabled: bool,
) -> AppResult<ObservedConfiguration> {
    use crate::{
        app_sync::Phase,
        deployment::publication::{ConfiguredSource, SyncState},
    };
    let snapshot = target::open_catalog(saved_target, sync_enabled)?;
    let target = &snapshot.target;
    let db = &snapshot.db;
    let private = snapshot.access == security::StorageAccess::Private;
    let compare_owned = sync_enabled && saved_target.is_some_and(|old| old.same_scope(target));
    let mut bindings = std::collections::BTreeMap::new();
    let mut owned = std::collections::BTreeMap::new();
    for proof in catalog.proofs.iter().filter(|proof| {
        proof.target_kind == crate::domain::ClientKind::GithubCopilotApp
            && proof.target_id == crate::app_sync::TARGET_ID
            && proof.owner_id == catalog.owner
    }) {
        let resource = resource(
            target,
            catalog.owner,
            &proof.connection_id,
            "0".repeat(64),
            false,
        )?;
        let id = ownership::resource_id(&crate::transaction::Resource::AppSqlite(Box::new(
            resource.clone(),
        )));
        if id == proof.resource_id {
            owned.insert(resource.provider_id.clone(), proof.connection_id.clone());
            bindings.insert(resource.provider_id, proof);
        }
    }
    let mut sources = import::provider_catalog(db, target, &owned, private && sync_enabled)?;
    for (id, proof) in bindings {
        let Some(connection) = catalog.connection(&proof.connection_id) else {
            continue;
        };
        let observed = sources.contains_key(&id);
        let source = match sources.entry(id.clone()) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(ConfiguredSource::unobserved(connection)?)
            }
        };
        if !compare_owned {
            continue;
        }
        let compared = (|| -> AppResult<_> {
            let live = rows::read_for_catalog(db, &id, target.format)?;
            if observed != live.is_some() {
                return Err(ownership::conflict());
            }
            let key = connection
                .has_secret
                .then_some(crate::deployment::projection::KEY_PRESENT);
            let projected = proof.desired_connection(connection);
            let desired = rows::desired(&projected, key, &id, live.as_ref(), target.format).ok();
            let removed = desired
                .as_ref()
                .is_some_and(|desired| !rows::removed(live.as_ref(), Some(desired)).is_empty());
            let structure = |projection: &rows::Projection| projection.structure()?.fingerprint();
            let live = live.as_ref().map(structure).transpose()?;
            let desired = desired.as_ref().map(structure).transpose()?;
            let (sync, legacy) =
                catalog.compare(connection, proof, live.as_deref(), desired.as_deref());
            let phase = match sync {
                _ if !observed || removed || desired.is_none() => Some(Phase::ReviewRequired),
                SyncState::Current => Some(Phase::SyncedConfiguration),
                SyncState::NeedsUpdate => Some(Phase::PendingSync),
                SyncState::LocallyModified => Some(Phase::Conflict),
                SyncState::Unknown => None,
            };
            Ok((sync, legacy, phase))
        })();
        let (sync, legacy, phase) =
            compared.unwrap_or((SyncState::Unknown, None, Some(Phase::Conflict)));
        source.sync_state = sync;
        source.legacy_comparison = legacy;
        source.app_sync_phase = phase;
    }
    target::ensure_closed(&target.binary)?;
    target::no_pending_wal(&target.database)?;
    let can_publish = private
        || (sync_enabled && cfg!(windows) && security::review_protection(&target.database).is_ok());
    let write_blocker =
        (!can_publish).then_some(crate::domain::DeploymentBlocker::UnsafeClientPermissions);
    Ok(ObservedConfiguration {
        target: snapshot.target,
        sources: sources.into_values().collect(),
        write_blocker,
    })
}

pub fn observed_source(resource: &AppResource) -> AppResult<Option<(String, usize)>> {
    use rusqlite::OptionalExtension;
    let _guard = resource.target.verify()?;
    if resource.provider_id != rows::provider_id(&resource.owner_id, &resource.connection_id)? {
        return Err(AppError::PlanChanged);
    }
    let db = open_readonly(&resource.target.database)?;
    resource.target.check_schema(&db)?;
    let name:Option<String>=db.query_row("SELECT CASE WHEN length(CAST(name AS BLOB))<=512 THEN name END FROM model_providers WHERE id=?1",[&resource.provider_id],|r|r.get(0)).optional().map_err(schema::sql_error)?;
    name.map(|name| {
        let count: i64 = db
            .query_row(
                "SELECT count(*) FROM provider_models WHERE provider_id=?1 AND substr(id,1,?2)=?3",
                rusqlite::params![
                    resource.provider_id,
                    resource.provider_id.len() as i64 + 3,
                    format!("{}-m-", resource.provider_id)
                ],
                |r| r.get(0),
            )
            .map_err(schema::sql_error)?;
        if count > 256 || name.chars().any(char::is_control) {
            return Err(AppError::Unsupported(
                "Unsupported App provider display metadata".into(),
            ));
        }
        Ok((name, count as usize))
    })
    .transpose()
}

pub fn validate_input(connection: &Provider) -> AppResult<()> {
    let mut candidate = connection.clone();
    candidate.has_secret = false;
    rows::desired(
        &candidate,
        None,
        &rows::provider_id("preview", &connection.id)?,
        None,
        schema::Format::V1,
    )
    .map(|_| ())
}

pub fn check_owned(
    target: &Target,
    owner: &str,
    connection: &str,
    records: &[TargetOwnership],
) -> AppResult<()> {
    let resource = resource(target, owner, connection, "0".repeat(64), false)?;
    let id = ownership::resource_id(&crate::transaction::Resource::AppSqlite(Box::new(
        resource.clone(),
    )));
    let proof = bound_proof(records, owner, connection, &id);
    let bytes = resource.read()?;
    match (proof, bytes) {
        (None, None) => Ok(()),
        (Some(_), None) => Err(AppError::AppProviderRemoved),
        (Some(proof), Some(bytes))
            if proof.projection_fingerprint
                == crate::fingerprint::bytes("app-owned-rows-v1", Some(&bytes)) =>
        {
            Ok(())
        }
        _ => Err(ownership::conflict()),
    }
}

#[cfg(test)]
pub(crate) mod tests;
