//! Mapping from `deno_core` errors to stable WShort errors.

use std::fmt::Display;

use wshort_domain::WShortError;

use crate::context::PluginId;
use crate::plugin::TerminationReason;

pub(crate) fn init_failed(context: &str, err: impl Display) -> WShortError {
    WShortError::RuntimeInitFailed {
        message: format!("{context}: {err}"),
    }
}

pub(crate) fn script_failed(err: impl Display) -> WShortError {
    WShortError::ScriptError {
        message: err.to_string(),
    }
}

pub(crate) fn terminated(plugin: &PluginId, reason: TerminationReason) -> WShortError {
    WShortError::RuntimeTerminated {
        plugin: plugin.to_string(),
        reason: reason.as_str().to_owned(),
    }
}

#[cfg(test)]
pub(crate) fn resolve_denied(specifier: impl Display, reason: impl Display) -> WShortError {
    WShortError::ModuleResolveDenied {
        specifier: specifier.to_string(),
        reason: reason.to_string(),
    }
}
