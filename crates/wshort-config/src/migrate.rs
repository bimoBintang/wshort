//! Chained config migrations (see docs/ALGORITHMS.md §1.6.3).
//!
//! Rules: one pure function per version step, no skipping versions, each step is
//! idempotent when re-applied to its own output.

use serde_json::{json, Map, Value};
use wshort_domain::WShortError;

use crate::model::CURRENT_SCHEMA_VERSION;

#[derive(Debug, Clone, PartialEq)]
pub struct MigrationOutcome {
    pub value: Value,
    pub from: u32,
}

pub fn migrate(mut value: Value) -> Result<MigrationOutcome, WShortError> {
    let from = value
        .get("schemaVersion")
        .and_then(Value::as_u64)
        .map_or(1, |v| v as u32);

    if from > CURRENT_SCHEMA_VERSION {
        return Err(WShortError::MigrationFailed {
            from,
            to: CURRENT_SCHEMA_VERSION,
            reason: "configuration was written by a newer WShort; update the app".to_string(),
        });
    }

    let mut version = from;
    while version < CURRENT_SCHEMA_VERSION {
        match version {
            1 => v1_to_v2(&mut value)?,
            2 => v2_to_v3(&mut value)?,
            other => {
                return Err(WShortError::MigrationFailed {
                    from: other,
                    to: other + 1,
                    reason: "no migration registered for this version".to_string(),
                });
            }
        }
        version += 1;
        if let Some(obj) = value.as_object_mut() {
            obj.insert("schemaVersion".to_string(), json!(version));
        }
    }

    Ok(MigrationOutcome { value, from })
}

fn object_mut<'a>(
    value: &'a mut Value,
    key: &str,
) -> Result<&'a mut Map<String, Value>, WShortError> {
    if !value.is_object() {
        return Err(WShortError::MigrationFailed {
            from: 0,
            to: 0,
            reason: "configuration root must be a table".to_string(),
        });
    }
    let obj = value
        .as_object_mut()
        .ok_or_else(|| WShortError::MigrationFailed {
            from: 0,
            to: 0,
            reason: "configuration root must be a table".to_string(),
        })?;
    let entry = obj.entry(key.to_string()).or_insert_with(|| json!({}));
    if !entry.is_object() {
        *entry = json!({});
    }
    entry
        .as_object_mut()
        .ok_or_else(|| WShortError::MigrationFailed {
            from: 0,
            to: 0,
            reason: format!("'{key}' must be a table"),
        })
}

/// v1 used a flat `[shortcuts]` map of command -> chord and had no capture settings.
fn v1_to_v2(value: &mut Value) -> Result<(), WShortError> {
    let existing = value.get("shortcuts").cloned().unwrap_or_else(|| json!({}));

    let bindings = if existing.get("bindings").is_some() {
        existing
            .get("bindings")
            .cloned()
            .unwrap_or_else(|| json!([]))
    } else {
        let mut converted = Vec::new();
        if let Some(map) = existing.as_object() {
            for (command, chord) in map {
                if let Some(chord) = chord.as_str() {
                    converted.push(json!({ "command": command, "chord": chord }));
                }
            }
        }
        Value::Array(converted)
    };

    // Replace, do not merge: the v1 keys are command names and must not survive as
    // unknown fields (the model uses deny_unknown_fields).
    let mut shortcuts = Map::new();
    shortcuts.insert("enabled".into(), json!(true));
    shortcuts.insert("captureMode".into(), json!("hook"));
    shortcuts.insert("lateModifierWindowMs".into(), json!(0));
    shortcuts.insert("multistepTimeoutMs".into(), json!(1200));
    shortcuts.insert("conflictPolicy".into(), json!("reject"));
    shortcuts.insert("bindings".into(), bindings);

    let root = value
        .as_object_mut()
        .ok_or_else(|| WShortError::MigrationFailed {
            from: 1,
            to: 2,
            reason: "configuration root must be a table".to_string(),
        })?;
    root.insert("shortcuts".into(), Value::Object(shortcuts));

    let general = object_mut(value, "general")?;
    general
        .entry("theme".to_string())
        .or_insert_with(|| json!("system"));
    general
        .entry("checkUpdates".to_string())
        .or_insert_with(|| json!(true));
    general
        .entry("startWithWindows".to_string())
        .or_insert_with(|| json!(false));
    general
        .entry("language".to_string())
        .or_insert_with(|| json!("auto"));

    let api = object_mut(value, "api")?;
    api.entry("port".to_string())
        .or_insert_with(|| json!(47321));
    api.entry("enabled".to_string())
        .or_insert_with(|| json!(false));

    Ok(())
}

