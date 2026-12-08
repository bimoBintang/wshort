//! Test doubles, compiled only into integration tests.
//!
//! These are not adapters and are never part of the shipped surface. The real
//! Word adapter will be `wshort-word-com` (Windows); until it exists, orchestration
//! is verified against this deterministic in-process implementation.

#![allow(dead_code)]

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use wshort_core::{Clock, PortFuture, WordPort};
use wshort_domain::{
    AffectedRange, Capability, CapabilitySet, DocumentContext, DocumentInfo, DocumentOp, OpOutcome,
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

    pub fn advance(&self, delta_ms: u64) {
        self.now_ms.fetch_add(delta_ms, Ordering::SeqCst);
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
    fail_once: Mutex<Option<WShortError>>,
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
            fail_once: Mutex::new(None),
        }
    }

    pub fn without_capability(mut self, capability: Capability) -> Self {
        let remaining = Capability::ALL
            .into_iter()
            .filter(|candidate| *candidate != capability && self.capabilities.supports(*candidate));
        self.capabilities = CapabilitySet::from_capabilities(remaining);
        self
    }

    pub fn with_context(mut self, context: DocumentContext) -> Self {
        self.context = context;
        self
    }

    pub fn fail_next_apply(&self, error: WShortError) {
        if let Ok(mut slot) = self.fail_once.lock() {
            *slot = Some(error);
        }
    }

    pub fn calls(&self) -> Vec<DocumentOp> {
        match self.calls.lock() {
            Ok(calls) => calls.clone(),
            Err(_) => Vec::new(),
        }
    }

    pub fn call_count(&self) -> usize {
        match self.calls.lock() {
            Ok(calls) => calls.len(),
            Err(_) => 0,
        }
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
        let failure = match self.fail_once.lock() {
            Ok(mut slot) => slot.take(),
            Err(_) => None,
        };
        Box::pin(async move {
            match failure {
                Some(error) => Err(error),
                None => Ok(OpOutcome {
                    affected: Some(AffectedRange { start: 0, end: 0 }),
                    warnings: Vec::new(),
                }),
            }
        })
    }
}
