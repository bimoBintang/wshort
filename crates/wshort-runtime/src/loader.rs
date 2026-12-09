//! Module loader with a per-plugin path jail.
//!
//! Resolution canonicalizes the target and returns the canonical URL. `load`
//! reads from the canonical path recorded during resolution, so a symlink swap
//! cannot redirect a later read outside the plugin root.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use deno_ast::MediaType;
use deno_core::error::ModuleLoaderError;
use deno_core::{
    ModuleCodeString, ModuleLoadOptions, ModuleLoadReferrer, ModuleLoadResponse, ModuleLoader,
    ModuleSource, ModuleSourceCode, ModuleSpecifier, ModuleType, ResolutionKind,
};

use wshort_domain::WShortError;

use crate::cache::{CacheKey, ModuleCache};
use crate::error::script_failed;
use crate::path_handle::VerifiedRoot;

const API_SPECIFIER: &str = "wshort:api";

#[cfg(test)]
type BeforeLoadHook = Box<dyn Fn(&Path) + Send + Sync>;

/// Loader scoped to one plugin root.
pub(crate) struct PluginModuleLoader {
    root: PathBuf,
    root_handle: VerifiedRoot,
    root_url: ModuleSpecifier,
    cache: Arc<ModuleCache>,
    canonical_paths: Mutex<HashMap<ModuleSpecifier, PathBuf>>,
    last_denial: Mutex<Option<String>>,
    max_module_bytes: usize,
    #[cfg(test)]
    before_load_hook: Mutex<Option<BeforeLoadHook>>,
}

impl PluginModuleLoader {
    pub(crate) fn new(
        root: PathBuf,
        cache: Arc<ModuleCache>,
        max_module_bytes: usize,
    ) -> Result<Self, WShortError> {
        let root = dunce::canonicalize(&root).map_err(|e| WShortError::Io {
            path: root.display().to_string(),
            message: e.to_string(),
        })?;
        let root_handle = VerifiedRoot::open(&root).map_err(|e| WShortError::Io {
            path: root.display().to_string(),
            message: e.to_string(),
        })?;
        let mut root_url = ModuleSpecifier::from_file_path(&root).map_err(|()| {
            WShortError::ModuleResolveDenied {
                specifier: root.display().to_string(),
                reason: "plugin root is not a valid file URL".to_owned(),
            }
        })?;
        if !root_url.as_str().ends_with('/') {
            root_url = ModuleSpecifier::parse(&format!("{}/", root_url.as_str())).map_err(|e| {
                WShortError::ModuleResolveDenied {
                    specifier: root.display().to_string(),
                    reason: format!("invalid plugin root URL: {e}"),
                }
            })?;
        }

        Ok(Self {
            root,
            root_handle,
            root_url,
            cache,
            canonical_paths: Mutex::new(HashMap::new()),
            last_denial: Mutex::new(None),
            max_module_bytes,
            #[cfg(test)]
            before_load_hook: Mutex::new(None),
        })
    }

    pub(crate) fn take_denial(&self) -> Option<String> {
        self.last_denial
            .lock()
            .ok()
            .and_then(|mut slot| slot.take())
    }

    #[cfg(test)]
    fn set_before_load_hook(&self, hook: impl Fn(&Path) + Send + Sync + 'static) {
        if let Ok(mut slot) = self.before_load_hook.lock() {
            *slot = Some(Box::new(hook));
        }
    }

    fn deny(&self, specifier: &str, reason: &str) -> ModuleLoaderError {
        if let Ok(mut slot) = self.last_denial.lock() {
            *slot = Some(format!("{specifier}: {reason}"));
        }
        ModuleLoaderError::generic(format!("module resolution denied: {specifier}: {reason}"))
    }

