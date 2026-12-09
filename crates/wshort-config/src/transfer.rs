//! `.wshort` ZIP transfer (export/import).

use std::io::{Cursor, Read, Write};

use base64::Engine as _;
use wshort_domain::{ConfigDiff, ImportValidation, Preset};

const MANIFEST_NAME: &str = "manifest.json";
const CONFIG_NAME: &str = "config.toml";
const PRESETS_DIR: &str = "presets/";

/// Import limits for untrusted `.wshort` archives. Export only ever writes a
/// handful of tiny entries, so these are generous for legitimate bundles but
/// stop bombs and pathological archives.
#[derive(Clone, Copy)]
struct ImportLimits {
    max_entries: usize,
    max_total_uncompressed: u64,
    max_entry_uncompressed: u64,
}

const DEFAULT_IMPORT_LIMITS: ImportLimits = ImportLimits {
    max_entries: 128,
    max_total_uncompressed: 64 * 1024 * 1024,
    max_entry_uncompressed: 16 * 1024 * 1024,
};

/// Reject names that could escape a destination directory or alias another
/// entry on Windows. Import never writes to disk today, but keeping the archive
/// format safe prevents a future extractor from reintroducing zip slip.
fn validate_entry_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("zip entry has an empty name".to_owned());
    }
    if name.contains('\0') {
        return Err(format!("zip entry name contains NUL: {name:?}"));
    }
    if name.contains('\\') {
        return Err(format!("zip entry uses a backslash: {name:?}"));
    }
    if name.starts_with('/') {
        return Err(format!("zip entry is absolute: {name:?}"));
    }
    let bytes = name.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        return Err(format!("zip entry has a drive prefix: {name:?}"));
    }
    if name.split('/').any(|part| part == ".." || part == ".") {
        return Err(format!("zip entry escapes or aliases a path: {name:?}"));
    }
    Ok(())
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Manifest {
    format: String,
    version: u32,
}

pub fn export_bundle(config_toml: &str, presets: &[Preset]) -> Result<String, String> {
    let mut buf = Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut buf);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);

        zip.start_file(MANIFEST_NAME, options)
            .map_err(|e| e.to_string())?;
        let manifest = Manifest {
            format: "wshort".to_owned(),
            version: 1,
        };
        let manifest_json = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
        zip.write_all(&manifest_json).map_err(|e| e.to_string())?;

        zip.start_file(CONFIG_NAME, options)
            .map_err(|e| e.to_string())?;
        zip.write_all(config_toml.as_bytes())
            .map_err(|e| e.to_string())?;

        for preset in presets {
            let name = format!("{PRESETS_DIR}{}.json", sanitize_id(&preset.id));
            zip.start_file(name, options).map_err(|e| e.to_string())?;
            let json = serde_json::to_vec_pretty(preset).map_err(|e| e.to_string())?;
            zip.write_all(&json).map_err(|e| e.to_string())?;
        }
        zip.finish().map_err(|e| e.to_string())?;
    }
    Ok(base64::engine::general_purpose::STANDARD.encode(buf.into_inner()))
}

#[derive(Debug)]
pub struct ImportedBundle {
    pub config_toml: Option<String>,
    pub presets: Vec<Preset>,
    pub manifest_ok: bool,
}

pub fn import_bundle(blob_base64: &str) -> Result<ImportedBundle, String> {
    import_bundle_with_limits(blob_base64, DEFAULT_IMPORT_LIMITS)
}

