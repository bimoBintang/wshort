//! Typed, classified errors with stable codes (see docs/SYSTEM_DESIGN.md §4.1).
//!
//! Codes are part of the public contract: never renumber an existing variant.

use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

pub type Result<T> = std::result::Result<T, WShortError>;

/// How the caller should react. This is the only field UI logic should branch on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorClass {
    /// May succeed if retried after a short delay.
    Transient,
    /// Retry after the runtime's asynchronous cleanup has had time to finish.
    RetryableLater,
    /// Cannot be retried as-is; user must change something (open Word, select text).
    Recoverable,
    /// Configuration or permission problem.
    Configuration,
    /// Component must be restarted.
    Fatal,
    /// Our bug. Collect a trace id and a log.
    Bug,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorInfo {
    pub code: String,
    pub class: ErrorClass,
    pub retryable: bool,
    pub message: String,
    pub trace_id: String,
}

#[derive(Debug, thiserror::Error)]
pub enum WShortError {
    #[error("Microsoft Word is not available: {detail}")]
    WordUnavailable { detail: String },

    #[error("Microsoft Word is busy: {detail}")]
    WordBusy { detail: String },

    #[error("Word adapter is degraded; restart WShort to recover: {detail}")]
    WordDegraded { detail: String },

    #[error(
        "Word disconnected during {operation}; document state is unknown, verify before retrying"
    )]
    WordOutcomeUnknown { operation: String },

    #[error("COM call failed ({hresult:#010x}) during {context}")]
    ComFailure { hresult: i32, context: String },

    #[error("no active document")]
    NoActiveDocument,

    #[error("document is read-only: {reason}")]
    DocumentReadOnly { reason: String },

    #[error("invalid selection: {kind}")]
    InvalidSelection { kind: String },

    #[error("shortcut {chord} conflicts with: {with}")]
    ShortcutConflict { chord: String, with: String },

    #[error("plugin {id} failed: {reason}")]
    PluginFailure { id: String, reason: String },

    #[error("plugin {plugin} is already loaded")]
    PluginAlreadyLoaded { plugin: String },

    #[error("plugin manifest for {plugin} is invalid: {detail}")]
    PluginManifestInvalid { plugin: String, detail: String },

    #[error("plugin dependency cycle: {cycle}")]
    PluginDependencyCycle { cycle: String },

    #[error("plugin {plugin} requires missing dependency {dependency}")]
    PluginDependencyMissing { plugin: String, dependency: String },

    #[error("duplicate plugin id {id}")]
    PluginDuplicateId { id: String },

    #[error("illegal plugin {plugin} transition: {from} -> {to}")]
    PluginIllegalTransition {
        plugin: String,
        from: String,
        to: String,
    },

    #[error("plugin {plugin} requires {field} {required}, host is {host}")]
    PluginVersionIncompatible {
        plugin: String,
        field: String,
        required: String,
        host: String,
    },

    #[error("plugin discovery rejected at {path}: {reason}")]
    PluginDiscoveryRejected { path: String, reason: String },

    #[error("script error: {message}")]
    ScriptError { message: String },

    #[error("runtime for plugin {plugin} terminated: {reason}")]
    RuntimeTerminated { plugin: String, reason: String },

    #[error("module resolution denied for {specifier}: {reason}")]
    ModuleResolveDenied { specifier: String, reason: String },

    #[error("runtime initialization failed: {message}")]
    RuntimeInitFailed { message: String },

    #[error("runtime for plugin {plugin} is busy")]
    RuntimeBusy { plugin: String },

    #[error(
        "plugin {plugin} dikarantina; mungkin pulih otomatis, restart aplikasi jika berlanjut"
    )]
    PluginQuarantined { plugin: String },

    #[error("runtime tidak sehat; mungkin pulih otomatis, restart aplikasi jika berlanjut")]
    RuntimeUnhealthy,

    #[error("plugin {plugin} has host operations still running")]
    OutstandingHostOps { plugin: String },

    #[error("unknown host method: {method}")]
    UnknownHostMethod { method: String },

    #[error("runtime is shutting down")]
    RuntimeShuttingDown,

    #[error("plugin {plugin} requires API version {required}, found {found}")]
    ApiVersionMismatch {
        plugin: String,
        found: u32,
        required: String,
    },

    #[error("method {method} requires an idempotency key")]
    IdempotencyKeyRequired { method: String },

    #[error("idempotency key conflict for method {method}")]
    IdempotencyKeyConflict { method: String },

    #[error("invalid idempotency key for method {method}: {reason}")]
    IdempotencyKeyInvalid { method: String, reason: String },

    #[error("idempotency table full for plugin {plugin}")]
    IdempotencyTableFull { plugin: String },

    #[error("result for method {method} is unknown; check document state before retrying")]
    IdempotencyUnknown { method: String },

    #[error("stored idempotency result for method {method} is too large to replay")]
    IdempotencyResultTooLarge { method: String },

    #[error("permission denied for {perm} (plugin {plugin})")]
    PermissionDenied { perm: String, plugin: String },

    #[error("plugin state quota exceeded for {plugin}: {detail}")]
    PluginStateQuotaExceeded { plugin: String, detail: String },

    #[error("could not modify document during {op}: {detail}")]
    DocModificationFailed { op: String, detail: String },

    #[error("operation {op} timed out after {ms} ms")]
    Timeout { ms: u64, op: String },

    #[error("verification failed: expected {expected}, got {actual}")]
    VerificationFailed { expected: String, actual: String },

    #[error("invalid configuration at {path}: {message}")]
    ConfigInvalid { path: String, message: String },

    #[error("config migration {from} -> {to} failed: {reason}")]
    MigrationFailed { from: u32, to: u32, reason: String },

    #[error("unsupported on this platform: {feature}")]
    UnsupportedPlatform { feature: String },

    #[error("invalid params for {method}: {detail}")]
    InvalidParams { method: String, detail: String },

    #[error("unknown method: {method}")]
    MethodNotFound { method: String },

    #[error("capability unavailable on this host: {capability}")]
    CapabilityUnavailable { capability: String },

    #[error("i/o error at {path}: {message}")]
    Io { path: String, message: String },

    #[error("internal error: {message}")]
    Internal { message: String },
}

