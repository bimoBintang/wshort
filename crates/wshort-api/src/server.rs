//! Loopback HTTP/JSON-RPC server.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use wshort_core::Core;

use crate::auth::{self, PairingState, TokenStore};
use crate::errors;
use crate::limits::{self, RateLimiter};
use crate::methods::{self, ApiContext};
use crate::rpc::{self, ErrorObject, Response};

pub struct ApiServer {
    local_addr: SocketAddr,
    pairing_code: String,
    shutdown_tx: Option<oneshot::Sender<()>>,
    join: Option<tokio::task::JoinHandle<()>>,
}

impl ApiServer {
    pub async fn bind(
        core: Arc<Core>,
        port: u16,
        allowed_origins: Vec<String>,
        token_ttl: Duration,
    ) -> Result<Self, std::io::Error> {
        let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port))).await?;
        let local_addr = listener.local_addr()?;
        let pairing = PairingState::new()
            .map_err(|e| std::io::Error::other(format!("pairing init failed: {e}")))?;
        let pairing_code = pairing.code().to_owned();
        tracing::info!(
            pairing_code = %pairing_code,
            port = local_addr.port(),
            "wshort-api pairing code (TTL 120s)"
        );

        let state = Arc::new(AppState {
            ctx: ApiContext {
                core,
                session_id: format!("s_{}", uuid_like()),
                server_version: env!("CARGO_PKG_VERSION").to_owned(),
            },
            port: local_addr.port(),
            allowed_origins,
            token_ttl,
            token: Mutex::new(None),
            pairing: Mutex::new(pairing),
            rate_limiter: Mutex::new(RateLimiter::new()),
            started_at: Instant::now(),
        });

        let app = Router::new()
            .route("/health", get(health))
            .route("/rpc", post(rpc))
            .route("/pair", post(pair))
            .with_state(state);

        let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
        let join = tokio::spawn(async move {
            let _ = axum::serve(listener, app)
                .with_graceful_shutdown(async {
                    let _ = shutdown_rx.await;
                })
                .await;
        });

        Ok(Self {
            local_addr,
            pairing_code,
            shutdown_tx: Some(shutdown_tx),
            join: Some(join),
        })
    }

    #[must_use]
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    #[must_use]
    pub fn pairing_code(&self) -> &str {
        &self.pairing_code
    }

    pub async fn shutdown(mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(join) = self.join.take() {
            let _ = join.await;
        }
    }
}

struct AppState {
    ctx: ApiContext,
    port: u16,
    allowed_origins: Vec<String>,
    token_ttl: Duration,
    token: Mutex<Option<TokenStore>>,
    pairing: Mutex<PairingState>,
    rate_limiter: Mutex<RateLimiter>,
    started_at: Instant,
}

async fn health() -> impl IntoResponse {
    Json(json!({ "ok": true }))
}

#[derive(Deserialize)]
struct PairRequest {
    code: String,
    #[allow(dead_code)]
    #[serde(default)]
    client_name: Option<String>,
    #[allow(dead_code)]
    #[serde(default)]
    origin: Option<String>,
}

async fn pair(State(state): State<Arc<AppState>>, request: Request) -> impl IntoResponse {
    let (parts, body) = request.into_parts();
    let headers = parts.headers;
    if let Err(err) = validate_host_origin(&state, &headers) {
        return rpc_error_response(None, err);
    }
    if let Some(len) = content_length(&headers) {
        if len as usize > limits::MAX_PAYLOAD_BYTES {
            return reject_oversized(body).await;
        }
    }
    let body = match axum::body::to_bytes(body, limits::MAX_PAYLOAD_BYTES).await {
        Ok(b) => b,
        Err(_) => return payload_too_large_response(),
    };
    let req: PairRequest = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(_) => {
            return rpc_error_response(None, ErrorObject::new(-32600, "Invalid Request", None))
        }
    };

    let now = Instant::now();
    let verify_result = {
        let mut pairing = match state.pairing.lock() {
            Ok(g) => g,
            Err(_) => {
                return rpc_error_response(None, ErrorObject::new(-32603, "Internal error", None))
            }
        };
        pairing.verify(&req.code, now)
    };
    if let Err(err) = verify_result {
        return rpc_error_response(None, err);
    }

    let token_string = {
        let mut token_guard = match state.token.lock() {
            Ok(g) => g,
            Err(_) => {
                return rpc_error_response(None, ErrorObject::new(-32603, "Internal error", None))
            }
        };
        if let Some(existing) = token_guard.as_ref() {
            if !existing.is_expired(now) {
                existing.token_string()
            } else {
                match TokenStore::issue(state.token_ttl) {
                    Ok(ts) => {
                        let s = ts.token_string();
                        *token_guard = Some(ts);
                        s
                    }
                    Err(_) => {
                        return rpc_error_response(
                            None,
                            ErrorObject::new(-32603, "Internal error", None),
                        )
                    }
                }
            }
        } else {
            match TokenStore::issue(state.token_ttl) {
                Ok(ts) => {
                    let s = ts.token_string();
                    *token_guard = Some(ts);
                    s
                }
                Err(_) => {
                    return rpc_error_response(
                        None,
                        ErrorObject::new(-32603, "Internal error", None),
                    )
                }
            }
        }
    };

    // Once-pair use: rotate pairing state so code can't be reused.
    if let Ok(mut pairing) = state.pairing.lock() {
        if let Ok(new_pairing) = PairingState::new() {
            *pairing = new_pairing;
        }
    }

    (StatusCode::OK, Json(json!({ "token": token_string }))).into_response()
}

