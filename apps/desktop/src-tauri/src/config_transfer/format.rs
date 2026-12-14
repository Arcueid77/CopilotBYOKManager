//! Version 1 portable manifest and authenticated on-disk envelope.
use super::{TransferError, TransferResult};
use crate::deployment_presets::DeploymentPreset;
use crate::domain::{
    ApiProtocol, ClientKind, Connection, ModelCapabilities, ModelSpec, ProviderKind,
};
use crate::error::{AppError, AppResult};
use crate::state::{next_revision, StateStore};
use crate::validation;
use argon2::{Algorithm, Argon2, Params, Version};
use chrono::Utc;
use ring::{aead, rand};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use uuid::Uuid;
use zeroize::{Zeroize, Zeroizing};

const MAGIC: &[u8; 8] = b"CBMBNDL\x01";
const SALT_BYTES: usize = 16;
const HEADER_BYTES: usize = MAGIC.len() + SALT_BYTES + aead::NONCE_LEN;
pub(super) const MAX_FILE_BYTES: usize = 8 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Bundle {
    pub(super) providers: Vec<PortableProvider>,
    pub(super) presets: Vec<PortablePreset>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct PortableProvider {
    pub(super) name: String,
    pub(super) base_url: String,
    pub(super) provider_kind: ProviderKind,
    pub(super) protocol: ApiProtocol,
    pub(super) headers: BTreeMap<String, String>,
    pub(super) models: Vec<PortableModel>,
    pub(super) enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) key: Option<ProviderKey>,
}

#[derive(Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct ProviderKey(pub(super) String);

