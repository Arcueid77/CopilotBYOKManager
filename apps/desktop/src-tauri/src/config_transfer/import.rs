use super::format::{name_key, Bundle, PortableProvider};
use super::{TransferError, TransferResult};
use crate::commands::ManagedState;
use crate::deployment_presets::{DeploymentPreset, PresetConnection};
use crate::domain::{ApiProtocol, Connection, CredentialState};
use crate::state::{next_revision, StateStore};
use crate::{fingerprint, secrets};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use uuid::Uuid;
use zeroize::Zeroizing;

pub(super) struct Review {
    pub(super) id: String,
    revision: String,
    bundle: Bundle,
    expires_at: Instant,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewView {
    pub(super) id: String,
    providers: Vec<ProviderReview>,
    presets: Vec<PresetReview>,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Conflict {
    None,
    SameName,
    MultipleMatches,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProviderReview {
    name: String,
    endpoint: String,
    protocol: ApiProtocol,
    models: usize,
    includes_key: bool,
    conflict: Conflict,
    keep_key_allowed: bool,
    local_credential: Option<CredentialState>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PresetReview {
    name: String,
    providers: Vec<usize>,
    name_conflict: bool,
}

fn matches<'a>(
    connections: &'a [Connection],
    provider: &PortableProvider,
) -> (Conflict, Option<&'a Connection>) {
    let name = name_key(&provider.name);
    let mut matching = connections
        .iter()
        .filter(|candidate| name_key(&candidate.name) == name);
    match (matching.next(), matching.next()) {
        (Some(_), Some(_)) => (Conflict::MultipleMatches, None),
        (Some(matched), None) => (Conflict::SameName, Some(matched)),
        _ => (Conflict::None, None),
    }
}

fn local_credential(connection: &Connection) -> CredentialState {
    secrets::observe_reference(&connection.secret_ref).state
}

fn can_keep_key(
    provider: &PortableProvider,
    existing: &Connection,
    credential: CredentialState,
) -> bool {
    credential == CredentialState::Missing || provider.same_destination(existing)
}

pub(super) fn review(state: &ManagedState, bundle: Bundle) -> TransferResult<ReviewView> {
    bundle.validate()?;
    let store = state.store()?;
    let revision = store.revision()?;
    let id = Uuid::new_v4().to_string();
    let view = ReviewView {
        id: id.clone(),
        providers: bundle
            .providers
            .iter()
            .map(|provider| {
                let (conflict, existing) = matches(store.connections(), provider);
                let credential = existing.map(local_credential);
                ProviderReview {
                    name: crate::redact::redact_text(&provider.name),
                    endpoint: crate::redact::redact_text(&provider.base_url),
                    protocol: provider.protocol,
                    models: provider.models.len(),
                    includes_key: provider.key.is_some(),
                    conflict,
                    keep_key_allowed: existing.zip(credential).is_none_or(
                        |(matched, credential)| can_keep_key(provider, matched, credential),
                    ),
                    local_credential: credential,
                }
            })
            .collect(),
        presets: bundle
            .presets
            .iter()
            .map(|preset| PresetReview {
                name: crate::redact::redact_text(&preset.name),
                providers: preset
                    .members
                    .iter()
                    .map(|member| member.provider)
                    .collect(),
                name_conflict: store
                    .presets()
                    .iter()
                    .any(|local| name_key(&local.name) == name_key(&preset.name)),
            })
            .collect(),
    };
    let review = Review {
        id,
        revision,
        bundle,
        expires_at: Instant::now() + Duration::from_secs(600),
    };
    *state
        .transfer
        .review
        .lock()
        .map_err(|_| TransferError::Busy)? = Some(review);
    Ok(view)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImportConfirmation {
    pub(super) confirmed: bool,
    pub(super) choices: Vec<Choice>,
    pub(super) include_presets: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Action {
    Add,
    Replace,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Choice {
    pub(super) index: usize,
    pub(super) action: Action,
    pub(super) import_key: bool,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Imported {
    pub(super) added: usize,
    pub(super) replaced: usize,
    pub(super) skipped: usize,
    pub(super) keys: usize,
    pub(super) presets: usize,
    pub(super) skipped_presets: usize,
    pub(super) previous_keys_retained: usize,
}

struct PreviousKey {
    reference: String,
    digest: String,
}

impl PreviousKey {
    fn capture(store: &StateStore, connection: &Connection) -> TransferResult<Option<Self>> {
        let key = store.secret_for(connection)?.map(Zeroizing::new);
        Ok(key.as_ref().map(|value| Self {
            reference: connection.secret_ref.clone(),
            digest: fingerprint::bytes("retired-import-provider-key-v1", Some(value.as_bytes())),
        }))
    }

    fn remove(self) -> bool {
        match secrets::get(&self.reference).map(|key| key.map(Zeroizing::new)) {
            Ok(None) => true,
            Ok(Some(key))
                if self.digest
                    == fingerprint::bytes(
                        "retired-import-provider-key-v1",
                        Some(key.as_bytes()),
                    ) =>
            {
                secrets::delete(&self.reference).is_ok()
            }
            _ => false,
        }
    }
}

pub(super) fn apply(
    state: &ManagedState,
    id: &str,
    confirmation: ImportConfirmation,
) -> TransferResult<Imported> {
    let review = {
        let mut pending = state
            .transfer
            .review
            .lock()
            .map_err(|_| TransferError::Busy)?;
        if pending.as_ref().is_none_or(|review| review.id != id) {
            return Err(TransferError::ReviewChanged);
        }
        pending
            .take()
            .filter(|review| review.expires_at > Instant::now())
            .ok_or(TransferError::ReviewChanged)?
    };
    if !confirmation.confirmed
        || confirmation.choices.is_empty()
        || confirmation.choices.len() > review.bundle.providers.len()
    {
        return Err(TransferError::InvalidSelection);
    }
    let _write = state.writes.lock().map_err(|_| TransferError::Busy)?;
    let mut store = state.store()?;
    let _lease = crate::write_lock::WriteLock::acquire(store.path())?;
    crate::deployment::ensure_no_pending_journal(store.path())?;
    if store.revision()? != review.revision {
        return Err(TransferError::ReviewChanged);
    }

    let mut result = Imported {
        skipped: review.bundle.providers.len() - confirmation.choices.len(),
        ..Imported::default()
    };
    let mut connections = store.connections().to_vec();
    let mut presets = store.presets().to_vec();
    let mut chosen = HashMap::new();
    let mut keys = Vec::new();
    let mut previous_keys = Vec::new();
    for choice in confirmation.choices {
        let provider = review
            .bundle
            .providers
            .get(choice.index)
            .ok_or(TransferError::InvalidSelection)?;
        if chosen.contains_key(&choice.index) {
            return Err(TransferError::InvalidSelection);
        }
        let (conflict, old) = matches(store.connections(), provider);
        if !matches!(
            (choice.action, conflict),
            (Action::Add, Conflict::None) | (Action::Replace, Conflict::SameName)
        ) {
            return Err(TransferError::InvalidSelection);
        }
        let mut connection = provider.to_connection(old)?;
        if choice.import_key {
            let key = provider
                .key
                .as_ref()
                .ok_or(TransferError::InvalidSelection)?;
            if let Some(old) = old {
                if let Some(previous) = PreviousKey::capture(&store, old)? {
                    previous_keys.push(previous);
                }
            }
            connection.secret_ref = format!("connection-slot:{}:{}", Uuid::new_v4(), connection.id);
            connection.secret_revision = next_revision(connection.secret_revision)?;
            connection.has_secret = true;
            keys.push((connection.secret_ref.clone(), key.0.as_str()));
        } else if let Some(old) = old {
            let credential = local_credential(old);
            if !can_keep_key(provider, old, credential) {
                return Err(TransferError::InvalidSelection);
            }
            if matches!(
                credential,
                CredentialState::Stored | CredentialState::Missing
            ) {
                connection.has_secret = credential == CredentialState::Stored;
            }
        }
        crate::validation::validate_connection(&connection)?;
        chosen.insert(choice.index, connection.id.clone());
        if let Some(old) = old {
            let target = connections
                .iter_mut()
                .find(|value| value.id == old.id)
                .ok_or(TransferError::ReviewChanged)?;
            *target = connection;
            result.replaced += 1;
        } else {
            connections.push(connection);
            result.added += 1;
        }
    }
    connections
        .sort_by_cached_key(|connection| (name_key(&connection.name), connection.id.clone()));
    if confirmation.include_presets {
        let mut names = presets
            .iter()
            .map(|preset| name_key(&preset.name))
            .collect::<HashSet<_>>();
        for preset in &review.bundle.presets {
            let members = preset
                .members
                .iter()
                .map(|member| {
                    chosen.get(&member.provider).map(|id| PresetConnection {
                        connection_id: id.clone(),
                        model_ids: member.model_ids.clone(),
                    })
                })
                .collect::<Option<Vec<_>>>();
            if let Some(connections) = members.filter(|_| names.insert(name_key(&preset.name))) {
                presets.push(DeploymentPreset {
                    id: Uuid::new_v4().to_string(),
                    name: preset.name.clone(),
                    connections,
                    target_ids: Vec::new(),
                    target_kinds: preset.target_kinds.clone(),
                });
                result.presets += 1;
            } else {
                result.skipped_presets += 1;
            }
        }
    }
    store.import_config_bundle(&review.revision, connections, presets, &keys)?;
    result.keys = keys.len();
    result.previous_keys_retained = previous_keys
        .into_iter()
        .map(|entry| usize::from(!entry.remove()))
        .sum();
    Ok(result)
}
