//! Authentication, pairing, and request-origin validation.

use std::time::{Duration, Instant};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;

use crate::errors;
use crate::rpc::ErrorObject;

pub const TOKEN_BYTES: usize = 32;
pub const PAIRING_CODE_TTL: Duration = Duration::from_secs(120);
pub const PAIRING_MAX_ATTEMPTS: u32 = 5;
pub const PAIRING_LOCKOUT: Duration = Duration::from_secs(60);

#[derive(Clone)]
pub struct TokenStore {
    token: [u8; TOKEN_BYTES],
    issued_at: Instant,
    ttl: Duration,
}

impl TokenStore {
    pub fn issue(ttl: Duration) -> Result<Self, getrandom::Error> {
        let mut token = [0u8; TOKEN_BYTES];
        getrandom::getrandom(&mut token)?;
        Ok(Self {
            token,
            issued_at: Instant::now(),
            ttl,
        })
    }

    #[must_use]
    pub fn token_string(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.token)
    }

    #[must_use]
    pub fn is_expired(&self, now: Instant) -> bool {
        now.duration_since(self.issued_at) >= self.ttl
    }

    #[must_use]
    pub fn verify(&self, presented: &str, now: Instant) -> bool {
        if self.is_expired(now) {
            return false;
        }
        let Ok(decoded) = URL_SAFE_NO_PAD.decode(presented.as_bytes()) else {
            return false;
        };
        constant_time_eq(&decoded, &self.token)
    }
}

#[derive(Debug, Clone)]
pub struct PairingState {
    code: String,
    created_at: Instant,
    attempts: u32,
    lockout_until: Option<Instant>,
}

impl PairingState {
    pub fn new() -> Result<Self, getrandom::Error> {
        Ok(Self {
            code: generate_code()?,
            created_at: Instant::now(),
            attempts: 0,
            lockout_until: None,
        })
    }

    #[must_use]
    pub fn code(&self) -> &str {
        &self.code
    }

    #[must_use]
    pub fn is_expired(&self, now: Instant) -> bool {
        now.duration_since(self.created_at) >= PAIRING_CODE_TTL
    }

    pub fn verify(&mut self, presented: &str, now: Instant) -> Result<(), ErrorObject> {
        if let Some(until) = self.lockout_until {
            if now < until {
                return Err(errors::unauthorized("pairing locked out; try again later"));
            }
            self.lockout_until = None;
            self.attempts = 0;
        }
        if self.is_expired(now) {
            return Err(errors::unauthorized("pairing code expired"));
        }
        if constant_time_eq(presented.as_bytes(), self.code.as_bytes()) {
            return Ok(());
        }
        self.attempts += 1;
        if self.attempts >= PAIRING_MAX_ATTEMPTS {
            self.lockout_until = Some(now + PAIRING_LOCKOUT);
            return Err(errors::unauthorized("pairing locked out; try again later"));
        }
        Err(errors::unauthorized("invalid pairing code"))
    }
}

impl Default for PairingState {
    fn default() -> Self {
        // Fallback should be rare; use a deterministic-ish failure-safe code is bad.
        // In practice caller uses new(). Default is only for convenience in tests.
        Self {
            code: "000000".to_owned(),
            created_at: Instant::now(),
            attempts: 0,
            lockout_until: None,
        }
    }
}

fn generate_code() -> Result<String, getrandom::Error> {
    let mut bytes = [0u8; 4];
    getrandom::getrandom(&mut bytes)?;
    let n = u32::from_le_bytes(bytes) % 1_000_000;
    Ok(format!("{n:06}"))
}

#[must_use]
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Validate `Host` header to block DNS rebinding.
pub fn validate_host(host: Option<&str>, port: u16) -> Result<(), ErrorObject> {
    let Some(host) = host else {
        return Err(errors::forbidden_origin("missing Host header"));
    };
    let allowed1 = format!("127.0.0.1:{port}");
    let allowed2 = format!("localhost:{port}");
    if host == allowed1 || host == allowed2 {
        return Ok(());
    }
    Err(errors::forbidden_origin("invalid Host header"))
}

/// Validate `Origin` header.
pub fn validate_origin(
    origin: Option<&str>,
    allowed_origins: &[String],
    has_cli_header: bool,
) -> Result<(), ErrorObject> {
    match origin {
        None => {
            if has_cli_header {
                Ok(())
            } else {
                Err(errors::forbidden_origin("missing Origin header"))
            }
        }
        Some("null") => Err(errors::forbidden_origin("null Origin is not allowed")),
        Some(o) => {
            if allowed_origins.iter().any(|a| a == o) {
                Ok(())
            } else {
                Err(errors::forbidden_origin("Origin not allowed"))
            }
        }
    }
}

#[must_use]
pub fn extract_bearer(authorization: Option<&str>) -> Option<&str> {
    let value = authorization?.strip_prefix("Bearer ")?;
    if value.is_empty() {
        None
    } else {
        Some(value)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn token_issues_and_verifies() {
        let store = TokenStore::issue(Duration::from_secs(60)).expect("token");
        let token = store.token_string();
        let now = Instant::now();
        assert!(store.verify(&token, now));
        assert!(!store.verify("bad", now));
    }

    #[test]
    fn token_expires() {
        let store = TokenStore::issue(Duration::from_millis(1)).expect("token");
        let token = store.token_string();
        std::thread::sleep(Duration::from_millis(5));
        assert!(!store.verify(&token, Instant::now()));
    }

    #[test]
    fn pairing_accepts_correct_code() {
        let mut pairing = PairingState::new().expect("pairing");
        let code = pairing.code().to_owned();
        let now = Instant::now();
        assert!(pairing.verify(&code, now).is_ok());
    }

    #[test]
    fn pairing_lockout_after_five_attempts() {
        let mut pairing = PairingState::new().expect("pairing");
        let now = Instant::now();
        for _ in 0..PAIRING_MAX_ATTEMPTS {
            let _ = pairing.verify("000001", now);
        }
        let code = pairing.code().to_owned();
        let err = pairing.verify(&code, now).unwrap_err();
        assert_eq!(err.code, -32001);
        assert!(err.message.contains("locked out"));
    }

    #[test]
    fn host_validation_blocks_rebinding() {
        assert!(validate_host(Some("127.0.0.1:47321"), 47321).is_ok());
        assert!(validate_host(Some("localhost:47321"), 47321).is_ok());
        assert!(validate_host(Some("evil.com:47321"), 47321).is_err());
        assert!(validate_host(None, 47321).is_err());
    }

    #[test]
    fn origin_validation() {
        let allow = vec!["https://addin.example".to_owned()];
        assert!(validate_origin(Some("https://addin.example"), &allow, false).is_ok());
        assert!(validate_origin(Some("https://evil.example"), &allow, false).is_err());
        assert!(validate_origin(Some("null"), &allow, false).is_err());
        assert!(validate_origin(None, &allow, false).is_err());
        assert!(validate_origin(None, &allow, true).is_ok());
    }

    #[test]
    fn bearer_extraction() {
        assert_eq!(extract_bearer(Some("Bearer abc")), Some("abc"));
        assert_eq!(extract_bearer(Some("Basic abc")), None);
        assert_eq!(extract_bearer(None), None);
    }
}