    fn load_sync(&self, specifier: &ModuleSpecifier) -> Result<ModuleSource, ModuleLoaderError> {
        if specifier.as_str() == API_SPECIFIER {
            return Ok(ModuleSource::new(
                ModuleType::JavaScript,
                ModuleSourceCode::String(ModuleCodeString::from(
                    crate::bootstrap::API_JS.to_owned(),
                )),
                specifier,
                None,
            ));
        }

        if specifier.scheme() != "file" {
            return Err(self.deny(specifier.as_str(), "only local file modules are allowed"));
        }

        let path = {
            let paths = self
                .canonical_paths
                .lock()
                .map_err(|_| self.deny(specifier.as_str(), "path cache poisoned"))?;
            paths.get(specifier).cloned()
        };

        let path = match path {
            Some(path) => path,
            None => {
                let path = specifier
                    .to_file_path()
                    .map_err(|()| self.deny(specifier.as_str(), "invalid file URL"))?;
                let path = dunce::canonicalize(&path)
                    .map_err(|e| self.deny(specifier.as_str(), &e.to_string()))?;
                if !path_is_within(&path, &self.root) {
                    return Err(self.deny(specifier.as_str(), "outside plugin root"));
                }
                path
            }
        };

        #[cfg(test)]
        if let Ok(hook) = self.before_load_hook.lock() {
            if let Some(hook) = hook.as_ref() {
                hook(&path);
            }
        }

        let (file, _opened_final_path) = self
            .root_handle
            .open_child(&path)
            .map_err(|e| self.deny(specifier.as_str(), &e.to_string()))?;
        self.root_handle.keep_alive();
        let metadata = file
            .metadata()
            .map_err(|e| self.deny(specifier.as_str(), &e.to_string()))?;
        if metadata.len() > self.max_module_bytes as u64 {
            return Err(self.deny(specifier.as_str(), "module exceeds size limit"));
        }
        let mut bytes = Vec::with_capacity(metadata.len() as usize);
        file.take(self.max_module_bytes as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| self.deny(specifier.as_str(), &e.to_string()))?;
        if bytes.len() > self.max_module_bytes {
            return Err(self.deny(specifier.as_str(), "module exceeds size limit"));
        }
        let source =
            String::from_utf8(bytes).map_err(|e| self.deny(specifier.as_str(), &e.to_string()))?;
        let media_type = MediaType::from_specifier(specifier);

        if matches!(
            media_type,
            MediaType::Json | MediaType::Jsonc | MediaType::Json5
        ) {
            return Err(self.deny(specifier.as_str(), "JSON modules are not supported in M2"));
        }
        if matches!(
            media_type,
            MediaType::Css
                | MediaType::Html
                | MediaType::Markdown
                | MediaType::Sql
                | MediaType::Wasm
        ) {
            return Err(self.deny(specifier.as_str(), "unsupported module media type"));
        }

        let key = CacheKey::new(specifier.as_str(), &source, media_type);
        let code = match self.cache.get(&key) {
            Some(code) => code,
            None => {
                let code = transpile_if_needed(specifier, &source, media_type)
                    .map_err(|e| self.deny(specifier.as_str(), &e.to_string()))?;
                let code = Arc::<str>::from(code);
                self.cache.insert(key, Arc::clone(&code));
                code
            }
        };

        Ok(ModuleSource::new(
            ModuleType::JavaScript,
            ModuleSourceCode::String(ModuleCodeString::from(code)),
            specifier,
            None,
        ))
    }
}

impl ModuleLoader for PluginModuleLoader {
    fn resolve(
        &self,
        specifier: &str,
        referrer: &str,
        _kind: ResolutionKind,
    ) -> Result<ModuleSpecifier, ModuleLoaderError> {
        if specifier == API_SPECIFIER {
            return ModuleSpecifier::parse(API_SPECIFIER)
                .map_err(|e| self.deny(specifier, &e.to_string()));
        }

        if specifier.starts_with("wshort:") {
            return Err(self.deny(specifier, "unknown wshort module"));
        }

        let base = if referrer.is_empty() || referrer == "." {
            self.root_url.clone()
        } else {
            ModuleSpecifier::parse(referrer)
                .map_err(|e| self.deny(specifier, &format!("invalid referrer: {e}")))?
        };

        let url = base
            .join(specifier)
            .map_err(|e| self.deny(specifier, &format!("invalid specifier: {e}")))?;

        if url.scheme() != "file" {
            return Err(self.deny(specifier, "only local file modules are allowed"));
        }
        if url.host().is_some() {
            return Err(self.deny(specifier, "file URLs with a host are not allowed"));
        }

        let path = url
            .to_file_path()
            .map_err(|()| self.deny(specifier, "invalid file URL"))?;

        #[cfg(windows)]
        reject_windows_ads(&path).map_err(|reason| self.deny(specifier, &reason))?;

        let canonical =
            dunce::canonicalize(&path).map_err(|e| self.deny(specifier, &e.to_string()))?;

        if !path_is_within(&canonical, &self.root) {
            return Err(self.deny(specifier, "outside plugin root"));
        }

        let canonical_url = ModuleSpecifier::from_file_path(&canonical)
            .map_err(|()| self.deny(specifier, "invalid canonical file URL"))?;

        if let Ok(mut paths) = self.canonical_paths.lock() {
            paths.insert(canonical_url.clone(), canonical);
        }

        Ok(canonical_url)
    }

    fn load(
        &self,
        module_specifier: &ModuleSpecifier,
        _maybe_referrer: Option<&ModuleLoadReferrer>,
        _options: ModuleLoadOptions,
    ) -> ModuleLoadResponse {
        ModuleLoadResponse::Sync(self.load_sync(module_specifier))
    }
}

