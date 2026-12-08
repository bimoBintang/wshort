//! Integration between plugin policy (`wshort-plugin`) and runtime execution.
//!
//! Discovery/manifest/graph/lifecycle decisions come from `wshort-plugin`; this
//! module only translates approved plugins into `PluginSpec`s and drives
//! `RuntimeHandle`.

use std::path::Path;

use wshort_domain::WShortError;
use wshort_plugin::{
    discover, plan_discovered, BlockReason, DiscoveredPlugin, DiscoveryLimits, HostVersions,
    Lifecycle, LoadPlan, PluginState,
};

use crate::context::{HostPermission, PermissionSet as HostPermissionSet, PluginId};
use crate::{PluginHandle, PluginSpec, RuntimeHandle};

/// Result for one plugin after a load attempt.
#[derive(Debug)]
pub struct PluginLoadReport {
    pub id: String,
    pub state: PluginState,
    pub lifecycle: Lifecycle,
    pub handle: Option<PluginHandle>,
    pub error: Option<WShortError>,
    pub blocked: Option<BlockReason>,
    pub quarantined: bool,
}

/// Outcome of loading a plugin directory.
#[derive(Debug)]
pub struct LoadDirectoryReport {
    pub discovered: Vec<DiscoveredPlugin>,
    pub plan: LoadPlan,
    pub plugins: Vec<PluginLoadReport>,
}

/// Convert domain manifest permissions to runtime host-op grants.
///
/// Document/shortcut/plugin-manage permissions are enforced at the core/command
/// layer, not as runtime host-op grants. Runtime host ops currently cover
/// `plugin.state.*` and `settings.*`.
#[must_use]
pub fn host_permissions(permissions: &wshort_domain::PermissionSet) -> HostPermissionSet {
    let mut grants = Vec::new();
    if permissions.allows(wshort_domain::Permission::Settings) {
        grants.push(HostPermission::SettingsRead);
        grants.push(HostPermission::SettingsWrite);
    }
    if permissions.allows(wshort_domain::Permission::PluginState) {
        grants.push(HostPermission::PluginState);
    }
    HostPermissionSet::from_host_grants(grants)
}

#[must_use]
pub fn spec_from_discovered(plugin: &DiscoveredPlugin) -> PluginSpec {
    PluginSpec::new(
        PluginId::new(plugin.manifest.id.clone()),
        plugin.directory.clone(),
        plugin.directory.join(&plugin.manifest.entry),
        host_permissions(&plugin.permissions),
    )
}

/// Discover, plan, and load plugins in dependency order.
///
/// Discovery and planning errors are returned. Individual plugin load failures
/// are captured in the report so other loadable plugins can still be attempted
/// in plan order when the failure is isolated; dependency-blocked plugins are
/// never attempted.
pub async fn load_directory(
    runtime: &RuntimeHandle,
    root: &Path,
    host: &HostVersions,
    limits: &DiscoveryLimits,
) -> Result<LoadDirectoryReport, WShortError> {
    let discovered = discover(root, host, limits)?;
    let plan = plan_discovered(&discovered)?;
    let mut plugins = Vec::new();

    for plugin in &discovered {
        let id = plugin.manifest.id.clone();
        if let Some(reason) = plan.blocked().get(&id).cloned() {
            let mut lifecycle = Lifecycle::new(id.clone());
            lifecycle.transition(PluginState::Validated, "manifest validated")?;
            lifecycle.transition(PluginState::Blocked, format!("blocked: {reason}"))?;
            plugins.push(PluginLoadReport {
                id,
                state: lifecycle.state(),
                lifecycle,
                handle: None,
                error: None,
                blocked: Some(reason),
                quarantined: false,
            });
        }
    }

    for id in plan.order() {
        if plan.is_blocked(id) {
            continue;
        }
        if let Err(error) = plan.ensure_loadable(id) {
            let mut lifecycle = Lifecycle::new(id.clone());
            let _ = lifecycle.transition(PluginState::Validated, "manifest validated");
            let _ = lifecycle.transition(PluginState::Blocked, format!("blocked: {error}"));
            plugins.push(PluginLoadReport {
                id: id.clone(),
                state: lifecycle.state(),
                lifecycle,
                handle: None,
                error: Some(error),
                blocked: None,
                quarantined: false,
            });
            continue;
        }
        let Some(plugin) = discovered
            .iter()
            .find(|candidate| &candidate.manifest.id == id)
        else {
            continue;
        };
        plugins.push(load_one(runtime, plugin).await);
    }

    plugins.sort_by(|left, right| left.id.cmp(&right.id));

    Ok(LoadDirectoryReport {
        discovered,
        plan,
        plugins,
    })
}

