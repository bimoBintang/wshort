//! Map `WShortError` to JSON-RPC 2.0 errors.

use serde_json::json;
use wshort_domain::WShortError;

use crate::rpc::ErrorObject;

/// JSON-RPC error codes from `docs/API_SPECIFICATION.md` §6.1.
pub mod code {
    pub const PARSE_ERROR: i32 = -32700;
    pub const INVALID_REQUEST: i32 = -32600;
    pub const METHOD_NOT_FOUND: i32 = -32601;
    pub const INVALID_PARAMS: i32 = -32602;
    pub const INTERNAL_ERROR: i32 = -32603;
    pub const UNAUTHORIZED: i32 = -32001;
    pub const FORBIDDEN_ORIGIN: i32 = -32002;
    pub const PERMISSION_DENIED: i32 = -32003;
    pub const CAPABILITY_UNAVAILABLE: i32 = -32004;
    pub const BUSY: i32 = -32005;
    pub const TIMEOUT: i32 = -32006;
    pub const RATE_LIMITED: i32 = -32008;
    pub const UNSUPPORTED_PROTOCOL: i32 = -32010;
    pub const PAYLOAD_TOO_LARGE: i32 = -32011;
}

#[must_use]
pub fn from_wshort(err: &WShortError) -> ErrorObject {
    let info = err.info();
    let rpc_code = jsonrpc_code(err);
    ErrorObject::new(
        rpc_code,
        err.to_string(),
        Some(json!({
            "wshortCode": info.code,
            "traceId": info.trace_id,
            "class": info.class,
            "retryable": info.retryable,
        })),
    )
}

#[must_use]
pub fn jsonrpc_code(err: &WShortError) -> i32 {
    match err {
        WShortError::MethodNotFound { .. } => code::METHOD_NOT_FOUND,
        WShortError::InvalidParams { .. }
        | WShortError::IdempotencyKeyRequired { .. }
        | WShortError::IdempotencyKeyInvalid { .. } => code::INVALID_PARAMS,
        WShortError::IdempotencyKeyConflict { .. } => code::INVALID_PARAMS,
        WShortError::IdempotencyUnknown { .. }
        | WShortError::IdempotencyTableFull { .. }
        | WShortError::RuntimeBusy { .. }
        | WShortError::OutstandingHostOps { .. } => code::BUSY,
        WShortError::IdempotencyResultTooLarge { .. } => code::INTERNAL_ERROR,
        WShortError::PermissionDenied { .. } => code::PERMISSION_DENIED,
        WShortError::CapabilityUnavailable { .. } => code::CAPABILITY_UNAVAILABLE,
        WShortError::Timeout { .. } => code::TIMEOUT,
        WShortError::PluginQuarantined { .. } | WShortError::RuntimeUnhealthy => code::BUSY,
        WShortError::ApiVersionMismatch { .. } => code::UNSUPPORTED_PROTOCOL,
        WShortError::RuntimeShuttingDown => code::BUSY,
        _ => code::INTERNAL_ERROR,
    }
}

#[must_use]
pub fn unauthorized(message: impl Into<String>) -> ErrorObject {
    ErrorObject::new(
        code::UNAUTHORIZED,
        message,
        Some(json!({ "wshortCode": "WSH-SEC-0701" })),
    )
}

#[must_use]
pub fn forbidden_origin(message: impl Into<String>) -> ErrorObject {
    ErrorObject::new(code::FORBIDDEN_ORIGIN, message, None)
}

#[must_use]
pub fn payload_too_large() -> ErrorObject {
    ErrorObject::new(code::PAYLOAD_TOO_LARGE, "Payload too large", None)
}

#[must_use]
pub fn rate_limited() -> ErrorObject {
    ErrorObject::new(code::RATE_LIMITED, "Rate limited", None)
}

#[must_use]
pub fn unsupported_protocol(message: impl Into<String>) -> ErrorObject {
    ErrorObject::new(code::UNSUPPORTED_PROTOCOL, message, None)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use wshort_domain::WShortError;

    #[test]
    fn maps_method_not_found() {
        let err = WShortError::MethodNotFound {
            method: "x.y".into(),
        };
        let obj = from_wshort(&err);
        assert_eq!(obj.code, -32601);
        assert_eq!(obj.data.as_ref().unwrap()["wshortCode"], "WSH-SYS-0804");
        assert!(obj.data.as_ref().unwrap()["traceId"].is_string());
    }

    #[test]
    fn maps_permission_denied() {
        let err = WShortError::PermissionDenied {
            perm: "document.write".into(),
            plugin: "p".into(),
        };
        let obj = from_wshort(&err);
        assert_eq!(obj.code, -32003);
        assert_eq!(obj.data.as_ref().unwrap()["wshortCode"], "WSH-SEC-0703");
    }

    #[test]
    fn maps_invalid_params() {
        let err = WShortError::InvalidParams {
            method: "m".into(),
            detail: "bad".into(),
        };
        let obj = from_wshort(&err);
        assert_eq!(obj.code, -32602);
        assert_eq!(obj.data.as_ref().unwrap()["wshortCode"], "WSH-SYS-0803");
    }

    #[test]
    fn maps_timeout() {
        let err = WShortError::Timeout {
            ms: 1000,
            op: "x".into(),
        };
        let obj = from_wshort(&err);
        assert_eq!(obj.code, -32006);
    }

    #[test]
    fn maps_idempotency_unknown_as_busy() {
        let err = WShortError::IdempotencyUnknown { method: "m".into() };
        let obj = from_wshort(&err);
        assert_eq!(obj.code, -32005);
        assert_eq!(obj.data.as_ref().unwrap()["retryable"], true);
    }

    #[test]
    fn unauthorized_has_wsh_sec_0701() {
        let obj = unauthorized("bad token");
        assert_eq!(obj.code, -32001);
        assert_eq!(obj.data.as_ref().unwrap()["wshortCode"], "WSH-SEC-0701");
    }
}