fn import_bundle_with_limits(
    blob_base64: &str,
    limits: ImportLimits,
) -> Result<ImportedBundle, String> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(blob_base64.trim())
        .map_err(|e| format!("invalid base64: {e}"))?;
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    if archive.len() > limits.max_entries {
        return Err(format!(
            "zip has {} entries, limit is {}",
            archive.len(),
            limits.max_entries
        ));
    }
    let mut total_uncompressed = 0_u64;
    let mut config_toml = None;
    let mut presets = Vec::new();
    let mut manifest_ok = false;

    for i in 0..archive.len() {
        let file = archive.by_index(i).map_err(|e| e.to_string())?;
        // A name that cannot be decoded is rejected, never skipped.
        let name = file.name().map_err(|e| e.to_string())?.to_string();
        validate_entry_name(&name)?;
        if file.is_symlink() {
            return Err(format!("zip entry is a symlink: {name:?}"));
        }
        if name.ends_with('/') {
            continue;
        }
        if file.size() > limits.max_entry_uncompressed {
            return Err(format!(
                "zip entry {name:?} is {} bytes, limit is {}",
                file.size(),
                limits.max_entry_uncompressed
            ));
        }
        total_uncompressed = total_uncompressed.saturating_add(file.size());
        if total_uncompressed > limits.max_total_uncompressed {
            return Err(format!(
                "zip uncompressed size exceeds {} bytes",
                limits.max_total_uncompressed
            ));
        }

        // Bounded read: a lying local header cannot force an unbounded read.
        let mut content = Vec::new();
        let mut bounded = file.take(limits.max_entry_uncompressed.saturating_add(1));
        bounded
            .read_to_end(&mut content)
            .map_err(|e| e.to_string())?;
        if content.len() as u64 > limits.max_entry_uncompressed {
            return Err(format!("zip entry {name:?} exceeds the read limit"));
        }

        if name == MANIFEST_NAME {
            if let Ok(m) = serde_json::from_slice::<Manifest>(&content) {
                manifest_ok = m.format == "wshort";
            }
        } else if name == CONFIG_NAME {
            config_toml = Some(String::from_utf8(content).map_err(|e| e.to_string())?);
        } else if name.starts_with(PRESETS_DIR) && name.ends_with(".json") {
            let preset: Preset = serde_json::from_slice(&content).map_err(|e| e.to_string())?;
            presets.push(preset);
        }
    }

    Ok(ImportedBundle {
        config_toml,
        presets,
        manifest_ok,
    })
}

pub fn diff_config(current_toml: &str, incoming_toml: &str) -> ConfigDiff {
    let cur: toml::Value = current_toml
        .parse()
        .unwrap_or(toml::Value::Table(Default::default()));
    let inc: toml::Value = incoming_toml
        .parse()
        .unwrap_or(toml::Value::Table(Default::default()));
    let mut changed = Vec::new();
    collect_changed_keys("", &cur, &inc, &mut changed);
    changed.sort();
    changed.dedup();
    ConfigDiff {
        changed_keys: changed,
        added_bindings: 0,
        removed_bindings: 0,
    }
}

fn collect_changed_keys(prefix: &str, a: &toml::Value, b: &toml::Value, out: &mut Vec<String>) {
    use toml::Value;
    match (a, b) {
        (Value::Table(ta), Value::Table(tb)) => {
            let mut keys: Vec<_> = ta.keys().chain(tb.keys()).cloned().collect();
            keys.sort();
            keys.dedup();
            for k in keys {
                let p = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                match (ta.get(&k), tb.get(&k)) {
                    (Some(va), Some(vb)) => collect_changed_keys(&p, va, vb, out),
                    _ => out.push(p),
                }
            }
        }
        _ => {
            if a != b {
                out.push(if prefix.is_empty() {
                    "<root>".to_owned()
                } else {
                    prefix.to_owned()
                });
            }
        }
    }
}

pub fn validate_import(bundle: &ImportedBundle) -> ImportValidation {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    if !bundle.manifest_ok {
        warnings.push("manifest.json missing or not wshort format".to_owned());
    }
    if let Some(cfg) = &bundle.config_toml {
        if crate::parse_and_validate(cfg).is_err() {
            errors.push("config.toml failed schema/semantic validation".to_owned());
        }
    } else {
        errors.push("config.toml missing from bundle".to_owned());
    }
    ImportValidation {
        ok: errors.is_empty(),
        errors,
        warnings,
    }
}

