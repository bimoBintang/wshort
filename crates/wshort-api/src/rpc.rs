//! JSON-RPC 2.0 envelope types.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const JSONRPC_VERSION: &str = "2.0";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RequestId {
    String(String),
    Number(i64),
}

impl RequestId {
    #[must_use]
    pub fn as_json(&self) -> Value {
        match self {
            Self::String(s) => Value::String(s.clone()),
            Self::Number(n) => Value::Number((*n).into()),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub jsonrpc: String,
    pub id: RequestId,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Response {
    pub jsonrpc: &'static str,
    pub id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorObject>,
}

impl Response {
    #[must_use]
    pub fn success(id: Value, result: Value) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION,
            id,
            result: Some(result),
            error: None,
        }
    }

    #[must_use]
    pub fn failure(id: Value, error: ErrorObject) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION,
            id,
            result: None,
            error: Some(error),
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ErrorObject {
    pub code: i32,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl ErrorObject {
    #[must_use]
    pub fn new(code: i32, message: impl Into<String>, data: Option<Value>) -> Self {
        Self {
            code,
            message: message.into(),
            data,
        }
    }
}

/// Parse a single JSON-RPC request body.
///
/// Batch (JSON array) is rejected with `-32600` per Phase C policy.
pub fn parse_request(body: &[u8]) -> Result<Request, ErrorObject> {
    let value: Value =
        serde_json::from_slice(body).map_err(|_| ErrorObject::new(-32700, "Parse error", None))?;

    if value.is_array() {
        return Err(ErrorObject::new(
            -32600,
            "Invalid Request: batch requests are not supported",
            None,
        ));
    }

    if !value.is_object() {
        return Err(ErrorObject::new(-32600, "Invalid Request", None));
    }

    let request: Request = serde_json::from_value(value)
        .map_err(|err| ErrorObject::new(-32600, format!("Invalid Request: {}", err), None))?;

    if request.jsonrpc != JSONRPC_VERSION {
        return Err(ErrorObject::new(
            -32600,
            "Invalid Request: jsonrpc must be \"2.0\"",
            None,
        ));
    }

    Ok(request)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_valid_request() {
        let body = br#"{"jsonrpc":"2.0","id":1,"method":"system.ping","params":{}}"#;
        let req = parse_request(body).expect("request");
        assert_eq!(req.method, "system.ping");
        assert_eq!(req.id, RequestId::Number(1));
        assert_eq!(req.params, json!({}));
    }

    #[test]
    fn parses_string_id_and_default_params() {
        let body = br#"{"jsonrpc":"2.0","id":"abc","method":"system.ping"}"#;
        let req = parse_request(body).expect("request");
        assert_eq!(req.id, RequestId::String("abc".to_owned()));
        assert_eq!(req.params, Value::Null);
    }

    #[test]
    fn rejects_batch() {
        let body = br#"[{"jsonrpc":"2.0","id":1,"method":"system.ping"}]"#;
        let err = parse_request(body).unwrap_err();
        assert_eq!(err.code, -32600);
        assert!(err.message.contains("batch"));
    }

    #[test]
    fn rejects_parse_error() {
        let err = parse_request(br#"{not json"#).unwrap_err();
        assert_eq!(err.code, -32700);
    }

    #[test]
    fn rejects_wrong_version() {
        let body = br#"{"jsonrpc":"1.0","id":1,"method":"system.ping"}"#;
        let err = parse_request(body).unwrap_err();
        assert_eq!(err.code, -32600);
    }

    #[test]
    fn rejects_missing_method() {
        let body = br#"{"jsonrpc":"2.0","id":1}"#;
        let err = parse_request(body).unwrap_err();
        assert_eq!(err.code, -32600);
    }

    #[test]
    fn success_response_shape() {
        let resp = Response::success(json!(1), json!({"ok": true}));
        let value = serde_json::to_value(resp).expect("json");
        assert_eq!(value["jsonrpc"], "2.0");
        assert_eq!(value["id"], 1);
        assert_eq!(value["result"]["ok"], true);
        assert!(value.get("error").is_none());
    }

    #[test]
    fn error_response_shape() {
        let resp = Response::failure(
            json!(1),
            ErrorObject::new(
                -32601,
                "Method not found",
                Some(json!({"wshortCode":"WSH-SYS-0804"})),
            ),
        );
        let value = serde_json::to_value(resp).expect("json");
        assert_eq!(value["error"]["code"], -32601);
        assert_eq!(value["error"]["data"]["wshortCode"], "WSH-SYS-0804");
        assert!(value.get("result").is_none());
    }
}
