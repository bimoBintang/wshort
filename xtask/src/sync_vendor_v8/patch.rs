use std::path::Path;

use super::error::SyncError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatchKind {
    WshortV8Manifest,
    V8BuildRs,
    DenoV8Manifest,
}

pub(crate) const OLD_SNIPPET: &str = r#"              if retries > 4 {
                panic!("Failed to create symlink");
              }
"#;

pub(crate) const NEW_SNIPPET: &str = r#"              if retries > 4 {
                // WShort patch: cross-drive symlinks need admin or Developer
                // Mode on Windows. Prebuilt builds only read files from the
                // crate root, so the real path is fine.
                if env_bool("V8_FROM_SOURCE") {
                  panic!(
                    "Failed to create symlink {symlink:?} -> {target:?}: \
                     building V8 from source across drives is unsupported. \
                     Put the project and target directory on the same drive, \
                     or run elevated / enable Developer Mode."
                  );
                }
                eprintln!(
                  "warning: could not create symlink {symlink:?} -> {target:?}; \
                   continuing with the real path (prebuilt build)"
                );
                return;
              }
"#;

const V8_PACKAGE_OLD: &str = "name = \"v8\"";
const V8_PACKAGE_NEW: &str = "name = \"wshort-v8\"";

const DENO_V8_DEP_HEADER: &str = "[dependencies.rusty_v8]";
const DENO_V8_OLD_PACKAGE: &str = "package = \"v8\"";
const DENO_V8_NEW_PACKAGE: &str = "package = \"wshort-v8\"";
const DENO_V8_PATH: &str = "path = \"../wshort-v8\"";

/// Normalize CRLF and lone CR to LF. Vendor files must be byte-stable across
/// Windows and Unix checkouts.
pub fn normalize_bytes(bytes: &[u8]) -> Vec<u8> {
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'\r' => {
                if bytes.get(index + 1) == Some(&b'\n') {
                    index += 1;
                }
                output.push(b'\n');
            }
            byte => output.push(byte),
        }
        index += 1;
    }
    output
}

pub fn apply_patch_bytes(kind: PatchKind, bytes: &[u8], path: &Path) -> Result<Vec<u8>, SyncError> {
    let normalized = normalize_bytes(bytes);
    match kind {
        PatchKind::WshortV8Manifest => apply_wshort_v8_manifest_patch(&normalized, path),
        PatchKind::V8BuildRs => apply_v8_build_patch(&normalized, path),
        PatchKind::DenoV8Manifest => apply_deno_v8_manifest_patch(&normalized, path),
    }
}

fn apply_wshort_v8_manifest_patch(bytes: &[u8], path: &Path) -> Result<Vec<u8>, SyncError> {
    let text = std::str::from_utf8(bytes).map_err(|_| SyncError::NonUtf8 {
        path: path.to_path_buf(),
    })?;
    let trailing_newline = text.ends_with('\n');
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let (start, end) = section_block(&lines, "[package]", path)?;

    let name_indexes: Vec<usize> = (start + 1..end)
        .filter(|index| {
            let line = lines[*index].trim();
            line == V8_PACKAGE_OLD || line == V8_PACKAGE_NEW
        })
        .collect();
    if name_indexes.is_empty() {
        return Err(SyncError::PatchNotFound {
            file: path.to_path_buf(),
        });
    }
    if name_indexes.len() > 1 {
        return Err(SyncError::PatchAmbiguous {
            file: path.to_path_buf(),
        });
    }

    let name_index = name_indexes[0];
    let leading = leading_whitespace(&lines[name_index]).to_owned();
    if lines[name_index].trim() == V8_PACKAGE_OLD {
        lines[name_index] = format!("{leading}{V8_PACKAGE_NEW}");
    }

    let mut output = lines.join("\n");
    if trailing_newline {
        output.push('\n');
    }
    Ok(output.into_bytes())
}

fn apply_v8_build_patch(bytes: &[u8], path: &Path) -> Result<Vec<u8>, SyncError> {
    let text = std::str::from_utf8(bytes).map_err(|_| SyncError::NonUtf8 {
        path: path.to_path_buf(),
    })?;

    let old_count = text.matches(OLD_SNIPPET).count();
    if old_count == 1 {
        return Ok(text.replacen(OLD_SNIPPET, NEW_SNIPPET, 1).into_bytes());
    }
    if old_count > 1 {
        return Err(SyncError::PatchAmbiguous {
            file: path.to_path_buf(),
        });
    }
    if text.contains(NEW_SNIPPET) {
        return Ok(bytes.to_vec());
    }
    Err(SyncError::PatchNotFound {
        file: path.to_path_buf(),
    })
}

