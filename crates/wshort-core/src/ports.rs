//! Ports owned by the application layer.
//!
//! Adapters (COM, mock, Office.js proxy) depend on this crate and implement
//! these traits; the core never depends on a concrete adapter. See
//! `docs/ADR/0020-core-layer-ports.md`.

use std::future::Future;
use std::pin::Pin;

use wshort_domain::{
    CapabilitySet, DocumentContext, DocumentOp, ExportOutcome, ImportOutcome, OpOutcome, Preset,
    Result,
};

/// Boxed future returned by an async port. Same shape as the runtime's
/// `HostFuture`, without pulling Tokio types into the trait signature.
pub type PortFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T>> + Send + 'a>>;

/// The active document host. One implementation per supported host (COM,
/// Office.js proxy, in-memory mock).
pub trait WordPort: Send + Sync {
    /// Features this host actually supports. Checked before any operation.
    fn capabilities(&self) -> CapabilitySet;

    /// Snapshot of the current document and selection.
    fn context(&self) -> PortFuture<'_, DocumentContext>;

    /// Apply one closed document operation.
    fn apply(&self, op: DocumentOp) -> PortFuture<'_, OpOutcome>;
}

/// Injected time source, so idempotency TTLs are testable without sleeping.
pub trait Clock: Send + Sync {
    /// Milliseconds since an arbitrary fixed origin. Only differences matter.
    fn now_ms(&self) -> u64;
}

/// Settings/config/preset persistence. Implemented outside core (filesystem, zip).
pub trait SettingsPort: Send + Sync {
    /// List available presets.
    fn list_presets(&self) -> PortFuture<'_, Vec<Preset>>;

    /// Load one preset by id.
    fn get_preset(&self, id: &str) -> PortFuture<'_, Preset>;

    /// Atomically apply a preset (config patch + bindings).
    fn apply_preset(&self, preset: &Preset) -> PortFuture<'_, ()>;

    /// Delete a preset by id. Returns true when it existed.
    fn delete_preset(&self, id: &str) -> PortFuture<'_, bool>;

    /// Export config as base64 zip blob.
    fn export_config(&self, include_plugins: bool) -> PortFuture<'_, ExportOutcome>;

    /// Import config from base64 zip blob. When `dry_run`, do not persist.
    fn import_config(&self, blob_base64: &str, dry_run: bool) -> PortFuture<'_, ImportOutcome>;

    /// Reset config to embedded defaults.
    fn reset_config(&self) -> PortFuture<'_, ()>;
}
