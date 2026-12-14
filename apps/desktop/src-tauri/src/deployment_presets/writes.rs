use crate::adapters;
use crate::deployment::{ownership, StoredPlan};
use crate::domain::ClientKind;
use crate::error::{AppError, AppResult};
use crate::transaction::{self, PreparedWrite, Resource};
use std::collections::BTreeMap;

pub(super) fn combine(plans: &[StoredPlan], owner: &str) -> AppResult<Vec<PreparedWrite>> {
    let mut combined = BTreeMap::<String, (Option<ClientKind>, PreparedWrite)>::new();
    for plan in plans {
        for write in &plan.writes {
            let resource_id = ownership::resource_id(&write.resource);
            let kind = plan
                .ownership_after
                .iter()
                .find(|claim| {
                    claim.connection_id == plan.plan.connection_id
                        && claim.resource_id == resource_id
                })
                .map(|claim| claim.target_kind);
            let Some((previous_kind, accumulated)) = combined.get_mut(&write.resource.key()) else {
                combined.insert(write.resource.key(), (kind, write.clone()));
                continue;
            };
            if *previous_kind != kind
                || accumulated.resource != write.resource
                || accumulated.before != write.before
                || accumulated.restore_mode != write.restore_mode
                || accumulated.write_mode != write.write_mode
            {
                return Err(AppError::PlanChanged);
            }
            if accumulated.after == write.after || !write.changed() {
                continue;
            }
            if !accumulated.changed() {
                accumulated.after.clone_from(&write.after);
                continue;
            }
            let current = accumulated.after.as_deref();
            let reviewed = write.after.as_deref();
            let connection = &plan.plan.connection_id;
            let merged = match (kind, &write.resource) {
                (Some(ClientKind::VsCodeCopilot), Resource::File(path)) => {
                    adapters::vscode::merge_preset_projection(
                        path, current, reviewed, owner, connection,
                    )
                }
                (Some(ClientKind::CopilotCli), Resource::File(_) | Resource::WslFile(_)) => {
                    adapters::copilot_cli::provider_registry::merge_preset_projection(
                        current, reviewed, owner, connection,
                    )
                }
                (Some(ClientKind::JetBrainsCopilot), Resource::File(_) | Resource::WslFile(_)) => {
                    adapters::jetbrains::byok::merge_preset_projection(
                        current, reviewed, owner, connection,
                    )
                }
                _ => Err(AppError::OwnershipConflict),
            }?;
            accumulated.after = Some(merged);
        }
    }
    transaction::deduplicate(combined.into_values().map(|(_, write)| write).collect())
}
