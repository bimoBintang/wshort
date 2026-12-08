//! Config persistence: read, migrate, validate, write atomically.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;
use wshort_domain::WShortError;

use crate::migrate::migrate;
use crate::model::{Config, DEFAULT_CONFIG_TOML};
use crate::validate::{validate_schema, validate_semantics, Report};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigSource {
    File,
    /// File missing or unreadable: caller got the embedded defaults.
    Defaults,
}

#[derive(Debug, Clone)]
pub struct InspectOutcome {
    pub source: ConfigSource,
    pub config: Option<Config>,
    pub migrated_from: Option<u32>,
    pub report: Report,
}

#[derive(Debug, Clone)]
pub struct LoadOutcome {
    pub config: Config,
    pub source: ConfigSource,
    pub migrated_from: Option<u32>,
    pub backup: Option<PathBuf>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct ConfigStore {
    path: PathBuf,
}

impl ConfigStore {
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Full diagnosis without side effects. Used by `wshort doctor`.
    #[must_use]
    pub fn inspect(&self) -> InspectOutcome {
        let mut report = Report::default();

        let text = match fs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                report.warnings.push(crate::validate::Issue {
                    code: "WSH-CFG-0605",
                    path: self.path.display().to_string(),
                    message: "config not found; using embedded defaults".to_string(),
                });
                return InspectOutcome {
                    source: ConfigSource::Defaults,
                    config: Some(Config::default()),
                    migrated_from: None,
                    report,
                };
            }
            Err(e) => {
                report.errors.push(crate::validate::Issue {
                    code: "WSH-SYS-0801",
                    path: self.path.display().to_string(),
                    message: e.to_string(),
                });
                return InspectOutcome {
                    source: ConfigSource::Defaults,
                    config: None,
                    migrated_from: None,
                    report,
                };
            }
        };

        let toml_value = match toml::from_str::<toml::Value>(&text) {
            Ok(v) => v,
            Err(e) => {
                report.errors.push(crate::validate::Issue {
                    code: "WSH-CFG-0601",
                    path: self.path.display().to_string(),
                    message: e.to_string(),
                });
                return InspectOutcome {
                    source: ConfigSource::File,
                    config: None,
                    migrated_from: None,
                    report,
                };
            }
        };

        let mut json_value = match serde_json::to_value(&toml_value) {
            Ok(v) => v,
            Err(e) => {
                report.errors.push(crate::validate::Issue {
                    code: "WSH-CFG-0606",
                    path: self.path.display().to_string(),
                    message: format!("could not normalize config: {e}"),
                });
                return InspectOutcome {
                    source: ConfigSource::File,
                    config: None,
                    migrated_from: None,
                    report,
                };
            }
        };

        // Migration first: a v1 document cannot satisfy the v3 schema by definition.
        let migrated = match migrate(json_value.clone()) {
            Ok(m) => m,
            Err(e) => {
                report.errors.push(crate::validate::Issue {
                    code: "WSH-CFG-0602",
                    path: "schemaVersion".to_string(),
                    message: e.to_string(),
                });
                return InspectOutcome {
                    source: ConfigSource::File,
                    config: None,
                    migrated_from: None,
                    report,
                };
            }
        };
        json_value = migrated.value;

        report.merge(validate_schema(&json_value));
        if !report.is_ok() {
            return InspectOutcome {
                source: ConfigSource::File,
                config: None,
                migrated_from: None,
                report,
            };
        }

        let config: Config = match serde_json::from_value(json_value) {
            Ok(c) => c,
            Err(e) => {
                report.errors.push(crate::validate::Issue {
                    code: "WSH-CFG-0601",
                    path: self.path.display().to_string(),
                    message: e.to_string(),
                });
                return InspectOutcome {
                    source: ConfigSource::File,
                    config: None,
                    migrated_from: None,
                    report,
                };
            }
        };

        report.merge(validate_semantics(&config));

        InspectOutcome {
            source: ConfigSource::File,
            config: Some(config),
            migrated_from: (migrated.from < crate::model::CURRENT_SCHEMA_VERSION)
                .then_some(migrated.from),
            report,
        }
    }

    /// Load, migrate (and persist the migration), validate.
    pub fn load(&self) -> Result<LoadOutcome, WShortError> {
        let outcome = self.inspect();

        if let Some(first) = outcome.report.errors.first() {
            return Err(WShortError::ConfigInvalid {
                path: first.path.clone(),
                message: first.message.clone(),
            });
        }

        let config = outcome.config.ok_or_else(|| WShortError::Internal {
            message: "config inspection produced no config and no error".to_string(),
        })?;

        let mut backup = None;
        if let Some(from) = outcome.migrated_from {
            backup = self.backup()?;
            self.save(&config)?;
            tracing::info!(
                from,
                to = crate::model::CURRENT_SCHEMA_VERSION,
                "config migrated"
            );
        }

        Ok(LoadOutcome {
            config,
            source: outcome.source,
            migrated_from: outcome.migrated_from,
            backup,
            warnings: outcome
                .report
                .warnings
                .iter()
                .map(|w| format!("{}: {}", w.path, w.message))
                .collect(),
        })
    }

    pub fn save(&self, config: &Config) -> Result<(), WShortError> {
        let text = toml::to_string_pretty(config).map_err(|e| WShortError::ConfigInvalid {
            path: self.path.display().to_string(),
            message: format!("could not serialize config: {e}"),
        })?;
        write_atomic(&self.path, text.as_bytes())
    }

    /// Copy the current file next to itself, timestamped. No-op if it does not exist.
    pub fn backup(&self) -> Result<Option<PathBuf>, WShortError> {
        if !self.path.exists() {
            return Ok(None);
        }
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let name = self.path.file_name().map_or_else(
            || "config.toml".to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let backup = self.path.with_file_name(format!("{name}.bak-{stamp}"));
        fs::copy(&self.path, &backup).map_err(|e| WShortError::Io {
            path: backup.display().to_string(),
            message: e.to_string(),
        })?;
        Ok(Some(backup))
    }

    /// Write the embedded default file over the current config.
    pub fn restore_defaults(&self) -> Result<Config, WShortError> {
        write_atomic(&self.path, DEFAULT_CONFIG_TOML.as_bytes())?;
        Ok(Config::default())
    }
}

