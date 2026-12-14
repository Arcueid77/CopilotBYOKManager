use crate::domain::{
    ApiProtocol, ClientKind, ClientStatus, ClientTarget, Connection, DeploymentOperation,
};
use crate::error::{AppError, AppResult};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use uuid::Uuid;

pub(crate) mod existing;

const LANGUAGE_MODELS_FILE: &str = "chatLanguageModels.json";
const PROFILE_STORAGE_FILE: &str = "storage.json";
const MAX_CONFIG_BYTES: u64 = 8 * 1024 * 1024;
const MAX_DISCOVERED_TARGETS: usize = 64;
const MANAGED_MARKER: &str = "copilotByokManagerManaged";
const CONNECTION_ID_FIELD: &str = "copilotByokManagerConnectionId";
const OWNER_ID_FIELD: &str = "copilotByokManagerInstallationOwnerId";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct VsCodeStorage {
    #[serde(default)]
    user_data_profiles: Vec<VsCodeStoredProfile>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct VsCodeStoredProfile {
    #[serde(default)]
    location: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    use_default_flags: Option<VsCodeUseDefaultFlags>,
}

#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct VsCodeUseDefaultFlags {
    #[serde(default)]
    language_models: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Edition {
    Stable,
    Insiders,
}

impl Edition {
    fn slug(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Insiders => "insiders",
        }
    }

    fn display_name(self) -> &'static str {
        match self {
            Self::Stable => "Visual Studio Code",
            Self::Insiders => "Visual Studio Code Insiders",
        }
    }
}

pub fn discover_targets() -> AppResult<Vec<ClientTarget>> {
    let roots = default_user_roots();
    let mut targets = Vec::new();

    for (edition, user_dir) in roots {
        if !user_dir.is_dir() {
            continue;
        }

        targets.push(make_target(
            edition, &user_dir, None, "Default", &user_dir, false,
        ));
        if targets.len() >= MAX_DISCOVERED_TARGETS {
            break;
        }

        let profiles_dir = user_dir.join("profiles");
        if !profiles_dir.is_dir() {
            continue;
        }

        for profile in read_stored_profiles(&user_dir).unwrap_or_else(|error| {
            log::warn!(
                "Failed to read VS Code profile metadata from {}: {error}",
                user_dir.display()
            );
            Vec::new()
        }) {
            if targets.len() >= MAX_DISCOVERED_TARGETS {
                break;
            }
            let location = profile.location.trim();
            let name = profile.name.trim();
            if location.is_empty() || name.is_empty() {
                continue;
            }
            let Some(profile_dir) = resolve_profile_dir(&profiles_dir, location) else {
                continue;
            };
            let inherits_models = if location.replace('\\', "/") == "builtin/agents" {
                true
            } else {
                profile
                    .use_default_flags
                    .unwrap_or_default()
                    .language_models
            };
            targets.push(make_target(
                edition,
                &user_dir,
                Some(location),
                name,
                &profile_dir,
                inherits_models,
            ));
        }
    }

    if targets.is_empty() {
        targets.push(ClientTarget {
            environment: None,
            registry_path: None,
            version: None,
            id: "vscode:not-installed".to_string(),
            kind: ClientKind::VsCodeCopilot,
            name: "VS Code Copilot".to_string(),
            detail: "No VS Code user data directory was detected".to_string(),
            path: None,
            detected: false,
            supports_write: false,
            status: ClientStatus::NotInstalled,
            diagnostic: None,
        });
    }

    targets.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(targets)
}

pub fn preview(
    connection: &Connection,
    target: &ClientTarget,
    revoke: bool,
) -> DeploymentOperation {
    let model_count = connection.enabled_models().count();
    let mismatch = !revoke
        && crate::provider_templates::vscode_protocol_mismatch(
            &connection.base_url,
            connection.protocol,
        );
    let changes = if model_count == 0 {
        vec![
            "Remove the Custom Endpoint group owned by this CopilotBYOKManager connection"
                .to_string(),
            "Preserve every group not owned by this CopilotBYOKManager connection".to_string(),
            "Create a private rollback backup before the first write".to_string(),
        ]
    } else {
        vec![
            format!("Publish {model_count} enabled model(s) as one Custom Endpoint group"),
            "Preserve every group not owned by this CopilotBYOKManager connection".to_string(),
            "Create a private rollback backup before the first write".to_string(),
            "Materialize the credential only in the native client configuration".to_string(),
            "Publishing adds or updates only this supplier group; select a published model in the client's model picker".to_string(),
        ]
    };
    DeploymentOperation {
        id: Uuid::new_v4().to_string(),
        target_id: target.id.clone(),
        target_kind: ClientKind::VsCodeCopilot,
        title: format!("Deploy {} to {}", connection.name, target.name),
        description: if mismatch {
            "The explicit inference path does not match the selected protocol".into()
        } else {
            target
                .path
                .as_deref()
                .map(|path| format!("Update {path}"))
                .unwrap_or_else(|| "VS Code is not available".to_string())
        },
        changes,
        supported: target.detected && target.supports_write && !mismatch,
        blocker: mismatch.then_some(crate::domain::DeploymentBlocker::IncompatibleEndpoint),
        diff: None,
        overwrite_required: false,
        requires_restart: false,
    }
}