async fn rpc(State(state): State<Arc<AppState>>, request: Request) -> impl IntoResponse {
    let (parts, body) = request.into_parts();
    let headers = parts.headers;
    if let Err(err) = validate_host_origin(&state, &headers) {
        return rpc_error_response(None, err);
    }
    if let Some(len) = content_length(&headers) {
        if len as usize > limits::MAX_PAYLOAD_BYTES {
            return reject_oversized(body).await;
        }
    }
    let body = match axum::body::to_bytes(body, limits::MAX_PAYLOAD_BYTES).await {
        Ok(b) => b,
        Err(_) => return payload_too_large_response(),
    };

    let presented = auth::extract_bearer(
        headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok()),
    );
    let Some(presented) = presented else {
        return rpc_error_response(None, errors::unauthorized("missing bearer token"));
    };

    let now = Instant::now();
    let token_ok = {
        let token_guard = match state.token.lock() {
            Ok(g) => g,
            Err(_) => {
                return rpc_error_response(None, ErrorObject::new(-32603, "Internal error", None))
            }
        };
        match token_guard.as_ref() {
            Some(ts) => ts.verify(presented, now),
            None => false,
        }
    };
    if !token_ok {
        return rpc_error_response(None, errors::unauthorized("invalid or expired token"));
    }

    let rate_ok = {
        let mut rl = match state.rate_limiter.lock() {
            Ok(g) => g,
            Err(_) => {
                return rpc_error_response(None, ErrorObject::new(-32603, "Internal error", None))
            }
        };
        rl.check("session", now)
    };
    if !rate_ok {
        return rpc_error_response(None, errors::rate_limited());
    }

    let request = match rpc::parse_request(&body) {
        Ok(r) => r,
        Err(err) => return rpc_error_response(None, err),
    };

    // handle system.ping with uptime
    if request.method == "system.ping" {
        let uptime_ms = state.started_at.elapsed().as_millis() as u64;
        let resp = Response::success(
            request.id.as_json(),
            json!({ "pong": true, "uptimeMs": uptime_ms }),
        );
        return (StatusCode::OK, Json(resp)).into_response();
    }

    let resp = methods::dispatch(&state.ctx, &request.id, &request.method, request.params).await;
    (StatusCode::OK, Json(resp)).into_response()
}

fn validate_host_origin(state: &AppState, headers: &HeaderMap) -> Result<(), ErrorObject> {
    let host = headers
        .get(axum::http::header::HOST)
        .and_then(|v| v.to_str().ok());
    auth::validate_host(host, state.port)?;
    let origin = headers
        .get(axum::http::header::ORIGIN)
        .and_then(|v| v.to_str().ok());
    let has_cli = headers.get("x-wshort-client").and_then(|v| v.to_str().ok()) == Some("cli");
    auth::validate_origin(origin, &state.allowed_origins, has_cli)?;
    Ok(())
}

fn content_length(headers: &HeaderMap) -> Option<u64> {
    headers
        .get(axum::http::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
}

/// HTTP 413 with the JSON-RPC error body. `Connection: close` tells the client
/// no more requests will follow on this socket.
fn payload_too_large_response() -> axum::response::Response {
    let mut response = (
        StatusCode::PAYLOAD_TOO_LARGE,
        Json(Response::failure(Value::Null, errors::payload_too_large())),
    )
        .into_response();
    response.headers_mut().insert(
        axum::http::header::CONNECTION,
        axum::http::HeaderValue::from_static("close"),
    );
    response
}

/// Reject on `Content-Length` before reading the body, but drain a bounded
/// prefix first. Without the drain, a client that is still writing sees a
/// connection reset instead of the 413 (reproduced with reqwest on Windows).
async fn reject_oversized(body: axum::body::Body) -> axum::response::Response {
    const DRAIN_LIMIT: usize = 8 * 1024 * 1024;
    let _ = axum::body::to_bytes(body, DRAIN_LIMIT).await;
    payload_too_large_response()
}

fn rpc_error_response(id: Option<Value>, err: ErrorObject) -> axum::response::Response {
    let resp = Response::failure(id.unwrap_or(Value::Null), err);
    (StatusCode::OK, Json(resp)).into_response()
}

fn uuid_like() -> String {
    // Simple random hex id; good enough for session id.
    let mut bytes = [0u8; 16];
    if getrandom::getrandom(&mut bytes).is_ok() {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    } else {
        "00000000000000000000000000000000".to_owned()
    }
}