fn apply_deno_v8_manifest_patch(bytes: &[u8], path: &Path) -> Result<Vec<u8>, SyncError> {
    let text = std::str::from_utf8(bytes).map_err(|_| SyncError::NonUtf8 {
        path: path.to_path_buf(),
    })?;
    let trailing_newline = text.ends_with('\n');
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let (start, end) = section_block(&lines, DENO_V8_DEP_HEADER, path)?;

    let package_indexes: Vec<usize> = (start + 1..end)
        .filter(|index| {
            let line = lines[*index].trim();
            line == DENO_V8_OLD_PACKAGE || line == DENO_V8_NEW_PACKAGE
        })
        .collect();
    if package_indexes.is_empty() {
        return Err(SyncError::PatchNotFound {
            file: path.to_path_buf(),
        });
    }
    if package_indexes.len() > 1 {
        return Err(SyncError::PatchAmbiguous {
            file: path.to_path_buf(),
        });
    }

    let package_index = package_indexes[0];
    let leading = leading_whitespace(&lines[package_index]).to_owned();
    if lines[package_index].trim() == DENO_V8_OLD_PACKAGE {
        lines[package_index] = format!("{leading}{DENO_V8_NEW_PACKAGE}");
    }

    let path_present = (start + 1..end).any(|index| lines[index].trim() == DENO_V8_PATH);
    if !path_present {
        lines.insert(package_index + 1, format!("{leading}{DENO_V8_PATH}"));
    }

    let mut output = lines.join("\n");
    if trailing_newline {
        output.push('\n');
    }
    Ok(output.into_bytes())
}

fn section_block(lines: &[String], header: &str, path: &Path) -> Result<(usize, usize), SyncError> {
    let headers: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.trim() == header)
        .map(|(index, _)| index)
        .collect();
    if headers.is_empty() {
        return Err(SyncError::PatchNotFound {
            file: path.to_path_buf(),
        });
    }
    if headers.len() > 1 {
        return Err(SyncError::PatchAmbiguous {
            file: path.to_path_buf(),
        });
    }

    let start = headers[0];
    let end = lines[start + 1..]
        .iter()
        .position(|line| line.trim_start().starts_with('['))
        .map(|offset| start + 1 + offset)
        .unwrap_or(lines.len());
    Ok((start, end))
}

fn section_bounds(lines: &[&str], header: &str) -> Option<(usize, usize)> {
    let start = lines.iter().position(|line| line.trim() == header)?;
    let end = lines[start + 1..]
        .iter()
        .position(|line| line.trim_start().starts_with('['))
        .map(|offset| start + 1 + offset)
        .unwrap_or(lines.len());
    Some((start, end))
}

fn leading_whitespace(line: &str) -> &str {
    &line[..line.len() - line.trim_start().len()]
}

pub fn is_patched(kind: PatchKind, bytes: &[u8]) -> bool {
    let normalized = normalize_bytes(bytes);
    let Ok(text) = std::str::from_utf8(&normalized) else {
        return false;
    };
    match kind {
        PatchKind::WshortV8Manifest => {
            let lines: Vec<&str> = text.lines().collect();
            let Some((start, end)) = section_bounds(&lines, "[package]") else {
                return false;
            };
            let block = &lines[start + 1..end];
            block.iter().any(|line| line.trim() == V8_PACKAGE_NEW)
                && !block.iter().any(|line| line.trim() == V8_PACKAGE_OLD)
        }
        PatchKind::V8BuildRs => text.contains(NEW_SNIPPET) && !text.contains(OLD_SNIPPET),
        PatchKind::DenoV8Manifest => {
            let lines: Vec<&str> = text.lines().collect();
            let Some((start, end)) = section_bounds(&lines, DENO_V8_DEP_HEADER) else {
                return false;
            };
            let block = &lines[start + 1..end];
            block.iter().any(|line| line.trim() == DENO_V8_NEW_PACKAGE)
                && block.iter().any(|line| line.trim() == DENO_V8_PATH)
                && !block.iter().any(|line| line.trim() == DENO_V8_OLD_PACKAGE)
        }
    }
}