#[cfg(test)]
pub fn apply(
    connection: &Connection,
    secret: Option<&str>,
    target: &ClientTarget,
) -> AppResult<String> {
    let path =
        target.path.as_deref().map(PathBuf::from).ok_or_else(|| {
            AppError::Unsupported("VS Code target has no configuration path".into())
        })?;
    let write = prepare(connection, secret, &path)?;
    if !write.changed() {
        return Ok("Already synchronized; original formatting preserved".into());
    }
    create_backup_once(&path)?;
    atomic_write_private(&path, write.after.as_deref().unwrap_or_default())?;
    Ok(format!("Updated {}", path.display()))
}

#[cfg(test)]
pub(crate) fn prepare(
    connection: &Connection,
    secret: Option<&str>,
    path: &Path,
) -> AppResult<crate::transaction::PreparedWrite> {
    crate::validation::validate_connection(connection)?;
    ensure_regular_file_or_missing(path)?;
    let before = crate::safe_io::read_optional(path, MAX_CONFIG_BYTES)?;
    let groups = read_groups(path)?;
    let mut desired = groups.clone();
    desired.retain(|group| !is_owned_group(group, &connection.id));
    if connection.default_model().is_some() {
        desired.push(render_group(connection, secret));
    }
    let after = if desired == groups {
        before.clone()
    } else {
        let mut bytes = serde_json::to_vec_pretty(&Value::Array(desired))
            .map_err(|_| AppError::Config("Cannot render VS Code model configuration".into()))?;
        bytes.push(b'\n');
        Some(bytes)
    };
    let write = crate::transaction::PreparedWrite::file(path, after, false)?;
    if write.before != before {
        return Err(AppError::Config(
            "VS Code configuration changed during preparation".into(),
        ));
    }
    Ok(write)
}

/// Only this guarded projection is used by native deployment. Legacy marker
/// handling above remains a fixture-level renderer, not ownership authority.
pub(crate) fn prepare_owned(
    connection: &Connection,
    secret: Option<&str>,
    path: &Path,
    owner_id: &str,
    proofs: &[crate::deployment::ownership::TargetOwnership],
    revoke: bool,
) -> AppResult<(crate::transaction::PreparedWrite, Option<String>)> {
    use crate::deployment::ownership;
    crate::validation::validate_connection(connection)?;
    let before = crate::safe_io::read_optional(path, MAX_CONFIG_BYTES)?;
    let groups = read_groups(path)?;
    let resource = crate::transaction::Resource::File(crate::safe_io::resource_path(path)?);
    let resource_id = ownership::resource_id(&resource);
    let candidates = groups
        .iter()
        .filter(|group| {
            group.get(CONNECTION_ID_FIELD).and_then(Value::as_str) == Some(&connection.id)
        })
        .collect::<Vec<_>>();
    if candidates.len() > 1 {
        return Err(ownership::conflict());
    }
    for group in &candidates {
        if !is_owned_group(group, &connection.id)
            || group.get(OWNER_ID_FIELD).and_then(Value::as_str) != Some(owner_id)
        {
            return Err(ownership::conflict());
        }
        ownership::verify_binding(proofs, owner_id, &connection.id, &resource_id)?;
    }
    let mut desired = groups.clone();
    let projection = if !revoke && connection.default_model().is_some() {
        let mut group = render_group(connection, secret);
        group[OWNER_ID_FIELD] = json!(owner_id);
        let fingerprint = group_claim(&group, true)?;
        if let Some(existing) = desired
            .iter_mut()
            .find(|g| is_owned_group(g, &connection.id))
        {
            *existing = group;
        } else {
            desired.push(group);
        }
        Some(fingerprint)
    } else {
        desired.retain(|group| !is_owned_group(group, &connection.id));
        None
    };
    let after = if desired == groups {
        before.clone()
    } else {
        let mut bytes = serde_json::to_vec_pretty(&Value::Array(desired))
            .map_err(|_| AppError::Config("Cannot render VS Code model configuration".into()))?;
        bytes.push(b'\n');
        Some(bytes)
    };
    let write = crate::transaction::PreparedWrite::file(path, after, false)?;
    if write.before != before {
        return Err(AppError::PlanChanged);
    }
    Ok((write, projection))
}

