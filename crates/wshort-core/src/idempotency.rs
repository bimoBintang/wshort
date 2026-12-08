//! Per-principal idempotency table.
//!
//! Keys are supplied by the caller (never generated here). A completed request
//! replays its stored result; a request that is still running, or whose result
//! could not be stored, reports `IdempotencyUnknown` so the client checks the
//! document before retrying. See `docs/ADR/0020-core-layer-ports.md`.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

use wshort_domain::{Result, WShortError};

use crate::ports::Clock;

/// Defaults from `docs/API_SPECIFICATION.md` section 8.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdempotencyConfig {
    /// How long a completed entry may be replayed.
    pub ttl_ms: u64,
    /// Hard cap per principal; a full table fails closed.
    pub max_entries_per_principal: usize,
    /// Results larger than this are not replayed.
    pub max_result_bytes: usize,
}

impl Default for IdempotencyConfig {
    fn default() -> Self {
        Self {
            ttl_ms: 60_000,
            max_entries_per_principal: 64,
            max_result_bytes: 256 * 1024,
        }
    }
}

/// Opaque idempotency key supplied by the client.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct IdempotencyKey(String);

impl IdempotencyKey {
    /// Accepts 8-64 bytes of ASCII alphanumerics, `-`, and `_`.
    pub fn parse(method: &str, raw: &str) -> Result<Self> {
        let valid_len = (8..=64).contains(&raw.len());
        let valid_chars = raw
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'));
        if !valid_len || !valid_chars {
            return Err(WShortError::IdempotencyKeyInvalid {
                method: method.to_owned(),
                reason: "expected 8-64 chars of [A-Za-z0-9_-]".to_owned(),
            });
        }
        Ok(Self(raw.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Outcome of claiming a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Begin {
    /// First time this key is seen; run the operation.
    Fresh,
    /// Completed earlier; return this stored JSON result.
    Replay(String),
    /// A previous attempt started but its result is not usable.
    Unknown,
    /// Completed earlier, but the stored result exceeded the replay cap.
    TooLarge,
}

#[derive(Clone, Debug)]
enum StoredResult {
    Json(String),
    TooLarge,
}

#[derive(Clone, Debug)]
struct Entry {
    request_hash: u64,
    stored_at_ms: u64,
    result: Option<StoredResult>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Slot {
    method: String,
    key: IdempotencyKey,
}

#[derive(Default)]
struct Inner {
    principals: BTreeMap<String, BTreeMap<Slot, Entry>>,
}

/// Thread-safe idempotency table keyed by principal, method, and client key.
pub struct IdempotencyTable {
    clock: Arc<dyn Clock>,
    config: IdempotencyConfig,
    inner: Mutex<Inner>,
}

impl IdempotencyTable {
    #[must_use]
    pub fn new(clock: Arc<dyn Clock>, config: IdempotencyConfig) -> Self {
        Self {
            clock,
            config,
            inner: Mutex::new(Inner::default()),
        }
    }

    /// Claim `key` for `method` on behalf of `principal`.
    ///
    /// A different request hash under the same key is a conflict, never a
    /// replay: silently reusing a key would hide a caller bug.
    pub fn begin(
        &self,
        principal: &str,
        method: &str,
        key: &IdempotencyKey,
        request_hash: u64,
    ) -> Result<Begin> {
        let now = self.clock.now_ms();
        let mut inner = self.lock()?;
        prune(&mut inner, now, self.config.ttl_ms);

        let slot = Slot {
            method: method.to_owned(),
            key: key.clone(),
        };
        let entries = inner.principals.entry(principal.to_owned()).or_default();

        if let Some(entry) = entries.get(&slot) {
            if entry.request_hash != request_hash {
                return Err(WShortError::IdempotencyKeyConflict {
                    method: method.to_owned(),
                });
            }
            return Ok(match &entry.result {
                Some(StoredResult::Json(json)) => Begin::Replay(json.clone()),
                Some(StoredResult::TooLarge) => Begin::TooLarge,
                None => Begin::Unknown,
            });
        }

        if entries.len() >= self.config.max_entries_per_principal {
            return Err(WShortError::IdempotencyTableFull {
                plugin: principal.to_owned(),
            });
        }

        entries.insert(
            slot,
            Entry {
                request_hash,
                stored_at_ms: now,
                result: None,
            },
        );
        Ok(Begin::Fresh)
    }

    /// Store the result of a successful run so the same key can replay it.
    pub fn complete(
        &self,
        principal: &str,
        method: &str,
        key: &IdempotencyKey,
        payload: &str,
    ) -> Result<()> {
        let result = if payload.len() > self.config.max_result_bytes {
            StoredResult::TooLarge
        } else {
            StoredResult::Json(payload.to_owned())
        };
        self.finish(principal, method, key, result)
    }

    /// Drop a reservation when the operation definitely did not run.
    ///
    /// A request that may have partially mutated the document must **not** call
    /// this; leaving the entry unresolved produces `IdempotencyUnknown` instead.
    pub fn abort(&self, principal: &str, method: &str, key: &IdempotencyKey) {
        if let Ok(mut inner) = self.inner.lock() {
            let slot = Slot {
                method: method.to_owned(),
                key: key.clone(),
            };
            let empty = if let Some(entries) = inner.principals.get_mut(principal) {
                entries.remove(&slot);
                entries.is_empty()
            } else {
                false
            };
            if empty {
                inner.principals.remove(principal);
            }
        }
    }

    /// Number of live entries for a principal. Test/diagnostic helper.
    #[must_use]
    pub fn len(&self, principal: &str) -> usize {
        self.lock().map_or(0, |inner| {
            inner.principals.get(principal).map_or(0, BTreeMap::len)
        })
    }

    #[must_use]
    pub fn is_empty(&self, principal: &str) -> bool {
        self.len(principal) == 0
    }

    fn finish(
        &self,
        principal: &str,
        method: &str,
        key: &IdempotencyKey,
        result: StoredResult,
    ) -> Result<()> {
        let now = self.clock.now_ms();
        let mut inner = self.lock()?;
        prune(&mut inner, now, self.config.ttl_ms);

        let slot = Slot {
            method: method.to_owned(),
            key: key.clone(),
        };
        let entries = inner.principals.entry(principal.to_owned()).or_default();
        match entries.get_mut(&slot) {
            Some(entry) => {
                entry.result = Some(result);
                entry.stored_at_ms = now;
            }
            None => {
                if entries.len() >= self.config.max_entries_per_principal {
                    return Err(WShortError::IdempotencyTableFull {
                        plugin: principal.to_owned(),
                    });
                }
                entries.insert(
                    slot,
                    Entry {
                        request_hash: 0,
                        stored_at_ms: now,
                        result: Some(result),
                    },
                );
            }
        }
        Ok(())
    }

    fn lock(&self) -> Result<MutexGuard<'_, Inner>> {
        self.inner.lock().map_err(|_| WShortError::Internal {
            message: "idempotency table poisoned".to_owned(),
        })
    }
}

fn prune(inner: &mut Inner, now: u64, ttl_ms: u64) {
    inner.principals.retain(|_, entries| {
        entries.retain(|_, entry| now.saturating_sub(entry.stored_at_ms) < ttl_ms);
        !entries.is_empty()
    });
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    #[derive(Debug, Default)]
    struct TestClock {
        now_ms: AtomicU64,
    }

    impl TestClock {
        fn new(now_ms: u64) -> Self {
            Self {
                now_ms: AtomicU64::new(now_ms),
            }
        }

        fn advance(&self, delta_ms: u64) {
            self.now_ms.fetch_add(delta_ms, Ordering::SeqCst);
        }
    }

    impl Clock for TestClock {
        fn now_ms(&self) -> u64 {
            self.now_ms.load(Ordering::SeqCst)
        }
    }

    fn table(config: IdempotencyConfig) -> (IdempotencyTable, Arc<TestClock>) {
        let clock = Arc::new(TestClock::new(1_000));
        (IdempotencyTable::new(clock.clone(), config), clock)
    }

    fn key(raw: &str) -> IdempotencyKey {
        IdempotencyKey::parse("m", raw).unwrap()
    }

    #[test]
    fn key_validation() {
        assert!(IdempotencyKey::parse("m", "01J8ZABCDEFG").is_ok());
        assert!(IdempotencyKey::parse("m", "short").is_err());
        assert!(IdempotencyKey::parse("m", "has space").is_err());
        assert!(IdempotencyKey::parse("m", "a".repeat(65).as_str()).is_err());
    }

    #[test]
    fn replays_completed_result() {
        let (table, _) = table(IdempotencyConfig::default());
        let k = key("01J8ZABCDEFG");
        assert_eq!(
            table.begin("p", "document.applyStyle", &k, 7).unwrap(),
            Begin::Fresh
        );
        table
            .complete("p", "document.applyStyle", &k, "{\"ok\":true}")
            .unwrap();
        assert_eq!(
            table.begin("p", "document.applyStyle", &k, 7).unwrap(),
            Begin::Replay("{\"ok\":true}".to_owned())
        );
    }

    #[test]
    fn same_key_different_request_conflicts() {
        let (table, _) = table(IdempotencyConfig::default());
        let k = key("01J8ZABCDEFG");
        table.begin("p", "m", &k, 1).unwrap();
        let error = table.begin("p", "m", &k, 2).unwrap_err();
        assert_eq!(error.code(), "WSH-RT-0522");
    }

    #[test]
    fn in_flight_request_is_unknown() {
        let (table, _) = table(IdempotencyConfig::default());
        let k = key("01J8ZABCDEFG");
        table.begin("p", "m", &k, 1).unwrap();
        assert_eq!(table.begin("p", "m", &k, 1).unwrap(), Begin::Unknown);
    }

    #[test]
    fn participants_are_isolated() {
        let (table, _) = table(IdempotencyConfig::default());
        let k = key("01J8ZABCDEFG");
        table.begin("a", "m", &k, 1).unwrap();
        assert_eq!(table.begin("b", "m", &k, 1).unwrap(), Begin::Fresh);
    }

    #[test]
    fn expiry_allows_reuse() {
        let (table, clock) = table(IdempotencyConfig {
            ttl_ms: 100,
            ..IdempotencyConfig::default()
        });
        let k = key("01J8ZABCDEFG");
        table.begin("p", "m", &k, 1).unwrap();
        table.complete("p", "m", &k, "{}").unwrap();
        clock.advance(100);
        assert_eq!(table.begin("p", "m", &k, 1).unwrap(), Begin::Fresh);
    }

    #[test]
    fn full_table_fails_closed() {
        let (table, _) = table(IdempotencyConfig {
            max_entries_per_principal: 1,
            ..IdempotencyConfig::default()
        });
        table.begin("p", "m", &key("01J8ZAAAAAAA"), 1).unwrap();
        let error = table.begin("p", "m", &key("01J8ZBBBBBBB"), 1).unwrap_err();
        assert_eq!(error.code(), "WSH-RT-0524");
        assert!(error.retryable());
    }

    #[test]
    fn oversized_result_is_reported_on_replay() {
        let (table, _) = table(IdempotencyConfig {
            max_result_bytes: 4,
            ..IdempotencyConfig::default()
        });
        let k = key("01J8ZABCDEFG");
        table.begin("p", "m", &k, 1).unwrap();
        table.complete("p", "m", &k, "too large").unwrap();
        assert_eq!(table.begin("p", "m", &k, 1).unwrap(), Begin::TooLarge);
    }

    #[test]
    fn abort_releases_reservation() {
        let (table, _) = table(IdempotencyConfig::default());
        let k = key("01J8ZABCDEFG");
        table.begin("p", "m", &k, 1).unwrap();
        table.abort("p", "m", &k);
        assert!(table.is_empty("p"));
        assert_eq!(table.begin("p", "m", &k, 1).unwrap(), Begin::Fresh);
    }
}
