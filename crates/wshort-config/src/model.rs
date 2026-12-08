//! Configuration model. Mirrors docs/DATA_MODEL.md §5.
//!
//! Wire format is camelCase. Unknown fields are rejected on purpose: a typo in a
//! shortcut name must fail loudly, not silently do nothing.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Bump when a migration step is added, never when a field is added with a default.
pub const CURRENT_SCHEMA_VERSION: u32 = 3;

pub const DEFAULT_CONFIG_TOML: &str = include_str!("../defaults/config.default.toml");

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Config {
    pub schema_version: u32,
    #[serde(default)]
    pub general: GeneralConfig,
    #[serde(default)]
    pub shortcuts: ShortcutConfig,
    #[serde(default)]
    pub document: DocumentConfig,
    #[serde(default)]
    pub plugins: PluginConfig,
    #[serde(default)]
    pub api: ApiConfig,
    #[serde(default)]
    pub logging: LoggingConfig,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GeneralConfig {
    /// BCP-47 tag, or "auto" to follow the OS.
    pub language: String,
    pub start_with_windows: bool,
    pub theme: Theme,
    pub check_updates: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShortcutConfig {
    pub enabled: bool,
    pub capture_mode: CaptureMode,
    /// 0 disables buffering. See docs/ALGORITHMS.md §1.2.5.
    pub late_modifier_window_ms: u32,
    pub multistep_timeout_ms: u32,
    pub conflict_policy: ConflictPolicy,
    #[serde(default)]
    pub bindings: Vec<BindingConfig>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CaptureMode {
    /// WH_KEYBOARD_LL (default).
    Hook,
    /// Delegate to Word's own KeyBindings; no global hook.
    WordKeybindings,
    Disabled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConflictPolicy {
    Reject,
    Shadow,
    Override,
    Remap,
    Namespace,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BindingConfig {
    /// Optional stable id. When absent, the loader derives one from command+chord.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub chord: ChordSpec,
    pub command: String,
    #[serde(default, skip_serializing_if = "is_null_value")]
    pub params: serde_json::Value,
    #[serde(default)]
    pub scope: BindingScope,
    #[serde(default)]
    pub allow_repeat: bool,
    #[serde(default)]
    pub requires_document: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin_id: Option<String>,
}

fn is_null_value(value: &serde_json::Value) -> bool {
    value.is_null()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ChordSpec {
    /// `chord = "Ctrl+Alt+1"`
    Single(String),
    /// `chord = ["Ctrl+K", "Ctrl+1"]` (2 or 3 steps)
    Sequence(#[schemars(length(min = 2, max = 3))] Vec<String>),
}

impl ChordSpec {
    #[must_use]
    pub fn single(&self) -> Option<&str> {
        match self {
            Self::Single(chord) => Some(chord),
            Self::Sequence(_) => None,
        }
    }

    #[must_use]
    pub fn parts(&self) -> Vec<&str> {
        match self {
            Self::Single(chord) => vec![chord.as_str()],
            Self::Sequence(sequence) => sequence.iter().map(String::as_str).collect(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BindingScope {
    Global,
    #[default]
    Application,
    Document,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DocumentConfig {
    /// Kept for documentation: WShort always prefers styles over manual formatting.
    pub style_first: bool,
    pub respect_track_changes: bool,
    #[serde(default)]
    pub caption: CaptionDefaults,
    #[serde(default)]
    pub numbering: NumberingDefaults,
    #[serde(default)]
    pub bibliography: BibliographyDefaults,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CaptionDefaults {
    pub label: String,
    /// Field identifier. Changing it breaks existing captions: warn the user.
    pub seq_id: String,
    pub position: CaptionPosition,
    pub separator: String,
    pub numbering: NumberingScheme,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CaptionPosition {
    Above,
    Below,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum NumberingScheme {
    Sequential,
    Chapter {
        heading_level: u8,
        separator: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NumberingDefaults {
    pub page_number_style: PageNumberStyle,
    pub restart_per_section: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PageNumberStyle {
    Arabic,
    LowerRoman,
    UpperRoman,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BibliographyDefaults {
    pub style: CitationStyle,
    /// Below this confidence WShort never rewrites an entry (see ALGORITHMS.md §5.4).
    pub auto_format_threshold: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CitationStyle {
    Apa,
    Mla,
    Chicago,
    Ieee,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginConfig {
    pub enabled: bool,
    /// Default false: third-party plugins are not a security boundary (ADR-0007).
    pub allow_untrusted: bool,
    pub max_plugins: usize,
    #[serde(default)]
    pub disabled: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApiConfig {
    pub enabled: bool,
    pub port: u16,
    #[serde(default)]
    pub allowed_origins: Vec<String>,
    pub token_ttl_minutes: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LoggingConfig {
    pub level: LogLevel,
    pub max_file_size_mb: u64,
    pub max_files: u32,
    pub redact_paths: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

// ---- Defaults -------------------------------------------------------------
// Written by hand (not parsed) so a broken default file cannot break startup.
// `tests::defaults_match_embedded_toml` keeps this in sync with the TOML.

impl Default for Config {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            general: GeneralConfig::default(),
            shortcuts: ShortcutConfig::default(),
            document: DocumentConfig::default(),
            plugins: PluginConfig::default(),
            api: ApiConfig::default(),
            logging: LoggingConfig::default(),
        }
    }
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            language: "auto".to_string(),
            start_with_windows: false,
            theme: Theme::System,
            check_updates: true,
        }
    }
}

impl Default for ShortcutConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            capture_mode: CaptureMode::Hook,
            late_modifier_window_ms: 0,
            multistep_timeout_ms: 1200,
            conflict_policy: ConflictPolicy::Reject,
            bindings: Vec::new(),
        }
    }
}

impl Default for DocumentConfig {
    fn default() -> Self {
        Self {
            style_first: true,
            respect_track_changes: true,
            caption: CaptionDefaults::default(),
            numbering: NumberingDefaults::default(),
            bibliography: BibliographyDefaults::default(),
        }
    }
}

impl Default for CaptionDefaults {
    fn default() -> Self {
        Self {
            label: "Gambar".to_string(),
            seq_id: "Gambar".to_string(),
            position: CaptionPosition::Below,
            separator: ". ".to_string(),
            numbering: NumberingScheme::Chapter {
                heading_level: 1,
                separator: ".".to_string(),
            },
        }
    }
}

impl Default for NumberingDefaults {
    fn default() -> Self {
        Self {
            page_number_style: PageNumberStyle::Arabic,
            restart_per_section: true,
        }
    }
}

impl Default for BibliographyDefaults {
    fn default() -> Self {
        Self {
            style: CitationStyle::Apa,
            auto_format_threshold: 0.85,
        }
    }
}

impl Default for PluginConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            allow_untrusted: false,
            max_plugins: 50,
            disabled: Vec::new(),
        }
    }
}

impl Default for ApiConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            port: 47321,
            allowed_origins: Vec::new(),
            token_ttl_minutes: 1440,
        }
    }
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            level: LogLevel::Info,
            max_file_size_mb: 5,
            max_files: 7,
            redact_paths: true,
        }
    }
}
