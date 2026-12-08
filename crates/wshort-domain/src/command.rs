//! Commands, permissions, and host capabilities.
//!
//! A command is inert metadata; execution lives in `wshort-core`. Keeping the
//! description here means the same registry can feed `command.list`, permission
//! checks, and the generated SDK table (ADR-0018).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::{Result, WShortError};

/// What a caller is allowed to do. Mirrors the `Permission` column of
/// `docs/API_SPECIFICATION.md` section 5.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Permission {
    #[serde(rename = "document.read")]
    DocumentRead,
    #[serde(rename = "document.write")]
    DocumentWrite,
    #[serde(rename = "document.structure")]
    DocumentStructure,
    #[serde(rename = "settings")]
    Settings,
    #[serde(rename = "plugin.manage")]
    PluginManage,
    #[serde(rename = "plugin.state")]
    PluginState,
}

impl Permission {
    /// Wire name used by the API contract.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DocumentRead => "document.read",
            Self::DocumentWrite => "document.write",
            Self::DocumentStructure => "document.structure",
            Self::Settings => "settings",
            Self::PluginManage => "plugin.manage",
            Self::PluginState => "plugin.state",
        }
    }

    /// Every permission, in contract order.
    pub const ALL: [Self; 6] = [
        Self::DocumentRead,
        Self::DocumentWrite,
        Self::DocumentStructure,
        Self::Settings,
        Self::PluginManage,
        Self::PluginState,
    ];
}

/// Host feature that must exist before a method is offered. Mirrors the
/// `Capability` column of `docs/API_SPECIFICATION.md` section 5.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Capability {
    #[serde(rename = "document.readContext")]
    DocumentReadContext,
    #[serde(rename = "document.applyStyle")]
    DocumentApplyStyle,
    #[serde(rename = "document.caption.insert")]
    DocumentCaptionInsert,
    #[serde(rename = "document.list.insert")]
    DocumentListInsert,
    #[serde(rename = "document.field.updateAll")]
    DocumentFieldUpdateAll,
    #[serde(rename = "document.pageNumbering.configure")]
    DocumentPageNumberingConfigure,
    #[serde(rename = "document.section.manage")]
    DocumentSectionManage,
    #[serde(rename = "document.bibliography.format")]
    DocumentBibliographyFormat,
    #[serde(rename = "shortcut.register")]
    ShortcutRegister,
    #[serde(rename = "plugin.manage")]
    PluginManage,
}

impl Capability {
    /// Wire name used in the `capabilities` map.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DocumentReadContext => "document.readContext",
            Self::DocumentApplyStyle => "document.applyStyle",
            Self::DocumentCaptionInsert => "document.caption.insert",
            Self::DocumentListInsert => "document.list.insert",
            Self::DocumentFieldUpdateAll => "document.field.updateAll",
            Self::DocumentPageNumberingConfigure => "document.pageNumbering.configure",
            Self::DocumentSectionManage => "document.section.manage",
            Self::DocumentBibliographyFormat => "document.bibliography.format",
            Self::ShortcutRegister => "shortcut.register",
            Self::PluginManage => "plugin.manage",
        }
    }

    /// Every capability, in contract order.
    pub const ALL: [Self; 10] = [
        Self::DocumentReadContext,
        Self::DocumentApplyStyle,
        Self::DocumentCaptionInsert,
        Self::DocumentListInsert,
        Self::DocumentFieldUpdateAll,
        Self::DocumentPageNumberingConfigure,
        Self::DocumentSectionManage,
        Self::DocumentBibliographyFormat,
        Self::ShortcutRegister,
        Self::PluginManage,
    ];
}

/// Immutable grants held by a principal.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PermissionSet {
    grants: BTreeSet<Permission>,
}

impl PermissionSet {
    #[must_use]
    pub fn none() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn all() -> Self {
        Self::from_grants(Permission::ALL)
    }

    #[must_use]
    pub fn from_grants(grants: impl IntoIterator<Item = Permission>) -> Self {
        Self {
            grants: grants.into_iter().collect(),
        }
    }

    #[must_use]
    pub fn allows(&self, permission: Permission) -> bool {
        self.grants.contains(&permission)
    }

    /// Iterate grants in deterministic order.
    pub fn iter(&self) -> impl Iterator<Item = Permission> + '_ {
        self.grants.iter().copied()
    }
}

/// Set of host capabilities, typically reported by the active Word adapter.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CapabilitySet {
    granted: BTreeSet<Capability>,
}

impl CapabilitySet {
    #[must_use]
    pub fn none() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn all() -> Self {
        Self::from_capabilities(Capability::ALL)
    }

    #[must_use]
    pub fn from_capabilities(capabilities: impl IntoIterator<Item = Capability>) -> Self {
        Self {
            granted: capabilities.into_iter().collect(),
        }
    }

    #[must_use]
    pub fn supports(&self, capability: Capability) -> bool {
        self.granted.contains(&capability)
    }

    /// Wire shape for `initialize`: every known capability with its support flag.
    #[must_use]
    pub fn to_map(&self) -> BTreeMap<&'static str, bool> {
        Capability::ALL
            .into_iter()
            .map(|capability| (capability.as_str(), self.supports(capability)))
            .collect()
    }
}

/// Stable builtin/plugin command identifier, e.g. `format.heading1`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CommandId(String);

