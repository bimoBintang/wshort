//! Bootstrap the plugin-facing API and remove the raw `deno_core` bridge from
//! the global object.

use deno_core::{JsRuntime, ModuleSpecifier};

use wshort_domain::WShortError;

use crate::error::init_failed;

pub(crate) const API_JS: &str = include_str!("../js/api.js");

const HIDE_JS: &str = r#"
for (const key of ["Deno", "__bootstrap", "__infra", "WebAssembly"]) {
  try { delete globalThis[key]; } catch (_) {}
}

if (typeof Deno !== "undefined") {
  try {
    Object.defineProperty(globalThis, "Deno", {
      value: undefined,
      configurable: true,
      writable: false,
    });
  } catch (_) {}
}

if (typeof Deno !== "undefined") {
  throw new Error("Deno leaked after bootstrap");
}
if (typeof __bootstrap !== "undefined") {
  throw new Error("__bootstrap leaked after bootstrap");
}
if (typeof WebAssembly !== "undefined") {
  throw new Error("WebAssembly leaked after bootstrap");
}
"#;

pub(crate) fn bootstrap(js: &mut JsRuntime) -> Result<(), WShortError> {
    let api = ModuleSpecifier::parse("wshort:api")
        .map_err(|e| init_failed("parse wshort:api specifier", e))?;

    js.lazy_load_es_module_with_code("wshort:api", API_JS.to_owned())
        .map_err(|e| init_failed("load wshort:api", e))?;

    let _ = api;

    js.execute_script("wshort:hide-globals", HIDE_JS)
        .map_err(|e| init_failed("hide deno_core globals", e))?;

    Ok(())
}
