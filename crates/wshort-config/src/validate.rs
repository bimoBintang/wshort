//! Structural (JSON Schema) and semantic validation.
//!
//! Two passes on purpose: the schema catches shape/typos, semantics catches things a
//! schema cannot express (port ranges, parseable chords, duplicate bindings).

use std::collections::BTreeMap;

use serde_json::Value;
use wshort_shortcut::parse_chord;

use crate::model::{BindingScope, ChordSpec, Config, CURRENT_SCHEMA_VERSION};
use crate::schema::config_schema;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub code: &'static str,
    pub path: String,
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    pub errors: Vec<Issue>,
    pub warnings: Vec<Issue>,
}

impl Report {
    #[must_use]
    pub fn is_ok(&self) -> bool {
        self.errors.is_empty()
    }

    pub fn merge(&mut self, other: Self) {
        self.errors.extend(other.errors);
        self.warnings.extend(other.warnings);
    }

    #[must_use]
    pub fn summary(&self) -> String {
        if let Some(first) = self.errors.first() {
            format!(
                "{} at {} ({} more)",
                first.message,
                first.path,
                self.errors.len() - 1
            )
        } else {
            "ok".to_string()
        }
    }
}

fn issue(code: &'static str, path: impl Into<String>, message: impl Into<String>) -> Issue {
    Issue {
        code,
        path: path.into(),
        message: message.into(),
    }
}

/// Validate the raw document against the generated JSON Schema.
#[must_use]
pub fn validate_schema(value: &Value) -> Report {
    let mut report = Report::default();
    let validator = match jsonschema::validator_for(config_schema()) {
        Ok(v) => v,
        Err(e) => {
            report.errors.push(issue(
                "WSH-CFG-0603",
                "<schema>",
                format!("internal: generated schema is invalid: {e}"),
            ));
            return report;
        }
    };

    for error in validator.iter_errors(value) {
        report.errors.push(issue(
            "WSH-CFG-0601",
            format!("{}", error.instance_path),
            error.to_string(),
        ));
    }
    report
}

/// Checks that need the typed model.
#[must_use]
pub fn validate_semantics(cfg: &Config) -> Report {
    let mut report = Report::default();

    if cfg.schema_version != CURRENT_SCHEMA_VERSION {
        report.errors.push(issue(
            "WSH-CFG-0604",
            "schemaVersion",
            format!(
                "expected {CURRENT_SCHEMA_VERSION}, found {} (run migration)",
                cfg.schema_version
            ),
        ));
    }

    validate_general(cfg, &mut report);
    validate_shortcuts(cfg, &mut report);
    validate_document(cfg, &mut report);
    validate_api(cfg, &mut report);
    validate_plugins(cfg, &mut report);
    validate_logging(cfg, &mut report);

    report
}

fn validate_general(cfg: &Config, report: &mut Report) {
    let lang = &cfg.general.language;
    let valid = lang == "auto" || is_bcp47(lang);
    if !valid {
        report.errors.push(issue(
            "WSH-CFG-0610",
            "general.language",
            format!("'{lang}' is not a BCP-47 tag and is not \"auto\""),
        ));
    }
}