impl Drop for ProviderKey {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct PortableModel {
    pub(super) model_id: String,
    name: String,
    pub(super) enabled: bool,
    capabilities: ModelCapabilities,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct PortablePreset {
    pub(super) name: String,
    pub(super) members: Vec<PortableMember>,
    pub(super) target_kinds: Vec<ClientKind>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct PortableMember {
    pub(super) provider: usize,
    pub(super) model_ids: Vec<String>,
}

pub(super) fn name_key(name: &str) -> String {
    name.trim().to_lowercase()
}

impl PortableProvider {
    pub(super) fn to_connection(&self, previous: Option<&Connection>) -> AppResult<Connection> {
        let id = previous.map_or_else(|| Uuid::new_v4().to_string(), |old| old.id.clone());
        let now = Utc::now();
        Ok(Connection {
            name: self.name.trim().into(),
            base_url: self.base_url.clone(),
            provider_kind: self.provider_kind,
            protocol: self.protocol,
            headers: self.headers.clone(),
            models: self
                .models
                .iter()
                .map(|model| {
                    let existing = previous.and_then(|old| {
                        old.models
                            .iter()
                            .find(|entry| entry.model_id == model.model_id)
                    });
                    ModelSpec {
                        id: existing
                            .map_or_else(|| Uuid::new_v4().to_string(), |old| old.id.clone()),
                        model_id: model.model_id.clone(),
                        name: model.name.clone(),
                        enabled: model.enabled,
                        capabilities: model.capabilities.clone(),
                    }
                })
                .collect(),
            enabled: self.enabled,
            secret_ref: previous
                .map_or_else(|| format!("connection:{id}"), |old| old.secret_ref.clone()),
            has_secret: previous.is_some_and(|old| old.has_secret),
            secret_revision: previous.map_or(0, |old| old.secret_revision),
            header_revision: match previous {
                Some(old) if old.headers != self.headers => next_revision(old.header_revision)?,
                Some(old) => old.header_revision,
                None => 0,
            },
            created_at: previous.map_or(now, |old| old.created_at),
            updated_at: now,
            id,
        })
    }

    pub(super) fn same_destination(&self, connection: &Connection) -> bool {
        self.base_url == connection.base_url
            && self.provider_kind == connection.provider_kind
            && self.protocol == connection.protocol
            && self.headers == connection.headers
    }
}

fn api_version(value: &str) -> bool {
    let date = value.strip_suffix("-preview").unwrap_or(value);
    date.len() == 10 && chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").is_ok()
}

fn portable_header(name: &str, value: &str) -> bool {
    let name = name.to_ascii_lowercase();
    if matches!(
        name.as_str(),
        "cookie" | "cookie2" | "set-cookie" | "proxy-authorization" | "x-github-token"
    ) {
        return false;
    }
    if matches!(
        value,
        "${apiKey}" | "Bearer ${apiKey}" | "Basic ${apiKey}" | "Token ${apiKey}"
    ) {
        return true;
    }
    match name.as_str() {
        "api-version" | "anthropic-version" => api_version(value),
        "content-type" | "accept" => matches!(value, "application/json" | "text/event-stream"),
        _ => false,
    }
}

fn portable_url(value: &str) -> AppResult<(String, bool)> {
    validation::validate_endpoint(value)?;
    let mut url = url::Url::parse(value).map_err(|_| AppError::PlanChanged)?;
    if url.query().is_some() {
        let mut pairs = url.query_pairs();
        let version_only = pairs
            .next()
            .is_some_and(|(key, value)| key == "api-version" && api_version(&value))
            && pairs.next().is_none();
        if !version_only {
            url.set_query(None);
            return Ok((url.into(), true));
        }
    }
    Ok((value.into(), false))
}

impl Bundle {
    pub(super) fn validate(&self) -> TransferResult<()> {
        let invalid = || TransferError::InvalidBundle;
        if self.providers.is_empty()
            || self.providers.len() > validation::MAX_CONNECTIONS
            || self.presets.len() > crate::deployment_presets::MAX_PRESETS
        {
            return Err(invalid());
        }
        let mut names = HashSet::new();
        for provider in &self.providers {
            if !names.insert(name_key(&provider.name))
                || provider
                    .headers
                    .iter()
                    .any(|(name, value)| !portable_header(name, value))
                || portable_url(&provider.base_url).map_err(|_| invalid())?.1
            {
                return Err(invalid());
            }
            validation::validate_connection(&provider.to_connection(None).map_err(|_| invalid())?)
                .map_err(|_| invalid())?;
            if let Some(key) = &provider.key {
                if key.0.trim().is_empty() {
                    return Err(invalid());
                }
                validation::validate_api_key(Some(&key.0)).map_err(|_| invalid())?;
            }
        }
        let checks = self
            .presets
            .iter()
            .map(|preset| {
                let connections = preset
                    .members
                    .iter()
                    .map(|member| {
                        let provider = self.providers.get(member.provider).ok_or_else(invalid)?;
                        if member.model_ids.iter().any(|id| {
                            !provider
                                .models
                                .iter()
                                .any(|model| &model.model_id == id && model.enabled)
                        }) {
                            return Err(invalid());
                        }
                        Ok(crate::deployment_presets::PresetConnection {
                            connection_id: member.provider.to_string(),
                            model_ids: member.model_ids.clone(),
                        })
                    })
                    .collect::<TransferResult<Vec<_>>>()?;
                Ok(DeploymentPreset {
                    id: Uuid::new_v4().to_string(),
                    name: preset.name.clone(),
                    connections,
                    target_ids: Vec::new(),
                    target_kinds: preset.target_kinds.clone(),
                })
            })
            .collect::<TransferResult<Vec<_>>>()?;
        crate::deployment_presets::validate_presets(&checks).map_err(|_| invalid())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExportSelection {
    pub(super) connection_ids: Vec<String>,
    pub(super) key_connection_ids: Vec<String>,
    pub(super) include_presets: bool,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Exported {
    pub(super) providers: usize,
    pub(super) keys: usize,
    pub(super) presets: usize,
    pub(super) omitted_headers: usize,
    pub(super) omitted_queries: usize,
    pub(super) omitted_presets: usize,
}

pub(super) fn collect(
    store: &StateStore,
    selection: &ExportSelection,
) -> TransferResult<(Bundle, Exported)> {
    store.ensure_writable()?;
    let keys = selection.key_connection_ids.iter().collect::<HashSet<_>>();
    let selected = selection.connection_ids.iter().collect::<HashSet<_>>();
    if selected.is_empty()
        || selected.len() != selection.connection_ids.len()
        || selected.len() > validation::MAX_CONNECTIONS
        || keys.len() != selection.key_connection_ids.len()
        || !keys.is_subset(&selected)
    {
        return Err(TransferError::InvalidSelection);
    }
    let mut bundle = Bundle {
        providers: Vec::new(),
        presets: Vec::new(),
    };
    let mut summary = Exported::default();
    let mut lookup = HashMap::new();
    let mut names = HashSet::new();
    for id in &selection.connection_ids {
        let connection = store.connection(id)?;
        if !names.insert(name_key(&connection.name)) {
            return Err(TransferError::DuplicateNames);
        }
        let key = if keys.contains(id) {
            let key = store
                .secret_for(&connection)?
                .filter(|key| !key.trim().is_empty())
                .ok_or(TransferError::UnavailableKey)?;
            summary.keys += 1;
            Some(ProviderKey(key))
        } else {
            None
        };
        let (base_url, removed_query) = portable_url(&connection.base_url)?;
        let headers: BTreeMap<_, _> = connection
            .headers
            .iter()
            .filter(|(name, value)| portable_header(name, value))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        summary.omitted_queries += usize::from(removed_query);
        summary.omitted_headers += connection.headers.len() - headers.len();
        lookup.insert(id.as_str(), bundle.providers.len());
        bundle.providers.push(PortableProvider {
            name: connection.name,
            base_url,
            provider_kind: connection.provider_kind,
            protocol: connection.protocol,
            headers,
            enabled: connection.enabled,
            key,
            models: connection
                .models
                .into_iter()
                .map(|model| PortableModel {
                    model_id: model.model_id,
                    name: model.name,
                    enabled: model.enabled,
                    capabilities: model.capabilities,
                })
                .collect(),
        });
    }
    if selection.include_presets {
        for preset in store.presets() {
            let members = preset
                .connections
                .iter()
                .map(|member| {
                    let index = *lookup.get(member.connection_id.as_str())?;
                    member
                        .model_ids
                        .iter()
                        .all(|id| {
                            bundle.providers[index]
                                .models
                                .iter()
                                .any(|model| &model.model_id == id && model.enabled)
                        })
                        .then(|| PortableMember {
                            provider: index,
                            model_ids: member.model_ids.clone(),
                        })
                })
                .collect::<Option<Vec<_>>>();
            if let Some(members) = members {
                bundle.presets.push(PortablePreset {
                    name: preset.name.clone(),
                    members,
                    target_kinds: preset.target_kinds.clone(),
                });
            } else {
                summary.omitted_presets += 1;
            }
        }
    }
    summary.providers = bundle.providers.len();
    summary.presets = bundle.presets.len();
    bundle.validate()?;
    Ok((bundle, summary))
}

pub(super) fn validate_passphrase(passphrase: &str) -> TransferResult<()> {
    if passphrase.len() > 1024 || passphrase.chars().count() < 12 {
        return Err(TransferError::BadPassphrase);
    }
    Ok(())
}

fn cipher(passphrase: &str, salt: &[u8]) -> TransferResult<aead::LessSafeKey> {
    let params = Params::new(64 * 1024, 3, 1, Some(32)).map_err(|_| TransferError::Encryption)?;
    let mut derived = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(passphrase.as_bytes(), salt, &mut *derived)
        .map_err(|_| TransferError::Encryption)?;
    aead::UnboundKey::new(&aead::AES_256_GCM, derived.as_ref())
        .map(aead::LessSafeKey::new)
        .map_err(|_| TransferError::Encryption)
}

pub(super) fn seal(bundle: &Bundle, passphrase: &str) -> TransferResult<Vec<u8>> {
    use rand::SecureRandom;
    validate_passphrase(passphrase)?;
    bundle.validate()?;
    let mut bytes =
        Zeroizing::new(serde_json::to_vec(bundle).map_err(|_| TransferError::InvalidBundle)?);
    let capacity = bytes.len() + HEADER_BYTES + aead::AES_256_GCM.tag_len();
    if capacity > MAX_FILE_BYTES {
        return Err(TransferError::TooLarge);
    }
    let random = rand::SystemRandom::new();
    let mut salt = [0u8; SALT_BYTES];
    let mut nonce = [0u8; aead::NONCE_LEN];
    random
        .fill(&mut salt)
        .and_then(|()| random.fill(&mut nonce))
        .map_err(|_| TransferError::Encryption)?;
    let mut packet = Vec::with_capacity(capacity);
    packet.extend_from_slice(MAGIC);
    packet.extend_from_slice(&salt);
    packet.extend_from_slice(&nonce);
    let tag = cipher(passphrase, &salt)?
        .seal_in_place_separate_tag(
            aead::Nonce::assume_unique_for_key(nonce),
            aead::Aad::from(&packet),
            &mut bytes,
        )
        .map_err(|_| TransferError::Encryption)?;
    packet.extend_from_slice(&bytes);
    packet.extend_from_slice(tag.as_ref());
    Ok(packet)
}

pub(super) fn open(packet: Vec<u8>, passphrase: &str) -> TransferResult<Bundle> {
    validate_passphrase(passphrase)?;
    if packet.len() > MAX_FILE_BYTES {
        return Err(TransferError::TooLarge);
    }
    if packet.len() < HEADER_BYTES + aead::AES_256_GCM.tag_len() || !packet.starts_with(MAGIC) {
        return Err(TransferError::InvalidBundle);
    }
    let mut packet = Zeroizing::new(packet);
    let (header, ciphertext) = packet.split_at_mut(HEADER_BYTES);
    let (salt, nonce) = header[MAGIC.len()..].split_at(SALT_BYTES);
    let nonce =
        aead::Nonce::try_assume_unique_for_key(nonce).map_err(|_| TransferError::InvalidBundle)?;
    let bytes = cipher(passphrase, salt)?
        .open_in_place(nonce, aead::Aad::from(header), ciphertext)
        .map_err(|_| TransferError::Authentication)?;
    let bundle: Bundle = serde_json::from_slice(bytes).map_err(|_| TransferError::InvalidBundle)?;
    bundle.validate()?;
    Ok(bundle)
}
