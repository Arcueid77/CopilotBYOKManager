//! Public multi-provider registry. No client authentication stores are accessed.
use super::registry_schema::{self as schema, parse, text, MAX_BYTES, MAX_ENTRIES};
use crate::deployment::ownership::{self, TargetOwnership};
use crate::deployment::publication::ConfiguredSource;
use crate::domain::{ApiProtocol, Connection, ProviderKind};
use crate::error::{AppError, AppResult};
use crate::{fingerprint, safe_io, transaction, validation};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

pub(super) fn path() -> AppResult<PathBuf> {
    super::routing::effective()
}

pub(super) fn test_path() -> Option<PathBuf> {
    #[cfg(test)]
    return TEST_PATH.with(|p| p.borrow().clone());
    #[cfg(not(test))]
    None
}

pub(crate) fn resource(path: &Path) -> AppResult<transaction::Resource> {
    Ok(transaction::Resource::File(super::routing::checked(path)?))
}

pub(super) fn routing_fingerprint(path: &Path) -> AppResult<String> {
    // Registry bytes are fingerprinted as a Resource. This covers changes to
    // the public routing variables even when the old file still exists.
    fingerprint::json("cli-routing-root-v3", &(path, super::routing::overrides()?))
}

pub(super) fn provider_name(owner: &str, connection: &str) -> AppResult<String> {
    Ok(format!(
        "cbm-{}",
        &fingerprint::json("cli-provider-name-v1", &(owner, connection))?[..24]
    ))
}

fn projection(root: &Map<String, Value>, provider: &str, canonical: bool) -> AppResult<String> {
    crate::deployment::projection::json_claim(
        schema::SCHEMA,
        &(
            root["providers"]
                .as_array()
                .unwrap()
                .iter()
                .find(|p| p["name"] == provider),
            root["models"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|m| m["provider"] == provider)
                .collect::<Vec<_>>(),
        ),
        canonical,
    )
}

pub(super) fn observe_at(
    path: &Path,
    connections: &[Connection],
    owner: &str,
) -> AppResult<Option<Vec<ConfiguredSource>>> {
    observe_bytes(
        safe_io::read_optional(path, MAX_BYTES)?.as_deref(),
        connections,
        owner,
    )
}

pub(crate) fn observe_bytes(
    bytes: Option<&[u8]>,
    connections: &[Connection],
    owner: &str,
) -> AppResult<Option<Vec<ConfiguredSource>>> {
    let root = parse(bytes)?;
    let providers = root["providers"].as_array().unwrap();
    let models = root["models"].as_array().unwrap();
    if providers.is_empty() && models.is_empty() {
        return Ok(None);
    }
    let mut sources = Vec::new();
    for provider in providers {
        let name = text(provider, "name")?;
        let known = connections
            .iter()
            .find(|c| provider_name(owner, &c.id).is_ok_and(|n| n == name));
        // Only display metadata leaves native memory, never the key, endpoint,
        // headers, arbitrary metadata or command-backed credentials.
        let label = known.map_or(name, |c| c.name.as_str());
        let mut label = label.to_owned();
        for key in ["apiKey", "bearerToken"] {
            label = crate::redact::redact_with_secret(
                &label,
                provider.get(key).and_then(Value::as_str),
            );
        }
        for value in provider
            .get("headers")
            .and_then(Value::as_object)
            .into_iter()
            .flat_map(|h| h.values())
        {
            label = crate::redact::redact_with_secret(&label, value.as_str());
        }
        let entries = models
            .iter()
            .filter(|m| m["provider"] == name)
            .collect::<Vec<_>>();
        let mut source =
            ConfiguredSource::new(&label, known.map(|c| c.id.as_str()), entries.len())?;
        if known.is_some() {
            source.set_structure(owner, structure(provider, entries));
        }
        sources.push(source);
    }
    Ok(Some(sources))
}