fn group_claim(group: &Value, canonical: bool) -> AppResult<String> {
    crate::deployment::projection::json_claim("vscode-owned-group-v1", group, canonical)
}

fn structure(group: &Value) -> AppResult<crate::deployment::projection::Projection> {
    use crate::deployment::projection::{fields, header_names, scalar, Model, Projection};
    let mut projection = Projection {
        name: scalar(&group["name"]),
        endpoint: scalar(&group["url"]),
        protocol: scalar(&group["apiType"]),
        headers: header_names(&group["requestHeaders"]),
        key_present: group["apiKey"].as_str().is_some_and(|key| !key.is_empty()),
        ..Default::default()
    };
    for model in group["models"]
        .as_array()
        .ok_or_else(crate::deployment::ownership::conflict)?
    {
        projection.add_model(
            model["id"].as_str().unwrap_or_default(),
            Model {
                endpoint: scalar(&model["url"]),
                protocol: scalar(&model["apiType"]),
                settings: json!((
                    fields(
                        model,
                        &[
                            "name",
                            "toolCalling",
                            "vision",
                            "thinking",
                            "contextWindow",
                            "maxOutputTokens"
                        ]
                    ),
                    header_names(&model["requestHeaders"])
                )),
                ..Default::default()
            },
        )?;
    }
    Ok(projection)
}

pub(crate) fn desired_structure(connection: &Connection) -> AppResult<String> {
    let key = connection
        .has_secret
        .then_some(crate::deployment::projection::KEY_PRESENT);
    structure(&render_group(connection, key))?.fingerprint()
}

