use crate::domain::{
    ApiProtocol, ClientKind, ClientStatus, ClientTarget, Connection, DeploymentBlocker,
    DeploymentOperation, ProviderKind,
};
use crate::error::{AppError, AppResult};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use uuid::Uuid;

mod current;
pub(crate) mod discovery;
#[cfg(any(windows, test))]
mod env_snapshot;
pub(crate) mod existing;
#[cfg(test)]
mod ownership_tests;
pub(crate) mod provider_registry;
mod registry_schema;
pub(crate) mod routing;
#[cfg(test)]
pub(crate) use provider_registry::import_at as import_catalog_at_for_test;

pub(crate) fn registry_for(target: &ClientTarget) -> AppResult<PathBuf> {
    if let Some(path) = target.registry_path.as_deref() {
        return routing::checked(Path::new(path));
    }
    #[cfg(test)]
    if let Some(path) = provider_registry::test_path() {
        return routing::checked(&path);
    }
    Err(AppError::Config(
        "Copilot CLI registry is unavailable".into(),
    ))
}

pub(crate) fn import_catalog(
    path: &Path,
    collect_keys: bool,
) -> AppResult<crate::provider_import::Catalog> {
    provider_registry::import_at(&routing::checked(path)?, collect_keys)
}

pub(crate) fn observe_current(
    path: &Path,
    connections: &[Connection],
    owner: &str,
) -> AppResult<Vec<crate::deployment::publication::ConfiguredSource>> {
    if let Some(sources) = provider_registry::observe_at(path, connections, owner)? {
        return Ok(sources);
    }
    if active_default(path) {
        current::observe(connections)
    } else {
        Ok(Vec::new())
    }
}

fn active_default(path: &Path) -> bool {
    routing::default_path()
        .and_then(|default| routing::checked(&default))
        .is_ok_and(|default| default == path)
        && provider_registry::path()
            .and_then(|active| routing::checked(&active))
            .is_ok_and(|active| active == path)
}

pub(crate) fn routing_fingerprint(target: &ClientTarget) -> AppResult<String> {
    provider_registry::routing_fingerprint(&registry_for(target)?)
}

pub(crate) fn has_custom_home() -> AppResult<bool> {
    Ok(routing::overrides()?.has_home())
}

pub(crate) fn model_selection_id(
    connection: &Connection,
    owner: &str,
) -> AppResult<Option<String>> {
    let provider = provider_registry::provider_name(owner, &connection.id)?;
    Ok(connection
        .default_model()
        .map(|m| format!("{provider}/{}", m.model_id)))
}

// Validate bounded existing configuration before preparing a transaction. In
// particular, unknown registry types are not silently replaced as missing data.
fn validate_existing_configuration() -> AppResult<()> {
    #[cfg(windows)]
    {
        env_snapshot::native_snapshot().map(|_| ())
    }
    #[cfg(unix)]
    {
        let home = crate::platform::home_dir()
            .ok_or_else(|| AppError::Config("Cannot resolve user home".into()))?;
        for path in unix_paths(&home) {
            crate::safe_file::read_optional(&path, 1024 * 1024)?;
        }
        Ok(())
    }
    #[cfg(not(any(windows, unix)))]
    Err(AppError::Unsupported(
        "CLI deployment is unsupported on this platform".into(),
    ))
}

const MANAGED_VARIABLES: &[&str] = &[
    "COPILOT_PROVIDER_TYPE",
    "COPILOT_PROVIDER_BASE_URL",
    "COPILOT_PROVIDER_API_KEY",
    "COPILOT_PROVIDER_WIRE_API",
    "COPILOT_PROVIDER_HEADERS",
    "COPILOT_MODEL",
    "COPILOT_PROVIDER_MODEL_ID",
    "COPILOT_PROVIDER_WIRE_MODEL",
    "COPILOT_PROVIDER_MAX_OUTPUT_TOKENS",
    "COPILOT_BYOK_MANAGER_COPILOT_OWNER_ID",
    "COPILOT_BYOK_MANAGER_COPILOT_CONNECTION_ID",
];

#[cfg(unix)]
const BLOCK_START: &str = "# >>> CopilotBYOKManager Copilot CLI >>>";
#[cfg(unix)]
const BLOCK_END: &str = "# <<< CopilotBYOKManager Copilot CLI <<<";

pub fn discover_targets(registered: &[PathBuf]) -> Vec<ClientTarget> {
    let resolved = discovery::executable();
    let diagnostic = resolved
        .as_ref()
        .err()
        .map(|e| crate::redact::redact_text(&e.to_string()));
    let executable = resolved.ok().flatten();
    let detected = executable.is_some();
    let active = provider_registry::path().and_then(|path| routing::checked(&path));
    let base = ClientTarget {
        environment: None,
        registry_path: None,
        version: None,
        id: routing::DEFAULT_ID.to_owned(),
        kind: ClientKind::CopilotCli,
        name: "GitHub Copilot CLI".to_string(),
        detail: diagnostic.clone().unwrap_or_else(|| {
            if detected {
                "Copilot CLI provider registry".to_string()
            } else {
                "The copilot executable was not found in the current search paths".to_string()
            }
        }),
        path: executable.map(|path| path.to_string_lossy().to_string()),
        detected,
        supports_write: detected,
        status: if diagnostic.is_some() {
            ClientStatus::Error
        } else if detected {
            ClientStatus::Available
        } else {
            ClientStatus::NotInstalled
        },
        diagnostic,
    };
    let mut targets = Vec::new();
    let mut paths = std::collections::BTreeSet::new();
    match active {
        Ok(path) => {
            paths.insert(path.clone());
            targets.push(registry_target(&base, &path));
            if let Ok(default) = routing::default_path().and_then(|path| routing::checked(&path)) {
                if paths.insert(default.clone()) {
                    targets.push(registry_target(&base, &default));
                }
            }
        }
        Err(error) => {
            let mut unavailable = base.clone();
            unavailable.id = "copilot-cli:unavailable".into();
            unavailable.supports_write = false;
            unavailable.status = ClientStatus::Error;
            unavailable.diagnostic = Some(crate::redact::redact_text(&error.to_string()));
            targets.push(unavailable);
        }
    }
    for path in registered {
        // Retain the identity of an inaccessible registered profile for recovery;
        // it gains write permission only after the path can be revalidated.
        let canonical = routing::checked(path);
        let observed = canonical.as_ref().unwrap_or(path);
        if !paths.insert(observed.clone()) {
            continue;
        }
        let mut target = registry_target(&base, observed);
        if canonical.is_err() {
            target.supports_write = false;
            target.status = ClientStatus::Error;
            target.diagnostic =
                Some("The registered Copilot CLI registry is inaccessible or linked".into());
        }
        targets.push(target);
    }
    targets
}

