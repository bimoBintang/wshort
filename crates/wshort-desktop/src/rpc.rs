use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;
use tauri::State;
use wshort_api::methods::{dispatch_for_caller, ApiContext, Caller};
use wshort_api::rpc::RequestId;
#[cfg(not(windows))]
use wshort_core::ports::PortFuture;
use wshort_core::ports::{Clock, WordPort};
use wshort_core::{register_builtins, Core};
#[cfg(not(windows))]
use wshort_domain::{CapabilitySet, DocumentContext, DocumentOp, OpOutcome, WShortError};

use crate::AppState;

#[cfg(not(windows))]
struct UnavailableWordPort;

#[cfg(not(windows))]
impl WordPort for UnavailableWordPort {
    fn capabilities(&self) -> CapabilitySet {
        CapabilitySet::none()
    }
    fn context(&self) -> PortFuture<'_, DocumentContext> {
        Box::pin(async {
            Err(WShortError::WordUnavailable {
                detail: "desktop Word adapter not connected".to_owned(),
            })
        })
    }
    fn apply(&self, _op: DocumentOp) -> PortFuture<'_, OpOutcome> {
        Box::pin(async {
            Err(WShortError::WordUnavailable {
                detail: "desktop Word adapter not connected".to_owned(),
            })
        })
    }
}

struct SystemClock;
impl Clock for SystemClock {
    fn now_ms(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64
    }
}

pub fn build_context() -> ApiContext {
    #[cfg(windows)]
    let word: Arc<dyn WordPort> = Arc::new(wshort_word_com::WordComAdapter::new());
    #[cfg(not(windows))]
    let word: Arc<dyn WordPort> = Arc::new(UnavailableWordPort);

    let mut core = Core::new(word, Arc::new(SystemClock));
    let _ = register_builtins(&mut core);
    ApiContext {
        core: Arc::new(core),
        session_id: "desktop".to_owned(),
        server_version: env!("CARGO_PKG_VERSION").to_owned(),
    }
}

fn strip_confirm_token(params: Value) -> Value {
    match params {
        Value::Object(mut map) => {
            map.remove("confirmToken");
            Value::Object(map)
        }
        other => other,
    }
}

#[tauri::command]
pub async fn rpc_call(
    state: State<'_, AppState>,
    method: String,
    params: Option<Value>,
) -> std::result::Result<Value, String> {
    let params = params.unwrap_or(Value::Null);
    if crate::confirm::is_destructive(&method) {
        if let Err(token) = state.confirm.require(&method, &params) {
            let response = serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "error": {
                    "code": "WSH-SEC-0705",
                    "message": "confirmation required",
                    "data": { "confirmToken": token, "method": method }
                }
            });
            return Ok(response);
        }
    }
    let params = strip_confirm_token(params);
    let response = dispatch_for_caller(
        &state.ctx,
        Caller::Ui,
        &RequestId::Number(1),
        &method,
        params,
    )
    .await;
    let value = serde_json::to_value(response).map_err(|e| e.to_string())?;

    let outcome = if value.get("error").is_some() {
        "error"
    } else {
        "ok"
    };
    let code = value
        .get("error")
        .and_then(|e| e.get("code"))
        .and_then(|c| c.as_str())
        .unwrap_or("");
    tracing::info!(target: "wshort.ui.audit", method = %method, outcome, code, "ui rpc");

    Ok(value)
}