pub(crate) fn import_at(
    path: &Path,
    collect_keys: bool,
) -> AppResult<crate::provider_import::Catalog> {
    use crate::provider_import::{protocol, repeats_private, Catalog, ModelFields};
    let root = parse(safe_io::read_optional(path, MAX_BYTES)?.as_deref())?;
    let mut catalog = Catalog::for_scan(collect_keys);
    for provider in root["providers"]
        .as_array()
        .ok_or_else(schema::unsupported)?
    {
        let name = text(provider, "name")?;
        let kind = provider["type"].as_str().unwrap_or("openai");
        let wire = if kind == "anthropic" {
            Some(ApiProtocol::Messages)
        } else {
            protocol(provider["wireApi"].as_str())
        };
        let models = root["models"].as_array().ok_or_else(schema::unsupported)?;
        let mut found = false;
        for model in models.iter().filter(|m| m["provider"] == name) {
            found = true;
            let id = ["wireModel", "modelId", "id"]
                .iter()
                .find_map(|key| model[*key].as_str())
                .unwrap_or_default();
            let supports = &model["capabilities"]["supports"];
            catalog.add(
                ModelFields {
                    provider: name,
                    endpoint: text(provider, "baseUrl")?,
                    protocol: wire,
                    kind: (kind == "azure").then_some(ProviderKind::Azure),
                    id,
                    name: model["name"].as_str().unwrap_or(id),
                    api_key: provider
                        .get("bearerToken")
                        .or_else(|| provider.get("apiKey"))
                        .and_then(Value::as_str),
                    caps: crate::domain::ModelCapabilities {
                        tool_calling: supports["toolCalls"].as_bool(),
                        vision: supports["vision"].as_bool(),
                        context_window: model["maxContextWindowTokens"].as_u64(),
                        max_output_tokens: model["maxOutputTokens"].as_u64(),
                        ..Default::default()
                    },
                },
                |s| {
                    repeats_private(s, provider["apiKey"].as_str(), provider.get("headers"))
                        || repeats_private(s, provider["bearerToken"].as_str(), None)
                },
            )?;
        }
        if !found {
            catalog.skipped += 1;
        }
    }
    Ok(catalog)
}

pub(super) fn prepare_at(
    path: &Path,
    connection: &Connection,
    secret: Option<&str>,
    owner: &str,
    proofs: &[TargetOwnership],
    revoke: bool,
) -> AppResult<(transaction::PreparedWrite, Option<String>)> {
    prepare_resource(resource(path)?, connection, secret, owner, proofs, revoke)
}

pub(crate) fn prepare_resource(
    resource: transaction::Resource,
    connection: &Connection,
    secret: Option<&str>,
    owner: &str,
    proofs: &[TargetOwnership],
    revoke: bool,
) -> AppResult<(transaction::PreparedWrite, Option<String>)> {
    validation::validate_connection(connection)?;
    validation::validate_api_key(secret)?;
    let before = match &resource {
        transaction::Resource::File(path) => safe_io::read_optional(path, MAX_BYTES)?,
        _ => resource.read()?,
    };
    let original = parse(before.as_deref())?;
    let mut root = original.clone();
    let provider = provider_name(owner, &connection.id)?;
    if revoke {
        ownership::verify_binding(
            proofs,
            owner,
            &connection.id,
            &ownership::resource_id(&resource),
        )?;
    }
    // Names are stable installation/connection-scoped live markers. Publication
    // needs confirmation, not historical ownership; revocation needs both.
    let provider_index = remove_group(&mut root, "providers", "name", &provider);
    let model_index = remove_group(&mut root, "models", "provider", &provider);
    let mut claim = None;
    if !revoke && connection.default_model().is_some() {
        if secret.is_none()
            && (connection.has_secret
                || connection.headers.values().any(|v| v.contains("${apiKey}")))
        {
            return Err(AppError::Config(
                "Provider API key is unavailable; restore it before publishing".into(),
            ));
        }
        if !super::supports_models(connection) {
            return Err(AppError::Unsupported("Copilot CLI requires tool-calling models; disable incompatible models before publishing".into()));
        }
        let (entry, entries) = render(connection, secret, &provider);
        root.get_mut("providers")
            .unwrap()
            .as_array_mut()
            .unwrap()
            .insert(provider_index, entry);
        root.get_mut("models")
            .unwrap()
            .as_array_mut()
            .unwrap()
            .splice(model_index..model_index, entries);
        claim = Some(projection(&root, &provider, true)?);
    }
    if ["providers", "models"]
        .iter()
        .any(|k| root[*k].as_array().unwrap().len() > MAX_ENTRIES)
    {
        return Err(schema::unsupported());
    }
    let after = if original == root {
        before.clone()
    } else {
        let mut bytes = serde_json::to_vec_pretty(&root).map_err(|_| schema::unsupported())?;
        bytes.push(b'\n');
        parse(Some(&bytes))?;
        Some(bytes)
    };
    let mut write = transaction::PreparedWrite::for_registry(resource, after)?;
    if write.before != before {
        return Err(AppError::PlanChanged);
    }
    #[cfg(unix)]
    {
        // A byte no-op cannot repair permissions through the byte-based journal.
        // Refuse to attest a public credential file as a successful private write.
        if claim.is_some()
            && !write.changed()
            && write.restore_mode.is_some_and(|mode| mode & 0o077 != 0)
        {
            return Err(AppError::Config("providers.json is readable by other users; restrict its permissions to 600 before publishing".into()));
        }
        write.write_mode = Some(0o600);
    }
    write.before = before;
    Ok((write, claim))
}

