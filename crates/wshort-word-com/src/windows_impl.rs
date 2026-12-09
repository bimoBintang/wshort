use std::sync::mpsc;
use std::thread;

use wshort_core::ports::{PortFuture, WordPort};
use wshort_domain::{CapabilitySet, DocumentContext, DocumentOp, OpOutcome, WShortError};

/// COM-backed Word adapter (STA worker thread).
///
/// All COM calls run on a dedicated STA thread to satisfy Word/COM threading rules.
pub struct WordComAdapter {
    tx: mpsc::Sender<WordRequest>,
}

enum WordRequest {
    Capabilities(mpsc::Sender<CapabilitySet>),
    Context(mpsc::Sender<Result<DocumentContext, WShortError>>),
    Apply(DocumentOp, mpsc::Sender<Result<OpOutcome, WShortError>>),
}

impl WordComAdapter {
    /// Create an adapter and spawn the STA worker.
    ///
    /// The worker lazily attaches to a running Word instance on first request.
    #[must_use]
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel::<WordRequest>();
        // If the worker cannot start, the receiver is dropped and every
        // request fails with `WordUnavailable` instead of panicking.
        if thread::Builder::new()
            .name("wshort-word-com".to_owned())
            .spawn(move || sta_worker(rx))
            .is_err()
        {
            tracing::error!("failed to spawn Word COM worker; adapter unavailable");
        }
        Self { tx }
    }
}

impl Default for WordComAdapter {
    fn default() -> Self {
        Self::new()
    }
}

impl WordPort for WordComAdapter {
    fn capabilities(&self) -> CapabilitySet {
        let (tx, rx) = mpsc::channel();
        if self.tx.send(WordRequest::Capabilities(tx)).is_err() {
            return CapabilitySet::none();
        }
        rx.recv().unwrap_or_else(|_| CapabilitySet::none())
    }

    fn context(&self) -> PortFuture<'_, DocumentContext> {
        let (tx, rx) = mpsc::channel();
        let send = self.tx.send(WordRequest::Context(tx));
        Box::pin(async move {
            send.map_err(|_| WShortError::WordUnavailable {
                detail: "Word COM worker not running".to_owned(),
            })?;
            rx.recv().map_err(|_| WShortError::WordUnavailable {
                detail: "Word COM worker dropped response".to_owned(),
            })?
        })
    }

    fn apply(&self, op: DocumentOp) -> PortFuture<'_, OpOutcome> {
        let (tx, rx) = mpsc::channel();
        let send = self.tx.send(WordRequest::Apply(op, tx));
        Box::pin(async move {
            send.map_err(|_| WShortError::WordUnavailable {
                detail: "Word COM worker not running".to_owned(),
            })?;
            rx.recv().map_err(|_| WShortError::WordUnavailable {
                detail: "Word COM worker dropped response".to_owned(),
            })?
        })
    }
}

#[allow(unsafe_code)]
fn sta_worker(rx: mpsc::Receiver<WordRequest>) {
    #[cfg(windows)]
    unsafe {
        // COM STA init.
        let _ = windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
        );
    }

    // TODO(Fase 1): pump Win32 messages while attached. Without a message
    // pump, callbacks from Word (or a call we are processing) can deadlock the
    // STA worker. Polling-only mode must not install any Word event sink.
    //
    // TODO(Fase 1): attach to an existing Word instance (ROT/GetActiveObject),
    // never CreateObject. Release COM references when idle so a closed Word
    // does not leave WINWORD.EXE alive; on disconnect, detach and re-attach.
    //
    // TODO(Fase 1): bound COM calls with a caller-side deadline, mark the
    // adapter degraded after a hang, and evaluate CoEnableCallCancellation /
    // CoCancelCall for the blocked worker. See docs/WORD_ADAPTER.md §3.
    while let Ok(req) = rx.recv() {
        match req {
            WordRequest::Capabilities(tx) => {
                let caps = probe_capabilities();
                let _ = tx.send(caps);
            }
            WordRequest::Context(tx) => {
                let _ = tx.send(read_context());
            }
            WordRequest::Apply(op, tx) => {
                let _ = tx.send(apply_op(op));
            }
        }
    }

    #[cfg(windows)]
    unsafe {
        windows::Win32::System::Com::CoUninitialize();
    }
}

fn probe_capabilities() -> CapabilitySet {
    // TODO(Fase 1): probe real Word capabilities after attach.
    CapabilitySet::none()
}

fn read_context() -> Result<DocumentContext, WShortError> {
    // TODO(Fase 1): attach to running Word and read selection/document context.
    Err(WShortError::WordUnavailable {
        detail: "Word COM attach not implemented yet (Fase 1)".to_owned(),
    })
}

fn apply_op(_op: DocumentOp) -> Result<OpOutcome, WShortError> {
    // TODO(Fase 1): map DocumentOp to Word COM calls.
    Err(WShortError::WordUnavailable {
        detail: "Word COM apply not implemented yet (Fase 1)".to_owned(),
    })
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