fn sanitize_id(id: &str) -> String {
    id.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn export_import_round_trip() {
        let cfg = crate::DEFAULT_CONFIG_TOML;
        let presets = vec![Preset {
            id: "p1".into(),
            name: "Preset 1".into(),
            description: None,
            config_patch: serde_json::json!({"general":{"theme":"dark"}}),
            bindings: vec![],
        }];
        let blob = export_bundle(cfg, &presets).expect("export");
        let imported = import_bundle(&blob).expect("import");
        assert!(imported.manifest_ok);
        assert!(imported
            .config_toml
            .as_deref()
            .unwrap_or("")
            .contains("schemaVersion"));
        assert_eq!(imported.presets.len(), 1);
        let v = validate_import(&imported);
        assert!(v.ok, "{:?}", v.errors);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod security_tests {
    use super::*;

    fn bundle(entries: &[(&str, &[u8])]) -> String {
        let mut buf = Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buf);
            for (name, body) in entries {
                zip.start_file(*name, zip::write::SimpleFileOptions::default())
                    .expect("start_file");
                zip.write_all(body).expect("write");
            }
            zip.finish().expect("finish");
        }
        base64::engine::general_purpose::STANDARD.encode(buf.into_inner())
    }

    fn symlink_bundle(name: &str) -> String {
        let mut buf = Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buf);
            zip.add_symlink(
                name,
                "../../outside",
                zip::write::SimpleFileOptions::default(),
            )
            .expect("add_symlink");
            zip.finish().expect("finish");
        }
        base64::engine::general_purpose::STANDARD.encode(buf.into_inner())
    }

    #[test]
    fn rejects_traversal_absolute_backslash_and_drive_names() {
        for name in [
            "../evil.json",
            "presets/../../evil.json",
            "./presets/p.json",
            "/etc/passwd",
            "C:\\Windows\\evil.json",
            "presets\\evil.json",
        ] {
            let error = import_bundle(&bundle(&[(name, b"{}")]))
                .expect_err("unsafe entry name must be rejected");
            assert!(
                error.contains("zip entry"),
                "unexpected error for {name:?}: {error}"
            );
        }
    }

    #[test]
    fn rejects_symlink_entries() {
        let error = import_bundle(&symlink_bundle("presets/link.json"))
            .expect_err("symlink entry must be rejected");
        assert!(error.contains("symlink"), "{error}");
    }

    #[test]
    fn rejects_too_many_entries() {
        let entries: Vec<(String, Vec<u8>)> = (0..9)
            .map(|i| (format!("presets/{i}.json"), b"{}".to_vec()))
            .collect();
        let refs: Vec<(&str, &[u8])> = entries
            .iter()
            .map(|(name, body)| (name.as_str(), body.as_slice()))
            .collect();
        let blob = bundle(&refs);
        let error = import_bundle_with_limits(
            &blob,
            ImportLimits {
                max_entries: 8,
                ..DEFAULT_IMPORT_LIMITS
            },
        )
        .expect_err("entry count limit");
        assert!(error.contains("entries"), "{error}");
    }

    #[test]
    fn rejects_entry_and_total_size_bombs() {
        let body = br#"{"id":"p","name":"Preset","bindings":[]}"#.to_vec();
        let entries: Vec<(String, Vec<u8>)> = (0..2)
            .map(|i| (format!("presets/{i}.json"), body.clone()))
            .collect();
        let refs: Vec<(&str, &[u8])> = entries
            .iter()
            .map(|(name, body)| (name.as_str(), body.as_slice()))
            .collect();
        let blob = bundle(&refs);

        let per_entry = import_bundle_with_limits(
            &blob,
            ImportLimits {
                max_entry_uncompressed: 32,
                ..DEFAULT_IMPORT_LIMITS
            },
        )
        .expect_err("per-entry limit");
        assert!(per_entry.contains("limit"), "{per_entry}");

        let total = import_bundle_with_limits(
            &blob,
            ImportLimits {
                max_total_uncompressed: 60,
                ..DEFAULT_IMPORT_LIMITS
            },
        )
        .expect_err("total limit");
        assert!(total.contains("uncompressed"), "{total}");
    }

    #[test]
    fn a_legitimate_bundle_still_imports() {
        let blob = bundle(&[
            ("manifest.json", br#"{"format":"wshort","version":1}"#),
            ("config.toml", crate::DEFAULT_CONFIG_TOML.as_bytes()),
            (
                "presets/p1.json",
                br#"{"id":"p1","name":"P","bindings":[]}"#,
            ),
        ]);
        let imported = import_bundle(&blob).expect("legitimate bundle");
        assert!(imported.manifest_ok);
        assert_eq!(imported.presets.len(), 1);
    }
}