impl CommandId {
    /// Parse and validate a command id.
    ///
    /// Rules: 1-64 bytes, ASCII alphanumeric plus `.`, `-`, `_`, and `:`.
    pub fn parse(raw: impl Into<String>) -> Result<Self> {
        let raw = raw.into();
        let valid_len = (1..=64).contains(&raw.len());
        let valid_chars = raw
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'));
        if !valid_len || !valid_chars {
            return Err(WShortError::ConfigInvalid {
                path: "command.id".to_owned(),
                message: format!("invalid command id: {raw:?}"),
            });
        }
        Ok(Self(raw))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for CommandId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// UI grouping for `command.list`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CommandCategory {
    Format,
    Insert,
    Reference,
    Layout,
    Plugin,
    System,
}

/// How much care a command needs. `High` implies confirmation or dry-run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RiskLevel {
    Low,
    Medium,
    High,
}

/// Description of a command. No behaviour is attached here.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CommandSpec {
    pub id: CommandId,
    pub title: String,
    pub category: CommandCategory,
    pub description: String,
    /// Permission the caller must hold.
    pub permission: Permission,
    /// Host feature that must exist, when the command touches a document.
    pub capability: Option<Capability>,
    /// JSON Schema for `params`, when the command takes arguments.
    pub args_schema: Option<serde_json::Value>,
    /// Label used for a single undo record, e.g. `WShort: Heading 1`.
    pub undo_label: String,
    pub risk: RiskLevel,
    /// Whether repeating the command with the same params is safe.
    pub idempotent: bool,
}

impl CommandSpec {
    /// Whether the command mutates a document and therefore needs an
    /// idempotency key.
    #[must_use]
    pub fn is_mutating(&self) -> bool {
        matches!(
            self.permission,
            Permission::DocumentWrite | Permission::DocumentStructure
        )
    }
}

/// In-memory command registry. Duplicate ids are rejected, never overwritten.
#[derive(Debug, Default)]
pub struct CommandRegistry {
    by_id: BTreeMap<CommandId, CommandSpec>,
}

impl CommandRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a command. Fails closed on a duplicate id.
    pub fn register(&mut self, spec: CommandSpec) -> Result<()> {
        if self.by_id.contains_key(&spec.id) {
            return Err(WShortError::ConfigInvalid {
                path: "command.id".to_owned(),
                message: format!("duplicate command id: {}", spec.id),
            });
        }
        self.by_id.insert(spec.id.clone(), spec);
        Ok(())
    }

    #[must_use]
    pub fn get(&self, id: &CommandId) -> Option<&CommandSpec> {
        self.by_id.get(id)
    }

    /// Deterministic listing, optionally filtered by category.
    #[must_use]
    pub fn list(&self, category: Option<CommandCategory>) -> Vec<&CommandSpec> {
        self.by_id
            .values()
            .filter(|spec| category.map_or(true, |wanted| spec.category == wanted))
            .collect()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn spec(id: &str) -> CommandSpec {
        CommandSpec {
            id: CommandId::parse(id).unwrap(),
            title: "Heading 1".to_owned(),
            category: CommandCategory::Format,
            description: String::new(),
            permission: Permission::DocumentWrite,
            capability: Some(Capability::DocumentApplyStyle),
            args_schema: None,
            undo_label: "WShort: Heading 1".to_owned(),
            risk: RiskLevel::Low,
            idempotent: true,
        }
    }

    #[test]
    fn command_id_rejects_bad_input() {
        assert!(CommandId::parse("").is_err());
        assert!(CommandId::parse("has space").is_err());
        assert!(CommandId::parse("a".repeat(65)).is_err());
        assert!(CommandId::parse("format.heading_1:ok").is_ok());
    }

    #[test]
    fn registry_rejects_duplicates() {
        let mut registry = CommandRegistry::new();
        registry.register(spec("format.heading1")).unwrap();
        let err = registry.register(spec("format.heading1")).unwrap_err();
        assert_eq!(err.code(), "WSH-CFG-0601");
        assert_eq!(registry.len(), 1);
    }

    #[test]
    fn registry_lists_deterministically_and_filters() {
        let mut registry = CommandRegistry::new();
        registry.register(spec("b.command")).unwrap();
        registry.register(spec("a.command")).unwrap();
        let ids: Vec<&str> = registry
            .list(None)
            .into_iter()
            .map(|entry| entry.id.as_str())
            .collect();
        assert_eq!(ids, ["a.command", "b.command"]);
        assert_eq!(registry.list(Some(CommandCategory::Format)).len(), 2);
        assert!(registry.list(Some(CommandCategory::Insert)).is_empty());
    }

    #[test]
    fn wire_names_match_the_contract() {
        for permission in Permission::ALL {
            let json = serde_json::to_string(&permission).unwrap();
            assert_eq!(json, format!("\"{}\"", permission.as_str()));
        }
        for capability in Capability::ALL {
            let json = serde_json::to_string(&capability).unwrap();
            assert_eq!(json, format!("\"{}\"", capability.as_str()));
        }
        let parsed: Permission = serde_json::from_str("\"document.write\"").unwrap();
        assert_eq!(parsed, Permission::DocumentWrite);
        let parsed: Capability = serde_json::from_str("\"document.readContext\"").unwrap();
        assert_eq!(parsed, Capability::DocumentReadContext);
    }

    #[test]
    fn permission_and_capability_sets_report_membership() {
        assert!(PermissionSet::all().allows(Permission::DocumentWrite));
        assert!(!PermissionSet::none().allows(Permission::DocumentRead));
        let caps = CapabilitySet::from_capabilities([Capability::DocumentApplyStyle]);
        assert!(caps.supports(Capability::DocumentApplyStyle));
        assert!(!caps.supports(Capability::DocumentReadContext));
        assert_eq!(caps.to_map().len(), Capability::ALL.len());
    }

    #[test]
    fn mutating_is_derived_from_permission() {
        assert!(spec("x").is_mutating());
        let mut read_only = spec("read");
        read_only.permission = Permission::DocumentRead;
        assert!(!read_only.is_mutating());
    }
}
