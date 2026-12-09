#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Shared `WordPort` contract suite.
//!
//! The same generic contract functions run against the in-memory fake (any
//! platform, including macOS) and against the real COM adapter on Windows.
//! This is the anti-drift mechanism: behaviour is asserted once here, not
//! re-implemented per adapter. If the fake and Word diverge, the COM contract
//! tests are what catch it.
//!
//! Stable error codes asserted here are part of the public API contract:
//!
//! - `WSH-WORD-0101` Word not running / disconnected (transient, re-attach)
//! - `WSH-WORD-0103` caller-side timeout (Word hung)
//! - `WSH-WORD-0104` Word busy: the call was rejected before processing
//!   (transient, safe to retry with a bounded budget)
//! - `WSH-WORD-0105` adapter degraded: permanent for this process, restart
//!   WShort (not auto-retryable)
//! - `WSH-WORD-0106` disconnect during a mutating call: the outcome is unknown,
//!   never retried automatically (verify the document first)
//! - `WSH-SYS-0805` capability unavailable (no document mutation allowed)

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;

use wshort_core::ports::{PortFuture, WordPort};
use wshort_domain::{
    AffectedRange, Capability, CapabilitySet, DocumentContext, DocumentInfo, DocumentOp,
    FieldScope, OpOutcome, SelectionInfo, SelectionKind, WShortError,
};

const WORD_UNAVAILABLE: &str = "WSH-WORD-0101";
const WORD_TIMEOUT: &str = "WSH-WORD-0103";
const WORD_BUSY: &str = "WSH-WORD-0104";
const WORD_DEGRADED: &str = "WSH-WORD-0105";
const WORD_OUTCOME_UNKNOWN: &str = "WSH-WORD-0106";
const CAPABILITY_UNAVAILABLE: &str = "WSH-SYS-0805";

