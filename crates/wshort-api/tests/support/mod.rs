#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Test doubles, compiled only into integration tests.

#![allow(dead_code)]

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use wshort_core::{Clock, PortFuture, WordPort};
use wshort_domain::{
    AffectedRange, CapabilitySet, DocumentContext, DocumentInfo, DocumentOp, OpOutcome,
    SelectionInfo, SelectionKind, WShortError,
};

#[derive(Debug, Default)]
pub struct TestClock {
    now_ms: AtomicU64,
}

impl TestClock {
    pub fn new(now_ms: u64) -> Self {
        Self {
            now_ms: AtomicU64::new(now_ms),
        }
    }
}

impl Clock for TestClock {
    fn now_ms(&self) -> u64 {
        self.now_ms.load(Ordering::SeqCst)
    }
}

pub fn empty_context() -> DocumentContext {
    DocumentContext {
        generation: 1,
        document: DocumentInfo {
            name: "Document1".to_owned(),
            path: None,
            read_only: false,
        },
        selection: SelectionInfo {
            kind: SelectionKind::InsertionPoint,
            text_preview: String::new(),
            paragraph_index: Some(0),
        },
        cursor: None,
    }
}

#[derive(Debug)]
pub struct TestWord {
    capabilities: CapabilitySet,
    context: DocumentContext,
    calls: Mutex<Vec<DocumentOp>>,
    outcome_unknown: AtomicBool,
}

impl Default for TestWord {
    fn default() -> Self {
        Self::new()
    }
}

impl TestWord {
    pub fn new() -> Self {
        Self {
            capabilities: CapabilitySet::all(),
            context: empty_context(),
            calls: Mutex::new(Vec::new()),
            outcome_unknown: AtomicBool::new(false),
        }
    }

    /// First `apply` disconnects mid-call and reports an unknown outcome; later
    /// calls would succeed, so any second call proves a retry happened.
    pub fn with_outcome_unknown() -> Self {
        Self {
            outcome_unknown: AtomicBool::new(true),
            ..Self::new()
        }
    }

    /// Port with no capabilities, i.e. Word is not running/attached.
    pub fn unavailable() -> Self {
        Self {
            capabilities: CapabilitySet::none(),
            context: empty_context(),
            calls: Mutex::new(Vec::new()),
            outcome_unknown: AtomicBool::new(false),
        }
    }

    pub fn call_count(&self) -> usize {
        self.calls.lock().map(|c| c.len()).unwrap_or(0)
    }
}

impl WordPort for TestWord {
    fn capabilities(&self) -> CapabilitySet {
        self.capabilities.clone()
    }

    fn context(&self) -> PortFuture<'_, DocumentContext> {
        let context = self.context.clone();
        Box::pin(async move { Ok(context) })
    }

    fn apply(&self, op: DocumentOp) -> PortFuture<'_, OpOutcome> {
        if let Ok(mut calls) = self.calls.lock() {
            calls.push(op);
        }
        if self.outcome_unknown.swap(false, Ordering::SeqCst) {
            return Box::pin(async {
                Err(WShortError::WordOutcomeUnknown {
                    operation: "document.applyStyle".to_owned(),
                })
            });
        }
        Box::pin(async move {
            Ok(OpOutcome {
                affected: Some(AffectedRange { start: 0, end: 0 }),
                warnings: Vec::new(),
            })
        })
    }
}