pub(crate) fn publication_change(
    write: &crate::transaction::PreparedWrite,
    path: &Path,
    connection: &Connection,
) -> AppResult<crate::deployment::projection::Change> {
    use crate::deployment::projection::header_settings;
    let read = |bytes: Option<&[u8]>| -> AppResult<Option<Value>> {
        let groups = bytes
            .map(|b| parse_groups(path, b))
            .transpose()?
            .unwrap_or_default();
        Ok(groups
            .into_iter()
            .find(|g| is_owned_group(g, &connection.id)))
    };
    let before = read(write.before.as_deref())?;
    let after = read(write.after.as_deref())?;
    let credential = |group: &Option<Value>| {
        group
            .as_ref()
            .and_then(|g| g["apiKey"].as_str())
            .filter(|k| !k.is_empty())
            .map(str::to_owned)
    };
    let old_key = credential(&before);
    let new_key = credential(&after);
    let headers_changed = match (&before, &after) {
        (Some(before), Some(after)) => {
            let differs = |before: &Value, after: &Value| {
                header_settings(&before["requestHeaders"], old_key.as_deref())
                    != header_settings(&after["requestHeaders"], new_key.as_deref())
            };
            differs(before, after)
                || before["models"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|old| {
                        after["models"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .find(|new| old["id"] == new["id"])
                            .is_some_and(|new| differs(old, new))
                    })
        }
        _ => false,
    };
    Ok(crate::deployment::projection::Change {
        before: before.as_ref().map(structure).transpose()?,
        after: after.as_ref().map(structure).transpose()?,
        before_claim: before.as_ref().map(|g| group_claim(g, true)).transpose()?,
        legacy_before_claim: before.as_ref().map(|g| group_claim(g, false)).transpose()?,
        credential_changed: old_key != new_key,
        headers_changed,
    })
}

pub(crate) fn original_backup(
    path: &Path,
    before: &[u8],
) -> AppResult<Option<crate::transaction::PreparedWrite>> {
    let backup = backup_path(path);
    if crate::safe_io::read_optional(&backup, MAX_CONFIG_BYTES)?.is_some() {
        return Ok(None);
    }
    Ok(Some(crate::transaction::PreparedWrite::file(
        &backup,
        Some(before.to_vec()),
        false,
    )?))
}

pub(crate) fn observe_current(
    path: &Path,
) -> AppResult<Vec<crate::deployment::publication::ConfiguredSource>> {
    use crate::deployment::publication::ConfiguredSource;
    let groups = read_groups(path)?;
    if groups.len() > 256 {
        return Err(crate::deployment::ownership::conflict());
    }
    let mut sources = Vec::new();
    for group in groups {
        if group.get("vendor").and_then(Value::as_str) != Some("customendpoint") {
            continue;
        }
        let models = group
            .get("models")
            .and_then(Value::as_array)
            .ok_or_else(crate::deployment::ownership::conflict)?;
        let name = group
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("Custom Endpoint");
        let name =
            crate::redact::redact_with_secret(name, group.get("apiKey").and_then(Value::as_str));
        let mut source = ConfiguredSource::new(
            &name,
            group.get(CONNECTION_ID_FIELD).and_then(Value::as_str),
            models.len(),
        )?;
        if group.get(MANAGED_MARKER).and_then(Value::as_bool) == Some(true) {
            if let Some(owner) = group.get(OWNER_ID_FIELD).and_then(Value::as_str) {
                source.set_structure(owner, structure(&group));
            }
        }
        sources.push(source);
    }
    Ok(sources)
}

pub(crate) fn import_catalog(
    path: &Path,
    collect_keys: bool,
) -> AppResult<crate::provider_import::Catalog> {
    use crate::provider_import::{protocol, repeats_private, Catalog, ModelFields};
    let mut catalog = Catalog::for_scan(collect_keys);
    let groups = read_groups(path)?;
    if groups.len() > 256 {
        return Err(crate::provider_import::too_large());
    }
    for group in groups.iter().filter(|g| g["vendor"] == "customendpoint") {
        let Some(models) = group["models"].as_array().filter(|m| !m.is_empty()) else {
            catalog.skipped += 1;
            continue;
        };
        for model in models {
            let url = model
                .get("url")
                .or_else(|| group.get("url"))
                .and_then(Value::as_str)
                .unwrap_or_default();
            let wire = match model.get("apiType").or_else(|| group.get("apiType")) {
                Some(value) => value.as_str().and_then(|s| protocol(Some(s))),
                None if url.trim_end_matches('/').ends_with("/messages") => {
                    Some(ApiProtocol::Messages)
                }
                None if url.trim_end_matches('/').ends_with("/responses") => {
                    Some(ApiProtocol::Responses)
                }
                None => protocol(None),
            };
            catalog.add(
                ModelFields {
                    provider: group["name"].as_str().unwrap_or_default(),
                    endpoint: url,
                    protocol: wire,
                    kind: None,
                    id: model["id"].as_str().unwrap_or_default(),
                    name: model["name"].as_str().unwrap_or_default(),
                    api_key: group.get("apiKey").and_then(Value::as_str),
                    caps: crate::domain::ModelCapabilities {
                        tool_calling: model["toolCalling"].as_bool(),
                        vision: model["vision"].as_bool(),
                        reasoning: model["thinking"].as_bool(),
                        context_window: model["contextWindow"]
                            .as_u64()
                            .or_else(|| model["maxInputTokens"].as_u64()),
                        max_output_tokens: model["maxOutputTokens"].as_u64(),
                    },
                },
                |s| {
                    [model, group]
                        .iter()
                        .any(|v| repeats_private(s, v["apiKey"].as_str(), v.get("requestHeaders")))
                },
            )?;
        }
    }
    Ok(catalog)
}

fn default_user_roots() -> Vec<(Edition, PathBuf)> {
    let Some(config_dir) = crate::platform::config_dir() else {
        return Vec::new();
    };
    user_roots_at(&config_dir)
}

fn user_roots_at(config_dir: &Path) -> Vec<(Edition, PathBuf)> {
    vec![
        (Edition::Stable, config_dir.join("Code").join("User")),
        (
            Edition::Insiders,
            config_dir.join("Code - Insiders").join("User"),
        ),
    ]
}

#[cfg(test)]
#[test]
fn stable_and_insiders_resolve_under_the_selected_xdg_config_root() {
    let dir = tempfile::tempdir().unwrap();
    let xdg = dir.path().join("xdg-config");
    let roots = user_roots_at(&xdg);
    assert_eq!(roots[0].1, xdg.join("Code/User"));
    assert_eq!(roots[1].1, xdg.join("Code - Insiders/User"));
}

fn make_target(
    edition: Edition,
    user_dir: &Path,
    profile_id: Option<&str>,
    profile_name: &str,
    profile_dir: &Path,
    inherits_models: bool,
) -> ClientTarget {
    let model_home = if inherits_models {
        user_dir
    } else {
        profile_dir
    };
    let path = model_home.join(LANGUAGE_MODELS_FILE);
    let id = profile_id
        .map(|profile| format!("vscode:{}:profile:{profile}", edition.slug()))
        .unwrap_or_else(|| format!("vscode:{}:default", edition.slug()));
    let name = if profile_id.is_some() {
        format!("{} · {}", edition.display_name(), profile_name)
    } else {
        format!("{} · Default", edition.display_name())
    };
    let detail = if inherits_models {
        "Named profile inheriting default language models".to_string()
    } else if profile_id.is_some() {
        "Named profile with its own language-model catalog".to_string()
    } else {
        "Default profile language-model catalog".to_string()
    };
    ClientTarget {
        environment: None,
        registry_path: None,
        version: None,
        id,
        kind: ClientKind::VsCodeCopilot,
        name,
        detail,
        path: Some(path.to_string_lossy().to_string()),
        detected: true,
        supports_write: true,
        status: ClientStatus::Available,
        diagnostic: None,
    }
}

fn read_stored_profiles(user_dir: &Path) -> AppResult<Vec<VsCodeStoredProfile>> {
    let path = user_dir.join("globalStorage").join(PROFILE_STORAGE_FILE);
    if !path.exists() {
        return Ok(Vec::new());
    }
    ensure_regular_file_or_missing(&path)?;
    let metadata = fs::metadata(&path).map_err(|error| AppError::io(&path, error))?;
    if metadata.len() > MAX_CONFIG_BYTES {
        return Err(AppError::InvalidInput(format!(
            "VS Code profile metadata exceeds {} MiB",
            MAX_CONFIG_BYTES / 1024 / 1024
        )));
    }
    let bytes = fs::read(&path).map_err(|error| AppError::io(&path, error))?;
    serde_json::from_slice::<VsCodeStorage>(&bytes)
        .map(|storage| storage.user_data_profiles)
        .map_err(|error| AppError::json(&path, error))
}

fn resolve_profile_dir(profiles_dir: &Path, location: &str) -> Option<PathBuf> {
    let relative = Path::new(location);
    if relative.is_absolute()
        || relative.as_os_str().is_empty()
        || !relative
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
    {
        return None;
    }
    let profile_dir = profiles_dir.join(relative);
    if !profile_dir.is_dir() {
        return None;
    }
    let canonical_root = fs::canonicalize(profiles_dir).ok()?;
    let canonical_profile = fs::canonicalize(&profile_dir).ok()?;
    canonical_profile
        .starts_with(canonical_root)
        .then_some(profile_dir)
}

fn read_groups(path: &Path) -> AppResult<Vec<Value>> {
    let Some(bytes) = crate::safe_io::read_optional(path, MAX_CONFIG_BYTES)? else {
        return Ok(Vec::new());
    };
    parse_groups(path, &bytes)
}

fn parse_groups(path: &Path, bytes: &[u8]) -> AppResult<Vec<Value>> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| AppError::Config("VS Code model configuration is not valid UTF-8".into()))?;
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    let value: Value = serde_json::from_str(text).or_else(|_| json5::from_str(text)).map_err(|_| {
        // JSON5 diagnostics echo whole source lines, including foreign API keys.
        // Redaction cannot know every secret or key name in client-owned data.
        AppError::Config(format!(
            "Failed to parse VS Code model configuration {}; repair its JSON/JSON5 syntax and preview again",
            path.display()
        ))
    })?;
    match value {
        Value::Array(groups) => Ok(groups),
        Value::Object(_) => Ok(vec![value]),
        _ => Err(AppError::InvalidInput(format!(
            "VS Code model configuration must be an array or object: {}",
            path.display()
        ))),
    }
}