pub(crate) fn merge_preset_projection(
    accumulated: Option<&[u8]>,
    reviewed: Option<&[u8]>,
    owner: &str,
    connection_id: &str,
) -> AppResult<Vec<u8>> {
    let mut combined = parse(accumulated)?;
    let reviewed = parse(reviewed)?;
    let provider = provider_name(owner, connection_id)?;
    for (field, identity) in [("providers", "name"), ("models", "provider")] {
        let index = remove_group(&mut combined, field, identity, &provider);
        let entries = reviewed[field]
            .as_array()
            .ok_or_else(schema::unsupported)?
            .iter()
            .filter(|entry| entry[identity].as_str() == Some(provider.as_str()))
            .cloned();
        combined[field]
            .as_array_mut()
            .ok_or_else(schema::unsupported)?
            .splice(index..index, entries);
    }
    let mut bytes = serde_json::to_vec_pretty(&combined).map_err(|_| schema::unsupported())?;
    bytes.push(b'\n');
    parse(Some(&bytes))?;
    Ok(bytes)
}

fn render(connection: &Connection, secret: Option<&str>, provider: &str) -> (Value, Vec<Value>) {
    let kind = match (connection.protocol, connection.provider_kind) {
        (ApiProtocol::Messages, _) => "anthropic",
        (_, ProviderKind::Azure) => "azure",
        _ => "openai",
    };
    let mut provider_entry =
        json!({"name": provider, "type": kind, "baseUrl": connection.base_url});
    if kind != "anthropic" {
        provider_entry["wireApi"] = json!(if connection.protocol == ApiProtocol::Responses {
            "responses"
        } else {
            "completions"
        });
    }
    if let Some(secret) = secret.filter(|s| !s.is_empty()) {
        provider_entry["apiKey"] = json!(secret);
    }
    let mut headers = Map::new();
    for (key, value) in &connection.headers {
        headers.insert(
            key.clone(),
            json!(value.replace("${apiKey}", secret.unwrap_or_default())),
        );
    }
    if !headers.is_empty() {
        provider_entry["headers"] = Value::Object(headers);
    }
    let mut entries = Vec::new();
    for model in connection.enabled_models() {
        let mut entry = json!({"id": model.model_id, "provider": provider, "modelId": model.model_id, "wireModel": model.model_id, "name": format!("{} · {}", connection.name, model.name)});
        if let Some(tokens) = model.capabilities.context_window {
            entry["maxContextWindowTokens"] = json!(tokens);
        }
        if let Some(tokens) = model.capabilities.max_output_tokens {
            entry["maxOutputTokens"] = json!(tokens);
        }
        let mut supports = Map::new();
        if let Some(vision) = model.capabilities.vision {
            supports.insert("vision".into(), json!(vision));
        }
        if let Some(tool_calls) = model.capabilities.tool_calling {
            supports.insert("toolCalls".into(), json!(tool_calls));
        }
        if !supports.is_empty() {
            entry["capabilities"] = json!({"supports": supports});
        }
        entries.push(entry);
    }
    (provider_entry, entries)
}

fn credential(provider: &Value) -> Value {
    crate::deployment::projection::fields(provider, &["apiKey", "bearerToken", "apiKeyCommand"])
}