fn registry_target(base: &ClientTarget, path: &Path) -> ClientTarget {
    let mut target = base.clone();
    target.id = routing::id(path).expect("a bounded UTF-8 path serializes");
    target.registry_path = Some(path.to_string_lossy().into_owned());
    target
}

fn supports_models(connection: &Connection) -> bool {
    connection
        .enabled_models()
        .all(|model| model.capabilities.tool_calling != Some(false))
}

pub fn preview(
    connection: &Connection,
    target: &ClientTarget,
    revoke: bool,
) -> DeploymentOperation {
    let model = connection
        .default_model()
        .map(|model| model.model_id.as_str())
        .unwrap_or("<no enabled model>");
    let writable = target.detected && target.supports_write;
    let compatible = revoke || supports_models(connection);
    let needs_base = !revoke
        && crate::provider_templates::cli_needs_base_url(
            &connection.base_url,
            connection.protocol,
            connection.provider_kind,
        );
    let supported = writable && compatible && !needs_base;
    DeploymentOperation {
        id: Uuid::new_v4().to_string(),
        target_id: target.id.clone(),
        target_kind: ClientKind::CopilotCli,
        title: format!("Activate {} for Copilot CLI", connection.name),
        description: if supported {
            format!(
                "Publish {} enabled model(s) to {}",
                connection.enabled_models().count(),
                target.registry_path.as_deref().unwrap_or("providers.json")
            )
        } else if writable && needs_base {
            "Use an API base URL without the inference path. For Messages, omit the trailing /v1."
                .into()
        } else if writable {
            "Copilot CLI requires tool-calling models; disable incompatible models before publishing".into()
        } else {
            target
                .diagnostic
                .clone()
                .unwrap_or_else(|| target.detail.clone())
        },
        changes: vec![
            "Update this provider and all enabled models; preserve other providers".to_string(),
            "Store the materialized provider key in the private providers.json file".to_string(),
            format!("Recommended model: {model}; select it with /model in a new CLI session"),
            "Keep the current CLI default model and independent environment configuration"
                .to_string(),
        ],
        supported,
        blocker: if writable && needs_base {
            Some(DeploymentBlocker::IncompatibleEndpoint)
        } else {
            (writable && !compatible).then_some(DeploymentBlocker::ModelToolCallingRequired)
        },
        diff: None,
        overwrite_required: false,
        requires_restart: true,
    }
}

#[cfg(test)]
pub fn apply(
    connection: &Connection,
    secret: Option<&str>,
    _target: &ClientTarget,
) -> AppResult<String> {
    crate::validation::validate_connection(connection)?;
    let values = desired_environment(connection, secret)?;
    #[cfg(windows)]
    apply_windows(&values)?;
    #[cfg(unix)]
    apply_unix(&values)?;
    #[cfg(not(any(windows, unix)))]
    return Err(AppError::Unsupported(
        "Copilot CLI environment deployment is not implemented on this platform".into(),
    ));

    Ok("Activated the provider for newly opened Copilot CLI processes".to_string())
}

/// Compute the user-environment projection for `connection`. This is the exact
/// variable set that [`apply`] persists through the platform backend, so tests
/// can verify provider/model switching without touching the real environment.
pub fn desired_environment(
    connection: &Connection,
    secret: Option<&str>,
) -> AppResult<BTreeMap<String, Option<String>>> {
    crate::validation::validate_connection(connection)?;
    let model = connection.default_model().ok_or_else(|| {
        AppError::InvalidInput("Copilot CLI requires at least one enabled model".to_string())
    })?;
    // The provider label is not wire authority. Anthropic's runtime type always
    // uses Messages, so OpenAI-compatible protocols must use the openai type.
    let provider_type = match (connection.protocol, connection.provider_kind) {
        (ApiProtocol::Messages, _) => "anthropic",
        (_, ProviderKind::Azure) => "azure",
        _ => "openai",
    };
    let wire_api = if provider_type == "anthropic" {
        None
    } else {
        Some(match connection.protocol {
            ApiProtocol::Responses => "responses".to_string(),
            ApiProtocol::ChatCompletions => "completions".to_string(),
            ApiProtocol::Messages => {
                return Err(AppError::InvalidInput(
                    "Provider does not support Messages".into(),
                ))
            }
        })
    };

    let headers = render_headers(connection, secret);
    let mut values = MANAGED_VARIABLES
        .iter()
        .map(|name| ((*name).to_string(), None))
        .collect::<BTreeMap<_, _>>();
    values.insert(
        "COPILOT_PROVIDER_TYPE".to_string(),
        Some(provider_type.to_string()),
    );
    values.insert(
        "COPILOT_PROVIDER_BASE_URL".to_string(),
        Some(connection.base_url.clone()),
    );
    values.insert(
        "COPILOT_PROVIDER_API_KEY".to_string(),
        secret.filter(|value| !value.is_empty()).map(str::to_string),
    );
    values.insert("COPILOT_PROVIDER_WIRE_API".to_string(), wire_api);
    values.insert(
        "COPILOT_PROVIDER_HEADERS".to_string(),
        (!headers.is_empty()).then_some(headers),
    );
    for name in [
        "COPILOT_MODEL",
        "COPILOT_PROVIDER_MODEL_ID",
        "COPILOT_PROVIDER_WIRE_MODEL",
    ] {
        values.insert(name.to_string(), Some(model.model_id.clone()));
    }
    values.insert(
        "COPILOT_PROVIDER_MAX_OUTPUT_TOKENS".to_string(),
        model
            .capabilities
            .max_output_tokens
            .map(|value| value.to_string()),
    );
    Ok(values)
}

