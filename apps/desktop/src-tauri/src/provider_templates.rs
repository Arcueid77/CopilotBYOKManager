//! Bundled form defaults and offline URL previews for the reviewed adapters.
use crate::adapters::jetbrains::byok;
use crate::domain::{ApiProtocol, ProviderKind};
use crate::validation;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use url::Url;

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProviderTemplate {
    id: String,
    name: String,
    provider_kind: ProviderKind,
    protocol: ApiProtocol,
    base_url: String,
    headers: BTreeMap<String, String>,
}

#[tauri::command]
pub fn get_provider_templates() -> Result<Vec<ProviderTemplate>, String> {
    serde_json::from_str(include_str!("../../web/provider-presets.json"))
        .map_err(|_| "Built-in provider templates are unavailable".into())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RouteNote {
    InvalidEndpoint,
    ProtocolMismatch,
    CliUseBase,
    JetBrainsQuery,
    JetBrainsRewrite,
    QueryHidden,
    AzureDeployment,
    ReplaceAzureResource,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Route {
    url: Option<String>,
    note: Option<RouteNote>,
}

impl Route {
    fn result(url: String) -> Self {
        Self {
            url: Some(url),
            note: None,
        }
    }

    fn note(note: RouteNote) -> Self {
        Self {
            url: None,
            note: Some(note),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderRoutes {
    vscode: Route,
    cli: Route,
    jetbrains: Route,
}

const fn suffix(protocol: ApiProtocol) -> &'static str {
    match protocol {
        ApiProtocol::ChatCompletions => "/chat/completions",
        ApiProtocol::Responses => "/responses",
        ApiProtocol::Messages => "/messages",
    }
}

fn explicit_path(path: &str) -> Option<ApiProtocol> {
    [
        ApiProtocol::Messages,
        ApiProtocol::Responses,
        ApiProtocol::ChatCompletions,
    ]
    .into_iter()
    .find(|protocol| path.contains(suffix(*protocol)))
}

pub(crate) fn vscode_protocol_mismatch(base_url: &str, protocol: ApiProtocol) -> bool {
    Url::parse(base_url).is_ok_and(|url| {
        let path = url.path().trim_end_matches('/');
        !path.ends_with(suffix(protocol))
            && [
                ApiProtocol::Messages,
                ApiProtocol::Responses,
                ApiProtocol::ChatCompletions,
            ]
            .into_iter()
            .any(|other| path.ends_with(suffix(other)))
    })
}

pub(crate) fn cli_needs_base_url(
    base_url: &str,
    protocol: ApiProtocol,
    kind: ProviderKind,
) -> bool {
    kind != ProviderKind::Azure
        && Url::parse(base_url).is_ok_and(|url| {
            let path = url.path().trim_end_matches('/');
            [
                ApiProtocol::ChatCompletions,
                ApiProtocol::Responses,
                ApiProtocol::Messages,
            ]
            .into_iter()
            .any(|wire| path.ends_with(suffix(wire)))
                || (protocol == ApiProtocol::Messages && path.ends_with("/v1"))
        })
}

fn vscode_route(base: &str, path: &str, protocol: ApiProtocol) -> Route {
    if explicit_path(path).is_some() {
        return if vscode_protocol_mismatch(base, protocol) {
            Route {
                url: Some(base.into()),
                note: Some(RouteNote::ProtocolMismatch),
            }
        } else {
            Route::result(base.into())
        };
    }
    let base = base.strip_suffix('/').unwrap_or(base);
    let versioned = base
        .rsplit('/')
        .next()
        .and_then(|tail| tail.strip_prefix('v'))
        .is_some_and(|digits| {
            !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
        });
    Route::result(format!(
        "{base}{}{}",
        if versioned { "" } else { "/v1" },
        suffix(protocol)
    ))
}

fn cli_route(base: &str, url: &Url, protocol: ApiProtocol, kind: ProviderKind) -> Route {
    let path = url.path().trim_end_matches('/');
    if kind == ProviderKind::Azure && !path.ends_with("/openai/v1") {
        return Route::note(RouteNote::AzureDeployment);
    }
    let route = format!(
        "{}{}{}",
        base.trim_end_matches('/'),
        if protocol == ApiProtocol::Messages {
            "/v1"
        } else {
            ""
        },
        suffix(protocol)
    );
    Route {
        url: Some(route),
        note: cli_needs_base_url(base, protocol, kind).then_some(RouteNote::CliUseBase),
    }
}

#[tauri::command]
pub fn describe_provider_routes(
    base_url: String,
    protocol: ApiProtocol,
    provider_kind: ProviderKind,
) -> ProviderRoutes {
    let all = |note| ProviderRoutes {
        vscode: Route::note(note),
        cli: Route::note(note),
        jetbrains: Route::note(note),
    };
    let base_url = base_url.trim();
    if validation::validate_endpoint(base_url).is_err()
        || provider_kind == ProviderKind::Azure && protocol == ApiProtocol::Messages
    {
        return all(RouteNote::InvalidEndpoint);
    }
    let Ok(mut url) = Url::parse(base_url) else {
        return all(RouteNote::InvalidEndpoint);
    };
    if url.host_str() == Some("your-resource.openai.azure.com") {
        return all(RouteNote::ReplaceAzureResource);
    }
    if url.query().is_some() {
        url.set_query(None);
        let mut vscode = if explicit_path(url.path()).is_some() {
            vscode_route(url.as_str(), url.path(), protocol)
        } else {
            Route::note(RouteNote::QueryHidden)
        };
        vscode.note.get_or_insert(RouteNote::QueryHidden);
        return ProviderRoutes {
            vscode,
            cli: Route::note(RouteNote::QueryHidden),
            jetbrains: Route::note(RouteNote::JetBrainsQuery),
        };
    }
    ProviderRoutes {
        vscode: vscode_route(base_url, url.path(), protocol),
        cli: cli_route(base_url, &url, protocol, provider_kind),
        jetbrains: match byok::effective_endpoint_for(base_url, protocol) {
            Ok(endpoint) => Route::result(endpoint),
            Err(_) => Route::note(RouteNote::JetBrainsRewrite),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_templates_are_credential_free_and_valid() {
        let templates = get_provider_templates().unwrap();
        let names: Vec<_> = templates.iter().map(|entry| entry.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "OpenAI",
                "Anthropic",
                "Azure OpenAI",
                "OpenRouter",
                "DeepSeek",
                "Ollama",
                "vLLM",
                "LiteLLM"
            ]
        );
        for entry in templates {
            validation::validate_endpoint(&entry.base_url).unwrap();
            validation::validate_headers(&entry.headers).unwrap();
            assert!(entry.headers.iter().all(|(name, value)| {
                matches!(
                    (name.as_str(), value.as_str()),
                    ("anthropic-version", "2023-06-01") | ("api-key", "${apiKey}")
                )
            }));
        }
    }

    #[test]
    fn route_preview_tracks_client_specific_versioning_and_never_echoes_query_values() {
        let routes = describe_provider_routes(
            "https://example.invalid".into(),
            ApiProtocol::Responses,
            ProviderKind::Openai,
        );
        assert_eq!(
            routes.vscode.url.as_deref(),
            Some("https://example.invalid/v1/responses")
        );
        assert_eq!(
            routes.cli.url.as_deref(),
            Some("https://example.invalid/responses")
        );
        assert_eq!(routes.jetbrains.url, routes.vscode.url);
        let routes = describe_provider_routes(
            "https://example.invalid/v1".into(),
            ApiProtocol::Messages,
            ProviderKind::Anthropic,
        );
        assert_eq!(
            routes.cli.url.as_deref(),
            Some("https://example.invalid/v1/v1/messages")
        );
        assert_eq!(routes.cli.note, Some(RouteNote::CliUseBase));
        let routes = describe_provider_routes(
            "https://example.invalid/v2".into(),
            ApiProtocol::Messages,
            ProviderKind::Anthropic,
        );
        assert_eq!(routes.jetbrains.note, Some(RouteNote::JetBrainsRewrite));
        let routes = describe_provider_routes("https://example.invalid/openai/deployments/d/chat/completions?signature=private-fixture".into(), ApiProtocol::ChatCompletions, ProviderKind::Azure);
        assert_eq!(routes.jetbrains.note, Some(RouteNote::JetBrainsQuery));
        assert!(!serde_json::to_string(&routes)
            .unwrap()
            .contains("private-fixture"));
    }
}