pub(crate) fn merge_preset_projection(
    path: &Path,
    accumulated: Option<&[u8]>,
    reviewed: Option<&[u8]>,
    owner: &str,
    connection_id: &str,
) -> AppResult<Vec<u8>> {
    let owns = |group: &Value| {
        is_owned_group(group, connection_id) && group[OWNER_ID_FIELD].as_str() == Some(owner)
    };
    let mut groups = parse_groups(path, accumulated.unwrap_or_default())?;
    let group = parse_groups(path, reviewed.unwrap_or_default())?
        .into_iter()
        .find(owns);
    let index = groups.iter().position(owns);
    match (index, group) {
        (Some(index), Some(group)) => groups[index] = group,
        (Some(index), None) => {
            groups.remove(index);
        }
        (None, Some(group)) => groups.push(group),
        (None, None) => (),
    }
    let mut bytes = serde_json::to_vec_pretty(&groups)
        .map_err(|_| AppError::Config("Cannot render VS Code model configuration".into()))?;
    bytes.push(b'\n');
    if bytes.len() as u64 > MAX_CONFIG_BYTES {
        return Err(AppError::InvalidInput(
            "VS Code model configuration exceeds its size limit".into(),
        ));
    }
    Ok(bytes)
}

fn is_owned_group(value: &Value, connection_id: &str) -> bool {
    value.get("vendor").and_then(Value::as_str) == Some("customendpoint")
        && value.get(MANAGED_MARKER).and_then(Value::as_bool) == Some(true)
        && value.get(CONNECTION_ID_FIELD).and_then(Value::as_str) == Some(connection_id)
}