fn validate_shortcuts(cfg: &Config, report: &mut Report) {
    let sc = &cfg.shortcuts;

    if sc.late_modifier_window_ms > 200 {
        report.errors.push(issue(
            "WSH-CFG-0611",
            "shortcuts.lateModifierWindowMs",
            "must be 0..=200 ms; larger values add typing latency",
        ));
    }
    if !(200..=5000).contains(&sc.multistep_timeout_ms) {
        report.errors.push(issue(
            "WSH-CFG-0612",
            "shortcuts.multistepTimeoutMs",
            "must be 200..=5000 ms",
        ));
    }

    let mut seen_ids: BTreeMap<&str, usize> = BTreeMap::new();
    let mut seen_chords: BTreeMap<String, Vec<usize>> = BTreeMap::new();

    for (i, b) in sc.bindings.iter().enumerate() {
        let at = format!("shortcuts.bindings[{i}]");

        if !is_command_id(&b.command) {
            report.errors.push(issue(
                "WSH-CFG-0613",
                format!("{at}.command"),
                format!(
                    "'{}' is not a command id (lowercase, dot-namespaced)",
                    b.command
                ),
            ));
        }

        if let Some(id) = b.id.as_deref() {
            if let Some(prev) = seen_ids.insert(id, i) {
                report.errors.push(issue(
                    "WSH-CFG-0614",
                    format!("{at}.id"),
                    format!("duplicate binding id '{id}' (also at index {prev})"),
                ));
            }
        }

        let parts = b.chord.parts();
        if let ChordSpec::Sequence(_) = b.chord {
            if !(2..=3).contains(&parts.len()) {
                report.errors.push(issue(
                    "WSH-CFG-0615",
                    format!("{at}.chord.sequence"),
                    "sequence must contain 2 or 3 chords",
                ));
            }
        }

        for (j, part) in parts.iter().enumerate() {
            match parse_chord(part) {
                Ok(chord) => {
                    if parts.len() == 1 {
                        seen_chords
                            .entry(wshort_shortcut::format_chord(chord))
                            .or_default()
                            .push(i);
                    }
                }
                Err(e) => report.errors.push(issue(
                    "WSH-CFG-0616",
                    format!("{at}.chord[{j}]"),
                    format!("'{part}': {e}"),
                )),
            }
        }

        if b.scope == BindingScope::Document && b.plugin_id.is_none() {
            report.warnings.push(issue(
                "WSH-CFG-0617",
                format!("{at}.scope"),
                "document-scoped binding outside a plugin has no effect on other documents",
            ));
        }
    }

    for (chord, indices) in seen_chords {
        if indices.len() > 1 {
            report.warnings.push(issue(
                "WSH-SHORT-0301",
                "shortcuts.bindings",
                format!(
                    "chord {chord} is bound {} times (indices {:?}); resolve with conflictPolicy",
                    indices.len(),
                    indices
                ),
            ));
        }
    }
}

fn validate_document(cfg: &Config, report: &mut Report) {
    let c = &cfg.document.caption;
    if c.label.trim().is_empty() {
        report.errors.push(issue(
            "WSH-CFG-0620",
            "document.caption.label",
            "label must not be empty",
        ));
    }
    if c.seq_id.trim().is_empty() {
        report.errors.push(issue(
            "WSH-CFG-0621",
            "document.caption.seqId",
            "seqId must not be empty",
        ));
    }
    if c.seq_id.chars().any(char::is_whitespace) {
        report.errors.push(issue(
            "WSH-CFG-0622",
            "document.caption.seqId",
            "seqId must not contain whitespace (it becomes a Word field identifier)",
        ));
    }
    if c.separator.len() > 8 {
        report.errors.push(issue(
            "WSH-CFG-0623",
            "document.caption.separator",
            "separator longer than 8 characters is almost certainly a mistake",
        ));
    }
    if let crate::model::NumberingScheme::Chapter { heading_level, .. } = &c.numbering {
        if !(1..=9).contains(heading_level) {
            report.errors.push(issue(
                "WSH-CFG-0624",
                "document.caption.numbering.headingLevel",
                "headingLevel must be 1..=9",
            ));
        }
    }

    let t = cfg.document.bibliography.auto_format_threshold;
    if !t.is_finite() || !(0.0..=1.0).contains(&t) {
        report.errors.push(issue(
            "WSH-CFG-0625",
            "document.bibliography.autoFormatThreshold",
            "must be between 0.0 and 1.0",
        ));
    }
}

fn validate_api(cfg: &Config, report: &mut Report) {
    if cfg.api.port < 1024 {
        report.errors.push(issue(
            "WSH-CFG-0630",
            "api.port",
            "ports below 1024 need privileges; use 1024..=65535",
        ));
    }
    if !(5..=43200).contains(&cfg.api.token_ttl_minutes) {
        report.errors.push(issue(
            "WSH-CFG-0631",
            "api.tokenTtlMinutes",
            "must be 5..=43200 minutes",
        ));
    }
    for (i, origin) in cfg.api.allowed_origins.iter().enumerate() {
        let ok = origin.starts_with("https://")
            || origin.starts_with("http://localhost")
            || origin.starts_with("http://127.0.0.1");
        if !ok {
            report.errors.push(issue(
                "WSH-CFG-0632",
                format!("api.allowedOrigins[{i}]"),
                "origin must be https:// (or http://localhost for development)",
            ));
        }
        if origin.contains('*') {
            report.errors.push(issue(
                "WSH-CFG-0633",
                format!("api.allowedOrigins[{i}]"),
                "wildcards are not allowed in origins",
            ));
        }
    }
}

