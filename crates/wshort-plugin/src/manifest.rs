//! `plugin.json` model and semantic validation.
//!
//! Parsing is strict (`deny_unknown_fields`): a typo must fail, not be
//! silently ignored. Nothing here executes plugin code.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path};

use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};
use wshort_domain::{
    Capability, CommandId, Permission, PermissionSet, Result, RiskLevel, WShortError,
};
use wshort_shortcut::parse_chord;

/// File name expected inside every plugin directory.
pub const MANIFEST_FILE: &str = "plugin.json";
/// Manifest schema version understood by this build.
pub const SUPPORTED_SCHEMA_VERSION: u32 = 1;
/// Upper bound for `plugin.json`; a manifest is metadata, not a bundle.
pub const MAX_MANIFEST_BYTES: u64 = 256 * 1024;

const MAX_NAME_CHARS: usize = 128;
const MAX_DESCRIPTION_CHARS: usize = 4 * 1024;
const MAX_PATH_BYTES: usize = 1024;

/// Versions of the running host that a manifest is checked against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostVersions {
    /// Public API version (`apiVersion` in the manifest).
    pub api: Version,
    /// Application version (`engines.wshort` in the manifest).
    pub app: Version,
}

impl HostVersions {
    #[must_use]
    pub fn new(api: Version, app: Version) -> Self {
        Self { api, app }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginManifest {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub version: Version,
    pub api_version: VersionReq,
    pub author: Author,
    #[serde(default)]
    pub description: String,
    pub entry: String,
    #[serde(default)]
    pub dependencies: BTreeMap<String, VersionReq>,
    #[serde(default)]
    pub permissions: Vec<Permission>,
    #[serde(default)]
    pub commands: Vec<PluginCommand>,
    #[serde(default)]
    pub contributes: Contributions,
    #[serde(default)]
    pub engines: Engines,
}

impl PluginManifest {
    /// Parse a manifest from raw bytes, with a size cap applied first.
    pub fn from_json(bytes: &[u8], hint: &str) -> Result<Self> {
        if bytes.len() as u64 > MAX_MANIFEST_BYTES {
            return Err(manifest_invalid(
                hint,
                format!("{MANIFEST_FILE} exceeds {MAX_MANIFEST_BYTES} bytes"),
            ));
        }
        serde_json::from_slice(bytes).map_err(|error| {
            manifest_invalid(hint, format!("cannot parse {MANIFEST_FILE}: {error}"))
        })
    }

    /// Validate the whole manifest against the host and return the deduplicated
    /// permission grant.
    pub fn validate(&self, host: &HostVersions) -> Result<PermissionSet> {
        let plugin = self.validation_label();

        if self.schema_version != SUPPORTED_SCHEMA_VERSION {
            return Err(manifest_invalid(
                &plugin,
                format!(
                    "schemaVersion {} is not supported (expected {SUPPORTED_SCHEMA_VERSION})",
                    self.schema_version
                ),
            ));
        }
        validate_id(&plugin, &self.id)?;
        validate_text(&plugin, "name", &self.name, MAX_NAME_CHARS)?;
        if self.description.chars().count() > MAX_DESCRIPTION_CHARS {
            return Err(manifest_invalid(
                &plugin,
                format!("description exceeds {MAX_DESCRIPTION_CHARS} characters"),
            ));
        }

        if !self.api_version.matches(&host.api) {
            return Err(WShortError::PluginVersionIncompatible {
                plugin: plugin.clone(),
                field: "apiVersion".to_owned(),
                required: self.api_version.to_string(),
                host: host.api.to_string(),
            });
        }
        if self
            .engines
            .wshort
            .as_ref()
            .is_some_and(|engine| !engine.matches(&host.app))
        {
            let required = self
                .engines
                .wshort
                .as_ref()
                .map(ToString::to_string)
                .unwrap_or_default();
            return Err(WShortError::PluginVersionIncompatible {
                plugin: plugin.clone(),
                field: "engines.wshort".to_owned(),
                required,
                host: host.app.to_string(),
            });
        }

        validate_relative_path(&plugin, "entry", &self.entry)?;
        if !has_extension(&self.entry, &["ts", "js"]) {
            return Err(manifest_invalid(&plugin, "entry must end with .ts or .js"));
        }

        for dependency in self.dependencies.keys() {
            validate_id(&plugin, dependency)?;
            if dependency == &self.id {
                return Err(manifest_invalid(
                    &plugin,
                    "a plugin cannot depend on itself",
                ));
            }
        }

        let mut command_ids = BTreeSet::new();
        for command in &self.commands {
            let command_id = CommandId::parse(command.id.clone()).map_err(|_| {
                manifest_invalid(&plugin, format!("invalid command id {:?}", command.id))
            })?;
            if !command_ids.insert(command_id) {
                return Err(manifest_invalid(
                    &plugin,
                    format!("duplicate command id {:?}", command.id),
                ));
            }
            validate_text(&plugin, "command.title", &command.title, MAX_NAME_CHARS)?;
            if let Some(chord) = &command.default_chord {
                parse_chord(chord).map_err(|error| {
                    manifest_invalid(&plugin, format!("invalid defaultChord {chord:?}: {error}"))
                })?;
            }
        }

        if let Some(settings) = &self.contributes.settings {
            validate_relative_path(&plugin, "contributes.settings", settings)?;
            if !has_extension(settings, &["json"]) {
                return Err(manifest_invalid(
                    &plugin,
                    "contributes.settings must end with .json",
                ));
            }
        }
        for (field, paths) in [
            ("contributes.presets", &self.contributes.presets),
            ("contributes.snippets", &self.contributes.snippets),
        ] {
            for path in paths {
                validate_relative_path(&plugin, field, path)?;
            }
        }

        Ok(PermissionSet::from_grants(self.permissions.iter().copied()))
    }

    fn validation_label(&self) -> String {
        if self.id.is_empty() {
            "<unknown>".to_owned()
        } else {
            self.id.clone()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Author {
    pub name: String,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginCommand {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub default_chord: Option<String>,
    #[serde(default)]
    pub requires: Vec<Capability>,
    #[serde(default = "default_risk")]
    pub risk: RiskLevel,
}

fn default_risk() -> RiskLevel {
    RiskLevel::Low
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Contributions {
    #[serde(default)]
    pub settings: Option<String>,
    #[serde(default)]
    pub presets: Vec<String>,
    #[serde(default)]
    pub snippets: Vec<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Engines {
    #[serde(default)]
    pub wshort: Option<VersionReq>,
}

fn manifest_invalid(plugin: &str, detail: impl Into<String>) -> WShortError {
    WShortError::PluginManifestInvalid {
        plugin: plugin.to_owned(),
        detail: detail.into(),
    }
}

fn validate_text(plugin: &str, field: &str, value: &str, max: usize) -> Result<()> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(manifest_invalid(
            plugin,
            format!("{field} must not be empty"),
        ));
    }
    if value.chars().count() > max {
        return Err(manifest_invalid(
            plugin,
            format!("{field} exceeds {max} characters"),
        ));
    }
    if value.chars().any(char::is_control) {
        return Err(manifest_invalid(
            plugin,
            format!("{field} contains a control character"),
        ));
    }
    Ok(())
}

fn validate_id(plugin: &str, id: &str) -> Result<()> {
    if is_valid_plugin_id(id) {
        Ok(())
    } else {
        Err(manifest_invalid(
            plugin,
            format!("invalid plugin id {id:?}; expected @scope/name"),
        ))
    }
}

/// `@scope/name` with lowercase ASCII scope/name up to 64 bytes each.
#[must_use]
pub fn is_valid_plugin_id(id: &str) -> bool {
    let Some(rest) = id.strip_prefix('@') else {
        return false;
    };
    let mut parts = rest.split('/');
    let (Some(scope), Some(name), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let valid_part = |part: &str| {
        !part.is_empty()
            && part.len() <= 64
            && part.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-' || byte == b'_'
            })
    };
    valid_part(scope) && valid_part(name)
}

/// Validate a portable relative path: no absolute roots, drive letters, `..`,
/// backslashes, or empty components.
pub fn validate_relative_path(plugin: &str, field: &str, raw: &str) -> Result<()> {
    let invalid = |reason: &str| manifest_invalid(plugin, format!("{field} {reason}: {raw:?}"));
    if raw.is_empty() {
        return Err(invalid("must not be empty"));
    }
    if raw.len() > MAX_PATH_BYTES {
        return Err(invalid("is too long"));
    }
    if raw.contains('\0') {
        return Err(invalid("contains a NUL byte"));
    }
    if raw.contains('\\') {
        return Err(invalid("must use forward slashes"));
    }
    if raw.contains(':') {
        return Err(invalid("must not contain a drive or stream separator"));
    }
    let path = Path::new(raw);
    if path.is_absolute() {
        return Err(invalid("must be relative"));
    }
    let mut components = 0usize;
    for component in path.components() {
        match component {
            Component::Normal(_) => components += 1,
            Component::CurDir => return Err(invalid("must not contain . components")),
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(invalid("must stay inside the plugin directory"));
            }
        }
    }
    if components == 0 {
        return Err(invalid("must name a file"));
    }
    Ok(())
}

fn has_extension(raw: &str, allowed: &[&str]) -> bool {
    match Path::new(raw)
        .extension()
        .and_then(|extension| extension.to_str())
    {
        Some(extension) => allowed
            .iter()
            .any(|candidate| extension.eq_ignore_ascii_case(candidate)),
        None => false,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn host() -> HostVersions {
        HostVersions::new(
            Version::parse("1.2.3").unwrap(),
            Version::parse("0.1.0").unwrap(),
        )
    }

    fn sample() -> PluginManifest {
        let raw = br#"{
            "schemaVersion": 1,
            "id": "@wshort/caption-pro",
            "name": "Caption Pro",
            "version": "1.2.0",
            "apiVersion": "^1.0",
            "author": { "name": "WShort" },
            "entry": "main.ts",
            "permissions": ["document.read", "document.write"],
            "commands": [
                {
                    "id": "caption.insertFigure",
                    "title": "Insert Figure Caption",
                    "defaultChord": "Ctrl+Alt+G",
                    "requires": ["document.caption.insert"],
                    "risk": "low"
                }
            ]
        }"#;
        PluginManifest::from_json(raw, "@wshort/caption-pro").unwrap()
    }

    #[test]
    fn valid_manifest_yields_permission_set() {
        let manifest = sample();
        let permissions = manifest.validate(&host()).unwrap();
        assert!(permissions.allows(Permission::DocumentRead));
        assert!(permissions.allows(Permission::DocumentWrite));
        assert!(!permissions.allows(Permission::PluginManage));
    }

    #[test]
    fn unknown_fields_are_rejected() {
        let raw = br#"{
            "schemaVersion": 1,
            "id": "@a/b",
            "name": "B",
            "version": "1.0.0",
            "apiVersion": "^1",
            "author": { "name": "A" },
            "entry": "main.js",
            "typoField": true
        }"#;
        let error = PluginManifest::from_json(raw, "@a/b").unwrap_err();
        assert_eq!(error.code(), "WSH-PLUG-0401");
    }

    #[test]
    fn unknown_permission_fails_closed() {
        let raw = br#"{
            "schemaVersion": 1,
            "id": "@a/b",
            "name": "B",
            "version": "1.0.0",
            "apiVersion": "^1",
            "author": { "name": "A" },
            "entry": "main.js",
            "permissions": ["document.everything"]
        }"#;
        let error = PluginManifest::from_json(raw, "@a/b").unwrap_err();
        assert_eq!(error.code(), "WSH-PLUG-0401");
    }

    #[test]
    fn api_version_mismatch_is_reported() {
        let mut manifest = sample();
        manifest.api_version = VersionReq::parse("^2.0").unwrap();
        let error = manifest.validate(&host()).unwrap_err();
        assert_eq!(error.code(), "WSH-PLUG-0408");
    }

    #[test]
    fn entry_must_stay_inside_the_plugin_directory() {
        for entry in ["../evil.js", "/etc/passwd", "main.exe", "main.js\\x"] {
            let mut manifest = sample();
            manifest.entry = entry.to_owned();
            let error = manifest.validate(&host()).unwrap_err();
            assert_eq!(error.code(), "WSH-PLUG-0401", "{entry}");
        }
    }

    #[test]
    fn plugin_ids_follow_the_at_scope_name_shape() {
        assert!(is_valid_plugin_id("@wshort/caption-pro"));
        assert!(is_valid_plugin_id("@a/b_1"));
        assert!(!is_valid_plugin_id("wshort/caption-pro"));
        assert!(!is_valid_plugin_id("@wshort/caption/pro"));
        assert!(!is_valid_plugin_id("@WShort/caption"));
        assert!(!is_valid_plugin_id("@/name"));
        assert!(!is_valid_plugin_id("@scope/"));
        assert!(!is_valid_plugin_id("@scope/na me"));
    }

    #[test]
    fn duplicate_commands_and_bad_chords_are_rejected() {
        let mut manifest = sample();
        manifest.commands.push(manifest.commands[0].clone());
        assert_eq!(
            manifest.validate(&host()).unwrap_err().code(),
            "WSH-PLUG-0401"
        );

        let mut manifest = sample();
        manifest.commands[0].default_chord = Some("Ctrl+NotAKey".to_owned());
        assert_eq!(
            manifest.validate(&host()).unwrap_err().code(),
            "WSH-PLUG-0401"
        );
    }

    #[test]
    fn self_dependency_is_rejected() {
        let mut manifest = sample();
        manifest
            .dependencies
            .insert(manifest.id.clone(), VersionReq::parse("^1").unwrap());
        assert_eq!(
            manifest.validate(&host()).unwrap_err().code(),
            "WSH-PLUG-0401"
        );
    }
}