/// v2 had no document, plugin or logging sections.
fn v2_to_v3(value: &mut Value) -> Result<(), WShortError> {
    let document = object_mut(value, "document")?;
    document
        .entry("styleFirst".to_string())
        .or_insert_with(|| json!(true));
    document
        .entry("respectTrackChanges".to_string())
        .or_insert_with(|| json!(true));
    document.entry("caption".to_string()).or_insert_with(|| {
        json!({
            "label": "Gambar",
            "seqId": "Gambar",
            "position": "below",
            "separator": ". ",
            "numbering": { "kind": "chapter", "headingLevel": 1, "separator": "." }
        })
    });
    document
        .entry("numbering".to_string())
        .or_insert_with(|| json!({ "pageNumberStyle": "arabic", "restartPerSection": true }));
    document
        .entry("bibliography".to_string())
        .or_insert_with(|| json!({ "style": "apa", "autoFormatThreshold": 0.85 }));

    let plugins = object_mut(value, "plugins")?;
    plugins
        .entry("enabled".to_string())
        .or_insert_with(|| json!(true));
    plugins
        .entry("allowUntrusted".to_string())
        .or_insert_with(|| json!(false));
    plugins
        .entry("maxPlugins".to_string())
        .or_insert_with(|| json!(50));
    plugins
        .entry("disabled".to_string())
        .or_insert_with(|| json!([]));

    let logging = object_mut(value, "logging")?;
    logging
        .entry("level".to_string())
        .or_insert_with(|| json!("info"));
    logging
        .entry("maxFileSizeMb".to_string())
        .or_insert_with(|| json!(5));
    logging
        .entry("maxFiles".to_string())
        .or_insert_with(|| json!(7));
    logging
        .entry("redactPaths".to_string())
        .or_insert_with(|| json!(true));

    let api = object_mut(value, "api")?;
    api.entry("allowedOrigins".to_string())
        .or_insert_with(|| json!([]));
    api.entry("tokenTtlMinutes".to_string())
        .or_insert_with(|| json!(1440));

    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::model::Config;
    use crate::validate::validate_semantics;

    fn v1() -> Value {
        serde_json::json!({
            "schemaVersion": 1,
            "general": { "language": "id-ID" },
            "shortcuts": {
                "format.heading1": "Ctrl+Alt+1",
                "format.heading2": "Ctrl+Alt+2"
            },
            "api": { "port": 47321 }
        })
    }

    #[test]
    fn v1_flat_map_becomes_bindings() {
        let out = migrate(v1()).unwrap();
        assert_eq!(out.from, 1);
        assert_eq!(out.value["schemaVersion"], 3);

        let bindings = out.value["shortcuts"]["bindings"].as_array().unwrap();
        assert_eq!(bindings.len(), 2);
        assert!(bindings.iter().any(|b| b["command"] == "format.heading1"));
    }

    #[test]
    fn migrated_v1_deserializes_and_validates() {
        let out = migrate(v1()).unwrap();
        let cfg: Config = serde_json::from_value(out.value).unwrap();
        let report = validate_semantics(&cfg);
        assert!(report.is_ok(), "{:?}", report.errors);
        assert_eq!(cfg.shortcuts.bindings.len(), 2);
        assert_eq!(cfg.document.caption.seq_id, "Gambar");
    }

    #[test]
    fn migration_is_idempotent_per_step() {
        let once = migrate(v1()).unwrap().value;
        let twice = migrate(once.clone()).unwrap();
        assert_eq!(once, twice.value);
        assert_eq!(twice.from, 3);
    }

    #[test]
    fn current_version_is_a_noop() {
        let current = serde_json::to_value(Config::default()).unwrap();
        let out = migrate(current.clone()).unwrap();
        assert_eq!(out.value, current);
        assert_eq!(out.from, 3);
    }

    #[test]
    fn newer_config_is_rejected_with_clear_error() {
        let err = migrate(serde_json::json!({ "schemaVersion": 99 })).unwrap_err();
        assert_eq!(err.code(), "WSH-CFG-0602");
        assert!(err.to_string().contains("newer WShort"));
    }

    #[test]
    fn missing_version_is_treated_as_v1() {
        let out = migrate(serde_json::json!({ "shortcuts": { "a.b": "Ctrl+Alt+B" } })).unwrap();
        assert_eq!(out.from, 1);
        assert_eq!(out.value["schemaVersion"], 3);
    }
}