fn render_group(connection: &Connection, secret: Option<&str>) -> Value {
    let headers = effective_headers(connection, secret);
    let models = connection
        .enabled_models()
        .map(|model| {
            let mut rendered = Map::new();
            rendered.insert("id".to_string(), json!(model.model_id));
            rendered.insert("name".to_string(), json!(model.name));
            rendered.insert("url".to_string(), json!(connection.base_url));
            rendered.insert(
                "toolCalling".to_string(),
                json!(model.capabilities.tool_calling.unwrap_or(true)),
            );
            if let Some(vision) = model.capabilities.vision {
                rendered.insert("vision".to_string(), json!(vision));
            }
            if let Some(reasoning) = model.capabilities.reasoning {
                rendered.insert("thinking".to_string(), json!(reasoning));
            }
            if let Some(context_window) = model.capabilities.context_window {
                rendered.insert("contextWindow".to_string(), json!(context_window));
            }
            if let Some(max_output_tokens) = model.capabilities.max_output_tokens {
                rendered.insert("maxOutputTokens".to_string(), json!(max_output_tokens));
            }
            if !headers.is_empty() {
                rendered.insert("requestHeaders".to_string(), json!(headers));
            }
            Value::Object(rendered)
        })
        .collect::<Vec<_>>();

    json!({
        "name": connection.name,
        "vendor": "customendpoint",
        "apiKey": secret.unwrap_or_default(),
        "apiType": connection.protocol.as_str(),
        "copilotByokManagerManaged": true,
        "copilotByokManagerConnectionId": connection.id,
        "models": models
    })
}

fn effective_headers(connection: &Connection, secret: Option<&str>) -> BTreeMap<String, String> {
    let mut headers = connection
        .headers
        .iter()
        .map(|(name, value)| {
            (
                name.clone(),
                secret
                    .map(|secret| value.replace("${apiKey}", secret))
                    .unwrap_or_else(|| value.clone()),
            )
        })
        .collect::<BTreeMap<_, _>>();

    let has_auth = headers.keys().any(|name| {
        matches!(
            name.to_ascii_lowercase().as_str(),
            "authorization" | "api-key" | "x-api-key" | "anthropic-api-key" | "x-goog-api-key"
        )
    });
    if !has_auth {
        if let Some(secret) = secret.filter(|value| !value.is_empty()) {
            if connection.protocol == ApiProtocol::Messages {
                headers.insert("x-api-key".to_string(), secret.to_string());
            } else {
                headers.insert("Authorization".to_string(), format!("Bearer {secret}"));
            }
        }
    }
    if connection.protocol == ApiProtocol::Messages
        && !headers
            .keys()
            .any(|name| name.eq_ignore_ascii_case("anthropic-version"))
    {
        headers.insert("anthropic-version".to_string(), "2023-06-01".to_string());
    }
    headers
}

fn backup_path(path: &Path) -> PathBuf {
    path.with_extension("json.copilot-byok-manager.bak")
}

#[cfg(test)]
fn create_backup_once(path: &Path) -> AppResult<()> {
    if !path.exists() {
        return Ok(());
    }
    let backup = backup_path(path);
    if backup.exists() {
        return Ok(());
    }
    let contents = fs::read(path).map_err(|error| AppError::io(path, error))?;
    atomic_write_private(&backup, &contents)
}

fn ensure_regular_file_or_missing(path: &Path) -> AppResult<()> {
    crate::safe_file::ensure_regular_or_missing(path)
}