impl WShortError {
    /// Stable machine-readable code. Changing one is a breaking API change.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::WordUnavailable { .. } => "WSH-WORD-0101",
            Self::ComFailure { .. } => "WSH-WORD-0102",
            Self::WordBusy { .. } => "WSH-WORD-0104",
            Self::WordDegraded { .. } => "WSH-WORD-0105",
            Self::WordOutcomeUnknown { .. } => "WSH-WORD-0106",
            Self::Timeout { .. } => "WSH-WORD-0103",
            Self::NoActiveDocument => "WSH-DOC-0201",
            Self::DocumentReadOnly { .. } => "WSH-DOC-0202",
            Self::InvalidSelection { .. } => "WSH-DOC-0203",
            Self::DocModificationFailed { .. } => "WSH-DOC-0410",
            Self::VerificationFailed { .. } => "WSH-DOC-0421",
            Self::ShortcutConflict { .. } => "WSH-SHORT-0301",
            Self::PluginManifestInvalid { .. } => "WSH-PLUG-0401",
            Self::PluginDependencyCycle { .. } => "WSH-PLUG-0402",
            Self::PluginDependencyMissing { .. } => "WSH-PLUG-0403",
            Self::PluginFailure { .. } => "WSH-PLUG-0404",
            Self::PluginAlreadyLoaded { .. } => "WSH-PLUG-0405",
            Self::PluginDuplicateId { .. } => "WSH-PLUG-0406",
            Self::PluginIllegalTransition { .. } => "WSH-PLUG-0407",
            Self::PluginVersionIncompatible { .. } => "WSH-PLUG-0408",
            Self::PluginDiscoveryRejected { .. } => "WSH-PLUG-0409",
            Self::ScriptError { .. } => "WSH-RT-0501",
            Self::RuntimeTerminated { .. } => "WSH-RT-0502",
            Self::ModuleResolveDenied { .. } => "WSH-RT-0503",
            Self::RuntimeInitFailed { .. } => "WSH-RT-0504",
            Self::RuntimeBusy { .. } => "WSH-RT-0505",
            Self::PluginQuarantined { .. } => "WSH-RT-0506",
            Self::OutstandingHostOps { .. } => "WSH-RT-0507",
            Self::RuntimeUnhealthy => "WSH-RT-0508",
            Self::UnknownHostMethod { .. } => "WSH-RT-0509",
            Self::RuntimeShuttingDown => "WSH-RT-0510",
            Self::ApiVersionMismatch { .. } => "WSH-RT-0520",
            Self::IdempotencyKeyRequired { .. } => "WSH-RT-0521",
            Self::IdempotencyKeyConflict { .. } => "WSH-RT-0522",
            Self::IdempotencyKeyInvalid { .. } => "WSH-RT-0523",
            Self::IdempotencyTableFull { .. } => "WSH-RT-0524",
            Self::IdempotencyUnknown { .. } => "WSH-RT-0525",
            Self::IdempotencyResultTooLarge { .. } => "WSH-RT-0526",
            Self::PermissionDenied { .. } => "WSH-SEC-0703",
            Self::PluginStateQuotaExceeded { .. } => "WSH-SEC-0704",
            Self::ConfigInvalid { .. } => "WSH-CFG-0601",
            Self::MigrationFailed { .. } => "WSH-CFG-0602",
            Self::UnsupportedPlatform { .. } => "WSH-SYS-0802",
            Self::InvalidParams { .. } => "WSH-SYS-0803",
            Self::MethodNotFound { .. } => "WSH-SYS-0804",
            Self::CapabilityUnavailable { .. } => "WSH-SYS-0805",
            Self::Io { .. } => "WSH-SYS-0801",
            Self::Internal { .. } => "WSH-SYS-0899",
        }
    }

    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Self::WordUnavailable { .. }
            | Self::WordBusy { .. }
            | Self::ComFailure { .. }
            | Self::Timeout { .. } => ErrorClass::Transient,
            Self::WordDegraded { .. } => ErrorClass::Fatal,
            Self::NoActiveDocument
            | Self::DocumentReadOnly { .. }
            | Self::InvalidSelection { .. }
            | Self::DocModificationFailed { .. }
            | Self::WordOutcomeUnknown { .. }
            | Self::PluginFailure { .. }
            | Self::ScriptError { .. }
            | Self::Io { .. } => ErrorClass::Recoverable,
            Self::PluginAlreadyLoaded { .. }
            | Self::UnknownHostMethod { .. }
            | Self::PluginStateQuotaExceeded { .. } => ErrorClass::Recoverable,
            Self::PluginManifestInvalid { .. }
            | Self::PluginDependencyCycle { .. }
            | Self::PluginDependencyMissing { .. }
            | Self::PluginDuplicateId { .. }
            | Self::PluginIllegalTransition { .. }
            | Self::PluginVersionIncompatible { .. }
            | Self::PluginDiscoveryRejected { .. }
            | Self::ShortcutConflict { .. }
            | Self::PermissionDenied { .. }
            | Self::ConfigInvalid { .. }
            | Self::MigrationFailed { .. }
            | Self::UnsupportedPlatform { .. }
            | Self::InvalidParams { .. }
            | Self::MethodNotFound { .. }
            | Self::CapabilityUnavailable { .. }
            | Self::ModuleResolveDenied { .. }
            | Self::ApiVersionMismatch { .. }
            | Self::IdempotencyKeyRequired { .. }
            | Self::IdempotencyKeyConflict { .. }
            | Self::IdempotencyKeyInvalid { .. }
            | Self::IdempotencyResultTooLarge { .. } => ErrorClass::Configuration,
            Self::VerificationFailed { .. } | Self::Internal { .. } => ErrorClass::Bug,
            Self::RuntimeTerminated { .. }
            | Self::RuntimeInitFailed { .. }
            | Self::RuntimeShuttingDown => ErrorClass::Fatal,
            Self::RuntimeBusy { .. }
            | Self::IdempotencyTableFull { .. }
            | Self::IdempotencyUnknown { .. } => ErrorClass::Transient,
            Self::PluginQuarantined { .. } | Self::RuntimeUnhealthy => ErrorClass::RetryableLater,
            Self::OutstandingHostOps { .. } => ErrorClass::Transient,
        }
    }

    #[must_use]
    pub fn retryable(&self) -> bool {
        matches!(
            self.class(),
            ErrorClass::Transient | ErrorClass::RetryableLater
        )
    }

    /// Whether this error counts toward plugin strike/quarantine policy (WS-1107).
    ///
    /// Domain/config/user errors do not count; plugin runtime faults do.
    #[must_use]
    pub fn counts_toward_plugin_strike(&self) -> bool {
        matches!(
            self,
            Self::ScriptError { .. }
                | Self::Timeout { .. }
                | Self::RuntimeTerminated { .. }
                | Self::RuntimeInitFailed { .. }
        )
    }

    #[must_use]
    pub fn info(&self) -> ErrorInfo {
        self.info_with_trace(new_trace_id())
    }

    #[must_use]
    pub fn info_with_trace(&self, trace_id: String) -> ErrorInfo {
        ErrorInfo {
            code: self.code().to_string(),
            class: self.class(),
            retryable: self.retryable(),
            message: self.to_string(),
            trace_id,
        }
    }
}

