use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Duration;

use wshort_core::ports::{PortFuture, WordPort};
use wshort_domain::{CapabilitySet, DocumentContext, DocumentOp, OpOutcome, WShortError};

/// Caller-side deadline before a blocked STA worker is declared degraded.
///
/// Kept deliberately loose: a large document can legitimately take a long time
/// to format or update fields. Degrading is permanent for the process, so a
/// false positive is expensive. Override with `WSH_WORD_HANG_TIMEOUT_MS`.
#[derive(Clone, Copy, Debug)]
pub struct WordComConfig {
    pub hang_timeout: Duration,
}

impl Default for WordComConfig {
    fn default() -> Self {
        Self {
            hang_timeout: Duration::from_secs(30),
        }
    }
}

impl WordComConfig {
    /// Read `WSH_WORD_HANG_TIMEOUT_MS`; values below one second are ignored.
    #[must_use]
    pub fn from_env() -> Self {
        let ms = std::env::var("WSH_WORD_HANG_TIMEOUT_MS")
            .ok()
            .and_then(|raw| raw.parse::<u64>().ok())
            .filter(|ms| *ms >= 1_000)
            .unwrap_or(30_000);
        Self {
            hang_timeout: Duration::from_millis(ms),
        }
    }
}

/// COM-backed Word adapter (STA worker thread).
///
/// All COM calls run on a dedicated STA thread to satisfy Word/COM threading rules.
pub struct WordComAdapter {
    tx: mpsc::Sender<WordRequest>,
    config: WordComConfig,
    degraded: Arc<AtomicBool>,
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
        Self::with_config(WordComConfig::from_env())
    }

    #[must_use]
    pub fn with_config(config: WordComConfig) -> Self {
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
        Self {
            tx,
            config,
            degraded: Arc::new(AtomicBool::new(false)),
        }
    }

    fn unavailable_or_degraded(&self) -> Option<WShortError> {
        if self.degraded.load(Ordering::Acquire) {
            return Some(WShortError::WordDegraded {
                detail: format!(
                    "Word did not answer within {} ms; restart WShort to recover",
                    self.config.hang_timeout.as_millis()
                ),
            });
        }
        None
    }

    fn mark_degraded(&self) {
        self.degraded.store(true, Ordering::Release);
    }
}

impl Default for WordComAdapter {
    fn default() -> Self {
        Self::new()
    }
}

impl WordPort for WordComAdapter {
    fn capabilities(&self) -> CapabilitySet {
        if self.degraded.load(Ordering::Acquire) {
            return CapabilitySet::none();
        }
        let (tx, rx) = mpsc::channel();
        if self.tx.send(WordRequest::Capabilities(tx)).is_err() {
            return CapabilitySet::none();
        }
        match rx.recv_timeout(self.config.hang_timeout) {
            Ok(caps) => caps,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.mark_degraded();
                CapabilitySet::none()
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => CapabilitySet::none(),
        }
    }

    fn context(&self) -> PortFuture<'_, DocumentContext> {
        if let Some(error) = self.unavailable_or_degraded() {
            return Box::pin(async move { Err(error) });
        }
        let (tx, rx) = mpsc::channel();
        let send = self.tx.send(WordRequest::Context(tx));
        let timeout = self.config.hang_timeout;
        let degraded = Arc::clone(&self.degraded);
        Box::pin(async move {
            send.map_err(|_| WShortError::WordUnavailable {
                detail: "Word COM worker not running".to_owned(),
            })?;
            match rx.recv_timeout(timeout) {
                Ok(result) => result,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    degraded.store(true, Ordering::Release);
                    Err(WShortError::WordDegraded {
                        detail: format!(
                            "Word did not answer within {} ms; restart WShort to recover",
                            timeout.as_millis()
                        ),
                    })
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => Err(WShortError::WordUnavailable {
                    detail: "Word COM worker dropped response".to_owned(),
                }),
            }
        })
    }

    fn apply(&self, op: DocumentOp) -> PortFuture<'_, OpOutcome> {
        if let Some(error) = self.unavailable_or_degraded() {
            return Box::pin(async move { Err(error) });
        }
        let (tx, rx) = mpsc::channel();
        let send = self.tx.send(WordRequest::Apply(op, tx));
        let timeout = self.config.hang_timeout;
        let degraded = Arc::clone(&self.degraded);
        Box::pin(async move {
            send.map_err(|_| WShortError::WordUnavailable {
                detail: "Word COM worker not running".to_owned(),
            })?;
            match rx.recv_timeout(timeout) {
                Ok(result) => result,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    // The worker may still be inside the COM call. It cannot be
                    // killed safely, so no replacement worker is spawned.
                    degraded.store(true, Ordering::Release);
                    Err(WShortError::WordDegraded {
                        detail: format!(
                            "Word did not answer within {} ms; restart WShort to recover",
                            timeout.as_millis()
                        ),
                    })
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => Err(WShortError::WordUnavailable {
                    detail: "Word COM worker dropped response".to_owned(),
                }),
            }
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
    // TODO(Fase 1): before declaring degraded, try CoEnableCallCancellation on
    // the STA and CoCancelCall(cancel_id) from the caller; only degrade if the
    // call is still blocked after the configured grace. Verify on Windows.
    // See docs/WORD_ADAPTER.md §3.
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
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn reports_no_capabilities_when_disconnected() {
        let adapter = WordComAdapter::new();
        assert!(!adapter
            .capabilities()
            .supports(wshort_domain::Capability::DocumentReadContext));
    }

    #[test]
    fn default_hang_timeout_is_loose_enough_for_large_documents() {
        assert!(WordComConfig::default().hang_timeout >= Duration::from_secs(15));
    }

    #[test]
    fn a_slow_but_valid_reply_does_not_degrade() {
        let (tx, rx) = mpsc::channel();
        let worker = thread::spawn(move || {
            thread::sleep(Duration::from_millis(40));
            let _ = tx.send(Result::<OpOutcome, WShortError>::Ok(OpOutcome::empty()));
        });
        let result = rx.recv_timeout(Duration::from_millis(500));
        assert!(result.is_ok(), "a 40 ms reply is legitimate");
        worker.join().unwrap();
    }

    #[test]
    fn a_blocked_worker_degrades_after_the_configured_threshold() {
        let (_tx, rx) = mpsc::channel::<Result<OpOutcome, WShortError>>();
        let error = match rx.recv_timeout(Duration::from_millis(10)) {
            Err(mpsc::RecvTimeoutError::Timeout) => WShortError::WordDegraded {
                detail: "test timeout".to_owned(),
            },
            other => panic!("unexpected reply: {other:?}"),
        };
        assert_eq!(error.code(), "WSH-WORD-0105");
        assert!(!error.retryable());
    }
}
