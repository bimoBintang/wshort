use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::error::SyncError;
use super::patch::{self, PatchKind};

pub struct PackageLayout {
    pub vendor_dir: &'static str,
    pub lock_name: &'static str,
    pub registry_name: &'static str,
    pub patches: &'static [(&'static str, PatchKind)],
    pub owned_files: &'static [&'static str],
    pub owned_dirs: &'static [&'static str],
    pub preserved_files: &'static [&'static str],
}

pub const V8: PackageLayout = PackageLayout {
    vendor_dir: "wshort-v8",
    lock_name: "wshort-v8",
    registry_name: "v8",
    patches: &[
        ("Cargo.toml", PatchKind::WshortV8Manifest),
        ("build.rs", PatchKind::V8BuildRs),
    ],
    owned_files: &["Cargo.toml", "build.rs", "README.md", ".gn", "BUILD.gn"],
    owned_dirs: &["src", "gen", "tests", "examples", "benches", "tools"],
    preserved_files: &["LICENSE", "PATCHES.md"],
};

pub const DENO_V8: PackageLayout = PackageLayout {
    vendor_dir: "deno-v8",
    lock_name: "deno_v8",
    registry_name: "deno_v8",
    patches: &[("Cargo.toml", PatchKind::DenoV8Manifest)],
    owned_files: &["Cargo.toml", "lib.rs"],
    owned_dirs: &[],
    preserved_files: &["LICENSE", "PATCHES.md"],
};

pub const PACKAGES: &[PackageLayout] = &[V8, DENO_V8];

/// Build the complete expected vendor tree in memory.
///
/// Owned files come from the registry source. Preserved files come from the
/// current vendor directory. All text files are normalized to LF and the
/// package's patch file receives the WShort patch.
pub fn expected_tree(
    package: &PackageLayout,
    registry: &Path,
    vendor: &Path,
) -> Result<BTreeMap<String, Vec<u8>>, SyncError> {
    let mut tree = BTreeMap::new();

    for relative in package.owned_files {
        insert_registry_file(package, registry, relative, &mut tree)?;
    }
    for relative in package.owned_dirs {
        let directory = registry.join(relative);
        if !directory.is_dir() {
            return Err(SyncError::RequiredFileMissing { path: directory });
        }
        walk_registry_dir(&directory, relative, &mut tree)?;
    }

    for relative in package.preserved_files {
        let path = vendor.join(relative);
        if !path.is_file() {
            return Err(SyncError::RequiredFileMissing { path });
        }
        let bytes = std::fs::read(&path).map_err(|error| SyncError::io("reading", &path, error))?;
        tree.insert((*relative).to_owned(), bytes);
    }

    Ok(tree)
}

fn insert_registry_file(
    package: &PackageLayout,
    registry: &Path,
    relative: &str,
    tree: &mut BTreeMap<String, Vec<u8>>,
) -> Result<(), SyncError> {
    let path = registry.join(relative);
    if !path.is_file() {
        return Err(SyncError::RequiredFileMissing { path });
    }
    let bytes = std::fs::read(&path).map_err(|error| SyncError::io("reading", &path, error))?;
    let bytes = patch::normalize_bytes(&bytes);
    let bytes = match package
        .patches
        .iter()
        .find(|(file, _)| *file == relative)
        .map(|(_, kind)| *kind)
    {
        Some(kind) => patch::apply_patch_bytes(kind, &bytes, &path)?,
        None => bytes,
    };
    tree.insert(relative.to_owned(), bytes);
    Ok(())
}

fn walk_registry_dir(
    directory: &Path,
    relative: &str,
    tree: &mut BTreeMap<String, Vec<u8>>,
) -> Result<(), SyncError> {
    let mut entries = std::fs::read_dir(directory)
        .map_err(|error| SyncError::io("reading", directory, error))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| SyncError::io("reading", directory, error))?;
    entries.sort_by_key(|entry| entry.file_name());

    for entry in entries {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.is_empty() || name == "." || name == ".." {
            continue;
        }
        let child_relative = format!("{relative}/{name}");
        let path = entry.path();
        let kind = entry
            .file_type()
            .map_err(|error| SyncError::io("reading", &path, error))?;
        if kind.is_dir() {
            walk_registry_dir(&path, &child_relative, tree)?;
        } else if kind.is_file() || kind.is_symlink() {
            let bytes =
                std::fs::read(&path).map_err(|error| SyncError::io("reading", &path, error))?;
            tree.insert(child_relative, patch::normalize_bytes(&bytes));
        }
    }
    Ok(())
}

/// Return all files that belong to the owned vendor surface, including
/// unexpected top-level entries. Preserved files are intentionally excluded.
pub fn actual_owned_paths(
    package: &PackageLayout,
    vendor: &Path,
) -> Result<Vec<String>, SyncError> {
    let mut paths = Vec::new();

    for relative in package.owned_files {
        let path = vendor.join(relative);
        if path.is_file() || path.is_symlink() {
            paths.push((*relative).to_owned());
        }
    }
    for relative in package.owned_dirs {
        let directory = vendor.join(relative);
        if directory.is_dir() {
            walk_actual_dir(&directory, relative, &mut paths)?;
        }
    }

    let entries =
        std::fs::read_dir(vendor).map_err(|error| SyncError::io("reading", vendor, error))?;
    for entry in entries {
        let entry = entry.map_err(|error| SyncError::io("reading", vendor, error))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if package.owned_files.iter().any(|item| *item == name)
            || package.owned_dirs.iter().any(|item| *item == name)
            || package.preserved_files.iter().any(|item| *item == name)
        {
            continue;
        }
        let kind = entry
            .file_type()
            .map_err(|error| SyncError::io("reading", entry.path(), error))?;
        if kind.is_dir() || kind.is_file() || kind.is_symlink() {
            paths.push(name);
        }
    }

    paths.sort();
    paths.dedup();
    Ok(paths)
}

fn walk_actual_dir(
    directory: &Path,
    relative: &str,
    paths: &mut Vec<String>,
) -> Result<(), SyncError> {
    let mut entries = std::fs::read_dir(directory)
        .map_err(|error| SyncError::io("reading", directory, error))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| SyncError::io("reading", directory, error))?;
    entries.sort_by_key(|entry| entry.file_name());

    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        let child_relative = format!("{relative}/{name}");
        let path = entry.path();
        let kind = entry
            .file_type()
            .map_err(|error| SyncError::io("reading", &path, error))?;
        if kind.is_dir() {
            walk_actual_dir(&path, &child_relative, paths)?;
        } else if kind.is_file() || kind.is_symlink() {
            paths.push(child_relative);
        }
    }
    Ok(())
}

/// Refuse paths that could escape the staging directory.
pub fn safe_relative_path(path: &str) -> bool {
    let mut components = Path::new(path).components();
    let Some(first) = components.next() else {
        return false;
    };
    if !matches!(first, std::path::Component::Normal(_)) {
        return false;
    }
    components.all(|component| matches!(component, std::path::Component::Normal(_)))
}

pub fn write_tree(root: &Path, tree: &BTreeMap<String, Vec<u8>>) -> Result<(), SyncError> {
    for (relative, bytes) in tree {
        if !safe_relative_path(relative) {
            return Err(SyncError::UnsafePath {
                path: relative.clone(),
            });
        }
        let path: PathBuf = root.join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| SyncError::io("creating", parent, error))?;
        }
        std::fs::write(&path, bytes).map_err(|error| SyncError::io("writing", &path, error))?;
    }
    Ok(())
}