fn validate_plugins(cfg: &Config, report: &mut Report) {
    if cfg.plugins.max_plugins > 500 {
        report.errors.push(issue(
            "WSH-CFG-0640",
            "plugins.maxPlugins",
            "must be 0..=500",
        ));
    }
    for (i, id) in cfg.plugins.disabled.iter().enumerate() {
        if !id.starts_with('@') || !id.contains('/') {
            report.errors.push(issue(
                "WSH-CFG-0641",
                format!("plugins.disabled[{i}]"),
                "plugin id must look like @scope/name",
            ));
        }
    }
}

fn validate_logging(cfg: &Config, report: &mut Report) {
    if !(1..=100).contains(&cfg.logging.max_file_size_mb) {
        report.errors.push(issue(
            "WSH-CFG-0650",
            "logging.maxFileSizeMb",
            "must be 1..=100",
        ));
    }
    if !(1..=90).contains(&cfg.logging.max_files) {
        report
            .errors
            .push(issue("WSH-CFG-0651", "logging.maxFiles", "must be 1..=90"));
    }
}

fn is_bcp47(tag: &str) -> bool {
    let mut parts = tag.split('-');
    let Some(lang) = parts.next() else {
        return false;
    };
    if lang.len() != 2 || !lang.chars().all(|c| c.is_ascii_lowercase()) {
        return false;
    }
    parts.all(|p| (2..=8).contains(&p.len()) && p.chars().all(|c| c.is_ascii_alphanumeric()))
}

fn is_command_id(id: &str) -> bool {
    let mut chars = id.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_lowercase() {
        return false;
    }
    id.len() <= 96
        && chars.all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '_' || c == '-'
        })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::model::{BindingConfig, ChordSpec};

    fn binding(command: &str, chord: &str) -> BindingConfig {
        BindingConfig {
            id: None,
            chord: ChordSpec::Single(chord.to_string()),
            command: command.to_string(),
            params: serde_json::Value::Null,
            scope: BindingScope::Application,
            allow_repeat: false,
            requires_document: false,
            plugin_id: None,
        }
    }

    #[test]
    fn default_config_is_semantically_valid() {
        let report = validate_semantics(&Config::default());
        assert!(report.is_ok(), "{:?}", report.errors);
        assert!(report.warnings.is_empty());
    }

    #[test]
    fn rejects_unparseable_chord() {
        let mut cfg = Config::default();
        cfg.shortcuts
            .bindings
            .push(binding("format.heading1", "Ctrl+Banana"));
        let report = validate_semantics(&cfg);
        assert!(report.errors.iter().any(|e| e.code == "WSH-CFG-0616"));
    }

    #[test]
    fn rejects_bad_command_id() {
        let mut cfg = Config::default();
        cfg.shortcuts
            .bindings
            .push(binding("Format Heading", "Ctrl+Alt+1"));
        assert!(validate_semantics(&cfg)
            .errors
            .iter()
            .any(|e| e.code == "WSH-CFG-0613"));
    }

    #[test]
    fn warns_on_duplicate_chord_but_does_not_fail() {
        let mut cfg = Config::default();
        cfg.shortcuts
            .bindings
            .push(binding("format.heading1", "Ctrl+Alt+1"));
        cfg.shortcuts
            .bindings
            .push(binding("format.heading2", "alt+ctrl+1"));
        let report = validate_semantics(&cfg);
        assert!(report.is_ok());
        assert!(report.warnings.iter().any(|w| w.code == "WSH-SHORT-0301"));
    }

    #[test]
    fn rejects_low_port_and_bad_origin() {
        let mut cfg = Config::default();
        cfg.api.port = 80;
        cfg.api.allowed_origins = vec!["*".to_string()];
        let report = validate_semantics(&cfg);
        assert!(report.errors.iter().any(|e| e.code == "WSH-CFG-0630"));
        assert!(report.errors.iter().any(|e| e.code == "WSH-CFG-0633"));
    }

    #[test]
    fn schema_rejects_wrong_types_and_typos() {
        let value = serde_json::json!({ "schemaVersion": 3, "shortcuts": { "enabled": "yes" } });
        let report = validate_schema(&value);
        assert!(!report.is_ok());
    }

    #[test]
    fn bcp47_accepts_common_tags() {
        assert!(is_bcp47("id-ID"));
        assert!(is_bcp47("en"));
        assert!(!is_bcp47("Indonesian"));
        assert!(!is_bcp47("ID-id"));
    }
}
