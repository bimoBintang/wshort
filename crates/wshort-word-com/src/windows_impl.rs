use std::sync::Arc;

use wshort_core::ports::{PortFuture, WordPort};
use wshort_domain::{CapabilitySet, DocumentContext, DocumentOp, OpOutcome, WShortError};

/// COM-backed Word adapter (STA worker thread).
///
/// Skeleton for Fase 1: attach, context read, and apply are wired as explicit
/// unsupported/unavailable until COM calls are implemented.
pub struct WordComAdapter {
    // TODO(Fase 1): STA worker handle + connection state.
    _private: (),
}

impl WordComAdapter {
    /// Create an adapter in disconnected state.
    #[must_use]
    pub fn new() -> Self {
        Self { _private: () }
    }
}

impl Default for WordComAdapter {
    fn default() -> Self {
        Self::new()
    }
}

impl WordPort for WordComAdapter {
    fn capabilities(&self) -> CapabilitySet {
        // TODO(Fase 1): report real capabilities after attach/probe.
        CapabilitySet::none()
    }

    fn context(&self) -> PortFuture<'_, DocumentContext> {
        Box::pin(async {
            Err(WShortError::WordUnavailable {
                detail: "Word COM adapter not attached (Windows Fase 1 skeleton)".to_owned(),
            })
        })
    }

    fn apply(&self, _op: DocumentOp) -> PortFuture<'_, OpOutcome> {
        Box::pin(async {
            Err(WShortError::WordUnavailable {
                detail: "Word COM adapter not attached (Windows Fase 1 skeleton)".to_owned(),
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_no_capabilities_when_disconnected() {
        let adapter = WordComAdapter::new();
        assert!(!adapter
            .capabilities()
            .supports(wshort_domain::Capability::DocumentReadContext));
    }
}
