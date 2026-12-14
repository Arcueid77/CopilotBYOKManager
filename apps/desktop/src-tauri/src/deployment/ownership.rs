//! Durable ownership proof. A marker alone is never authority to replace data.
//! Resource identities and projections are hashed; materialized keys stay out of state.
use crate::domain::ClientKind;
use crate::error::{AppError, AppResult};
use crate::{fingerprint, transaction};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const MAX_OWNERSHIP_RECORDS: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetOwnership {
    pub owner_id: String,
    pub connection_id: String,
    pub target_id: String,
    pub target_kind: ClientKind,
    pub resource_id: String,
    pub projection_fingerprint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structure_fingerprint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_revision: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header_revision: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub preset_model_ids: Vec<String>,
    pub target_fingerprint: String,
    pub deployed_at: DateTime<Utc>,
}

impl TargetOwnership {
    pub(crate) fn desired_connection<'a>(
        &self,
        connection: &'a crate::domain::Connection,
    ) -> std::borrow::Cow<'a, crate::domain::Connection> {
        if self.preset_model_ids.is_empty() {
            return std::borrow::Cow::Borrowed(connection);
        }
        let mut subset = connection.clone();
        subset
            .models
            .retain(|model| self.preset_model_ids.contains(&model.model_id));
        std::borrow::Cow::Owned(subset)
    }
}

pub fn resource_id(resource: &transaction::Resource) -> String {
    fingerprint::bytes("owned-resource-v1", Some(resource.key().as_bytes()))
}

pub fn conflict() -> AppError {
    AppError::OwnershipConflict
}

/// Ownership identifies the group we may update; its old content is not an
/// immutable baseline. The new plan separately binds current before bytes.
pub fn verify_binding(
    records: &[TargetOwnership],
    owner_id: &str,
    connection_id: &str,
    resource: &str,
) -> AppResult<()> {
    if records.iter().any(|record| {
        record.owner_id == owner_id
            && record.connection_id == connection_id
            && record.resource_id == resource
    }) {
        Ok(())
    } else {
        Err(conflict())
    }
}

pub fn cli_projection(writes: &[transaction::PreparedWrite], after: bool) -> AppResult<String> {
    let mut values = writes
        .iter()
        .map(|write| {
            let bytes = if after { &write.after } else { &write.before };
            (
                resource_id(&write.resource),
                fingerprint::bytes("owned-value-v1", bytes.as_deref()),
            )
        })
        .collect::<Vec<_>>();
    values.sort();
    fingerprint::json("cli-owned-projection-v1", &values)
}

pub fn cli_resource_id() -> String {
    // CLI has a single physical user-environment projection, even with multiple logical consumers.
    fingerprint::bytes("owned-resource-v1", Some(b"copilot-cli:user-environment"))
}

pub fn validate(
    records: &[TargetOwnership],
    owner: &str,
    connections: &HashSet<String>,
) -> AppResult<()> {
    if records.len() > MAX_OWNERSHIP_RECORDS {
        return Err(AppError::InvalidInput(
            "Too many configuration ownership records".into(),
        ));
    }
    let mut identities = HashSet::new();
    for record in records {
        if record.owner_id != owner
            || !connections.contains(&record.connection_id.to_ascii_lowercase())
            || record.target_id.is_empty()
            || record.target_id.len() > 512
            || record.target_id.chars().any(char::is_control)
            || [
                &record.resource_id,
                &record.projection_fingerprint,
                &record.target_fingerprint,
            ]
            .iter()
            .copied()
            .chain(record.structure_fingerprint.iter())
            .any(|value| value.len() != 64 || !value.bytes().all(|b| b.is_ascii_hexdigit()))
            || !identities.insert((&record.target_id, &record.connection_id))
            || !crate::deployment_presets::valid_model_ids(&record.preset_model_ids)
            || (record.target_kind == ClientKind::GithubCopilotApp
                && record.target_id != crate::app_sync::TARGET_ID)
        {
            return Err(AppError::InvalidInput(
                "Invalid configuration ownership proof; read-only recovery is required".into(),
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn binding_requires_durable_identity_not_old_content() {
        let record = TargetOwnership {
            owner_id: "owner".into(),
            connection_id: "connection".into(),
            target_id: "target".into(),
            target_kind: ClientKind::VsCodeCopilot,
            resource_id: "resource".into(),
            projection_fingerprint: "old-content".into(),
            structure_fingerprint: None,
            secret_revision: None,
            header_revision: None,
            preset_model_ids: Vec::new(),
            target_fingerprint: "old-target".into(),
            deployed_at: Utc::now(),
        };
        assert!(verify_binding(&[], "owner", "connection", "resource").is_err());
        verify_binding(
            std::slice::from_ref(&record),
            "owner",
            "connection",
            "resource",
        )
        .unwrap();
        for (owner, connection, resource) in [
            ("foreign", "connection", "resource"),
            ("owner", "other", "resource"),
            ("owner", "connection", "copied"),
        ] {
            assert!(
                verify_binding(std::slice::from_ref(&record), owner, connection, resource).is_err()
            );
        }
    }
}