#[cfg(test)]
fn atomic_write_private(path: &Path, bytes: &[u8]) -> AppResult<()> {
    crate::safe_file::atomic_write_private(path, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{ModelCapabilities, ModelSpec, ProviderKind};
    use chrono::Utc;

    fn model(model_id: &str, enabled: bool) -> ModelSpec {
        ModelSpec {
            id: format!("id-{model_id}"),
            model_id: model_id.to_string(),
            name: format!("Model {model_id}"),
            enabled,
            capabilities: ModelCapabilities::default(),
        }
    }

    fn connection_with(
        provider_kind: ProviderKind,
        protocol: ApiProtocol,
        models: Vec<ModelSpec>,
    ) -> Connection {
        Connection {
            id: "openrouter".to_string(),
            name: "OpenRouter".to_string(),
            base_url: "https://openrouter.example/v1/chat/completions".to_string(),
            enabled: true,
            provider_kind,
            protocol,
            headers: BTreeMap::new(),
            models,
            secret_ref: "connection:openrouter".to_string(),
            has_secret: true,
            secret_revision: 0,
            header_revision: 0,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }
    }

    fn connection() -> Connection {
        connection_with(
            ProviderKind::Openai,
            ApiProtocol::ChatCompletions,
            vec![model("example/model", true)],
        )
    }

    fn target_for(path: &Path) -> ClientTarget {
        ClientTarget {
            environment: None,
            registry_path: None,
            version: None,
            id: "vscode:stable:default".to_string(),
            kind: ClientKind::VsCodeCopilot,
            name: "Visual Studio Code · Default".to_string(),
            detail: "test target".to_string(),
            path: Some(path.to_string_lossy().to_string()),
            detected: true,
            supports_write: true,
            status: ClientStatus::Available,
            diagnostic: None,
        }
    }

    fn read_config(path: &Path) -> Vec<Value> {
        let text = fs::read_to_string(path).expect("config file");
        serde_json::from_str(&text).expect("config must be valid JSON after a write")
    }

    fn managed_group<'a>(groups: &'a [Value], connection_id: &str) -> &'a Value {
        groups
            .iter()
            .find(|group| is_owned_group(group, connection_id))
            .expect("a group owned by the connection")
    }

    #[test]
    fn replaces_only_the_same_connection_group() {
        let connection = connection();
        let mut groups = vec![
            json!({"name":"User","vendor":"customendpoint"}),
            json!({"name":"Old","vendor":"customendpoint", "copilotByokManagerManaged":true, "copilotByokManagerConnectionId":"openrouter"}),
            json!({"name":"Other","vendor":"customendpoint", "copilotByokManagerManaged":true, "copilotByokManagerConnectionId":"other"}),
        ];
        groups.retain(|group| !is_owned_group(group, &connection.id));
        groups.push(render_group(&connection, Some("secret")));

        assert_eq!(groups.len(), 3);
        assert!(groups.iter().any(|value| value["name"] == "User"));
        assert!(groups
            .iter()
            .any(|value| value[CONNECTION_ID_FIELD] == "other"));
        assert!(groups
            .iter()
            .any(|value| value[CONNECTION_ID_FIELD] == "openrouter"));
    }

    #[test]
    fn apply_publishes_enabled_models_to_a_fresh_config() {
        let directory = tempfile::tempdir().expect("temp directory");
        let path = directory.path().join(LANGUAGE_MODELS_FILE);
        let connection = connection();

        apply(&connection, Some("secret"), &target_for(&path)).expect("apply");

        let groups = read_config(&path);
        assert_eq!(groups.len(), 1);
        let group = managed_group(&groups, "openrouter");
        assert_eq!(group["name"], "OpenRouter");
        assert_eq!(group["vendor"], "customendpoint");
        assert_eq!(group["apiType"], "chat-completions");
        assert_eq!(group["apiKey"], "secret");

        let models = group["models"].as_array().expect("models array");
        assert_eq!(models.len(), 1);
        assert_eq!(models[0]["id"], "example/model");
        assert_eq!(models[0]["name"], "Model example/model");
        assert_eq!(
            models[0]["url"],
            "https://openrouter.example/v1/chat/completions"
        );
        assert_eq!(
            models[0]["requestHeaders"]["Authorization"],
            "Bearer secret"
        );

        // Nothing existed before, so there is nothing to roll back to.
        assert!(!backup_path(&path).exists());
    }

    #[test]
    fn apply_switches_models_and_preserves_foreign_groups() {
        let directory = tempfile::tempdir().expect("temp directory");
        let path = directory.path().join(LANGUAGE_MODELS_FILE);
        let seed =
            r#"[{"name":"User Group","vendor":"customendpoint","models":[{"id":"user/model"}]}]"#;
        fs::write(&path, seed).expect("seed config");
        let target = target_for(&path);

        // First activation publishes model-a next to the user's group.
        let first = connection_with(
            ProviderKind::Openai,
            ApiProtocol::ChatCompletions,
            vec![model("upstream/model-a", true)],
        );
        apply(&first, Some("secret"), &target).expect("first apply");
        let groups = read_config(&path);
        assert_eq!(groups.len(), 2);
        assert_eq!(
            managed_group(&groups, "openrouter")["models"][0]["id"],
            "upstream/model-a"
        );

        // The backup captured the pre-CopilotBYOKManager file exactly once.
        let backup = fs::read_to_string(backup_path(&path)).expect("backup after first write");
        assert_eq!(backup, seed);

        // Switching the connection to model-b replaces only the managed group.
        let switched = connection_with(
            ProviderKind::Openai,
            ApiProtocol::ChatCompletions,
            vec![model("upstream/model-b", true)],
        );
        apply(&switched, Some("secret"), &target).expect("second apply");
        let groups = read_config(&path);
        assert_eq!(groups.len(), 2);
        assert!(groups.iter().any(|group| group["name"] == "User Group"));
        let managed = managed_group(&groups, "openrouter");
        assert_eq!(managed["models"].as_array().expect("models").len(), 1);
        assert_eq!(managed["models"][0]["id"], "upstream/model-b");
        let rendered = serde_json::to_string(&groups).expect("serialize groups");
        assert!(!rendered.contains("upstream/model-a"));

        // The rollback backup still holds the original user configuration.
        let backup = fs::read_to_string(backup_path(&path)).expect("backup after second write");
        assert_eq!(backup, seed);
    }

    #[test]
    fn apply_without_enabled_models_removes_the_managed_group() {
        let directory = tempfile::tempdir().expect("temp directory");
        let path = directory.path().join(LANGUAGE_MODELS_FILE);
        fs::write(
            &path,
            r#"[{"name":"User Group","vendor":"customendpoint"}]"#,
        )
        .expect("seed config");
        let target = target_for(&path);

        apply(&connection(), Some("secret"), &target).expect("first apply");
        assert_eq!(read_config(&path).len(), 2);

        let disabled = connection_with(
            ProviderKind::Openai,
            ApiProtocol::ChatCompletions,
            vec![model("example/model", false)],
        );
        apply(&disabled, Some("secret"), &target).expect("second apply");

        let groups = read_config(&path);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0]["name"], "User Group");
    }

    #[test]
    fn apply_materializes_anthropic_headers() {
        let directory = tempfile::tempdir().expect("temp directory");
        let path = directory.path().join(LANGUAGE_MODELS_FILE);
        let connection = connection_with(
            ProviderKind::Anthropic,
            ApiProtocol::Messages,
            vec![model("claude-example", true)],
        );

        apply(&connection, Some("sk-ant"), &target_for(&path)).expect("apply");

        let groups = read_config(&path);
        let group = managed_group(&groups, "openrouter");
        assert_eq!(group["apiType"], "messages");
        let headers = &group["models"][0]["requestHeaders"];
        assert_eq!(headers["x-api-key"], "sk-ant");
        assert_eq!(headers["anthropic-version"], "2023-06-01");
    }

    #[test]
    fn apply_without_a_secret_writes_no_authorization_header() {
        let directory = tempfile::tempdir().expect("temp directory");
        let path = directory.path().join(LANGUAGE_MODELS_FILE);

        apply(&connection(), None, &target_for(&path)).expect("apply");

        let groups = read_config(&path);
        let group = managed_group(&groups, "openrouter");
        assert_eq!(group["apiKey"], "");
        assert!(group["models"][0].get("requestHeaders").is_none());
    }

    #[test]
    fn apply_tolerates_json5_comments_in_existing_config() {
        let directory = tempfile::tempdir().expect("temp directory");
        let path = directory.path().join(LANGUAGE_MODELS_FILE);
        fs::write(
            &path,
            "[\n  // user-owned group\n  { name: 'User Group', vendor: 'customendpoint', },\n]\n",
        )
        .expect("seed json5 config");

        apply(&connection(), Some("secret"), &target_for(&path)).expect("apply");

        let groups = read_config(&path);
        assert_eq!(groups.len(), 2);
        assert!(groups.iter().any(|group| group["name"] == "User Group"));
    }

    #[cfg(unix)]
    #[test]
    fn apply_refuses_a_symlinked_config() {
        let directory = tempfile::tempdir().expect("temp directory");
        let real = directory.path().join("real.json");
        fs::write(&real, "[]").expect("real file");
        let path = directory.path().join(LANGUAGE_MODELS_FILE);
        std::os::unix::fs::symlink(&real, &path).expect("symlink");

        let error = apply(&connection(), Some("secret"), &target_for(&path))
            .expect_err("must refuse symlink");
        assert!(matches!(error, AppError::InvalidInput(_)));
    }
}
