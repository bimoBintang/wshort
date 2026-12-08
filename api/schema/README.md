# Schemas

Single source of truth for cross-boundary contracts:

- `config.schema.json` — user config (TOML is converted to JSON for validation)
- `plugin-manifest.schema.json`
- `document-ops.schema.json`
- `capabilities.json` — op × host matrix

Codegen target: Rust types (serde) and TypeScript types must both be derived from these.
