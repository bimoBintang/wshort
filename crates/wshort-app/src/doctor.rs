//! `wshort doctor`: one command that answers "why is it not working?".
//!
//! Every check is read-only except two write probes, and both probes are cleaned up.

use std::path::{Path, PathBuf};

use serde::Serialize;
use wshort_config::ConfigStore;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Ok,
    Warn,
    Fail,
    Skip,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub id: &'static str,
    pub status: Status,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DoctorReport {
    pub version: &'static str,
    pub platform: &'static str,
    pub config_path: String,
    pub checks: Vec<Check>,
}

impl DoctorReport {
    #[must_use]
    pub fn exit_code(&self) -> u8 {
        if self.checks.iter().any(|c| c.status == Status::Fail) {
            2
        } else if self.checks.iter().any(|c| c.status == Status::Warn) {
            1
        } else {
            0
        }
    }

    #[must_use]
    pub fn render(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "wshort {} doctor ({})\nconfig: {}\n\n",
            self.version, self.platform, self.config_path
        ));
        for check in &self.checks {
            let mark = match check.status {
                Status::Ok => "ok  ",
                Status::Warn => "warn",
                Status::Fail => "FAIL",
                Status::Skip => "skip",
            };
            out.push_str(&format!("[{mark}] {:<18} {}\n", check.id, check.detail));
        }
        out
    }
}

fn check(id: &'static str, status: Status, detail: impl Into<String>) -> Check {
    Check {
        id,
        status,
        detail: detail.into(),
    }
}

fn probe_writable(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let probe = dir.join(format!(".wshort-probe-{}", std::process::id()));
    std::fs::write(&probe, b"ok").map_err(|e| format!("cannot write {}: {e}", probe.display()))?;
    std::fs::remove_file(&probe).map_err(|e| format!("cannot remove {}: {e}", probe.display()))
}

#[must_use]
pub fn run(config_path: PathBuf) -> DoctorReport {
    let mut checks = Vec::new();

    let store = ConfigStore::new(&config_path);
    let outcome = store.inspect();

    if outcome.report.errors.is_empty() {
        let status = if outcome.report.warnings.is_empty() {
            Status::Ok
        } else {
            Status::Warn
        };
        let mut detail = match outcome.source {
            wshort_config::ConfigSource::File => "parsed and validated".to_string(),
            wshort_config::ConfigSource::Defaults => "using embedded defaults".to_string(),
        };
        if let Some(from) = outcome.migrated_from {
            // `inspect` is read-only on purpose; the migration is written on next start.
            detail.push_str(&format!(
                "; migration from v{from} pending (applied on next start)"
            ));
        }
        checks.push(check("config.parse", status, detail));
    } else {
        let first = &outcome.report.errors[0];
        checks.push(check(
            "config.parse",
            Status::Fail,
            format!(
                "{} at {} ({} error(s) total)",
                first.message,
                first.path,
                outcome.report.errors.len()
            ),
        ));
    }

    let semantic_errors = outcome
        .report
        .errors
        .iter()
        .filter(|e| e.code.starts_with("WSH-CFG-06"))
        .count();
    checks.push(check(
        "config.schema",
        if semantic_errors == 0 {
            Status::Ok
        } else {
            Status::Fail
        },
        format!("{semantic_errors} configuration error(s)"),
    ));

    let data_dir = config_path
        .parent()
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    checks.push(match probe_writable(&data_dir) {
        Ok(()) => check("data.writable", Status::Ok, data_dir.display().to_string()),
        Err(e) => check("data.writable", Status::Fail, e),
    });

    let log_dir = data_dir.join("logs");
    checks.push(match probe_writable(&log_dir) {
        Ok(()) => check("logs.writable", Status::Ok, log_dir.display().to_string()),
        Err(e) => check("logs.writable", Status::Fail, e),
    });

    let plugins_dir = data_dir.join("plugins");
    let host = wshort_plugin::HostVersions::new(
        semver::Version::parse("1.0.0").unwrap_or_else(|_| semver::Version::new(1, 0, 0)),
        semver::Version::parse(env!("CARGO_PKG_VERSION"))
            .unwrap_or_else(|_| semver::Version::new(0, 0, 0)),
    );
    match wshort_plugin::discover(
        &plugins_dir,
        &host,
        &wshort_plugin::DiscoveryLimits::default(),
    ) {
        Ok(plugins) => {
            checks.push(check(
                "plugins.dir",
                Status::Ok,
                format!("{} plugin(s) in {}", plugins.len(), plugins_dir.display()),
            ));
            match wshort_plugin::plan_discovered(&plugins) {
                Ok(plan) => {
                    let detail = format!(
                        "{} loadable, {} blocked",
                        plan.order().len(),
                        plan.blocked().len()
                    );
                    let status = if plan.blocked().is_empty() {
                        Status::Ok
                    } else {
                        Status::Warn
                    };
                    checks.push(check("plugins.plan", status, detail));
                }
                Err(error) => checks.push(check(
                    "plugins.plan",
                    Status::Fail,
                    format!("{} [{}]", error, error.code()),
                )),
            }
        }
        Err(error) => {
            checks.push(check(
                "plugins.dir",
                Status::Fail,
                format!("{} [{}]", error, error.code()),
            ));
        }
    }

    checks.push(check(
        "platform",
        Status::Ok,
        format!("{} / {}", std::env::consts::OS, std::env::consts::ARCH),
    ));

    if cfg!(windows) {
        checks.push(check(
            "word.com",
            Status::Skip,
            "COM adapter not implemented yet (milestone M6)",
        ));
        checks.push(check(
            "input.hook",
            Status::Skip,
            "low-level hook not implemented yet (milestone M6)",
        ));
    } else {
        checks.push(check(
            "word.com",
            Status::Skip,
            "Word/COM requires Windows; run doctor inside the test VM",
        ));
        checks.push(check(
            "input.hook",
            Status::Skip,
            "WH_KEYBOARD_LL requires Windows; run doctor inside the test VM",
        ));
    }

    DoctorReport {
        version: env!("CARGO_PKG_VERSION"),
        platform: std::env::consts::OS,
        config_path: config_path.display().to_string(),
        checks,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn missing_config_warns_but_does_not_fail() {
        let dir = tempfile::tempdir().unwrap();
        let report = run(dir.path().join("config.toml"));
        assert_eq!(report.exit_code(), 1, "{}", report.render());
        assert!(report
            .checks
            .iter()
            .any(|c| c.id == "data.writable" && c.status == Status::Ok));
    }

    #[test]
    fn broken_config_fails_with_exit_code_two() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "schemaVersion = [").unwrap();
        let report = run(path);
        assert_eq!(report.exit_code(), 2);
        assert!(report
            .checks
            .iter()
            .any(|c| c.id == "config.parse" && c.status == Status::Fail));
    }

    #[test]
    fn valid_config_exits_zero() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, wshort_config::DEFAULT_CONFIG_TOML).unwrap();
        let report = run(path);
        assert_eq!(report.exit_code(), 0, "{}", report.render());
    }

    #[test]
    fn report_serializes_to_camel_case_json() {
        let dir = tempfile::tempdir().unwrap();
        let report = run(dir.path().join("config.toml"));
        let json = serde_json::to_value(&report).unwrap();
        assert!(json.get("configPath").is_some());
        assert!(json["checks"].as_array().unwrap()[0].get("id").is_some());
    }
}