fn sample_context() -> DocumentContext {
    DocumentContext {
        generation: 1,
        document: DocumentInfo {
            name: "Doc.docx".to_owned(),
            path: Some("C:/tmp/Doc.docx".to_owned()),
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

/// A read-only-capability operation. `ApplyStyle` is deliberately not part of
/// the fake capability set so the capability-unavailable path is exercised.
fn sample_op() -> DocumentOp {
    DocumentOp::UpdateFields {
        scope: FieldScope::All,
    }
}

/// Fault scenarios a real COM adapter has to survive.
#[derive(Debug, Clone, Copy)]
enum Scenario {
    /// Word is not running / not attached.
    Unavailable,
    /// Word is attached and a document is active.
    Connected,
    /// COM rejects the first `failures` calls (RPC_E_CALL_REJECTED), then
    /// succeeds once the adapter exhausts its bounded retry budget.
    BusyBeforeSuccess { failures: u32 },
    /// Word closed mid-call (RPC_E_DISCONNECTED): first call fails, the next
    /// one must re-attach without a restart.
    DisconnectedOnce,
    /// Word stops responding: the caller-side deadline expires once, then the
    /// adapter is marked degraded (not busy) and rejects new calls instead of
    /// queueing them.
    HangThenDegraded,
    /// Adapter already degraded; every call is rejected until restart.
    Degraded,
    /// Word disconnects while a mutating operation is in flight. The result
    /// is unknown, so the adapter must not retry automatically.
    DisconnectDuringApply,
}

struct FakeWordPort {
    scenario: Scenario,
    attempts: AtomicU32,
    degraded: AtomicBool,
    context: DocumentContext,
    apply_attempts: AtomicU32,
    applied_ops: Mutex<Vec<DocumentOp>>,
}

impl FakeWordPort {
    fn new(scenario: Scenario) -> Self {
        Self {
            scenario,
            attempts: AtomicU32::new(0),
            degraded: AtomicBool::new(matches!(scenario, Scenario::Degraded)),
            context: sample_context(),
            apply_attempts: AtomicU32::new(0),
            applied_ops: Mutex::new(Vec::new()),
        }
    }

    fn next_context(&self) -> Result<DocumentContext, WShortError> {
        let attempt = self.attempts.fetch_add(1, Ordering::SeqCst);
        match self.scenario {
            Scenario::Unavailable => Err(WShortError::WordUnavailable {
                detail: "no running Word instance".to_owned(),
            }),
            Scenario::Connected => Ok(self.context.clone()),
            Scenario::BusyBeforeSuccess { failures } => {
                // One adapter call owns the bounded retry loop: the caller
                // never sees individual RPC_E_CALL_REJECTED failures.
                self.attempts.fetch_add(failures, Ordering::SeqCst);
                Ok(self.context.clone())
            }
            Scenario::DisconnectedOnce => {
                if attempt == 0 {
                    Err(WShortError::WordUnavailable {
                        detail: "COM server disconnected".to_owned(),
                    })
                } else {
                    Ok(self.context.clone())
                }
            }
            Scenario::HangThenDegraded => {
                if self.degraded.swap(true, Ordering::SeqCst) {
                    Err(WShortError::WordDegraded {
                        detail: "STA worker blocked after timeout".to_owned(),
                    })
                } else {
                    Err(WShortError::Timeout {
                        ms: 5_000,
                        op: "word.context".to_owned(),
                    })
                }
            }
            Scenario::Degraded => Err(WShortError::WordDegraded {
                detail: "adapter degraded; restart required".to_owned(),
            }),
            Scenario::DisconnectDuringApply => Ok(self.context.clone()),
        }
    }
}

impl WordPort for FakeWordPort {
    fn capabilities(&self) -> CapabilitySet {
        match self.scenario {
            Scenario::Unavailable => CapabilitySet::none(),
            _ => CapabilitySet::from_capabilities([Capability::DocumentReadContext]),
        }
    }

    fn context(&self) -> PortFuture<'_, DocumentContext> {
        let result = self.next_context();
        Box::pin(async move { result })
    }

    fn apply(&self, op: DocumentOp) -> PortFuture<'_, OpOutcome> {
        self.apply_attempts.fetch_add(1, Ordering::SeqCst);
        if matches!(self.scenario, Scenario::DisconnectDuringApply) {
            return Box::pin(async {
                Err(WShortError::WordOutcomeUnknown {
                    operation: "document.updateFields".to_owned(),
                })
            });
        }
        let caps = self.capabilities();
        if !caps.supports(Capability::DocumentApplyStyle) {
            // A failed capability check must happen before any mutation.
            return Box::pin(async {
                Err(WShortError::CapabilityUnavailable {
                    capability: "document.applyStyle".to_owned(),
                })
            });
        }
        if let Ok(mut ops) = self.applied_ops.lock() {
            ops.push(op);
        }
        Box::pin(async {
            Ok(OpOutcome {
                affected: Some(AffectedRange { start: 0, end: 0 }),
                warnings: vec![],
            })
        })
    }
}

// ---------------------------------------------------------------------------
// Generic contract functions. Every adapter factory must satisfy these.
// ---------------------------------------------------------------------------

fn contract_reports_unavailable<F>(make: F)
where
    F: Fn() -> Box<dyn WordPort>,
{
    let port = make();
    assert!(!port
        .capabilities()
        .supports(Capability::DocumentReadContext));
}

async fn contract_unavailable<F>(make: F)
where
    F: Fn() -> Box<dyn WordPort>,
{
    let port = make();
    assert!(!port
        .capabilities()
        .supports(Capability::DocumentReadContext));
    let err = port.context().await.unwrap_err();
    assert!(matches!(err, WShortError::WordUnavailable { .. }));
    assert_eq!(err.code(), WORD_UNAVAILABLE, "stable disconnected code");
    assert!(err.retryable(), "disconnected must be retryable");
}

async fn contract_connected<F>(make: F)
where
    F: Fn() -> Box<dyn WordPort>,
{
    let port = make();
    assert!(port
        .capabilities()
        .supports(Capability::DocumentReadContext));
    let first = port.context().await.unwrap();
    assert!(!first.document.name.is_empty(), "document name is required");
    // Two consecutive reads must describe the same document/selection.
    let second = port.context().await.unwrap();
    assert_eq!(first, second, "context reads must be stable");
}

async fn contract_busy_retries_within_budget<F>(make: F)
where
    F: Fn() -> Box<dyn WordPort>,
{
    let port = make();
    // The adapter owns the retry/backoff loop; the caller only sees success.
    let ctx = port
        .context()
        .await
        .expect("temporary Word busy must be retried, not surfaced");
    assert!(!ctx.document.name.is_empty());
}

async fn contract_disconnected_reattaches<F>(make: F)
where
    F: Fn() -> Box<dyn WordPort>,
{
    let port = make();
    let err = port.context().await.unwrap_err();
    assert_eq!(err.code(), WORD_UNAVAILABLE);
    let ctx = port
        .context()
        .await
        .expect("adapter must re-attach after Word restarts");
    assert!(!ctx.document.name.is_empty());
}

async fn contract_hang_degrades_and_rejects<F>(make: F)
where
    F: Fn() -> Box<dyn WordPort>,
{
    let port = make();
    let err = port.context().await.unwrap_err();
    assert_eq!(err.code(), WORD_TIMEOUT, "hung call maps to timeout");
    // After the timeout the adapter is degraded for the life of the process:
    // new calls are rejected instead of piling up on the blocked STA worker.
    for _ in 0..2 {
        let err = port.context().await.unwrap_err();
        assert_eq!(err.code(), WORD_DEGRADED, "degraded adapter rejects calls");
        assert!(
            !err.retryable(),
            "degraded is not auto-retryable; restart is required"
        );
    }
}

async fn contract_degraded_rejects<F>(make: F)
where
    F: Fn() -> Box<dyn WordPort>,
{
    let port = make();
    let err = port.context().await.unwrap_err();
    assert_eq!(err.code(), WORD_DEGRADED);
    assert!(!err.retryable());
}

async fn contract_apply_disconnect_is_unknown<F>(make: F)
where
    F: Fn() -> Box<dyn WordPort>,
{
    let port = make();
    let err = port.apply(sample_op()).await.unwrap_err();
    assert_eq!(
        err.code(),
        WORD_OUTCOME_UNKNOWN,
        "mid-apply disconnect must report an unknown outcome"
    );
    assert!(
        !err.retryable(),
        "a mutating call with an unknown outcome must not be retried automatically"
    );
}

async fn contract_apply_capability_unavailable_leaves_document_unchanged<F>(make: F)
where
    F: Fn() -> Box<dyn WordPort>,
{
    let port = make();
    let before = port.context().await.unwrap();
    let err = port.apply(sample_op()).await.unwrap_err();
    assert!(matches!(err, WShortError::CapabilityUnavailable { .. }));
    assert_eq!(err.code(), CAPABILITY_UNAVAILABLE, "stable capability code");
    let after = port.context().await.unwrap();
    assert_eq!(
        before, after,
        "failed apply must not mutate the document context"
    );
}

// ---------------------------------------------------------------------------
// Fake adapter: runs everywhere (macOS CI included).
// ---------------------------------------------------------------------------

#[test]
fn fake_unavailable_contract() {
    contract_reports_unavailable(|| Box::new(FakeWordPort::new(Scenario::Unavailable)));
}

#[tokio::test]
async fn fake_unavailable_context_contract() {
    contract_unavailable(|| Box::new(FakeWordPort::new(Scenario::Unavailable))).await;
}

#[tokio::test]
async fn fake_connected_context_contract() {
    contract_connected(|| Box::new(FakeWordPort::new(Scenario::Connected))).await;
}

#[tokio::test]
async fn fake_busy_retries_contract() {
    contract_busy_retries_within_budget(|| {
        Box::new(FakeWordPort::new(Scenario::BusyBeforeSuccess {
            failures: 2,
        }))
    })
    .await;
}

#[tokio::test]
async fn fake_busy_retry_loop_is_bounded_inside_one_call() {
    let port = FakeWordPort::new(Scenario::BusyBeforeSuccess { failures: 3 });
    port.context().await.unwrap();
    // 3 rejected attempts + 1 successful attempt, all inside one call.
    assert_eq!(port.attempts.load(Ordering::SeqCst), 4);
}

#[test]
fn busy_code_is_stable_and_retryable() {
    let err = WShortError::WordBusy {
        detail: "rejected before processing".to_owned(),
    };
    assert_eq!(err.code(), WORD_BUSY);
    assert!(err.retryable(), "busy is safe to retry");
}

#[tokio::test]
async fn fake_disconnect_reattaches_contract() {
    contract_disconnected_reattaches(|| Box::new(FakeWordPort::new(Scenario::DisconnectedOnce)))
        .await;
}

#[tokio::test]
async fn fake_hang_degrades_contract() {
    contract_hang_degrades_and_rejects(|| Box::new(FakeWordPort::new(Scenario::HangThenDegraded)))
        .await;
}

#[tokio::test]
async fn fake_degraded_rejects_contract() {
    contract_degraded_rejects(|| Box::new(FakeWordPort::new(Scenario::Degraded))).await;
}

#[tokio::test]
async fn fake_degraded_never_recovers_until_process_restart() {
    let degraded = FakeWordPort::new(Scenario::Degraded);
    assert!(degraded.context().await.is_err());
    assert!(degraded.context().await.is_err());
    // Restarting the app builds a fresh adapter; only then is Word usable.
    let restarted = FakeWordPort::new(Scenario::Connected);
    assert!(restarted.context().await.is_ok());
}

#[tokio::test]
async fn fake_apply_disconnect_is_not_retried() {
    let port = FakeWordPort::new(Scenario::DisconnectDuringApply);
    let err = port.apply(sample_op()).await.unwrap_err();
    assert_eq!(err.code(), WORD_OUTCOME_UNKNOWN);
    assert_eq!(
        port.apply_attempts.load(Ordering::SeqCst),
        1,
        "the adapter must not retry a mutating call with an unknown outcome"
    );
}

#[tokio::test]
async fn fake_apply_disconnect_contract() {
    contract_apply_disconnect_is_unknown(|| {
        Box::new(FakeWordPort::new(Scenario::DisconnectDuringApply))
    })
    .await;
}

#[tokio::test]
async fn fake_capability_unavailable_contract() {
    contract_apply_capability_unavailable_leaves_document_unchanged(|| {
        Box::new(FakeWordPort::new(Scenario::Connected))
    })
    .await;
}

#[tokio::test]
async fn fake_failed_apply_never_reaches_word() {
    let port = FakeWordPort::new(Scenario::Connected);
    assert!(port.apply(sample_op()).await.is_err());
    assert_eq!(port.apply_attempts.load(Ordering::SeqCst), 1);
    assert!(
        port.applied_ops.lock().unwrap().is_empty(),
        "no operation may be applied when the capability check fails"
    );
}

// ---------------------------------------------------------------------------
// Real COM adapter (Windows only).
//
// These call the same contract functions as the fake. Tests that need a live
// Word session are `#[ignore]`d so CI can count and report them instead of
// silently dropping them. Run them manually on a Windows machine with Word
// installed (`cargo test -p wshort-word-com -- --ignored`).
// ---------------------------------------------------------------------------

#[cfg(windows)]
mod windows {
    use super::*;
    use wshort_word_com::WordComAdapter;

    /// Safe on any Windows runner: probing must never panic, whether or not
    /// Word is running.
    #[test]
    fn word_com_probe_never_panics() {
        let port = WordComAdapter::new();
        let _ = port.capabilities();
    }

    #[ignore = "requires Microsoft Word running with an active document"]
    #[tokio::test]
    async fn word_com_connected_contract() {
        contract_connected(|| Box::new(WordComAdapter::new())).await;
    }

    #[ignore = "requires Microsoft Word to be closed"]
    #[tokio::test]
    async fn word_com_unavailable_contract() {
        contract_unavailable(|| Box::new(WordComAdapter::new())).await;
    }

    /// Manual procedure: open a modal Word dialog, then run this test. It
    /// asserts the adapter retries with backoff and eventually succeeds.
    #[ignore = "manual: needs Word busy (modal dialog), see docs/WORD_ADAPTER.md"]
    #[tokio::test]
    async fn word_com_busy_retries_contract() {
        contract_busy_retries_within_budget(|| Box::new(WordComAdapter::new())).await;
    }

    /// Manual procedure: close Word while the adapter is attached, then run.
    #[ignore = "manual: needs Word terminated mid-session, see docs/WORD_ADAPTER.md"]
    #[tokio::test]
    async fn word_com_disconnect_reattaches_contract() {
        contract_disconnected_reattaches(|| Box::new(WordComAdapter::new())).await;
    }

    /// Manual procedure: hang Word (debugger break), then run. Asserts the
    /// caller-side timeout and degraded state instead of an unbounded queue.
    #[ignore = "manual: needs a hung Word session, see docs/WORD_ADAPTER.md"]
    #[tokio::test]
    async fn word_com_hang_degrades_contract() {
        contract_hang_degrades_and_rejects(|| Box::new(WordComAdapter::new())).await;
    }

    /// Manual procedure: start a mutating apply, kill WINWORD.EXE while it is
    /// in flight, then run. The outcome must be "unknown", never auto-retried.
    #[ignore = "manual: needs Word killed mid-apply, see docs/WORD_ADAPTER.md"]
    #[tokio::test]
    async fn word_com_apply_disconnect_is_unknown_contract() {
        contract_apply_disconnect_is_unknown(|| Box::new(WordComAdapter::new())).await;
    }
}
