//! Settings, preset, and config transfer types.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Opaque subscription id returned by context subscriptions.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SubscriptionId(pub String);

impl SubscriptionId {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for SubscriptionId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// A preset: config patch + bindings applied atomically.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preset {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Config patch object (TOML/JSON-compatible map). Applied over current config.
    #[serde(default)]
    pub config_patch: Value,
    /// Bindings to apply as part of this preset.
    #[serde(default)]
    pub bindings: Vec<PresetBinding>,
}

/// Binding as carried inside a preset / settings transfer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresetBinding {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub chord: Value,
    pub command: String,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub params: Value,
    #[serde(default = "default_scope")]
    pub scope: String,
    #[serde(default)]
    pub allow_repeat: bool,
    #[serde(default)]
    pub requires_document: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin_id: Option<String>,
}

fn default_scope() -> String {
    "application".to_owned()
}

/// Result of a config import dry-run or actual import.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportOutcome {
    pub diff: ConfigDiff,
    pub validation: ImportValidation,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub applied: Option<bool>,
}

/// Diff summary for config import.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ConfigDiff {
    #[serde(default)]
    pub changed_keys: Vec<String>,
    #[serde(default)]
    pub added_bindings: usize,
    #[serde(default)]
    pub removed_bindings: usize,
}

/// Validation result for config import.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ImportValidation {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// Result of config export.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportOutcome {
    pub blob_base64: String,
}

/// Shortcut binding wire type (JSON-RPC).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutBinding {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Single chord string like "Ctrl+Alt+1" (sequence not supported in Phase D).
    pub chord: String,
    pub command: String,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub params: Value,
    #[serde(default = "default_scope")]
    pub scope: String,
    #[serde(default)]
    pub allow_repeat: bool,
    #[serde(default)]
    pub requires_document: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin_id: Option<String>,
    #[serde(default)]
    pub disabled: bool,
}

/// Conflict detected during shortcut registration/check.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutConflictInfo {
    pub chord: String,
    pub with_binding_id: String,
    pub severity: String,
}
