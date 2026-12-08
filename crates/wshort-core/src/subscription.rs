//! Context subscription model with coalescing (<= 8/sec). Core-only; no transport.

use std::collections::BTreeMap;
use std::sync::Mutex;

use wshort_domain::{DocumentContext, SubscriptionId};

const MIN_INTERVAL_MS: u64 = 125; // 8 per second

#[derive(Clone, Debug)]
pub struct ContextEvent {
    pub subscription_id: SubscriptionId,
    pub context: DocumentContext,
}

#[derive(Debug)]
struct Sub {
    last_emit_ms: Option<u64>,
    pending: Option<DocumentContext>,
}

#[derive(Debug, Default)]
pub struct SubscriptionManager {
    subs: Mutex<BTreeMap<String, Sub>>,
    next_id: Mutex<u64>,
}

impl SubscriptionManager {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn subscribe(&self) -> SubscriptionId {
        let mut next = self.next_id.lock().unwrap_or_else(|e| e.into_inner());
        *next += 1;
        let id = SubscriptionId(format!("sub-{}", *next));
        drop(next);
        let mut subs = self.subs.lock().unwrap_or_else(|e| e.into_inner());
        subs.insert(
            id.0.clone(),
            Sub {
                last_emit_ms: None,
                pending: None,
            },
        );
        id
    }

    pub fn unsubscribe(&self, id: &SubscriptionId) -> bool {
        let mut subs = self.subs.lock().unwrap_or_else(|e| e.into_inner());
        subs.remove(&id.0).is_some()
    }

    /// Publish a context update. Returns events that are ready to emit now (coalesced).
    pub fn publish(&self, context: DocumentContext, now_ms: u64) -> Vec<ContextEvent> {
        let mut subs = self.subs.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = Vec::new();
        for (id, sub) in subs.iter_mut() {
            let ready = match sub.last_emit_ms {
                None => true,
                Some(last) => now_ms.saturating_sub(last) >= MIN_INTERVAL_MS,
            };
            if ready {
                sub.last_emit_ms = Some(now_ms);
                sub.pending = None;
                out.push(ContextEvent {
                    subscription_id: SubscriptionId(id.clone()),
                    context: context.clone(),
                });
            } else {
                sub.pending = Some(context.clone());
            }
        }
        out
    }

    /// Drain any pending events whose coalescing window has elapsed.
    pub fn drain_ready(&self, now_ms: u64) -> Vec<ContextEvent> {
        let mut subs = self.subs.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = Vec::new();
        for (id, sub) in subs.iter_mut() {
            let Some(pending) = sub.pending.take() else {
                continue;
            };
            let ready = match sub.last_emit_ms {
                None => true,
                Some(last) => now_ms.saturating_sub(last) >= MIN_INTERVAL_MS,
            };
            if ready {
                sub.last_emit_ms = Some(now_ms);
                out.push(ContextEvent {
                    subscription_id: SubscriptionId(id.clone()),
                    context: pending,
                });
            } else {
                sub.pending = Some(pending);
            }
        }
        out
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.subs.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use wshort_domain::{DocumentInfo, SelectionInfo, SelectionKind};

    fn ctx(gen: u32) -> DocumentContext {
        DocumentContext {
            generation: gen,
            document: DocumentInfo {
                name: "d".into(),
                path: None,
                read_only: false,
            },
            selection: SelectionInfo {
                kind: SelectionKind::None,
                text_preview: String::new(),
                paragraph_index: None,
            },
            cursor: None,
        }
    }

    #[test]
    fn coalesces_to_8_per_second() {
        let mgr = SubscriptionManager::new();
        let _id = mgr.subscribe();
        let e1 = mgr.publish(ctx(1), 0);
        assert_eq!(e1.len(), 1);
        let e2 = mgr.publish(ctx(2), 50);
        assert_eq!(e2.len(), 0); // within 125ms window
        let e3 = mgr.publish(ctx(3), 100);
        assert_eq!(e3.len(), 0);
        let drained = mgr.drain_ready(125);
        assert_eq!(drained.len(), 1);
        assert_eq!(drained[0].context.generation, 3);
    }
}