/// Short correlation id: not a UUID, just enough to join a UI report to a log line.
#[must_use]
pub fn new_trace_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);

    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    let hi = (nanos >> 32) as u32 ^ n as u32;
    let lo = nanos as u32 ^ std::process::id();
    format!("{hi:08x}{lo:08x}")
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn every_variant_has_a_stable_code() {
        let samples = [
            WShortError::WordUnavailable { detail: "x".into() },
            WShortError::WordBusy { detail: "x".into() },
            WShortError::ComFailure {
                hresult: -1,
                context: "x".into(),
            },
            WShortError::NoActiveDocument,
            WShortError::DocumentReadOnly { reason: "x".into() },
            WShortError::InvalidSelection { kind: "x".into() },
            WShortError::ShortcutConflict {
                chord: "Ctrl+A".into(),
                with: "x".into(),
            },
            WShortError::PluginFailure {
                id: "p".into(),
                reason: "x".into(),
            },
            WShortError::PluginAlreadyLoaded { plugin: "p".into() },
            WShortError::PluginManifestInvalid {
                plugin: "p".into(),
                detail: "d".into(),
            },
            WShortError::PluginDependencyCycle {
                cycle: "a -> a".into(),
            },
            WShortError::PluginDependencyMissing {
                plugin: "p".into(),
                dependency: "d".into(),
            },
            WShortError::PluginDuplicateId { id: "p".into() },
            WShortError::PluginIllegalTransition {
                plugin: "p".into(),
                from: "discovered".into(),
                to: "active".into(),
            },
            WShortError::PluginVersionIncompatible {
                plugin: "p".into(),
                field: "apiVersion".into(),
                required: "^2".into(),
                host: "1.0.0".into(),
            },
            WShortError::PluginDiscoveryRejected {
                path: "p".into(),
                reason: "symlink".into(),
            },
            WShortError::ScriptError {
                message: "x".into(),
            },
            WShortError::RuntimeTerminated {
                plugin: "p".into(),
                reason: "x".into(),
            },
            WShortError::ModuleResolveDenied {
                specifier: "s".into(),
                reason: "x".into(),
            },
            WShortError::RuntimeInitFailed {
                message: "x".into(),
            },
            WShortError::RuntimeBusy { plugin: "p".into() },
            WShortError::PluginQuarantined { plugin: "p".into() },
            WShortError::OutstandingHostOps { plugin: "p".into() },
            WShortError::RuntimeUnhealthy,
            WShortError::UnknownHostMethod { method: "x".into() },
            WShortError::RuntimeShuttingDown,
            WShortError::PermissionDenied {
                perm: "p".into(),
                plugin: "x".into(),
            },
            WShortError::PluginStateQuotaExceeded {
                plugin: "p".into(),
                detail: "quota".into(),
            },
            WShortError::DocModificationFailed {
                op: "o".into(),
                detail: "x".into(),
            },
            WShortError::Timeout {
                ms: 1,
                op: "o".into(),
            },
            WShortError::VerificationFailed {
                expected: "a".into(),
                actual: "b".into(),
            },
            WShortError::ConfigInvalid {
                path: "p".into(),
                message: "m".into(),
            },
            WShortError::MigrationFailed {
                from: 1,
                to: 2,
                reason: "r".into(),
            },
            WShortError::UnsupportedPlatform {
                feature: "f".into(),
            },
            WShortError::InvalidParams {
                method: "m".into(),
                detail: "d".into(),
            },
            WShortError::MethodNotFound { method: "m".into() },
            WShortError::CapabilityUnavailable {
                capability: "c".into(),
            },
            WShortError::Io {
                path: "p".into(),
                message: "m".into(),
            },
            WShortError::Internal {
                message: "m".into(),
            },
        ];

        for err in &samples {
            let code = err.code();
            let parts: Vec<&str> = code.split('-').collect();
            assert_eq!(parts.len(), 3, "code must be WSH-DOMAIN-NNNN: {code}");
            assert_eq!(parts[0], "WSH", "bad prefix: {code}");
            assert!(
                !parts[1].is_empty() && parts[1].chars().all(|c| c.is_ascii_uppercase()),
                "bad domain: {code}"
            );
            assert_eq!(parts[2].len(), 4, "bad number: {code}");
            assert!(
                parts[2].chars().all(|c| c.is_ascii_digit()),
                "bad number: {code}"
            );
            assert!(!err.to_string().is_empty());
        }
    }

    #[test]
    fn codes_are_unique_per_variant() {
        let mut seen = std::collections::HashSet::new();
        for e in [
            WShortError::PluginAlreadyLoaded {
                plugin: String::new(),
            },
            WShortError::PluginManifestInvalid {
                plugin: String::new(),
                detail: String::new(),
            },
            WShortError::PluginDependencyCycle {
                cycle: String::new(),
            },
            WShortError::PluginDependencyMissing {
                plugin: String::new(),
                dependency: String::new(),
            },
            WShortError::PluginDuplicateId { id: String::new() },
            WShortError::PluginIllegalTransition {
                plugin: String::new(),
                from: String::new(),
                to: String::new(),
            },
            WShortError::PluginVersionIncompatible {
                plugin: String::new(),
                field: String::new(),
                required: String::new(),
                host: String::new(),
            },
            WShortError::PluginDiscoveryRejected {
                path: String::new(),
                reason: String::new(),
            },
            WShortError::PluginQuarantined {
                plugin: String::new(),
            },
            WShortError::OutstandingHostOps {
                plugin: String::new(),
            },
            WShortError::RuntimeUnhealthy,
            WShortError::UnknownHostMethod {
                method: String::new(),
            },
            WShortError::RuntimeShuttingDown,
            WShortError::PluginStateQuotaExceeded {
                plugin: String::new(),
                detail: String::new(),
            },
            WShortError::NoActiveDocument,
            WShortError::DocumentReadOnly {
                reason: String::new(),
            },
            WShortError::InvalidSelection {
                kind: String::new(),
            },
            WShortError::VerificationFailed {
                expected: String::new(),
                actual: String::new(),
            },
            WShortError::Internal {
                message: String::new(),
            },
        ] {
            assert!(seen.insert(e.code()), "duplicate code {}", e.code());
        }
    }

    #[test]
    fn retryable_errors_include_delayed_recovery() {
        assert!(WShortError::Timeout {
            ms: 5,
            op: "x".into()
        }
        .retryable());
        assert!(WShortError::RuntimeBusy { plugin: "p".into() }.retryable());
        assert!(WShortError::PluginQuarantined { plugin: "p".into() }.retryable());
        assert_eq!(
            WShortError::PluginQuarantined { plugin: "p".into() }.class(),
            ErrorClass::RetryableLater
        );
        assert!(WShortError::RuntimeUnhealthy.retryable());
        assert_eq!(
            WShortError::OutstandingHostOps { plugin: "p".into() }.code(),
            "WSH-RT-0507"
        );
        assert!(!WShortError::RuntimeTerminated {
            plugin: "p".into(),
            reason: "x".into()
        }
        .retryable());
        assert!(!WShortError::NoActiveDocument.retryable());
        assert!(!WShortError::ConfigInvalid {
            path: "p".into(),
            message: "m".into()
        }
        .retryable());
    }

    #[test]
    fn trace_ids_differ_between_calls() {
        let a = new_trace_id();
        let b = new_trace_id();
        assert_ne!(a, b);
        assert_eq!(a.len(), 16);
    }

    #[test]
    fn error_info_serializes_camel_case() {
        let info = WShortError::NoActiveDocument.info();
        let json = serde_json::to_value(&info).unwrap();
        assert!(json.get("traceId").is_some());
        assert!(json.get("trace_id").is_none());
        assert_eq!(json["code"], "WSH-DOC-0201");
    }
}
