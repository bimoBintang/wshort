//! Plugin discovery, manifest validation, dependency planning, and lifecycle.
//!
//! This crate is pure host-side policy: it reads `plugin.json`, checks paths
//! and versions, and decides what may load in which order. It never executes
//! plugin code and never touches Word. The runtime owns execution under
//! `wshort-runtime`.

pub mod discover;
pub mod graph;
pub mod lifecycle;
pub mod manifest;
pub mod quarantine;

pub use discover::{
    discover, plan_discovered, DiscoveredPlugin, DiscoveryLimits, DEFAULT_MAX_PLUGINS,
    DEFAULT_MAX_PLUGIN_BYTES,
};
pub use graph::{plan, plan_refs, BlockReason, LoadPlan};
pub use lifecycle::{Lifecycle, PluginState, Transition};
pub use manifest::{
    is_valid_plugin_id, validate_relative_path, Author, Contributions, Engines, HostVersions,
    PluginCommand, PluginManifest, MANIFEST_FILE, MAX_MANIFEST_BYTES, SUPPORTED_SCHEMA_VERSION,
};
pub use quarantine::{
    StrikeOutcome, StrikePolicy, StrikeTracker, DEFAULT_STRIKE_LIMIT, DEFAULT_STRIKE_WINDOW,
};

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use semver::Version;
    use std::fs;
    use tempfile::TempDir;

    fn host() -> HostVersions {
        HostVersions::new(
            Version::parse("1.0.0").expect("api version"),
            Version::parse("0.1.0").expect("app version"),
        )
    }

    fn write_plugin(root: &std::path::Path, dir: &str, manifest: &serde_json::Value) {
        let plugin_dir = root.join(dir);
        fs::create_dir_all(&plugin_dir).expect("plugin dir");
        fs::write(
            plugin_dir.join("plugin.json"),
            serde_json::to_vec_pretty(manifest).expect("manifest json"),
        )
        .expect("manifest write");
        fs::write(
            plugin_dir.join("main.js"),
            "export function onActivate() {}\n",
        )
        .expect("entry write");
    }

    fn manifest(id: &str, version: &str, dependencies: serde_json::Value) -> serde_json::Value {
        serde_json::json!({
            "schemaVersion": 1,
            "id": id,
            "name": id,
            "version": version,
            "apiVersion": "^1.0",
            "author": { "name": "WShort" },
            "entry": "main.js",
            "permissions": ["document.read"],
            "dependencies": dependencies,
        })
    }

    #[test]
    fn discovers_and_orders_real_directories() {
        let root = TempDir::new().expect("temp dir");
        write_plugin(
            root.path(),
            "app",
            &manifest("@a/app", "1.0.0", serde_json::json!({ "@a/lib": "^1" })),
        );
        write_plugin(
            root.path(),
            "lib",
            &manifest("@a/lib", "1.2.0", serde_json::json!({})),
        );

        let plugins =
            discover(root.path(), &host(), &DiscoveryLimits::default()).expect("discover");
        assert_eq!(plugins.len(), 2);
        assert_eq!(plugins[0].manifest.id, "@a/app");
        assert!(plugins[0]
            .permissions
            .allows(wshort_domain::Permission::DocumentRead));

        let plan = plan_discovered(&plugins).expect("plan");
        assert_eq!(plan.order(), ["@a/lib", "@a/app"]);
        assert!(plan.blocked().is_empty());
    }

    #[test]
    fn missing_root_is_empty_not_an_error() {
        let root = TempDir::new().expect("temp dir");
        let plugins = discover(
            &root.path().join("no-plugins-here"),
            &host(),
            &DiscoveryLimits::default(),
        )
        .expect("missing root");
        assert!(plugins.is_empty());
    }

    #[test]
    fn missing_entry_is_rejected_during_discovery() {
        let root = TempDir::new().expect("temp dir");
        let dir = root.path().join("broken");
        fs::create_dir_all(&dir).expect("plugin dir");
        fs::write(
            dir.join("plugin.json"),
            serde_json::to_vec(&manifest("@a/broken", "1.0.0", serde_json::json!({})))
                .expect("json"),
        )
        .expect("manifest");
        let error = discover(root.path(), &host(), &DiscoveryLimits::default()).unwrap_err();
        assert_eq!(error.code(), "WSH-PLUG-0401");
    }

    #[test]
    fn total_size_limit_is_enforced() {
        let root = TempDir::new().expect("temp dir");
        write_plugin(
            root.path(),
            "big",
            &manifest("@a/big", "1.0.0", serde_json::json!({})),
        );
        fs::write(root.path().join("big").join("blob.bin"), vec![0u8; 64]).expect("blob");

        let limits = DiscoveryLimits {
            max_plugin_bytes: 32,
            ..DiscoveryLimits::default()
        };
        let error = discover(root.path(), &host(), &limits).unwrap_err();
        assert_eq!(error.code(), "WSH-PLUG-0409");
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_plugin_directories_are_rejected() {
        use std::os::unix::fs::symlink;

        let root = TempDir::new().expect("temp dir");
        let real = TempDir::new().expect("real plugin");
        write_plugin(
            real.path(),
            "real",
            &manifest("@a/real", "1.0.0", serde_json::json!({})),
        );
        symlink(real.path().join("real"), root.path().join("link")).expect("symlink");

        let error = discover(root.path(), &host(), &DiscoveryLimits::default()).unwrap_err();
        assert_eq!(error.code(), "WSH-PLUG-0409");
    }

    #[test]
    fn discovery_keeps_missing_dependencies_as_blocked() {
        let root = TempDir::new().expect("temp dir");
        write_plugin(
            root.path(),
            "app",
            &manifest("@a/app", "1.0.0", serde_json::json!({ "@a/lib": "^1" })),
        );

        let plugins =
            discover(root.path(), &host(), &DiscoveryLimits::default()).expect("discover");
        let plan = plan_discovered(&plugins).expect("plan");
        assert!(plan.order().is_empty());
        assert!(plan.is_blocked("@a/app"));
    }
}
