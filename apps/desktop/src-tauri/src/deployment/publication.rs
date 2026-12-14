//! Current public configuration. Observations never grant write authority or
//! claim model selection, authentication, or a successful provider request.
use super::{ownership, projection::Projection};
use crate::domain::{ClientKind, ClientTarget, Connection, CredentialObservation, CredentialState};
use crate::{adapters, error::AppResult};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfiguredSource {
    pub connection_id: Option<String>,
    pub name: String,
    pub model_count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manual_deletion_id: Option<String>,
    #[serde(default)]
    pub sync_state: SyncState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy_comparison: Option<LegacyComparison>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub not_observed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_sync_phase: Option<crate::app_sync::Phase>,
    #[serde(skip)]
    structure: Option<(String, String)>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SyncState {
    Current,
    NeedsUpdate,
    LocallyModified,
    #[default]
    Unknown,
}

/// A direct comparison with saved settings when there is no three-way baseline.
/// This never verifies a credential value or establishes publication ownership.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LegacyComparison {
    MatchesSaved,
    DiffersFromSaved,
    SavedSettingsChanged,
}

impl ConfiguredSource {
    pub(crate) fn new(
        name: &str,
        connection_id: Option<&str>,
        model_count: usize,
    ) -> AppResult<Self> {
        if name.len() > 512 || model_count > 256 || name.chars().any(char::is_control) {
            return Err(crate::error::AppError::Config(
                "Unsupported provider display metadata".into(),
            ));
        }
        Ok(Self {
            name: crate::redact::redact_text(name),
            connection_id: connection_id
                .filter(|id| {
                    id.len() <= 160 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                })
                .map(str::to_owned),
            model_count: model_count as u32,
            manual_deletion_id: None,
            sync_state: SyncState::Unknown,
            legacy_comparison: None,
            not_observed: false,
            app_sync_phase: None,
            structure: None,
        })
    }

    pub(crate) fn unobserved(connection: &Connection) -> AppResult<Self> {
        let mut source = Self::new(&connection.name, Some(&connection.id), 0)?;
        source.not_observed = true;
        Ok(source)
    }