fn structure<'a>(
    provider: &Value,
    models: impl IntoIterator<Item = &'a Value>,
) -> AppResult<crate::deployment::projection::Projection> {
    use crate::deployment::projection::{fields, header_names, scalar, Model, Projection};
    let mut projection = Projection {
        endpoint: scalar(&provider["baseUrl"]),
        protocol: scalar(&provider["wireApi"]),
        settings: fields(provider, &["type"]),
        headers: header_names(&provider["headers"]),
        key_present: ["apiKey", "bearerToken", "apiKeyCommand"]
            .iter()
            .any(|key| provider.get(key).is_some_and(|value| !value.is_null())),
        ..Default::default()
    };
    for model in models {
        let label = model["name"].as_str();
        let (provider_label, model_label) = label
            .and_then(|label| label.split_once(" · "))
            .map_or((None, label), |(provider, model)| {
                (Some(provider.to_owned()), Some(model))
            });
        projection.add_model(
            text(model, "id")?,
            Model {
                provider_label,
                settings: json!((
                    model_label,
                    fields(
                        model,
                        &[
                            "modelId",
                            "wireModel",
                            "maxContextWindowTokens",
                            "maxOutputTokens"
                        ]
                    ),
                    fields(&model["capabilities"]["supports"], &["vision", "toolCalls"])
                )),
                ..Default::default()
            },
        )?;
    }
    Ok(projection)
}

pub(crate) fn desired_structure(connection: &Connection, owner: &str) -> AppResult<String> {
    let key = connection
        .has_secret
        .then_some(crate::deployment::projection::KEY_PRESENT);
    let (provider, models) = render(connection, key, &provider_name(owner, &connection.id)?);
    structure(&provider, &models)?.fingerprint()
}

pub(crate) fn publication_change(
    write: &transaction::PreparedWrite,
    owner: &str,
    connection: &Connection,
) -> AppResult<crate::deployment::projection::Change> {
    use crate::deployment::projection::header_settings;
    let name = provider_name(owner, &connection.id)?;
    let before = parse(write.before.as_deref())?;
    let after = parse(write.after.as_deref())?;
    let provider = |root: &Map<String, Value>| {
        root["providers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == name)
            .cloned()
    };
    let project = |root: &Map<String, Value>, provider: &Value| {
        structure(
            provider,
            root["models"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|m| m["provider"] == name),
        )
    };
    let old = provider(&before);
    let new = provider(&after);
    Ok(crate::deployment::projection::Change {
        before: old.as_ref().map(|p| project(&before, p)).transpose()?,
        after: new.as_ref().map(|p| project(&after, p)).transpose()?,
        before_claim: old
            .as_ref()
            .map(|_| projection(&before, &name, true))
            .transpose()?,
        legacy_before_claim: old
            .as_ref()
            .map(|_| projection(&before, &name, false))
            .transpose()?,
        credential_changed: old.as_ref().map(credential) != new.as_ref().map(credential)
            && (old
                .as_ref()
                .is_some_and(|p| credential(p).as_object().is_some_and(|v| !v.is_empty()))
                || new
                    .as_ref()
                    .is_some_and(|p| credential(p).as_object().is_some_and(|v| !v.is_empty()))),
        headers_changed: matches!((&old, &new), (Some(old), Some(new)) if
            header_settings(&old["headers"], old["apiKey"].as_str()) != header_settings(&new["headers"], new["apiKey"].as_str())),
    })
}

fn remove_group(root: &mut Map<String, Value>, array: &str, key: &str, provider: &str) -> usize {
    let values = root.get_mut(array).unwrap().as_array_mut().unwrap();
    let index = values
        .iter()
        .position(|v| v[key] == provider)
        .unwrap_or(values.len());
    values.retain(|v| v[key] != provider);
    index
}

#[cfg(test)]
thread_local! { static TEST_PATH: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) }; }

#[cfg(test)]
pub(super) fn test_active() -> bool {
    TEST_PATH.with(|p| p.borrow().is_some())
}

#[cfg(test)]
pub(crate) fn with_test_path<T>(path: &Path, f: impl FnOnce() -> T) -> T {
    struct Reset(Option<PathBuf>);
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_PATH.with(|p| *p.borrow_mut() = self.0.take());
        }
    }
    let _reset = Reset(TEST_PATH.with(|p| p.replace(Some(path.to_path_buf()))));
    f()
}

#[cfg(test)]
#[path = "registry_tests.rs"]
mod tests;