async fn load_one(runtime: &RuntimeHandle, plugin: &DiscoveredPlugin) -> PluginLoadReport {
    let id = plugin.manifest.id.clone();
    let mut lifecycle = Lifecycle::new(id.clone());

    let result = async {
        lifecycle.transition(PluginState::Validated, "manifest validated")?;
        lifecycle.transition(PluginState::Loaded, "loading into runtime")?;
        let spec = spec_from_discovered(plugin);
        let handle = runtime.load_plugin(spec).await?;
        lifecycle.transition(PluginState::Initialized, "module initialized")?;
        lifecycle.transition(PluginState::Active, "onActivate completed")?;
        Ok::<PluginHandle, WShortError>(handle)
    }
    .await;

    match result {
        Ok(handle) => {
            runtime.clear_plugin_strikes(&PluginId::new(id.clone()));
            PluginLoadReport {
                id,
                state: lifecycle.state(),
                lifecycle,
                handle: Some(handle),
                error: None,
                blocked: None,
                quarantined: false,
            }
        }
        Err(error) => {
            let quarantined = matches!(error, WShortError::PluginQuarantined { .. })
                || runtime.is_policy_quarantined(&PluginId::new(id.clone()));
            if quarantined {
                if lifecycle.state() == PluginState::Loaded
                    || lifecycle.state() == PluginState::Initialized
                {
                    let _ =
                        lifecycle.transition(PluginState::Failed, format!("load failed: {error}"));
                }
                if lifecycle.state().can_transition_to(PluginState::Disabled) {
                    let _ =
                        lifecycle.transition(PluginState::Disabled, "quarantined by strike policy");
                } else if lifecycle.state() != PluginState::Failed
                    && lifecycle.state() != PluginState::Disabled
                {
                    let _ = lifecycle
                        .transition(PluginState::Rejected, format!("load failed: {error}"));
                }
            } else if lifecycle.state() == PluginState::Loaded
                || lifecycle.state() == PluginState::Initialized
            {
                let _ = lifecycle.transition(PluginState::Failed, format!("load failed: {error}"));
            } else {
                let _ =
                    lifecycle.transition(PluginState::Rejected, format!("load failed: {error}"));
            }
            PluginLoadReport {
                id,
                state: lifecycle.state(),
                lifecycle,
                handle: None,
                error: Some(error),
                blocked: None,
                quarantined,
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::context::{HostFuture, HostMethod, HostPermission};
    use serde_json::json;
    use std::sync::Arc;
    use tempfile::TempDir;
    use wshort_domain::Permission;
    use wshort_plugin::manifest::HostVersions;

    struct TestHost;

    impl crate::context::HostDispatcher for TestHost {
        fn call(
            &self,
            plugin: PluginId,
            _permissions: HostPermissionSet,
            method: HostMethod,
            params: serde_json::Value,
        ) -> HostFuture {
            Box::pin(async move {
                Ok(match method {
                    HostMethod::HostEcho => params,
                    HostMethod::HostPing => json!({ "pong": true }),
                    HostMethod::PluginStateGet => json!({ "plugin": plugin.as_str() }),
                    HostMethod::PluginStateSet
                    | HostMethod::PluginStateDelete
                    | HostMethod::SettingsGet
                    | HostMethod::SettingsSet
                    | HostMethod::CacheGet
                    | HostMethod::CacheSet
                    | HostMethod::CacheDelete
                    | HostMethod::CacheClear => serde_json::Value::Null,
                })
            })
        }
    }

    fn host_versions() -> HostVersions {
        HostVersions::new(
            semver::Version::parse("1.0.0").unwrap(),
            semver::Version::parse("0.1.0").unwrap(),
        )
    }

    fn write_plugin(root: &Path, dir: &str, manifest: &serde_json::Value, source: &str) {
        let plugin_dir = root.join(dir);
        std::fs::create_dir_all(&plugin_dir).unwrap();
        std::fs::write(
            plugin_dir.join("plugin.json"),
            serde_json::to_vec_pretty(manifest).unwrap(),
        )
        .unwrap();
        std::fs::write(plugin_dir.join("main.js"), source).unwrap();
    }

    fn manifest(id: &str, deps: serde_json::Value) -> serde_json::Value {
        json!({
            "schemaVersion": 1,
            "id": id,
            "name": id,
            "version": "1.0.0",
            "apiVersion": "^1.0",
            "author": { "name": "WShort" },
            "entry": "main.js",
            "permissions": ["plugin.state", "settings"],
            "dependencies": deps
        })
    }

    fn test_runtime() -> RuntimeHandle {
        let mut config = crate::RuntimeConfig::new(Arc::new(TestHost));
        config.default_limits.init_timeout = std::time::Duration::from_secs(5);
        config.default_limits.activation_timeout = std::time::Duration::from_secs(2);
        config.default_limits.command_timeout = std::time::Duration::from_secs(2);
        RuntimeHandle::new(config)
    }

    #[test]
    fn host_permissions_map_domain_settings_and_plugin_state() {
        let domain = wshort_domain::PermissionSet::from_grants([
            Permission::Settings,
            Permission::PluginState,
            Permission::DocumentRead,
        ]);
        let host = host_permissions(&domain);
        assert!(host.allows(HostPermission::SettingsRead));
        assert!(host.allows(HostPermission::SettingsWrite));
        assert!(host.allows(HostPermission::PluginState));
    }

    #[test]
    fn spec_from_discovered_uses_manifest_entry() {
        let temp = TempDir::new().unwrap();
        let raw = manifest("@a/b", json!({}));
        write_plugin(temp.path(), "b", &raw, "export function onActivate() {}");
        let plugins = discover(temp.path(), &host_versions(), &DiscoveryLimits::default()).unwrap();
        let spec = spec_from_discovered(&plugins[0]);
        assert_eq!(spec.id.as_str(), "@a/b");
        assert!(spec.entry.ends_with("main.js"));
        assert!(spec.permissions.allows(HostPermission::PluginState));
    }

    #[tokio::test]
    async fn load_directory_loads_in_dependency_order_and_blocks_missing_dep() {
        let temp = TempDir::new().unwrap();
        write_plugin(
            temp.path(),
            "lib",
            &manifest("@a/lib", json!({})),
            "export function onActivate() {}",
        );
        write_plugin(
            temp.path(),
            "app",
            &manifest("@a/app", json!({ "@a/lib": "^1.0.0" })),
            "export function onActivate() {}",
        );
        write_plugin(
            temp.path(),
            "blocked",
            &manifest("@a/blocked", json!({ "@a/missing": "^1.0.0" })),
            "export function onActivate() {}",
        );

        let runtime = test_runtime();
        let report = load_directory(
            &runtime,
            temp.path(),
            &host_versions(),
            &DiscoveryLimits::default(),
        )
        .await
        .unwrap();

        assert_eq!(report.plan.order(), ["@a/lib", "@a/app"]);
        let lib = report.plugins.iter().find(|p| p.id == "@a/lib").unwrap();
        let app = report.plugins.iter().find(|p| p.id == "@a/app").unwrap();
        let blocked = report
            .plugins
            .iter()
            .find(|p| p.id == "@a/blocked")
            .unwrap();
        assert_eq!(lib.state, PluginState::Active, "lib error: {:?}", lib.error);
        assert!(lib.handle.is_some());
        assert_eq!(app.state, PluginState::Active, "app error: {:?}", app.error);
        assert_eq!(
            blocked.state,
            PluginState::Blocked,
            "blocked error: {:?}",
            blocked.error
        );
        assert!(blocked.handle.is_none());
        assert!(matches!(
            blocked.blocked,
            Some(BlockReason::MissingDependency { .. })
        ));

        let _ = runtime.shutdown().await;
    }

    #[tokio::test]
    async fn load_directory_reports_activation_failure() {
        let temp = TempDir::new().unwrap();
        write_plugin(
            temp.path(),
            "bad",
            &manifest("@a/bad", json!({})),
            "export function onActivate() { throw new Error('boom'); }",
        );

        let runtime = test_runtime();
        let report = load_directory(
            &runtime,
            temp.path(),
            &host_versions(),
            &DiscoveryLimits::default(),
        )
        .await
        .unwrap();

        let bad = report.plugins.iter().find(|p| p.id == "@a/bad").unwrap();
        assert_eq!(bad.state, PluginState::Failed, "error: {:?}", bad.error);
        assert!(bad.error.is_some());
        assert!(bad.handle.is_none());

        let _ = runtime.shutdown().await;
    }

    #[tokio::test]
    async fn activation_timeout_fails_plugin_ws1106() {
        let temp = TempDir::new().unwrap();
        write_plugin(
            temp.path(),
            "hang",
            &manifest("@a/hang", json!({})),
            "export function onActivate() { while (true) {} }",
        );

        let mut config = crate::RuntimeConfig::new(Arc::new(TestHost));
        config.default_limits.init_timeout = std::time::Duration::from_secs(5);
        config.default_limits.activation_timeout = std::time::Duration::from_millis(200);
        config.default_limits.command_timeout = std::time::Duration::from_secs(1);
        let runtime = RuntimeHandle::new(config);

        let report = load_directory(
            &runtime,
            temp.path(),
            &host_versions(),
            &DiscoveryLimits::default(),
        )
        .await
        .unwrap();

        let hang = report.plugins.iter().find(|p| p.id == "@a/hang").unwrap();
        assert_eq!(hang.state, PluginState::Failed, "error: {:?}", hang.error);
        assert!(hang.error.is_some());
        assert!(hang.handle.is_none());

        let _ = runtime.shutdown().await;
    }

    #[tokio::test]
    async fn strike_policy_quarantines_after_three_faults_ws1107() {
        let temp = TempDir::new().unwrap();
        write_plugin(
            temp.path(),
            "bad",
            &manifest("@a/bad", json!({})),
            "export function onActivate() { throw new Error('boom'); }",
        );

        let mut config = crate::RuntimeConfig::new(Arc::new(TestHost));
        config.default_limits.init_timeout = std::time::Duration::from_secs(5);
        config.default_limits.activation_timeout = std::time::Duration::from_secs(2);
        config.default_limits.command_timeout = std::time::Duration::from_secs(2);
        config.strike_policy = Arc::new(std::sync::Mutex::new(wshort_plugin::StrikePolicy::new(
            3,
            std::time::Duration::from_secs(600),
        )));
        let runtime = RuntimeHandle::new(config);
        let plugin = discover(temp.path(), &host_versions(), &DiscoveryLimits::default())
            .unwrap()
            .remove(0);

        for attempt in 1..=3 {
            let report = load_one(&runtime, &plugin).await;
            assert!(report.error.is_some(), "attempt {attempt} should fail");
            if attempt < 3 {
                assert!(
                    !report.quarantined,
                    "attempt {attempt} should not quarantine"
                );
            }
        }

        let quarantined = load_one(&runtime, &plugin).await;
        assert!(quarantined.quarantined, "error: {:?}", quarantined.error);
        assert!(matches!(
            quarantined.error,
            Some(WShortError::PluginQuarantined { .. })
        ));

        let _ = runtime.shutdown().await;
    }

    #[tokio::test]
    async fn command_faults_quarantine_plugin_ws1107() {
        let temp = TempDir::new().unwrap();
        write_plugin(
            temp.path(),
            "boom",
            &manifest("@a/boom", json!({})),
            "export function onActivate() {} export function boom() { throw new Error('boom'); }",
        );

        let mut config = crate::RuntimeConfig::new(Arc::new(TestHost));
        config.default_limits.init_timeout = std::time::Duration::from_secs(5);
        config.default_limits.activation_timeout = std::time::Duration::from_secs(2);
        config.default_limits.command_timeout = std::time::Duration::from_secs(2);
        config.strike_policy = Arc::new(std::sync::Mutex::new(wshort_plugin::StrikePolicy::new(
            3,
            std::time::Duration::from_secs(600),
        )));
        let runtime = RuntimeHandle::new(config);
        let plugin = discover(temp.path(), &host_versions(), &DiscoveryLimits::default())
            .unwrap()
            .remove(0);
        let report = load_one(&runtime, &plugin).await;
        assert_eq!(
            report.state,
            PluginState::Active,
            "error: {:?}",
            report.error
        );
        let handle = report.handle.expect("handle");

        for _ in 0..3 {
            let err = handle.call("boom", json!({})).await.unwrap_err();
            assert!(err.counts_toward_plugin_strike(), "err: {err}");
        }

        assert!(runtime.is_policy_quarantined(&PluginId::new("@a/boom")));

        let _ = runtime.shutdown().await;
    }
}