    pub(crate) fn set_structure(&mut self, owner: &str, structure: AppResult<Projection>) {
        self.structure = structure
            .and_then(|p| p.fingerprint())
            .ok()
            .map(|fp| (owner.into(), fp));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConfigurationState {
    Available,
    Unavailable,
    Unsupported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConfigurationIssue {
    ClientRunning,
    UnsafePermissions,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientConfiguration {
    pub target_id: String,
    pub state: ConfigurationState,
    pub sources: Vec<ConfiguredSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<ConfigurationIssue>,
    /// A catalog can be readable while publication to the same target is blocked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub write_blocker: Option<crate::domain::DeploymentBlocker>,
}

pub fn selection_notice(kind: ClientKind) -> &'static str {
    match kind {
        ClientKind::VsCodeCopilot => "请到客户端的模型选择器中选用刚发布的模型。",
        ClientKind::JetBrainsCopilot => {
            "重启相关 IDE 后，请到客户端的模型选择器中选用刚发布的模型。"
        }
        ClientKind::CopilotCli => {
            "供应商与模型已写入 providers.json；请启动新的 CLI 会话，在 /model 中选择模型。"
        }
        ClientKind::GithubCopilotApp => "重新启动 App，在模型选择器中选择刚同步的模型。",
    }
}

pub(crate) struct SyncCatalog<'a> {
    pub connections: &'a [Connection],
    pub owner: &'a str,
    pub proofs: &'a [ownership::TargetOwnership],
    pub credentials: &'a BTreeMap<String, CredentialObservation>,
}

impl SyncCatalog<'_> {
    pub(crate) fn connection(&self, id: &str) -> Option<&Connection> {
        self.connections.iter().find(|c| c.id == id)
    }

    fn unobserved_target(&self, target: &ClientTarget) -> Vec<ConfiguredSource> {
        self.proofs
            .iter()
            .filter(|proof| {
                proof.target_id == target.id
                    && proof.target_kind == target.kind
                    && proof.owner_id == self.owner
            })
            .filter_map(|proof| {
                ConfiguredSource::unobserved(self.connection(&proof.connection_id)?).ok()
            })
            .collect()
    }

    pub(crate) fn compare(
        &self,
        connection: &Connection,
        proof: &ownership::TargetOwnership,
        live: Option<&str>,
        desired: Option<&str>,
    ) -> (SyncState, Option<LegacyComparison>) {
        let Some(desired) = desired else {
            return (SyncState::Unknown, None);
        };
        if self.credentials.get(&connection.id).is_some_and(|c| {
            matches!(
                c.state,
                CredentialState::Unavailable
                    | CredentialState::Locked
                    | CredentialState::PermissionDenied
            )
        }) {
            return (SyncState::Unknown, None);
        }
        let (Some(baseline), Some(secret_revision)) = (
            proof.structure_fingerprint.as_deref(),
            proof.secret_revision,
        ) else {
            let comparison = live.map(|live| {
                if live != desired {
                    LegacyComparison::DiffersFromSaved
                } else if connection.updated_at > proof.deployed_at
                    && (connection.secret_revision > proof.secret_revision.unwrap_or_default()
                        || connection.header_revision > proof.header_revision.unwrap_or_default())
                {
                    LegacyComparison::SavedSettingsChanged
                } else {
                    LegacyComparison::MatchesSaved
                }
            });
            return (SyncState::Unknown, comparison);
        };
        let state = if live == Some(desired) {
            if connection.secret_revision == secret_revision
                && connection.header_revision == proof.header_revision.unwrap_or_default()
            {
                SyncState::Current
            } else {
                SyncState::NeedsUpdate
            }
        } else if live == Some(baseline) {
            SyncState::NeedsUpdate
        } else {
            SyncState::LocallyModified
        };
        (state, None)
    }

    fn reconcile_json(
        &self,
        kind: ClientKind,
        resource_id: &str,
        sources: &mut Vec<ConfiguredSource>,
    ) {
        let mut seen = HashSet::new();
        for proof in self.proofs.iter().filter(|p| {
            p.target_kind == kind
                && p.owner_id == self.owner
                && p.resource_id == resource_id
                && seen.insert(&p.connection_id)
        }) {
            let Some(connection) = self.connection(&proof.connection_id) else {
                continue;
            };
            let projected = proof.desired_connection(connection);
            let desired = match kind {
                ClientKind::VsCodeCopilot => adapters::vscode::desired_structure(&projected),
                ClientKind::JetBrainsCopilot => {
                    adapters::jetbrains::byok::desired_structure(&projected, self.owner)
                }
                ClientKind::CopilotCli => {
                    adapters::copilot_cli::provider_registry::desired_structure(
                        &projected, self.owner,
                    )
                }
                ClientKind::GithubCopilotApp => unreachable!(),
            }
            .ok();
            let mut matches = sources
                .iter_mut()
                .filter(|source| source.connection_id.as_deref() == Some(&connection.id));
            if let Some(source) = matches.next() {
                if matches.next().is_none() {
                    if let Some((_, fp)) = source
                        .structure
                        .take()
                        .filter(|(owner, _)| owner == self.owner)
                    {
                        (source.sync_state, source.legacy_comparison) =
                            self.compare(connection, proof, Some(&fp), desired.as_deref());
                    }
                }
            } else if let Ok(mut source) = ConfiguredSource::unobserved(connection) {
                (source.sync_state, source.legacy_comparison) =
                    self.compare(connection, proof, None, desired.as_deref());
                sources.push(source);
            }
        }
        for source in sources.iter_mut() {
            source.structure = None;
            if source
                .connection_id
                .as_deref()
                .is_some_and(|id| self.connection(id).is_none())
            {
                source.connection_id = None;
            }
        }
    }
}

pub(crate) fn observe(
    targets: &[ClientTarget],
    catalog: &SyncCatalog<'_>,
) -> Vec<ClientConfiguration> {
    // Read shared catalogs once. Audit/ownership fingerprints are not current state.
    let mut catalogs: HashMap<(ClientKind, String), AppResult<Vec<ConfiguredSource>>> =
        HashMap::new();
    targets
        .iter()
        .map(|target| {
            let mut result = ClientConfiguration {
                target_id: target.id.clone(),
                state: ConfigurationState::Unsupported,
                sources: Vec::new(),
                issue: None,
                write_blocker: None,
            };
            if !target.detected || !target.supports_write {
                result.sources = catalog.unobserved_target(target);
                return result;
            }
            let path = if let Some(remote) = target.wsl_file() {
                Some(remote.key())
            } else {
                match target.kind {
                    ClientKind::VsCodeCopilot => target.path.clone(),
                    ClientKind::JetBrainsCopilot => adapters::jetbrains::byok::store_path()
                        .ok()
                        .map(|p| p.to_string_lossy().into_owned()),
                    ClientKind::CopilotCli => adapters::copilot_cli::registry_for(target)
                        .ok()
                        .map(|path| path.to_string_lossy().into_owned()),
                    ClientKind::GithubCopilotApp => None,
                }
            };
            result.state = ConfigurationState::Unavailable;
            if let Some(path) = path {
                let sources = catalogs
                    .entry((target.kind, path.clone()))
                    .or_insert_with(|| {
                        let (resource, mut sources) = if let Some(remote) = target.wsl_file() {
                            let resource =
                                crate::transaction::Resource::WslFile(Box::new(remote.clone()));
                            let bytes = resource.read()?;
                            let sources = match target.kind {
                                ClientKind::CopilotCli => {
                                    adapters::copilot_cli::provider_registry::observe_bytes(
                                        bytes.as_deref(),
                                        catalog.connections,
                                        catalog.owner,
                                    )?
                                    .unwrap_or_default()
                                }
                                ClientKind::JetBrainsCopilot => {
                                    adapters::jetbrains::byok::observe_bytes(bytes.as_deref())?
                                }
                                _ => return Err(crate::error::AppError::PlanChanged),
                            };
                            (resource, sources)
                        } else {
                            match target.kind {
                                ClientKind::VsCodeCopilot | ClientKind::JetBrainsCopilot => {
                                    let path = Path::new(&path);
                                    let resource = crate::transaction::Resource::File(
                                        crate::safe_io::resource_path(path)?,
                                    );
                                    let sources = if target.kind == ClientKind::VsCodeCopilot {
                                        adapters::vscode::observe_current(path)?
                                    } else {
                                        adapters::jetbrains::byok::observe_current(path)?
                                    };
                                    (resource, sources)
                                }
                                ClientKind::CopilotCli => (
                                    adapters::copilot_cli::provider_registry::resource(Path::new(
                                        &path,
                                    ))?,
                                    adapters::copilot_cli::observe_current(
                                        Path::new(&path),
                                        catalog.connections,
                                        catalog.owner,
                                    )?,
                                ),
                                ClientKind::GithubCopilotApp => unreachable!(),
                            }
                        };
                        catalog.reconcile_json(
                            target.kind,
                            &ownership::resource_id(&resource),
                            &mut sources,
                        );
                        Ok(sources)
                    });
                if let Ok(sources) = sources {
                    result.sources = sources.clone();
                    result.state = ConfigurationState::Available;
                } else {
                    result.sources = catalog.unobserved_target(target);
                    if matches!(sources, Err(crate::error::AppError::Unsupported(_))) {
                        result.state = ConfigurationState::Unsupported;
                    }
                }
            }
            result
        })
        .collect()
}

#[cfg(test)]
mod tests;
