//! Plugin discovery under a single root directory.
//!
//! One directory level equals one plugin. The scan is deterministic, rejects
//! symlinks, and enforces per-manifest and total size limits before any code
//! can run. Discovery only reads metadata and `plugin.json`; entries are
//! existence-checked but never executed.

use std::fs;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

use wshort_domain::{PermissionSet, Result, WShortError};

use crate::manifest::{HostVersions, PluginManifest, MANIFEST_FILE, MAX_MANIFEST_BYTES};

/// Default cap from `docs/API_SPECIFICATION.md` section 8.
pub const DEFAULT_MAX_PLUGIN_BYTES: u64 = 20 * 1024 * 1024;
/// Defensive cap so one root cannot exhaust memory with directories.
pub const DEFAULT_MAX_PLUGINS: usize = 512;

/// Tunable limits for a discovery pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiscoveryLimits {
    pub max_plugins: usize,
    pub max_plugin_bytes: u64,
    pub max_manifest_bytes: u64,
}

impl Default for DiscoveryLimits {
    fn default() -> Self {
        Self {
            max_plugins: DEFAULT_MAX_PLUGINS,
            max_plugin_bytes: DEFAULT_MAX_PLUGIN_BYTES,
            max_manifest_bytes: MAX_MANIFEST_BYTES,
        }
    }
}

/// A plugin directory that passed manifest validation and path checks.
#[derive(Debug, Clone)]
pub struct DiscoveredPlugin {
    pub directory: PathBuf,
    pub manifest: PluginManifest,
    pub permissions: PermissionSet,
    pub bytes: u64,
}

/// Scan `root` for plugin directories.
///
/// A missing root is not an error: a fresh install has no plugins yet. Any
/// existing but unreadable root is an error, and so is a symlink anywhere in
/// the plugin tree.
pub fn discover(
    root: &Path,
    host: &HostVersions,
    limits: &DiscoveryLimits,
) -> Result<Vec<DiscoveredPlugin>> {
    let root_meta = match fs::symlink_metadata(root) {
        Ok(meta) => meta,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(io_error(root, &error)),
    };
    if root_meta.file_type().is_symlink() {
        return Err(rejected(root, "plugin root is a symlink"));
    }
    if !root_meta.is_dir() {
        return Err(rejected(root, "plugin root is not a directory"));
    }

    let canonical_root = fs::canonicalize(root).map_err(|error| io_error(root, &error))?;
    let mut directories = Vec::new();
    let entries = fs::read_dir(root).map_err(|error| io_error(root, &error))?;
    for entry in entries {
        let entry = entry.map_err(|error| io_error(root, &error))?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path).map_err(|error| io_error(&path, &error))?;
        if meta.file_type().is_symlink() {
            return Err(rejected(&path, "symlink is not allowed in a plugin root"));
        }
        if meta.is_dir() {
            directories.push(path);
        }
    }
    directories.sort();
    if directories.len() > limits.max_plugins {
        return Err(rejected(
            root,
            format!("more than {} plugin directories", limits.max_plugins),
        ));
    }

    let mut plugins = Vec::with_capacity(directories.len());
    for directory in directories {
        plugins.push(load_plugin(&directory, &canonical_root, host, limits)?);
    }
    plugins.sort_by(|left, right| {
        left.manifest
            .id
            .cmp(&right.manifest.id)
            .then_with(|| left.directory.cmp(&right.directory))
    });
    Ok(plugins)
}

/// Build a load plan from a discovery result without cloning manifests into a
/// second owned collection.
pub fn plan_discovered(plugins: &[DiscoveredPlugin]) -> Result<crate::graph::LoadPlan> {
    let manifests: Vec<&PluginManifest> = plugins.iter().map(|plugin| &plugin.manifest).collect();
    crate::graph::plan_refs(&manifests)
}