pub(crate) fn prepare(
    connection: &Connection,
    secret: Option<&str>,
) -> AppResult<Vec<crate::transaction::PreparedWrite>> {
    if !active_default(&routing::checked(&routing::default_path()?)?) {
        return Err(AppError::Unsupported(
            "The legacy CLI environment route is outside the active default profile".into(),
        ));
    }
    validate_existing_configuration()?;
    let values = desired_environment(connection, secret)?;
    #[cfg(windows)]
    {
        use winreg::types::ToRegValue;
        values
            .into_iter()
            .map(|(name, value)| {
                let resource = crate::transaction::Resource::UserEnvironment(name);
                let before = resource.read()?;
                if let Some(bytes) = &before {
                    if bytes.len() < 4
                        || !matches!(
                            u32::from_le_bytes(
                                bytes[..4].try_into().map_err(|_| AppError::Config(
                                    "Invalid registry value".into()
                                ))?
                            ),
                            1 | 2
                        )
                    {
                        return Err(AppError::Unsupported(
                            "Non-string provider environment requires manual review".into(),
                        ));
                    }
                }
                let after = value.map(|value| {
                    let raw = value.to_reg_value();
                    let mut bytes = (raw.vtype as u32).to_le_bytes().to_vec();
                    bytes.extend(raw.bytes);
                    bytes
                });
                Ok(crate::transaction::PreparedWrite {
                    resource,
                    before,
                    after,
                    restore_mode: None,
                    write_mode: None,
                })
            })
            .collect()
    }
    #[cfg(unix)]
    {
        let home = crate::platform::home_dir()
            .ok_or_else(|| AppError::Config("Cannot resolve home".into()))?;
        prepare_unix_at(&home, &values)
    }
}

fn legacy_resources() -> AppResult<Vec<crate::transaction::Resource>> {
    #[cfg(test)]
    if provider_registry::test_active() {
        return Ok(Vec::new());
    }
    #[cfg(windows)]
    {
        Ok(MANAGED_VARIABLES
            .iter()
            .map(|name| crate::transaction::Resource::UserEnvironment((*name).into()))
            .collect())
    }
    #[cfg(unix)]
    {
        let home = crate::platform::home_dir()
            .ok_or_else(|| AppError::Config("Cannot resolve home".into()))?;
        unix_paths(&home)
            .into_iter()
            .map(|path| {
                Ok(crate::transaction::Resource::File(
                    crate::safe_io::resource_path(&path)?,
                ))
            })
            .collect()
    }
}

pub(crate) fn observed_resources(
    target: &ClientTarget,
) -> AppResult<Vec<crate::transaction::Resource>> {
    let path = registry_for(target)?;
    let mut resources = if target.id == routing::DEFAULT_ID {
        legacy_resources()?
    } else {
        Vec::new()
    };
    resources.push(provider_registry::resource(&path)?);
    Ok(resources)
}

pub(crate) fn recovery_resources(registered: &[PathBuf]) -> Vec<crate::transaction::Resource> {
    let mut resources = legacy_resources().unwrap_or_default();
    let candidates = [routing::default_path(), provider_registry::path()]
        .into_iter()
        .filter_map(Result::ok)
        .chain(registered.iter().cloned());
    resources.extend(candidates.filter_map(|path| provider_registry::resource(&path).ok()));
    resources
}

pub(crate) fn prepare_owned(
    target: &ClientTarget,
    connection: &Connection,
    secret: Option<&str>,
    owner_id: &str,
    proofs: &[crate::deployment::ownership::TargetOwnership],
    revoke: bool,
) -> AppResult<(
    Vec<crate::transaction::PreparedWrite>,
    String,
    Option<String>,
)> {
    use crate::deployment::ownership;
    if let Some(file) = target.wsl_file() {
        let resource = crate::transaction::Resource::WslFile(Box::new(file.clone()));
        let id = ownership::resource_id(&resource);
        let (write, projection) = provider_registry::prepare_resource(
            resource, connection, secret, owner_id, proofs, revoke,
        )?;
        return Ok((vec![write], id, projection));
    }
    let path = registry_for(target)?;
    let legacy = target.id == routing::DEFAULT_ID
        && proofs.iter().any(|p| {
            p.owner_id == owner_id
                && p.connection_id == connection.id
                && p.resource_id == ownership::cli_resource_id()
        });
    if revoke && legacy {
        return Ok((
            prepare_legacy_owned(connection, secret, owner_id, proofs, true)?,
            ownership::cli_resource_id(),
            None,
        ));
    }
    let (write, projection) =
        provider_registry::prepare_at(&path, connection, secret, owner_id, proofs, revoke)?;
    let resource_id = ownership::resource_id(&write.resource);
    let mut writes = vec![write];
    // Upgrade only this Connection's durably owned environment route. Foreign
    // routes and other Connections stay untouched; all cleanup is journaled.
    if !revoke && legacy && active_default(&path) {
        writes.extend(prepare_legacy_owned(
            connection, None, owner_id, proofs, true,
        )?);
    }
    Ok((writes, resource_id, projection))
}

