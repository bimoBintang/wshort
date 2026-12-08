#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Mutex;

use wshort_core::ports::{PortFuture, WordPort};
use wshort_domain::{
    AffectedRange, Capability, CapabilitySet, DocumentContext, DocumentInfo, DocumentOp,
    FieldScope, OpOutcome, SelectionInfo, SelectionKind, WShortError,
};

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

struct FakeWordPort {
    capabilities: CapabilitySet,
    context: Result<DocumentContext, WShortError>,
    calls: Mutex<Vec<DocumentOp>>,
}

impl FakeWordPort {
    fn connected() -> Self {
        Self {
            capabilities: CapabilitySet::from_capabilities([Capability::DocumentReadContext]),
            context: Ok(sample_context()),
            calls: Mutex::new(Vec::new()),
        }
    }

    fn unavailable() -> Self {
        Self {
            capabilities: CapabilitySet::none(),
            context: Err(WShortError::WordUnavailable {
                detail: "no word".to_owned(),
            }),
            calls: Mutex::new(Vec::new()),
        }
    }
}

impl WordPort for FakeWordPort {
    fn capabilities(&self) -> CapabilitySet {
        self.capabilities.clone()
    }

    fn context(&self) -> PortFuture<'_, DocumentContext> {
        let result = match &self.context {
            Ok(v) => Ok(v.clone()),
            Err(e) => Err(match e {
                WShortError::WordUnavailable { detail } => WShortError::WordUnavailable {
                    detail: detail.clone(),
                },
                _ => WShortError::WordUnavailable {
                    detail: "unavailable".to_owned(),
                },
            }),
        };
        Box::pin(async move { result })
    }

    fn apply(&self, _op: DocumentOp) -> PortFuture<'_, OpOutcome> {
        if let Ok(mut calls) = self.calls.lock() {
            calls.push(_op);
        }
        let caps = self.capabilities.clone();
        Box::pin(async move {
            if !caps.supports(Capability::DocumentApplyStyle) {
                return Err(WShortError::CapabilityUnavailable {
                    capability: "document.applyStyle".to_owned(),
                });
            }
            Ok(OpOutcome {
                affected: Some(AffectedRange { start: 0, end: 0 }),
                warnings: vec![],
            })
        })
    }
}

fn contract_reports_unavailable(port: &dyn WordPort) {
    assert!(!port
        .capabilities()
        .supports(Capability::DocumentReadContext));
}

async fn contract_context_unavailable(port: &dyn WordPort) {
    let err = port.context().await.unwrap_err();
    assert!(matches!(err, WShortError::WordUnavailable { .. }));
}

async fn contract_connected_context(port: &dyn WordPort) {
    assert!(port
        .capabilities()
        .supports(Capability::DocumentReadContext));
    let ctx = port.context().await.unwrap();
    assert_eq!(ctx.document.name, "Doc.docx");
}

async fn contract_apply_unsupported_when_capability_missing(port: &dyn WordPort) {
    let err = port
        .apply(DocumentOp::UpdateFields {
            scope: FieldScope::All,
        })
        .await
        .unwrap_err();
    assert!(matches!(err, WShortError::CapabilityUnavailable { .. }));
}

#[test]
fn fake_unavailable_contract() {
    let port = FakeWordPort::unavailable();
    contract_reports_unavailable(&port);
}

#[tokio::test]
async fn fake_unavailable_context_contract() {
    let port = FakeWordPort::unavailable();
    contract_context_unavailable(&port).await;
}

#[tokio::test]
async fn fake_connected_context_contract() {
    let port = FakeWordPort::connected();
    contract_connected_context(&port).await;
}

#[tokio::test]
async fn fake_apply_unsupported_contract() {
    let port = FakeWordPort::connected();
    contract_apply_unsupported_when_capability_missing(&port).await;
}

#[cfg(windows)]
#[tokio::test]
async fn windows_adapter_unavailable_contract() {
    let port = wshort_word_com::WordComAdapter::new();
    // When Word is not attached, adapter must report unavailable (not panic/hang).
    assert!(!port
        .capabilities()
        .supports(Capability::DocumentReadContext));
    let err = port.context().await.unwrap_err();
    assert!(matches!(err, WShortError::WordUnavailable { .. }));
}
