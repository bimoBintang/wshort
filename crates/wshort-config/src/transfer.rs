//! `.wshort` ZIP transfer (export/import).

use std::io::{Cursor, Read, Write};

use base64::Engine as _;
use wshort_domain::{ConfigDiff, ImportValidation, Preset};

const MANIFEST_NAME: &str = "manifest.json";
const CONFIG_NAME: &str = "config.toml";
const PRESETS_DIR: &str = "presets/";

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

pub struct ImportedBundle {
    pub config_toml: Option<String>,
    pub presets: Vec<Preset>,
    pub manifest_ok: bool,
}

pub fn import_bundle(blob_base64: &str) -> Result<ImportedBundle, String> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(blob_base64.trim())
        .map_err(|e| format!("invalid base64: {e}"))?;
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let mut config_toml = None;
    let mut presets = Vec::new();
    let mut manifest_ok = false;

    for i in 0..archive.len() {
        let mut file = archive.by_index(i).map_err(|e| e.to_string())?;
        let name = file.name().map_err(|e| e.to_string())?.to_string();
        if name.ends_with('/') {
            continue;
        }
        let mut content = Vec::new();
        file.read_to_end(&mut content).map_err(|e| e.to_string())?;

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