fn prepare_legacy_owned(
    connection: &Connection,
    secret: Option<&str>,
    owner_id: &str,
    proofs: &[crate::deployment::ownership::TargetOwnership],
    revoke: bool,
) -> AppResult<Vec<crate::transaction::PreparedWrite>> {
    let writes = if revoke {
        validate_existing_configuration()?;
        legacy_resources()?
            .into_iter()
            .map(|resource| {
                let before = resource.read()?;
                Ok(crate::transaction::PreparedWrite {
                    resource,
                    after: before.clone(),
                    before,
                    restore_mode: None,
                    write_mode: None,
                })
            })
            .collect::<AppResult<Vec<_>>>()?
    } else {
        prepare(connection, secret)?
    };
    finish_preparation(connection, owner_id, proofs, revoke, writes)
}

fn finish_preparation(
    connection: &Connection,
    owner_id: &str,
    proofs: &[crate::deployment::ownership::TargetOwnership],
    revoke: bool,
    mut writes: Vec<crate::transaction::PreparedWrite>,
) -> AppResult<Vec<crate::transaction::PreparedWrite>> {
    use crate::deployment::ownership;
    // CLI publication replaces the reviewed route after explicit confirmation,
    // regardless of who created it. Revocation still requires durable ownership.
    // The native plan retains these exact before bytes for stale checks/rollback.
    if revoke {
        ownership::verify_binding(
            proofs,
            owner_id,
            &connection.id,
            &ownership::cli_resource_id(),
        )?;
        verify_current_owner(&writes, owner_id, &connection.id)?;
    }
    #[cfg(windows)]
    for write in &mut writes {
        use winreg::types::ToRegValue;
        if revoke {
            write.after = None;
            continue;
        }
        let crate::transaction::Resource::UserEnvironment(name) = &write.resource else {
            continue;
        };
        let value = match name.as_str() {
            "COPILOT_BYOK_MANAGER_COPILOT_OWNER_ID" => Some(owner_id),
            "COPILOT_BYOK_MANAGER_COPILOT_CONNECTION_ID" => Some(connection.id.as_str()),
            _ => None,
        };
        if let Some(value) = value {
            let raw = value.to_reg_value();
            let mut bytes = (raw.vtype as u32).to_le_bytes().to_vec();
            bytes.extend(raw.bytes);
            write.after = Some(bytes);
        }
    }
    #[cfg(unix)]
    {
        let marker = format!(
            "# CopilotBYOKManager owner={owner_id} connection={}",
            crate::fingerprint::bytes("cli-connection-marker-v1", Some(connection.id.as_bytes()))
        );
        for (index, write) in writes.iter_mut().enumerate() {
            if revoke {
                if matches!(index, 0 | 1 | 5) {
                    write.after = None;
                } else if let Some(before) = &write.before {
                    let text = std::str::from_utf8(before).map_err(|_| ownership::conflict())?;
                    // Never append a block or newline when there is nothing to revoke.
                    write.after = if text.contains(BLOCK_START) {
                        Some(replace_bounded_block(text, "")?.into_bytes())
                    } else {
                        write.before.clone()
                    };
                }
                let crate::transaction::Resource::File(path) = &write.resource else {
                    return Err(ownership::conflict());
                };
                use std::os::unix::fs::PermissionsExt;
                write.restore_mode = std::fs::metadata(path)
                    .ok()
                    .map(|m| m.permissions().mode() & 0o777);
                write.write_mode = write.restore_mode;
            } else if let Some(after) = &write.after {
                let text = std::str::from_utf8(after).map_err(|_| ownership::conflict())?;
                write.after = Some(if matches!(index, 0 | 1 | 5) {
                    format!("{marker}\n{text}").into_bytes()
                } else {
                    text.replacen(BLOCK_START, &format!("{BLOCK_START}\n{marker}"), 1)
                        .into_bytes()
                });
            }
        }
    }
    Ok(writes)
}

