//! Wire types for the host bridge.
//!
//! These types are deliberately small and serializable so they can be used by
//! both the `op2` bridge and the JSON-RPC layer added in M3.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Request from plugin JavaScript to the host.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcRequest {
    /// Host method name, for example `"host.ping"`.
    pub method: String,
    /// Validated JSON text. The JavaScript side snapshots parameters once and
    /// sends a string so getters or proxies cannot change them afterwards.
    #[serde(default = "default_params")]
    pub params: String,
}

fn default_params() -> String {
    "null".to_owned()
}

/// Response envelope. The explicit `ok` field avoids prototype-pollution
/// tricks such as adding a global `error` property.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcResponse {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<RpcError>,
}

impl RpcResponse {
    #[must_use]
    pub fn ok(result: Value) -> Self {
        Self {
            ok: true,
            result: Some(result),
            error: None,
        }
    }

    #[must_use]
    pub fn error(code: &str, message: impl Into<String>) -> Self {
        Self {
            ok: false,
            result: None,
            error: Some(RpcError {
                code: code.to_owned(),
                message: message.into(),
                data: None,
            }),
        }
    }
}

/// Structured error returned to JavaScript.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcError {
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}
