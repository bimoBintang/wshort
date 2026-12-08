//! End-to-end tests for the public plugin API using real temporary directories.

#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod support {
    use std::fs;
    use std::path::Path;

    pub fn write_plugin(root: &Path, dir: &str, manifest: &serde_json::Value) {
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

    pub fn manifest(id: &str, version: &str, dependencies: serde_json::Value) -> serde_json::Value {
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
}

#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::fs;

    use semver::Version;
    use tempfile::TempDir;
    use wshort_plugin::{
        discover, plan_discovered, DiscoveryLimits, HostVersions, Lifecycle, PluginState,
    };

    use crate::support::{manifest, write_plugin};

    fn host() -> HostVersions {
        HostVersions::new(
            Version::parse("1.0.0").unwrap(),
            Version::parse("0.1.0").unwrap(),
        )
    }

    #[test]
    fn discover_plan_and_lifecycle_work_together() {
        let root = TempDir::new().unwrap();
        write_plugin(
            root.path(),
            "app",
            &manifest(
                "@acme/app",
                "1.0.0",
                serde_json::json!({ "@acme/lib": "^1" }),
            ),
        );
        write_plugin(
            root.path(),
            "lib",
            &manifest("@acme/lib", "1.3.0", serde_json::json!({})),
        );

        let plugins = discover(root.path(), &host(), &DiscoveryLimits::default()).unwrap();
        assert_eq!(plugins.len(), 2);
        assert_eq!(plugins[0].manifest.id, "@acme/app");
        assert!(plugins[0].bytes > 0);

        let plan = plan_discovered(&plugins).unwrap();
        assert_eq!(plan.order(), ["@acme/lib", "@acme/app"]);

        let mut lifecycle = Lifecycle::new("@acme/lib");
        lifecycle
            .transition(PluginState::Validated, "manifest ok")
            .unwrap();
        lifecycle
            .transition(PluginState::Loaded, "module resolved")
            .unwrap();
        lifecycle
            .transition(PluginState::Initialized, "onActivate ok")
            .unwrap();
        lifecycle
            .transition(PluginState::Active, "commands registered")
            .unwrap();
        assert_eq!(lifecycle.history().len(), 4);
        assert!(lifecycle
            .transition(PluginState::Blocked, "nonsense")
            .is_err());
    }

    #[test]
    fn contribution_paths_cannot_escape_the_plugin_directory() {
        let root = TempDir::new().unwrap();
        let mut broken = manifest("@acme/broken", "1.0.0", serde_json::json!({}));
        broken["contributes"] = serde_json::json!({ "settings": "../../settings.json" });
        write_plugin(root.path(), "broken", &broken);

        let error = discover(root.path(), &host(), &DiscoveryLimits::default()).unwrap_err();
        assert_eq!(error.code(), "WSH-PLUG-0401");
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_inside_a_plugin_are_rejected_by_the_size_walk() {
        use std::os::unix::fs::symlink;

        let root = TempDir::new().unwrap();
        write_plugin(
            root.path(),
            "linked",
            &manifest("@acme/linked", "1.0.0", serde_json::json!({})),
        );
        let outside = TempDir::new().unwrap();
        fs::write(outside.path().join("payload.bin"), b"outside").unwrap();
        symlink(
            outside.path().join("payload.bin"),
            root.path().join("linked").join("payload.bin"),
        )
        .unwrap();

        let error = discover(root.path(), &host(), &DiscoveryLimits::default()).unwrap_err();
        assert_eq!(error.code(), "WSH-PLUG-0409");
    }

    #[test]
    fn duplicate_manifest_ids_are_rejected_at_plan_time() {
        let root = TempDir::new().unwrap();
        write_plugin(
            root.path(),
            "one",
            &manifest("@acme/dup", "1.0.0", serde_json::json!({})),
        );
        write_plugin(
            root.path(),
            "two",
            &manifest("@acme/dup", "1.1.0", serde_json::json!({})),
        );

        let plugins = discover(root.path(), &host(), &DiscoveryLimits::default()).unwrap();
        assert_eq!(plugins.len(), 2);
        let error = plan_discovered(&plugins).unwrap_err();
        assert_eq!(error.code(), "WSH-PLUG-0406");
    }
}
