use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::Value;

const TOKEN_TTL: Duration = Duration::from_secs(30);

#[derive(Clone)]
struct Entry {
    method: String,
    args_hash: u64,
    expires_at: Instant,
}

/// One-time confirmation tokens for destructive UI actions.
#[derive(Default)]
pub struct ConfirmStore {
    inner: Mutex<HashMap<String, Entry>>,
}

impl ConfirmStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `Ok(())` when a valid matching token was consumed.
    /// Returns `Err(token)` when confirmation is required (a fresh token).
    pub fn require(&self, method: &str, params: &Value) -> Result<(), String> {
        let provided = params
            .get("confirmToken")
            .and_then(Value::as_str)
            .map(str::to_owned);

        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        inner.retain(|_, e| e.expires_at > now);

        let args_hash = hash_args(method, params);
        if let Some(token) = provided {
            if let Some(entry) = inner.remove(&token) {
                if entry.method == method && entry.args_hash == args_hash && entry.expires_at > now
                {
                    return Ok(());
                }
            }
            // invalid/expired/mismatch -> issue a new one
        }

        let token = new_token();
        inner.insert(
            token.clone(),
            Entry {
                method: method.to_owned(),
                args_hash,
                expires_at: now + TOKEN_TTL,
            },
        );
        Err(token)
    }
}

fn hash_args(method: &str, params: &Value) -> u64 {
    // Stable enough for binding token to a specific action payload.
    let mut s = method.to_owned();
    s.push('\n');
    // remove confirmToken before hashing
    if let Some(obj) = params.as_object() {
        let mut filtered = serde_json::Map::new();
        for (k, v) in obj {
            if k != "confirmToken" {
                filtered.insert(k.clone(), v.clone());
            }
        }
        s.push_str(&serde_json::to_string(&Value::Object(filtered)).unwrap_or_default());
    } else {
        s.push_str(&serde_json::to_string(params).unwrap_or_default());
    }
    // FNV-1a 64-bit
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn new_token() -> String {
    // No extra dep; derive from time + address entropy. Good enough for local single-user confirmation.
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!("ct-{nanos:x}-{:x}", std::process::id())
}

pub fn is_destructive(method: &str) -> bool {
    matches!(method, "config.import" | "config.reset")
}
