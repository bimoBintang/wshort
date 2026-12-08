//! Configuration: model, schema, validation, migration, persistence, watching.

pub mod migrate;
pub mod model;
pub mod schema;
pub mod store;
pub mod transfer;
pub mod validate;
pub mod watch;

pub use model::{
    ApiConfig, BindingConfig, BindingScope, CaptionDefaults, CaptionPosition, CaptureMode,
    ChordSpec, CitationStyle, Config, ConflictPolicy, DocumentConfig, GeneralConfig, LogLevel,
    LoggingConfig, NumberingDefaults, NumberingScheme, PageNumberStyle, PluginConfig,
    ShortcutConfig, Theme, CURRENT_SCHEMA_VERSION, DEFAULT_CONFIG_TOML,
};
pub use store::{parse_and_validate, ConfigSource, ConfigStore, InspectOutcome, LoadOutcome};
pub use transfer::{diff_config, export_bundle, import_bundle, validate_import, ImportedBundle};
pub use validate::{validate_schema, validate_semantics, Issue, Report};
pub use watch::{ConfigWatcher, WatchEvent, WatchOptions};
