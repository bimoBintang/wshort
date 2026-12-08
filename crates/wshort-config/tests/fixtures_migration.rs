#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! Golden-file tests for the migration chain.
//!
//! The fixtures are documents a user could have written, not generated from the current
//! model. If a migration changes, these fail.

use std::path::PathBuf;

use wshort_config::{parse_and_validate, Config, ConfigStore};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/config")
        .join(name)
}

#[test]
fn v1_fixture_migrates_to_current_and_validates() {
    let store = ConfigStore::new(fixture("v1.toml"));
    let outcome = store.inspect();

    assert!(outcome.report.is_ok(), "{:?}", outcome.report.errors);
    assert_eq!(outcome.migrated_from, Some(1));

    let config = outcome.config.expect("config");
    assert_eq!(config.schema_version, wshort_config::CURRENT_SCHEMA_VERSION);
    assert_eq!(config.shortcuts.bindings.len(), 3);
    assert_eq!(config.general.language, "id-ID");
    assert_eq!(config.api.port, 47321);
}

#[test]
fn v2_fixture_keeps_user_values_while_filling_new_sections() {
    let text = std::fs::read_to_string(fixture("v2.toml")).expect("fixture");
    let (config, report) = parse_and_validate(&text).expect("valid config");

    assert!(report.is_ok(), "{:?}", report.errors);
    assert_eq!(config.general.theme, wshort_config::Theme::Dark);
    assert!(config.general.start_with_windows);
    assert!(config.api.enabled);
    assert_eq!(config.shortcuts.bindings.len(), 1);
    // New in v3:
    assert_eq!(config.document.caption.label, "Gambar");
    assert!(config.plugins.enabled);
    assert_eq!(config.logging.level, wshort_config::LogLevel::Info);
}

#[test]
fn every_fixture_is_a_stable_round_trip() {
    for name in ["v1.toml", "v2.toml"] {
        let text = std::fs::read_to_string(fixture(name)).expect("fixture");
        let (config, _) = parse_and_validate(&text).expect("valid config");

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.toml");
        let store = ConfigStore::new(&path);
        store.save(&config).expect("save");

        let reloaded = store.load().expect("reload");
        assert_eq!(
            reloaded.config, config,
            "{name} did not survive a save/load cycle"
        );
        assert_eq!(
            reloaded.migrated_from, None,
            "{name} should already be current"
        );
    }
}

#[test]
fn default_config_file_is_valid_and_current() {
    let (config, report) = parse_and_validate(wshort_config::DEFAULT_CONFIG_TOML).expect("default");
    assert!(report.is_ok(), "{:?}", report.errors);
    assert_eq!(config, Config::default());
}