fn transpile_if_needed(
    specifier: &ModuleSpecifier,
    source: &str,
    media_type: MediaType,
) -> Result<String, WShortError> {
    if !matches!(
        media_type,
        MediaType::TypeScript
            | MediaType::Mts
            | MediaType::Cts
            | MediaType::Dts
            | MediaType::Dmts
            | MediaType::Dcts
            | MediaType::Tsx
            | MediaType::Jsx
    ) {
        return Ok(source.to_owned());
    }

    let parsed = deno_ast::parse_module(deno_ast::ParseParams {
        specifier: specifier.clone(),
        text: Arc::<str>::from(source),
        media_type,
        capture_tokens: false,
        scope_analysis: false,
        maybe_syntax: None,
    })
    .map_err(|e| script_failed(format!("{specifier}: {e}")))?;

    let emitted = parsed
        .transpile(
            &deno_ast::TranspileOptions::default(),
            &deno_ast::TranspileModuleOptions::default(),
            &deno_ast::EmitOptions {
                source_map: deno_ast::SourceMapOption::Inline,
                ..Default::default()
            },
        )
        .map_err(|e| script_failed(format!("{specifier}: {e}")))?;

    Ok(emitted.into_source().text)
}

fn path_is_within(path: &Path, root: &Path) -> bool {
    #[cfg(windows)]
    {
        let path = path.to_string_lossy().replace('/', "\\").to_lowercase();
        let root = root.to_string_lossy().replace('/', "\\").to_lowercase();
        path == root
            || path
                .strip_prefix(&root)
                .is_some_and(|rest| rest.starts_with('\\'))
    }

    #[cfg(not(windows))]
    {
        path.starts_with(root)
    }
}

#[cfg(windows)]
fn reject_windows_ads(path: &Path) -> Result<(), String> {
    let text = path.to_string_lossy();
    let after_drive = if text.len() >= 2 && text.as_bytes()[1] == b':' {
        &text[2..]
    } else {
        &text[..]
    };

    if after_drive.contains(':') {
        return Err("NTFS alternate data streams are not allowed".to_owned());
    }

    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::error::resolve_denied;

    #[test]
    fn plain_js_is_not_transpiled() {
        let specifier = ModuleSpecifier::parse("file:///tmp/a.js").unwrap();
        let source = "export const x = 1;";
        assert_eq!(
            transpile_if_needed(&specifier, source, MediaType::JavaScript).unwrap(),
            source
        );
    }

    #[test]
    fn typescript_is_transpiled() {
        let specifier = ModuleSpecifier::parse("file:///tmp/a.ts").unwrap();
        let source = "export const x: number = 1;";
        let output = transpile_if_needed(&specifier, source, MediaType::TypeScript).unwrap();
        assert!(!output.contains(": number"));
        assert!(output.contains("export"));
    }

    #[test]
    fn rejects_unknown_wshort_module() {
        let cache = Arc::new(ModuleCache::default());
        let loader = PluginModuleLoader::new(std::env::temp_dir(), cache, 1024).unwrap();
        let err = loader
            .resolve("wshort:other", "", ResolutionKind::MainModule)
            .unwrap_err();
        assert!(err.to_string().contains("unknown wshort module"));
    }

    #[test]
    fn allows_api_module() {
        let cache = Arc::new(ModuleCache::default());
        let loader = PluginModuleLoader::new(std::env::temp_dir(), cache, 1024).unwrap();
        let specifier = loader
            .resolve("wshort:api", "", ResolutionKind::Import)
            .unwrap();
        assert_eq!(specifier.as_str(), "wshort:api");
    }

    #[test]
    fn resolve_denial_is_recorded() {
        let cache = Arc::new(ModuleCache::default());
        let loader = PluginModuleLoader::new(std::env::temp_dir(), cache, 1024).unwrap();
        let _ = loader.resolve("https://example.com/a.js", "", ResolutionKind::Import);
        assert!(loader.take_denial().is_some());
        assert!(loader.take_denial().is_none());
    }

    #[test]
    fn resolve_denied_error_is_stable() {
        let err = resolve_denied("file:///x", "outside plugin root");
        assert_eq!(err.code(), "WSH-RT-0503");
    }

    #[test]
    fn opened_handle_is_rechecked_after_resolve_before_read() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("plugin");
        let module_dir = root.join("mod");
        let outside = temp.path().join("outside");
        std::fs::create_dir_all(&module_dir).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(module_dir.join("main.js"), "export const inside = true;").unwrap();
        std::fs::write(outside.join("main.js"), "export const outside = true;").unwrap();
        let loader =
            PluginModuleLoader::new(root.clone(), Arc::new(ModuleCache::default()), 4096).unwrap();
        let specifier = loader
            .resolve("mod/main.js", "", ResolutionKind::MainModule)
            .unwrap();
        let root_for_hook = root.clone();
        let outside_for_hook = outside.clone();
        loader.set_before_load_hook(move |_| {
            let original = root_for_hook.join("mod");
            std::fs::rename(&original, root_for_hook.join("old-mod")).unwrap();
            #[cfg(windows)]
            {
                let status = std::process::Command::new("cmd")
                    .arg("/C")
                    .arg("mklink")
                    .arg("/J")
                    .arg(&original)
                    .arg(&outside_for_hook)
                    .status()
                    .unwrap();
                assert!(status.success());
            }
            #[cfg(not(windows))]
            std::os::unix::fs::symlink(&outside_for_hook, &original).unwrap();
        });
        let error = loader.load_sync(&specifier).unwrap_err();
        assert!(error.to_string().contains("outside plugin root"));
    }
}
