use std::path::{Path, PathBuf};

use super::error::SyncError;

/// Resolve the cargo registry `src` root that contains the crate sources.
pub fn registry_root(override_path: Option<&Path>) -> Result<PathBuf, SyncError> {
    if let Some(path) = override_path {
        if path.is_dir() {
            return Ok(path.to_path_buf());
        }
        return Err(SyncError::RegistryOverrideInvalid {
            path: path.to_path_buf(),
        });
    }

    let cargo_home = cargo_home()?;
    Ok(cargo_home.join("registry").join("src"))
}

/// Resolve the directory of a `<crate_name>-<version>` crate source.
pub fn locate_registry_source(
    root: &Path,
    crate_name: &str,
    version: &str,
) -> Result<PathBuf, SyncError> {
    if !root.is_dir() {
        return Err(SyncError::RegistryRootMissing {
            path: root.to_path_buf(),
        });
    }

    let wanted = format!("{crate_name}-{version}");
    let mut candidates = Vec::new();
    find_in(root, &wanted, &mut candidates)?;
    for entry in std::fs::read_dir(root).map_err(|error| SyncError::io("reading", root, error))? {
        let entry = entry.map_err(|error| SyncError::io("reading", root, error))?;
        if !entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
            continue;
        }
        find_in(&entry.path(), &wanted, &mut candidates)?;
    }

    candidates.sort();
    candidates.dedup();
    candidates
        .into_iter()
        .next()
        .ok_or_else(|| SyncError::RegistryNotFound {
            crate_name: crate_name.to_owned(),
            version: version.to_owned(),
            root: root.to_path_buf(),
        })
}

fn find_in(directory: &Path, wanted: &str, candidates: &mut Vec<PathBuf>) -> Result<(), SyncError> {
    let entries =
        std::fs::read_dir(directory).map_err(|error| SyncError::io("reading", directory, error))?;
    for entry in entries {
        let entry = entry.map_err(|error| SyncError::io("reading", directory, error))?;
        if entry.file_name() == wanted
            && entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false)
        {
            candidates.push(entry.path());
        }
    }
    Ok(())
}

fn cargo_home() -> Result<PathBuf, SyncError> {
    if let Some(path) = std::env::var_os("CARGO_HOME") {
        return Ok(PathBuf::from(path));
    }
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    home.map(|path| PathBuf::from(path).join(".cargo"))
        .ok_or(SyncError::CargoHomeMissing)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn finds_hashed_registry_directory() {
        let temp = tempfile::tempdir().unwrap();
        let crate_dir = temp
            .path()
            .join("registry")
            .join("src")
            .join("index.crates.io-1234")
            .join("v8-150.4.0");
        std::fs::create_dir_all(&crate_dir).unwrap();
        std::fs::write(crate_dir.join("Cargo.toml"), "[package]\n").unwrap();

        let found =
            locate_registry_source(&temp.path().join("registry").join("src"), "v8", "150.4.0")
                .unwrap();
        assert_eq!(found, crate_dir);
    }

    #[test]
    fn finds_direct_registry_directory() {
        let temp = tempfile::tempdir().unwrap();
        let crate_dir = temp.path().join("deno_v8-0.5.0");
        std::fs::create_dir_all(&crate_dir).unwrap();
        std::fs::write(crate_dir.join("Cargo.toml"), "[package]\n").unwrap();

        let found = locate_registry_source(temp.path(), "deno_v8", "0.5.0").unwrap();
        assert_eq!(found, crate_dir);
    }

    #[test]
    fn reports_missing_crate() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("registry").join("src");
        std::fs::create_dir_all(&root).unwrap();

        let error = locate_registry_source(&root, "v8", "150.4.0").unwrap_err();
        let text = error.to_string();
        assert!(text.contains("v8-150.4.0"));
        assert!(text.contains("cargo fetch"));
    }
}
