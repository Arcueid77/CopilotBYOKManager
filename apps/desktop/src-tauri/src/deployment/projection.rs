//! Semantic comparison of one provider's allowlisted, non-credential fields.
use crate::domain::DeploymentDiff;
use crate::error::AppResult;
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default, Serialize)]
pub(crate) struct Projection {
    pub name: Value,
    pub endpoint: Value,
    pub protocol: Value,
    pub settings: Value,
    pub headers: BTreeSet<String>,
    pub key_present: bool,
    pub models: BTreeMap<String, Model>,
    pub order: Vec<String>,
}

#[derive(Default, Serialize)]
pub(crate) struct Model {
    pub endpoint: Value,
    pub protocol: Value,
    pub settings: Value,
    /// CLI projects the provider label as part of each model's display name.
    pub provider_label: Option<String>,
}

impl Projection {
    pub fn fingerprint(&self) -> AppResult<String> {
        crate::fingerprint::json("provider-structure-v1", self)
    }

    pub fn add_model(&mut self, id: &str, model: Model) -> AppResult<()> {
        if id.is_empty()
            || id.len() > 512
            || self.models.len() >= 256
            || self.models.insert(id.to_owned(), model).is_some()
        {
            return Err(crate::deployment::ownership::conflict());
        }
        self.order.push(id.to_owned());
        Ok(())
    }

    pub fn diff(before: Option<&Self>, after: Option<&Self>) -> DeploymentDiff {
        let mut diff = DeploymentDiff {
            provider_added: before.is_none() && after.is_some(),
            provider_removed: before.is_some() && after.is_none(),
            ..Default::default()
        };
        match (before, after) {
            (Some(old), Some(new)) => {
                diff.endpoint_changed = old.endpoint != new.endpoint
                    || route_values(old, |model| &model.endpoint)
                        != route_values(new, |model| &model.endpoint);
                diff.protocol_changed = old.protocol != new.protocol
                    || route_values(old, |model| &model.protocol)
                        != route_values(new, |model| &model.protocol);
                diff.name_changed = old.name != new.name;
                diff.settings_changed = old.settings != new.settings || old.headers != new.headers;
                diff.credential_changed = old.key_present != new.key_present;
                for (id, model) in &old.models {
                    if let Some(next) = new.models.get(id) {
                        diff.endpoint_changed |= model.endpoint != next.endpoint;
                        diff.protocol_changed |= model.protocol != next.protocol;
                        diff.name_changed |= model.provider_label != next.provider_label;
                        diff.models_changed += usize::from(model.settings != next.settings);
                    } else {
                        diff.models_removed += 1;
                    }
                }
                diff.models_added = new
                    .models
                    .keys()
                    .filter(|id| !old.models.contains_key(*id))
                    .count();
                let old_order = old.order.iter().filter(|id| new.models.contains_key(*id));
                let new_order = new.order.iter().filter(|id| old.models.contains_key(*id));
                diff.settings_changed |= !old_order.eq(new_order);
            }
            (None, Some(new)) => {
                diff.models_added = new.models.len();
                diff.credential_changed = new.key_present;
            }
            (Some(old), None) => {
                diff.models_removed = old.models.len();
                diff.credential_changed = old.key_present;
            }
            (None, None) => {}
        }
        diff
    }
}

fn route_values(projection: &Projection, field: fn(&Model) -> &Value) -> BTreeSet<&str> {
    projection
        .models
        .values()
        .filter_map(|model| field(model).as_str())
        .collect()
}

pub(crate) struct Change {
    pub before: Option<Projection>,
    pub after: Option<Projection>,
    pub before_claim: Option<String>,
    pub legacy_before_claim: Option<String>,
    pub credential_changed: bool,
    pub headers_changed: bool,
}

impl Change {
    pub fn matches_claim(&self, published: &str) -> bool {
        self.before_claim.as_deref() == Some(published)
            || self.legacy_before_claim.as_deref() == Some(published)
    }
}

/// Retain existing full ownership proofs while ignoring object-key order in
/// newly published JSON groups. This hash stays separate from observation.
pub(crate) fn json_claim(
    domain: &str,
    projection: &impl Serialize,
    canonical: bool,
) -> AppResult<String> {
    if !canonical {
        return crate::fingerprint::json(domain, projection);
    }
    let mut value =
        serde_json::to_value(projection).map_err(|_| crate::deployment::ownership::conflict())?;
    value.sort_all_objects();
    crate::fingerprint::json(domain, &value)
}

// Renderers supply explicit field names. Never include opaque nested objects or
// arbitrary header values in a structural fingerprint.
pub(crate) fn scalar(value: &Value) -> Value {
    if value.is_object() || value.is_array() {
        Value::Null
    } else {
        value.clone()
    }
}

pub(crate) fn fields(value: &Value, keys: &[&str]) -> Value {
    Value::Object(
        keys.iter()
            .filter_map(|key| value.get(*key).map(|v| (key.to_string(), scalar(v))))
            .collect::<Map<_, _>>(),
    )
}

pub(crate) fn header_names(value: &Value) -> BTreeSet<String> {
    value
        .as_object()
        .into_iter()
        .flat_map(|map| map.keys())
        .map(|name| name.to_ascii_lowercase())
        .collect()
}

/// Compare header templates within native review. A key rotation alone should
/// not appear as an edit to each materialized header derived from that key.
pub(crate) fn header_settings(value: &Value, key: Option<&str>) -> BTreeMap<String, String> {
    let key = key.filter(|key| !key.is_empty());
    value
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(name, value)| {
            let value = value.as_str()?;
            let normalized =
                key.map_or_else(|| value.to_owned(), |key| value.replace(key, "${apiKey}"));
            Some((name.to_ascii_lowercase(), normalized))
        })
        .collect()
}

/// Used only to render a key-present projection while observing metadata.
pub(crate) const KEY_PRESENT: &str = "metadata-only-placeholder";

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn replacing_all_models_still_reports_a_changed_per_model_endpoint() {
        let mut old = Projection::default();
        let mut new = Projection::default();
        old.add_model(
            "old",
            Model {
                endpoint: json!("https://old.invalid"),
                ..Default::default()
            },
        )
        .unwrap();
        new.add_model(
            "new",
            Model {
                endpoint: json!("https://new.invalid"),
                ..Default::default()
            },
        )
        .unwrap();
        let diff = Projection::diff(Some(&old), Some(&new));
        assert!(diff.endpoint_changed);
        assert_eq!(
            (diff.models_added, diff.models_removed, diff.models_changed),
            (1, 1, 0)
        );
    }
}