fn verify_current_owner(
    writes: &[crate::transaction::PreparedWrite],
    owner: &str,
    connection: &str,
) -> AppResult<()> {
    if writes.iter().all(|write| write.before.is_none()) {
        return Ok(());
    }
    #[cfg(windows)]
    for bytes in writes.iter().filter_map(|write| write.before.as_deref()) {
        if bytes.len() < 4 || !matches!(u32::from_le_bytes(bytes[..4].try_into().unwrap()), 1 | 2) {
            return Err(crate::deployment::ownership::conflict());
        }
    }
    #[cfg(windows)]
    for (field, expected) in [
        ("COPILOT_BYOK_MANAGER_COPILOT_OWNER_ID", owner),
        ("COPILOT_BYOK_MANAGER_COPILOT_CONNECTION_ID", connection),
    ] {
        let bytes = writes
            .iter()
            .find_map(|write| match &write.resource {
                crate::transaction::Resource::UserEnvironment(name) if name == field => {
                    write.before.as_deref()
                }
                _ => None,
            })
            .ok_or_else(crate::deployment::ownership::conflict)?;
        if bytes.len() < 4
            || current::decode(
                u32::from_le_bytes(bytes[..4].try_into().unwrap()),
                &bytes[4..],
            )? != expected
        {
            return Err(crate::deployment::ownership::conflict());
        }
    }
    #[cfg(unix)]
    {
        let marker = format!(
            "# CopilotBYOKManager owner={owner} connection={}",
            crate::fingerprint::bytes("cli-connection-marker-v1", Some(connection.as_bytes()))
        );
        for (index, write) in writes.iter().enumerate() {
            if let Some(bytes) = &write.before {
                let text = std::str::from_utf8(bytes)
                    .map_err(|_| crate::deployment::ownership::conflict())?;
                if (matches!(index, 0 | 1 | 5) || text.contains(BLOCK_START))
                    && !text.lines().any(|line| line == marker)
                {
                    return Err(crate::deployment::ownership::conflict());
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn notify_environment() -> Option<String> {
    #[cfg(test)]
    if provider_registry::test_active() {
        return None;
    }
    #[cfg(feature = "local-e2e")]
    if crate::test_support::active() {
        return None;
    }
    #[cfg(windows)]
    if broadcast_environment_change().is_err() {
        return Some("Configuration is saved, but the environment-change notification failed; restart the terminal or sign out/in".into());
    }
    None
}

#[cfg(unix)]
fn unix_paths(home: &Path) -> Vec<PathBuf> {
    vec![
        home.join(".copilot-byok-manager/copilot-cli-env.sh"),
        home.join(".copilot-byok-manager/copilot-cli-env.fish"),
        home.join(".profile"),
        home.join(".bashrc"),
        home.join(".zshrc"),
        home.join(".config/fish/conf.d/copilot-byok-manager-copilot.fish"),
    ]
}

#[cfg(unix)]
fn prepare_unix_at(
    home: &Path,
    values: &BTreeMap<String, Option<String>>,
) -> AppResult<Vec<crate::transaction::PreparedWrite>> {
    use crate::transaction::PreparedWrite;
    let paths = unix_paths(home);
    let mut writes = vec![
        PreparedWrite::file(
            &paths[0],
            Some(render_posix_env(values).into_bytes()),
            false,
        )?,
        PreparedWrite::file(&paths[1], Some(render_fish_env(values).into_bytes()), false)?,
    ];
    let block = format!(
        "{BLOCK_START}\n. {}\n{BLOCK_END}",
        shell_quote(&paths[0].to_string_lossy())
    );
    for path in &paths[2..5] {
        let before = crate::safe_io::read_optional(path, crate::transaction::MAX_RESOURCE_BYTES)?;
        let text = std::str::from_utf8(before.as_deref().unwrap_or_default())
            .map_err(|_| AppError::Config("Shell profile is not UTF-8".into()))?;
        let after = replace_bounded_block(text, &block)?.into_bytes();
        let write = PreparedWrite::file(path, Some(after), true)?;
        if before != write.before {
            return Err(AppError::Config(
                "Shell profile changed during preparation".into(),
            ));
        }
        writes.push(write);
    }
    let fish = format!("source {}\n", fish_quote(&paths[1].to_string_lossy()));
    writes.push(PreparedWrite::file(
        &paths[5],
        Some(fish.into_bytes()),
        false,
    )?);
    Ok(writes)
}

fn render_headers(connection: &Connection, secret: Option<&str>) -> String {
    connection
        .headers
        .iter()
        .map(|(name, value)| {
            let value = secret
                .map(|secret| value.replace("${apiKey}", secret))
                .unwrap_or_else(|| value.clone());
            format!("{name}: {value}")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Writable user-environment backend. Production uses the Windows registry;
/// tests substitute an in-memory fake so the deployment transaction is never
/// exercised against the real user environment.
#[cfg(test)]
trait UserEnvStore {
    fn get(&self, name: &str) -> Option<String>;
    fn set(&mut self, name: &str, value: &str) -> std::io::Result<()>;
    fn delete(&mut self, name: &str) -> std::io::Result<()>;
}

/// Snapshot the managed variables, apply every change, and restore the
/// snapshot if any write fails so a partial environment is never left behind.
#[cfg(test)]
fn apply_env_values(
    store: &mut dyn UserEnvStore,
    values: &BTreeMap<String, Option<String>>,
) -> AppResult<()> {
    let mut before = BTreeMap::new();
    for name in MANAGED_VARIABLES {
        before.insert((*name).to_string(), store.get(name));
    }

    for name in MANAGED_VARIABLES {
        let result = match values.get(*name).and_then(Option::as_deref) {
            Some(value) => store.set(name, value),
            None => match store.delete(name) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(error),
            },
        };
        if let Err(error) = result {
            let mut rollback_failed = false;
            for rollback_name in MANAGED_VARIABLES {
                match before.get(*rollback_name).and_then(Option::as_deref) {
                    Some(value) => {
                        rollback_failed |= store.set(rollback_name, value).is_err();
                    }
                    None => {
                        rollback_failed |= store.delete(rollback_name).is_err();
                    }
                }
            }
            return Err(AppError::Config(format!(
                "Failed to update {name}; rollback status: {}: {error}",
                if rollback_failed {
                    "incomplete; manual recovery required"
                } else {
                    "restored"
                }
            )));
        }
    }
    Ok(())
}

#[cfg(all(windows, test))]
struct RegistryEnvStore(winreg::RegKey);

#[cfg(all(windows, test))]
impl UserEnvStore for RegistryEnvStore {
    fn get(&self, name: &str) -> Option<String> {
        self.0.get_value::<String, _>(name).ok()
    }

    fn set(&mut self, name: &str, value: &str) -> std::io::Result<()> {
        self.0.set_value(name, &value)
    }

    fn delete(&mut self, name: &str) -> std::io::Result<()> {
        self.0.delete_value(name)
    }
}

#[cfg(all(windows, test))]
fn apply_windows(values: &BTreeMap<String, Option<String>>) -> AppResult<()> {
    #[cfg(feature = "local-e2e")]
    if crate::test_support::active() {
        return Err(AppError::Unsupported(
            "Isolated deployment requires the transactional path".into(),
        ));
    }

    use winreg::enums::HKEY_CURRENT_USER;
    let (key, _) = winreg::RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey("Environment")
        .map_err(|error| AppError::Config(format!("Failed to open HKCU\\Environment: {error}")))?;
    let mut store = RegistryEnvStore(key);
    apply_env_values(&mut store, values)?;
    if broadcast_environment_change().is_err() {
        log::warn!("Environment saved; notification failed. Open a new login session if needed");
    }
    Ok(())
}

#[cfg(windows)]
fn broadcast_environment_change() -> AppResult<()> {
    #[cfg(feature = "local-e2e")]
    if crate::test_support::active() {
        return Ok(());
    }

    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
    };
    let environment = std::ffi::OsStr::new("Environment")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect::<Vec<_>>();
    let mut result = 0usize;
    let delivered = unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            environment.as_ptr() as isize,
            SMTO_ABORTIFHUNG,
            5_000,
            &mut result,
        )
    };
    if delivered == 0 {
        return Err(AppError::Config(
            "Updated HKCU\\Environment but failed to broadcast WM_SETTINGCHANGE".to_string(),
        ));
    }
    Ok(())
}

#[cfg(all(unix, test))]
fn apply_unix(values: &BTreeMap<String, Option<String>>) -> AppResult<()> {
    let home = crate::platform::home_dir()
        .ok_or_else(|| AppError::Config("Cannot resolve the user home directory".into()))?;
    apply_unix_at(&home, values)
}

/// Write the managed environment files and shell-profile blocks under `home`.
/// Split from [`apply_unix`] so tests can target a temporary home directory.
#[cfg(all(unix, test))]
fn apply_unix_at(home: &Path, values: &BTreeMap<String, Option<String>>) -> AppResult<()> {
    let writes = prepare_unix_at(home, values)?;
    let path = home.join(".copilot-byok-manager/cli-adapter-journal.json");
    let mut transaction =
        crate::transaction::Transaction::begin(path, &Uuid::new_v4().to_string(), writes)?;
    if let Err(error) = transaction.apply() {
        transaction.rollback()?;
        transaction.clear()?;
        return Err(error);
    }
    transaction.complete()
}

#[cfg(unix)]
fn render_posix_env(values: &BTreeMap<String, Option<String>>) -> String {
    let mut output =
        String::from("# Managed by CopilotBYOKManager. Do not edit while management is enabled.\n");
    for name in MANAGED_VARIABLES {
        if let Some(value) = values.get(*name).and_then(Option::as_deref) {
            output.push_str(&format!("export {name}={}\n", shell_quote(value)));
        } else {
            output.push_str(&format!("unset {name}\n"));
        }
    }
    output
}

#[cfg(unix)]
fn render_fish_env(values: &BTreeMap<String, Option<String>>) -> String {
    let mut output =
        String::from("# Managed by CopilotBYOKManager. Do not edit while management is enabled.\n");
    for name in MANAGED_VARIABLES {
        if let Some(value) = values.get(*name).and_then(Option::as_deref) {
            output.push_str(&format!("set -gx {name} {}\n", fish_quote(value)));
        } else {
            output.push_str(&format!("set -e {name}\n"));
        }
    }
    output
}

#[cfg(unix)]
fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace("'", "'\"'\"'"))
}

#[cfg(unix)]
fn fish_quote(value: &str) -> String {
    format!("'{}'", value.replace("\\", "\\\\").replace("'", "\\'"))
}

#[cfg(unix)]
fn replace_bounded_block(existing: &str, block: &str) -> AppResult<String> {
    if existing.matches(BLOCK_START).count() > 1 || existing.matches(BLOCK_END).count() > 1 {
        return Err(AppError::Config(
            "Multiple managed shell blocks require manual review".into(),
        ));
    }
    match (existing.find(BLOCK_START), existing.find(BLOCK_END)) {
        (None, None) => {
            let mut output = existing.trim_end_matches('\n').to_string();
            if !output.is_empty() {
                output.push_str("\n\n");
            }
            output.push_str(block);
            output.push('\n');
            Ok(output)
        }
        (Some(start), Some(end_start)) if end_start >= start => {
            let end = end_start + BLOCK_END.len();
            let mut output = String::new();
            output.push_str(&existing[..start]);
            output.push_str(block);
            output.push_str(&existing[end..]);
            if !output.ends_with('\n') {
                output.push('\n');
            }
            Ok(output)
        }
        _ => Err(AppError::Config(
            "Shell profile contains an incomplete CopilotBYOKManager block".into(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{ModelCapabilities, ModelSpec};
    use chrono::Utc;
    use std::io;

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
            id: "one".to_string(),
            name: "One".to_string(),
            enabled: true,
            base_url: "https://example.invalid/v1".to_string(),
            provider_kind,
            protocol,
            headers: BTreeMap::new(),
            models,
            secret_ref: "connection:one".to_string(),
            has_secret: true,
            secret_revision: 0,
            header_revision: 0,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }
    }

    pub(super) fn connection() -> Connection {
        let mut spec = model("gpt-example", true);
        spec.capabilities.max_output_tokens = Some(16_384);
        connection_with(ProviderKind::Openai, ApiProtocol::Responses, vec![spec])
    }

    #[test]
    fn maps_responses_provider_environment() {
        let values = desired_environment(&connection(), Some("secret")).expect("environment");
        assert_eq!(
            values["COPILOT_PROVIDER_WIRE_API"].as_deref(),
            Some("responses")
        );
        assert_eq!(values["COPILOT_MODEL"].as_deref(), Some("gpt-example"));
        assert_eq!(
            values["COPILOT_PROVIDER_API_KEY"].as_deref(),
            Some("secret")
        );
        assert_eq!(
            values["COPILOT_PROVIDER_MAX_OUTPUT_TOKENS"].as_deref(),
            Some("16384")
        );
    }

    #[test]
    fn anthropic_protocol_uses_anthropic_provider_type() {
        let connection = connection_with(
            ProviderKind::Custom,
            ApiProtocol::Messages,
            vec![model("m", true)],
        );
        let values = desired_environment(&connection, Some("secret")).expect("environment");
        assert_eq!(
            values["COPILOT_PROVIDER_TYPE"].as_deref(),
            Some("anthropic")
        );
        assert_eq!(values["COPILOT_PROVIDER_WIRE_API"], None);
    }

    #[test]
    fn explicit_protocol_wins_over_provider_label() {
        for provider in [
            ProviderKind::Openai,
            ProviderKind::Anthropic,
            ProviderKind::Azure,
            ProviderKind::Custom,
            ProviderKind::Local,
        ] {
            for (protocol, wire) in [
                (ApiProtocol::ChatCompletions, Some("completions")),
                (ApiProtocol::Responses, Some("responses")),
                (ApiProtocol::Messages, None),
            ] {
                let connection = connection_with(provider, protocol, vec![model("m", true)]);
                let result = desired_environment(&connection, Some("secret"));
                if provider == ProviderKind::Azure && protocol == ApiProtocol::Messages {
                    assert!(result.is_err());
                    continue;
                }
                let values = result.expect("projection");
                let expected_type = if protocol == ApiProtocol::Messages {
                    "anthropic"
                } else if provider == ProviderKind::Azure {
                    "azure"
                } else {
                    "openai"
                };
                assert_eq!(
                    values["COPILOT_PROVIDER_TYPE"].as_deref(),
                    Some(expected_type)
                );
                assert_eq!(values["COPILOT_PROVIDER_WIRE_API"].as_deref(), wire);
            }
        }
    }

    #[test]
    fn azure_connections_use_azure_provider_type() {
        let connection = connection_with(
            ProviderKind::Azure,
            ApiProtocol::Responses,
            vec![model("m", true)],
        );
        let values = desired_environment(&connection, None).expect("environment");
        assert_eq!(values["COPILOT_PROVIDER_TYPE"].as_deref(), Some("azure"));
        assert_eq!(
            values["COPILOT_PROVIDER_WIRE_API"].as_deref(),
            Some("responses")
        );
    }

    #[test]
    fn chat_completions_maps_to_completions_wire_api() {
        let connection = connection_with(
            ProviderKind::Openai,
            ApiProtocol::ChatCompletions,
            vec![model("m", true)],
        );
        let values = desired_environment(&connection, None).expect("environment");
        assert_eq!(values["COPILOT_PROVIDER_TYPE"].as_deref(), Some("openai"));
        assert_eq!(
            values["COPILOT_PROVIDER_WIRE_API"].as_deref(),
            Some("completions")
        );
    }

    #[test]
    fn first_enabled_model_drives_every_model_variable() {
        let connection = connection_with(
            ProviderKind::Openai,
            ApiProtocol::ChatCompletions,
            vec![model("disabled-model", false), model("active-model", true)],
        );
        let values = desired_environment(&connection, None).expect("environment");
        for name in [
            "COPILOT_MODEL",
            "COPILOT_PROVIDER_MODEL_ID",
            "COPILOT_PROVIDER_WIRE_MODEL",
        ] {
            assert_eq!(values[name].as_deref(), Some("active-model"), "{name}");
        }
    }

    #[test]
    fn switching_models_rewrites_every_model_variable() {
        let before = desired_environment(
            &connection_with(
                ProviderKind::Openai,
                ApiProtocol::ChatCompletions,
                vec![model("model-a", true)],
            ),
            Some("secret"),
        )
        .expect("environment for model-a");
        let after = desired_environment(
            &connection_with(
                ProviderKind::Openai,
                ApiProtocol::ChatCompletions,
                vec![model("model-b", true)],
            ),
            Some("secret"),
        )
        .expect("environment for model-b");

        for name in [
            "COPILOT_MODEL",
            "COPILOT_PROVIDER_MODEL_ID",
            "COPILOT_PROVIDER_WIRE_MODEL",
        ] {
            assert_eq!(before[name].as_deref(), Some("model-a"), "{name} before");
            assert_eq!(after[name].as_deref(), Some("model-b"), "{name} after");
        }
        // Routing variables stay stable across a pure model switch.
        assert_eq!(
            before["COPILOT_PROVIDER_TYPE"],
            after["COPILOT_PROVIDER_TYPE"]
        );
        assert_eq!(
            before["COPILOT_PROVIDER_BASE_URL"],
            after["COPILOT_PROVIDER_BASE_URL"]
        );
    }

    #[test]
    fn empty_secret_clears_api_key_but_keeps_routing() {
        let values = desired_environment(&connection(), Some("")).expect("environment");
        assert_eq!(values["COPILOT_PROVIDER_API_KEY"], None);
        assert_eq!(
            values["COPILOT_PROVIDER_BASE_URL"].as_deref(),
            Some("https://example.invalid/v1")
        );
    }

    #[test]
    fn header_placeholders_are_materialized_with_the_secret() {
        let mut connection = connection();
        connection
            .headers
            .insert("X-Custom-Auth".to_string(), "Bearer ${apiKey}".to_string());
        let values = desired_environment(&connection, Some("sekret")).expect("environment");
        assert_eq!(
            values["COPILOT_PROVIDER_HEADERS"].as_deref(),
            Some("X-Custom-Auth: Bearer sekret")
        );
    }

    #[test]
    fn a_connection_without_enabled_models_is_rejected() {
        let connection = connection_with(
            ProviderKind::Openai,
            ApiProtocol::ChatCompletions,
            vec![model("m", false)],
        );
        let error = desired_environment(&connection, None).expect_err("must fail");
        assert!(matches!(error, AppError::InvalidInput(_)));
    }

    #[derive(Default)]
    struct FakeEnvStore {
        values: BTreeMap<String, String>,
        fail_on_set: Option<String>,
    }

    impl UserEnvStore for FakeEnvStore {
        fn get(&self, name: &str) -> Option<String> {
            self.values.get(name).cloned()
        }

        fn set(&mut self, name: &str, value: &str) -> io::Result<()> {
            if self.fail_on_set.as_deref() == Some(name) {
                return Err(io::Error::new(io::ErrorKind::PermissionDenied, "injected"));
            }
            self.values.insert(name.to_string(), value.to_string());
            Ok(())
        }

        fn delete(&mut self, name: &str) -> io::Result<()> {
            match self.values.remove(name) {
                Some(_) => Ok(()),
                // Mirror the registry: deleting an absent value reports NotFound.
                None => Err(io::Error::new(io::ErrorKind::NotFound, "absent")),
            }
        }
    }

    fn populated_store() -> FakeEnvStore {
        let mut store = FakeEnvStore::default();
        store.values.insert(
            "COPILOT_PROVIDER_BASE_URL".to_string(),
            "https://old.invalid/v1".to_string(),
        );
        store
            .values
            .insert("COPILOT_MODEL".to_string(), "old-model".to_string());
        store
            .values
            .insert("UNRELATED_VARIABLE".to_string(), "must survive".to_string());
        store
    }

    #[test]
    fn apply_env_values_projects_and_clears_variables() {
        let mut store = populated_store();
        let values = desired_environment(
            &connection_with(
                ProviderKind::Openai,
                ApiProtocol::ChatCompletions,
                vec![model("new-model", true)],
            ),
            Some("new-secret"),
        )
        .expect("environment");
        apply_env_values(&mut store, &values).expect("apply");

        assert_eq!(
            store.values["COPILOT_PROVIDER_BASE_URL"],
            "https://example.invalid/v1"
        );
        assert_eq!(store.values["COPILOT_MODEL"], "new-model");
        assert_eq!(store.values["COPILOT_PROVIDER_API_KEY"], "new-secret");
        assert_eq!(store.values["COPILOT_PROVIDER_WIRE_API"], "completions");
        // Desired `None` entries clear stale variables.
        assert!(!store.values.contains_key("COPILOT_PROVIDER_HEADERS"));
        assert!(!store
            .values
            .contains_key("COPILOT_PROVIDER_MAX_OUTPUT_TOKENS"));
        // Variables CopilotBYOKManager does not manage are never touched.
        assert_eq!(store.values["UNRELATED_VARIABLE"], "must survive");
    }

    #[test]
    fn apply_env_values_restores_the_snapshot_on_failure() {
        let mut store = populated_store();
        store.fail_on_set = Some("COPILOT_MODEL".to_string());
        let values = desired_environment(
            &connection_with(
                ProviderKind::Openai,
                ApiProtocol::ChatCompletions,
                vec![model("new-model", true)],
            ),
            Some("new-secret"),
        )
        .expect("environment");

        let error = apply_env_values(&mut store, &values).expect_err("must fail");
        assert!(error.to_string().contains("COPILOT_MODEL"));

        // Every managed variable is back to its pre-apply state.
        assert_eq!(
            store.values["COPILOT_PROVIDER_BASE_URL"],
            "https://old.invalid/v1"
        );
        assert_eq!(store.values["COPILOT_MODEL"], "old-model");
        assert!(!store.values.contains_key("COPILOT_PROVIDER_API_KEY"));
        assert!(!store.values.contains_key("COPILOT_PROVIDER_TYPE"));
        assert_eq!(store.values["UNRELATED_VARIABLE"], "must survive");
    }

    #[test]
    fn repeated_apply_of_the_same_model_is_idempotent() {
        let mut store = FakeEnvStore::default();
        let values = desired_environment(&connection(), Some("secret")).expect("environment");
        apply_env_values(&mut store, &values).expect("first apply");
        let once = store.values.clone();
        apply_env_values(&mut store, &values).expect("second apply");
        assert_eq!(once, store.values);
    }

    #[cfg(unix)]
    #[test]
    fn updates_a_bounded_shell_block_idempotently() {
        let block = format!("{BLOCK_START}\n. '/tmp/env'\n{BLOCK_END}");
        let once = replace_bounded_block("export BEFORE=1\n", &block).expect("insert block");
        let twice = replace_bounded_block(&once, &block).expect("replace block");
        assert_eq!(once, twice);
        assert!(once.contains("export BEFORE=1"));
    }

    #[cfg(unix)]
    #[test]
    fn apply_unix_at_writes_managed_files_under_the_given_home() {
        let home = tempfile::tempdir().expect("temp home");
        let values = desired_environment(&connection(), Some("secret")).expect("environment");
        apply_unix_at(home.path(), &values).expect("first apply");
        // Re-applying must be idempotent for both env files and profile blocks.
        apply_unix_at(home.path(), &values).expect("second apply");

        let env_file = home.path().join(".copilot-byok-manager/copilot-cli-env.sh");
        let env_text = std::fs::read_to_string(&env_file).expect("env file");
        assert!(env_text.contains("export COPILOT_PROVIDER_TYPE='openai'"));
        assert!(env_text.contains("export COPILOT_MODEL='gpt-example'"));
        assert!(env_text.contains("export COPILOT_PROVIDER_API_KEY='secret'"));
        assert!(env_text.contains("unset COPILOT_PROVIDER_HEADERS"));

        let fish_file = home
            .path()
            .join(".copilot-byok-manager/copilot-cli-env.fish");
        let fish_text = std::fs::read_to_string(&fish_file).expect("fish env file");
        assert!(fish_text.contains("set -gx COPILOT_MODEL 'gpt-example'"));

        for name in [".profile", ".bashrc", ".zshrc"] {
            let text = std::fs::read_to_string(home.path().join(name)).expect("profile file");
            assert_eq!(text.matches(BLOCK_START).count(), 1, "{name}");
            assert!(text.contains(". '"), "{name}");
        }
        let fish_hook = home
            .path()
            .join(".config/fish/conf.d/copilot-byok-manager-copilot.fish");
        assert!(fish_hook.is_file());
    }

    #[cfg(unix)]
    #[test]
    fn apply_unix_at_refuses_a_symlinked_profile() {
        let home = tempfile::tempdir().expect("temp home");
        let outside = home.path().join("elsewhere");
        std::fs::write(&outside, "export REAL=1\n").expect("outside file");
        std::os::unix::fs::symlink(&outside, home.path().join(".bashrc")).expect("symlink");

        let values = desired_environment(&connection(), Some("secret")).expect("environment");
        let error = apply_unix_at(home.path(), &values).expect_err("must refuse symlink");
        assert!(matches!(error, AppError::InvalidInput(_)));
    }
}