/// Write via temp file + rename so a crash never leaves a half-written config.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), WShortError> {
    let dir = path.parent().ok_or_else(|| WShortError::Io {
        path: path.display().to_string(),
        message: "path has no parent directory".to_string(),
    })?;
    fs::create_dir_all(dir).map_err(|e| WShortError::Io {
        path: dir.display().to_string(),
        message: e.to_string(),
    })?;

    let file_name = path.file_name().map_or_else(
        || "config.toml".to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let tmp = dir.join(format!(".{file_name}.tmp-{}", std::process::id()));

    {
        let mut file = fs::File::create(&tmp).map_err(|e| WShortError::Io {
            path: tmp.display().to_string(),
            message: e.to_string(),
        })?;
        file.write_all(bytes).map_err(|e| WShortError::Io {
            path: tmp.display().to_string(),
            message: e.to_string(),
        })?;
        file.sync_all().map_err(|e| WShortError::Io {
            path: tmp.display().to_string(),
            message: e.to_string(),
        })?;
    }

    fs::rename(&tmp, path).map_err(|e| WShortError::Io {
        path: path.display().to_string(),
        message: e.to_string(),
    })?;

    #[cfg(unix)]
    {
        if let Ok(dir_handle) = fs::File::open(dir) {
            let _ = dir_handle.sync_all();
        }
    }

    Ok(())
}

/// Parse an arbitrary TOML document into a validated config (no file I/O).
pub fn parse_and_validate(text: &str) -> Result<(Config, Report), WShortError> {
    let toml_value =
        toml::from_str::<toml::Value>(text).map_err(|e| WShortError::ConfigInvalid {
            path: "<memory>".to_string(),
            message: e.to_string(),
        })?;
    let json_value: Value =
        serde_json::to_value(&toml_value).map_err(|e| WShortError::ConfigInvalid {
            path: "<memory>".to_string(),
            message: e.to_string(),
        })?;

    let migrated = migrate(json_value)?;
    let mut report = validate_schema(&migrated.value);
    if !report.is_ok() {
        return Err(WShortError::ConfigInvalid {
            path: report.errors[0].path.clone(),
            message: report.errors[0].message.clone(),
        });
    }
    let config: Config =
        serde_json::from_value(migrated.value).map_err(|e| WShortError::ConfigInvalid {
            path: "<memory>".to_string(),
            message: e.to_string(),
        })?;
    report.merge(validate_semantics(&config));
    Ok((config, report))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::model::DEFAULT_CONFIG_TOML;

    #[test]
    fn missing_file_yields_defaults_with_warning() {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(dir.path().join("config.toml"));
        let out = store.load().unwrap();
        assert_eq!(out.source, ConfigSource::Defaults);
        assert_eq!(out.config, Config::default());
        assert_eq!(out.warnings.len(), 1);
    }

    #[test]
    fn embedded_default_round_trips_to_the_same_config() {
        let (cfg, report) = parse_and_validate(DEFAULT_CONFIG_TOML).unwrap();
        assert!(report.is_ok(), "{:?}", report.errors);
        assert_eq!(cfg, Config::default());
    }

    #[test]
    fn save_then_load_is_stable() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let store = ConfigStore::new(&path);

        let mut cfg = Config::default();
        cfg.general.language = "id-ID".to_string();
        store.save(&cfg).unwrap();

        let out = store.load().unwrap();
        assert_eq!(out.config, cfg);
        assert_eq!(out.source, ConfigSource::File);
        assert_eq!(out.migrated_from, None);

        let leftovers: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty(), "temp files left behind");
    }

    #[test]
    fn broken_toml_reports_position() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "schemaVersion = [").unwrap();
        let err = ConfigStore::new(&path).load().unwrap_err();
        assert_eq!(err.code(), "WSH-CFG-0601");
        assert!(
            err.to_string().to_lowercase().contains("line") || err.to_string().contains("expected")
        );
    }

    #[test]
    fn unknown_field_is_rejected_not_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "schemaVersion = 3\nnope = true\n").unwrap();
        let out = ConfigStore::new(&path).inspect();
        assert!(!out.report.is_ok());
        assert!(out.config.is_none());
    }

    #[test]
    fn migration_persists_and_backs_up() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(
            &path,
            r#"
schemaVersion = 1
[general]
language = "id-ID"
[shortcuts]
"format.heading1" = "Ctrl+Alt+1"
"#,
        )
        .unwrap();

        let store = ConfigStore::new(&path);
        let out = store.load().unwrap();
        assert_eq!(out.migrated_from, Some(1));
        assert_eq!(out.config.shortcuts.bindings.len(), 1);
        assert!(out.backup.is_some());
        assert!(out.backup.unwrap().exists());

        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("schemaVersion = 3"));
        assert!(saved.contains("format.heading1"));

        let reloaded = store.load().unwrap();
        assert_eq!(reloaded.migrated_from, None);
    }

    #[test]
    fn restore_defaults_writes_the_embedded_document() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let store = ConfigStore::new(&path);
        store.save(&Config::default()).unwrap();
        store.restore_defaults().unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(text, DEFAULT_CONFIG_TOML);
    }
}