fn load_plugin(
    directory: &Path,
    canonical_root: &Path,
    host: &HostVersions,
    limits: &DiscoveryLimits,
) -> Result<DiscoveredPlugin> {
    let hint = directory_name(directory);
    let canonical_directory =
        fs::canonicalize(directory).map_err(|error| io_error(directory, &error))?;
    if !canonical_directory.starts_with(canonical_root) {
        return Err(rejected(directory, "plugin directory escapes its root"));
    }

    let manifest_path = directory.join(MANIFEST_FILE);
    let manifest_meta = match fs::symlink_metadata(&manifest_path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Err(WShortError::PluginManifestInvalid {
                plugin: hint,
                detail: format!("{MANIFEST_FILE} is missing"),
            });
        }
        Err(error) => return Err(io_error(&manifest_path, &error)),
    };
    if manifest_meta.file_type().is_symlink() {
        return Err(rejected(&manifest_path, "manifest is a symlink"));
    }
    if !manifest_meta.is_file() {
        return Err(WShortError::PluginManifestInvalid {
            plugin: hint,
            detail: format!("{MANIFEST_FILE} is not a regular file"),
        });
    }
    if manifest_meta.len() > limits.max_manifest_bytes {
        return Err(WShortError::PluginManifestInvalid {
            plugin: hint,
            detail: format!(
                "{MANIFEST_FILE} exceeds {} bytes",
                limits.max_manifest_bytes
            ),
        });
    }

    let bytes = read_capped(&manifest_path, limits.max_manifest_bytes, &hint)?;
    let manifest = PluginManifest::from_json(&bytes, &hint)?;
    let permissions = manifest.validate(host)?;
    let bytes = directory_size(directory, limits.max_plugin_bytes)?;

    let entry = directory.join(&manifest.entry);
    let entry_meta = match fs::symlink_metadata(&entry) {
        Ok(meta) => meta,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Err(WShortError::PluginManifestInvalid {
                plugin: manifest.id.clone(),
                detail: format!("entry {:?} does not exist", manifest.entry),
            });
        }
        Err(error) => return Err(io_error(&entry, &error)),
    };
    if entry_meta.file_type().is_symlink() {
        return Err(rejected(&entry, "entry is a symlink"));
    }
    if !entry_meta.is_file() {
        return Err(WShortError::PluginManifestInvalid {
            plugin: manifest.id.clone(),
            detail: format!("entry {:?} is not a regular file", manifest.entry),
        });
    }
    let canonical_entry = fs::canonicalize(&entry).map_err(|error| io_error(&entry, &error))?;
    if !canonical_entry.starts_with(&canonical_directory) {
        return Err(rejected(
            &entry,
            "entry resolves outside the plugin directory",
        ));
    }

    Ok(DiscoveredPlugin {
        directory: canonical_directory,
        manifest,
        permissions,
        bytes,
    })
}

fn read_capped(path: &Path, max: u64, hint: &str) -> Result<Vec<u8>> {
    let file = fs::File::open(path).map_err(|error| io_error(path, &error))?;
    let mut reader = file.take(max.saturating_add(1));
    let mut buffer = Vec::new();
    reader
        .read_to_end(&mut buffer)
        .map_err(|error| io_error(path, &error))?;
    if buffer.len() as u64 > max {
        return Err(WShortError::PluginManifestInvalid {
            plugin: hint.to_owned(),
            detail: format!("{MANIFEST_FILE} exceeds {max} bytes"),
        });
    }
    Ok(buffer)
}

fn directory_size(directory: &Path, max: u64) -> Result<u64> {
    let mut stack = vec![directory.to_path_buf()];
    let mut total = 0u64;
    while let Some(current) = stack.pop() {
        let entries = fs::read_dir(&current).map_err(|error| io_error(&current, &error))?;
        for entry in entries {
            let entry = entry.map_err(|error| io_error(&current, &error))?;
            let path = entry.path();
            let meta = fs::symlink_metadata(&path).map_err(|error| io_error(&path, &error))?;
            if meta.file_type().is_symlink() {
                return Err(rejected(&path, "symlink is not allowed inside a plugin"));
            }
            if meta.is_dir() {
                stack.push(path);
                continue;
            }
            if meta.is_file() {
                total = total.checked_add(meta.len()).ok_or_else(|| {
                    rejected(directory, "plugin size overflowed the accounting limit")
                })?;
                if total > max {
                    return Err(rejected(directory, format!("plugin exceeds {max} bytes")));
                }
            }
        }
    }
    Ok(total)
}

fn directory_name(directory: &Path) -> String {
    directory.file_name().map_or_else(
        || directory.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

fn rejected(path: &Path, reason: impl Into<String>) -> WShortError {
    WShortError::PluginDiscoveryRejected {
        path: path.display().to_string(),
        reason: reason.into(),
    }
}

fn io_error(path: &Path, error: &std::io::Error) -> WShortError {
    WShortError::Io {
        path: path.display().to_string(),
        message: error.to_string(),
    }
}
