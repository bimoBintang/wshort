use std::path::Path;

use super::error::SyncError;

/// Read a package version from a Cargo.lock file.
pub fn read_lock_version(lock: &Path, package: &str) -> Result<String, SyncError> {
    if !lock.is_file() {
        return Err(SyncError::LockMissing {
            path: lock.to_path_buf(),
        });
    }
    let text =
        std::fs::read_to_string(lock).map_err(|error| SyncError::io("reading", lock, error))?;
    parse_lock_version(&text, package).ok_or_else(|| SyncError::LockVersionMissing {
        package: package.to_owned(),
    })
}

/// Find the version in the `[[package]]` block whose name is exactly `package`.
pub fn parse_lock_version(text: &str, package: &str) -> Option<String> {
    let mut in_package = false;
    let mut name: Option<String> = None;
    let mut version: Option<String> = None;

    for line in text.lines() {
        let line = line.trim();
        if line == "[[package]]" {
            if in_package && name.as_deref() == Some(package) {
                if let Some(version) = version.take() {
                    return Some(version);
                }
            }
            in_package = true;
            name = None;
            version = None;
            continue;
        }
        if !in_package {
            continue;
        }
        if let Some(value) = quoted_value(line, "name") {
            name = Some(value);
        } else if let Some(value) = quoted_value(line, "version") {
            version = Some(value);
        }
    }

    if in_package && name.as_deref() == Some(package) {
        return version;
    }
    None
}

/// Read the package version from a vendored Cargo.toml.
pub fn read_manifest_version(manifest: &Path) -> Result<String, SyncError> {
    if !manifest.is_file() {
        return Err(SyncError::VendorManifestMissing {
            path: manifest.to_path_buf(),
        });
    }
    let text = std::fs::read_to_string(manifest)
        .map_err(|error| SyncError::io("reading", manifest, error))?;
    parse_manifest_version(&text).ok_or_else(|| SyncError::ManifestVersionMissing {
        path: manifest.to_path_buf(),
    })
}

pub fn parse_manifest_version(text: &str) -> Option<String> {
    let mut in_package = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_package = line == "[package]";
            continue;
        }
        if in_package {
            if let Some(value) = quoted_value(line, "version") {
                return Some(value);
            }
        }
    }
    None
}

fn quoted_value(line: &str, key: &str) -> Option<String> {
    let prefix = format!("{key} = \"");
    line.strip_prefix(&prefix)?
        .strip_suffix('"')
        .map(str::to_owned)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn parses_v8_version_from_lock() {
        let lock = r#"
version = 3

[[package]]
name = "serde"
version = "1.0.0"

[[package]]
name = "wshort-v8"
version = "150.4.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
"#;
        assert_eq!(
            parse_lock_version(lock, "wshort-v8").as_deref(),
            Some("150.4.0")
        );
    }

    #[test]
    fn parses_deno_v8_version_from_lock() {
        let lock = r#"
[[package]]
name = "deno_v8"
version = "0.5.0"
"#;
        assert_eq!(
            parse_lock_version(lock, "deno_v8").as_deref(),
            Some("0.5.0")
        );
    }

    #[test]
    fn returns_none_when_package_is_absent() {
        let lock = "[[package]]\nname = \"serde\"\nversion = \"1.0.0\"\n";
        assert!(parse_lock_version(lock, "wshort-v8").is_none());
    }

    #[test]
    fn parses_manifest_version() {
        let manifest = "[package]\nname = \"wshort-v8\"\nversion = \"150.4.0\"\n\n[dependencies]\n";
        assert_eq!(parse_manifest_version(manifest).as_deref(), Some("150.4.0"));
    }
}