pub fn patch_file(kind: PatchKind, path: &Path) -> Result<bool, SyncError> {
    let bytes = std::fs::read(path).map_err(|error| SyncError::io("reading", path, error))?;
    let patched = apply_patch_bytes(kind, &bytes, path)?;
    if patched == bytes {
        return Ok(false);
    }
    std::fs::write(path, patched).map_err(|error| SyncError::io("writing", path, error))?;
    Ok(true)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn patch_applies_exactly_once() {
        let input = format!("before\n{OLD_SNIPPET}after\n");
        let output = apply_patch_bytes(
            PatchKind::V8BuildRs,
            input.as_bytes(),
            Path::new("build.rs"),
        )
        .unwrap();
        let text = String::from_utf8(output).unwrap();
        assert!(text.contains(NEW_SNIPPET));
        assert!(!text.contains(OLD_SNIPPET));
    }

    #[test]
    fn patch_is_idempotent() {
        let input = format!("before\n{OLD_SNIPPET}after\n");
        let once = apply_patch_bytes(
            PatchKind::V8BuildRs,
            input.as_bytes(),
            Path::new("build.rs"),
        )
        .unwrap();
        let twice = apply_patch_bytes(PatchKind::V8BuildRs, &once, Path::new("build.rs")).unwrap();
        assert_eq!(once, twice);
    }

    #[test]
    fn patch_rejects_unexpected_input() {
        let error = apply_patch_bytes(
            PatchKind::V8BuildRs,
            b"fn main() {}\n",
            Path::new("build.rs"),
        )
        .unwrap_err();
        assert!(matches!(error, SyncError::PatchNotFound { .. }));
    }

    #[test]
    fn patch_rejects_ambiguous_input() {
        let input = format!("{OLD_SNIPPET}{OLD_SNIPPET}");
        let error = apply_patch_bytes(
            PatchKind::V8BuildRs,
            input.as_bytes(),
            Path::new("build.rs"),
        )
        .unwrap_err();
        assert!(matches!(error, SyncError::PatchAmbiguous { .. }));
    }

    #[test]
    fn normalizes_crlf_and_lone_cr() {
        assert_eq!(normalize_bytes(b"a\r\nb\rc\n"), b"a\nb\nc\n");
    }

    #[test]
    fn patch_accepts_crlf_input() {
        let input = format!("before\r\n{}after\r\n", OLD_SNIPPET.replace('\n', "\r\n"));
        let output = apply_patch_bytes(
            PatchKind::V8BuildRs,
            input.as_bytes(),
            Path::new("build.rs"),
        )
        .unwrap();
        assert!(is_patched(PatchKind::V8BuildRs, &output));
    }

    #[test]
    fn wshort_v8_manifest_patch_renames_package() {
        let input = "[package]\nname = \"v8\"\nversion = \"150.4.0\"\n";
        let output = apply_patch_bytes(
            PatchKind::WshortV8Manifest,
            input.as_bytes(),
            Path::new("Cargo.toml"),
        )
        .unwrap();
        let text = String::from_utf8(output).unwrap();
        assert!(text.contains("name = \"wshort-v8\""));
        assert!(!text.contains("name = \"v8\""));
        assert!(is_patched(PatchKind::WshortV8Manifest, text.as_bytes()));
    }

    #[test]
    fn wshort_v8_manifest_patch_is_idempotent() {
        let input = "[package]\nname = \"v8\"\nversion = \"150.4.0\"\n";
        let once = apply_patch_bytes(
            PatchKind::WshortV8Manifest,
            input.as_bytes(),
            Path::new("Cargo.toml"),
        )
        .unwrap();
        let twice =
            apply_patch_bytes(PatchKind::WshortV8Manifest, &once, Path::new("Cargo.toml")).unwrap();
        assert_eq!(once, twice);
    }

    fn deno_manifest(package: &str, path: Option<&str>) -> String {
        let path_line = path.map(|line| format!("{line}\n")).unwrap_or_default();
        format!(
            "[package]\nname = \"deno_v8\"\nversion = \"0.5.0\"\n\n\
             [features]\nv8 = [\"dep:rusty_v8\"]\n\n\
             [dependencies.rusty_v8]\nversion = \"150.4.0\"\noptional = true\n\
             default-features = false\n{package}\n{path_line}\n\
             [dependencies.v8x_backend]\nversion = \"=149.4.0-rc.4\"\n"
        )
    }

    #[test]
    fn deno_v8_manifest_patch_redirects_to_wshort_v8() {
        let input = deno_manifest(DENO_V8_OLD_PACKAGE, None);
        let output = apply_patch_bytes(
            PatchKind::DenoV8Manifest,
            input.as_bytes(),
            Path::new("Cargo.toml"),
        )
        .unwrap();
        let text = String::from_utf8(output).unwrap();
        assert!(text.contains(DENO_V8_NEW_PACKAGE));
        assert!(text.contains(DENO_V8_PATH));
        assert!(!text.contains(DENO_V8_OLD_PACKAGE));
        assert!(is_patched(PatchKind::DenoV8Manifest, text.as_bytes()));
    }

    #[test]
    fn deno_v8_manifest_patch_is_idempotent() {
        let input = deno_manifest(DENO_V8_OLD_PACKAGE, None);
        let once = apply_patch_bytes(
            PatchKind::DenoV8Manifest,
            input.as_bytes(),
            Path::new("Cargo.toml"),
        )
        .unwrap();
        let twice =
            apply_patch_bytes(PatchKind::DenoV8Manifest, &once, Path::new("Cargo.toml")).unwrap();
        assert_eq!(once, twice);
    }

    #[test]
    fn deno_v8_manifest_patch_rejects_missing_dependency_block() {
        let error = apply_patch_bytes(
            PatchKind::DenoV8Manifest,
            b"[package]\nname = \"deno_v8\"\n",
            Path::new("Cargo.toml"),
        )
        .unwrap_err();
        assert!(matches!(error, SyncError::PatchNotFound { .. }));
    }
}
