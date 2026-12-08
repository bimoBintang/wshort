//! JSON Schema derived from the Rust types (single source of truth, no drift).

use std::sync::OnceLock;

use schemars::schema_for;
use serde_json::Value;

use crate::model::Config;

/// Cached schema document. Generated once per process.
#[must_use]
pub fn config_schema() -> &'static Value {
    static SCHEMA: OnceLock<Value> = OnceLock::new();
    SCHEMA.get_or_init(|| {
        let schema = schema_for!(Config);
        serde_json::to_value(schema).unwrap_or(Value::Null)
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn schema_is_an_object_with_properties() {
        let schema = config_schema();
        assert_eq!(schema["type"], "object");
        assert!(schema["properties"]["schemaVersion"].is_object());
        assert!(schema["properties"]["shortcuts"].is_object());
    }

    #[test]
    fn schema_rejects_unknown_top_level_fields() {
        let validator = jsonschema::validator_for(config_schema()).unwrap();
        let bad = serde_json::json!({ "schemaVersion": 3, "nope": true });
        assert!(!validator.is_valid(&bad));
    }

    #[test]
    fn schema_accepts_the_default_document() {
        let value: serde_json::Value =
            toml::from_str::<toml::Value>(crate::model::DEFAULT_CONFIG_TOML)
                .map(|v| serde_json::to_value(v).unwrap())
                .unwrap();
        let validator = jsonschema::validator_for(config_schema()).unwrap();
        assert!(
            validator.is_valid(&value),
            "default config violates its own schema"
        );
    }
}
