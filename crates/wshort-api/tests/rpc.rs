#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/mod.rs"]
mod support;

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use wshort_api::ApiServer;
use wshort_core::Core;

use support::{TestClock, TestWord};

async fn start_server() -> (ApiServer, String) {
    start_server_with_origins(vec!["https://addin.example".to_owned()]).await
}

async fn start_server_with_origins(allowed_origins: Vec<String>) -> (ApiServer, String) {
    start_server_with_word(TestWord::new(), allowed_origins).await
}

async fn start_server_with_word(
    word: TestWord,
    allowed_origins: Vec<String>,
) -> (ApiServer, String) {
    let word = Arc::new(word);
    let clock = Arc::new(TestClock::new(0));
    let core = Arc::new(Core::new(word, clock));
    let server = ApiServer::bind(core, 0, allowed_origins, Duration::from_secs(3600))
        .await
        .expect("bind");
    let base = format!("http://{}", server.local_addr());
    (server, base)
}

async fn pair_and_token(base: &str, code: &str) -> String {
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("{base}/pair"))
        .header("Host", base.trim_start_matches("http://"))
        .header("Origin", "https://addin.example")
        .json(&json!({ "code": code, "clientName": "test", "origin": "https://addin.example" }))
        .send()
        .await
        .expect("pair");
    assert!(resp.status().is_success());
    let body: Value = resp.json().await.expect("json");
    body["token"].as_str().expect("token").to_owned()
}

async fn rpc_call(base: &str, token: &str, body: Value) -> Value {
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("{base}/rpc"))
        .header("Host", base.trim_start_matches("http://"))
        .header("Origin", "https://addin.example")
        .header("Authorization", format!("Bearer {token}"))
        .json(&body)
        .send()
        .await
        .expect("rpc");
    resp.json().await.expect("json")
}

#[tokio::test]
async fn health_without_auth() {
    let (server, base) = start_server().await;
    let resp = reqwest::get(format!("{base}/health"))
        .await
        .expect("health");
    assert!(resp.status().is_success());
    let body: Value = resp.json().await.expect("json");
    assert_eq!(body["ok"], true);
    server.shutdown().await;
}

#[tokio::test]
async fn rpc_rejects_missing_token() {
    let (server, base) = start_server().await;
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("{base}/rpc"))
        .header("Host", base.trim_start_matches("http://"))
        .header("Origin", "https://addin.example")
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"system.ping"}))
        .send()
        .await
        .expect("rpc");
    let body: Value = resp.json().await.expect("json");
    assert_eq!(body["error"]["code"], -32001);
    assert_eq!(body["error"]["data"]["wshortCode"], "WSH-SEC-0701");
    server.shutdown().await;
}

#[tokio::test]
async fn rpc_rejects_invalid_token() {
    let (server, base) = start_server().await;
    let body = rpc_call(
        &base,
        "bad-token",
        json!({"jsonrpc":"2.0","id":1,"method":"system.ping"}),
    )
    .await;
    assert_eq!(body["error"]["code"], -32001);
    assert_eq!(body["error"]["data"]["wshortCode"], "WSH-SEC-0701");
    server.shutdown().await;
}

#[tokio::test]
async fn rpc_rejects_bad_origin() {
    let (server, base) = start_server().await;
    let token = pair_and_token(&base, server.pairing_code()).await;
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("{base}/rpc"))
        .header("Host", base.trim_start_matches("http://"))
        .header("Origin", "https://evil.example")
        .header("Authorization", format!("Bearer {token}"))
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"system.ping"}))
        .send()
        .await
        .expect("rpc");
    let body: Value = resp.json().await.expect("json");
    assert_eq!(body["error"]["code"], -32002);
    server.shutdown().await;
}

#[tokio::test]
async fn rpc_rejects_payload_too_large() {
    let (server, base) = start_server().await;
    let token = pair_and_token(&base, server.pairing_code()).await;
    let big = "a".repeat(1024 * 1024 + 10);
    let client = reqwest::Client::new();
    // The server drains a bounded prefix before closing, so a real client
    // (UI/CLI) must be able to read the 413 on Windows and Linux instead of
    // seeing a connection reset while it is still writing.
    let resp = client
        .post(format!("{base}/rpc"))
        .header("Host", base.trim_start_matches("http://"))
        .header("Origin", "https://addin.example")
        .header("Authorization", format!("Bearer {token}"))
        .body(big)
        .send()
        .await
        .expect("oversized request should return a response");
    assert_eq!(resp.status(), reqwest::StatusCode::PAYLOAD_TOO_LARGE);
    let body: Value = resp.json().await.expect("json");
    assert_eq!(body["error"]["code"], -32011);
    server.shutdown().await;
}

#[tokio::test]
async fn rpc_rejects_batch() {
    let (server, base) = start_server().await;
    let token = pair_and_token(&base, server.pairing_code()).await;
    let body = rpc_call(
        &base,
        &token,
        json!([{"jsonrpc":"2.0","id":1,"method":"system.ping"}]),
    )
    .await;
    assert_eq!(body["error"]["code"], -32600);
    assert!(body["error"]["message"].as_str().unwrap().contains("batch"));
    server.shutdown().await;
}

#[tokio::test]
async fn initialize_and_ping() {
    let (server, base) = start_server().await;
    let token = pair_and_token(&base, server.pairing_code()).await;
    let init = rpc_call(
        &base,
        &token,
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"1.0","clientName":"test"}}),
    )
    .await;
    assert_eq!(init["result"]["protocolVersion"], "1.0");
    assert!(init["result"]["capabilities"]["document.readContext"]
        .as_bool()
        .unwrap());
    assert_eq!(init["result"]["limits"]["maxPayloadBytes"], 1024 * 1024);

    let ping = rpc_call(
        &base,
        &token,
        json!({"jsonrpc":"2.0","id":2,"method":"system.ping"}),
    )
    .await;
    assert_eq!(ping["result"]["pong"], true);
    assert!(ping["result"]["uptimeMs"].is_number());
    server.shutdown().await;
}

#[tokio::test]
async fn protocol_major_mismatch_rejected() {
    let (server, base) = start_server().await;
    let token = pair_and_token(&base, server.pairing_code()).await;
    let resp = rpc_call(
        &base,
        &token,
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2.0"}}),
    )
    .await;
    assert_eq!(resp["error"]["code"], -32010);
    server.shutdown().await;
}

#[tokio::test]
async fn unknown_method_and_invalid_params() {
    let (server, base) = start_server().await;
    let token = pair_and_token(&base, server.pairing_code()).await;
    let unknown = rpc_call(
        &base,
        &token,
        json!({"jsonrpc":"2.0","id":1,"method":"nope"}),
    )
    .await;
    assert_eq!(unknown["error"]["code"], -32601);
    assert_eq!(unknown["error"]["data"]["wshortCode"], "WSH-SYS-0804");

    let bad = rpc_call(
        &base,
        &token,
        json!({"jsonrpc":"2.0","id":2,"method":"document.applyStyle","params":{"style":"Heading 1"}}),
    )
    .await;
    assert_eq!(bad["error"]["code"], -32602);
    server.shutdown().await;
}

#[tokio::test]
async fn document_apply_style_replays_with_idempotency() {
    let word = Arc::new(TestWord::new());
    let word_ref = Arc::clone(&word);
    let clock = Arc::new(TestClock::new(0));
    let core = Arc::new(Core::new(word, clock));
    let server = ApiServer::bind(
        core,
        0,
        vec!["https://addin.example".to_owned()],
        Duration::from_secs(3600),
    )
    .await
    .expect("bind");
    let base = format!("http://{}", server.local_addr());
    let token = pair_and_token(&base, server.pairing_code()).await;

    let req = json!({
        "jsonrpc":"2.0","id":1,"method":"document.applyStyle",
        "params":{"target":{"kind":"selection"},"style":"Heading 1","idempotencyKey":"idem-key-0001"}
    });
    let first = rpc_call(&base, &token, req.clone()).await;
    assert_eq!(first["result"]["ok"], true, "resp: {first}");
    assert_eq!(first["result"]["replayed"], false, "resp: {first}");
    assert_eq!(word_ref.call_count(), 1);

    let second = rpc_call(&base, &token, req).await;
    assert_eq!(second["result"]["ok"], true);
    assert_eq!(second["result"]["replayed"], true);
    assert_eq!(word_ref.call_count(), 1);

    server.shutdown().await;
}

#[tokio::test]
async fn idempotency_key_required() {
    let (server, base) = start_server().await;
    let token = pair_and_token(&base, server.pairing_code()).await;
    let resp = rpc_call(
        &base,
        &token,
        json!({"jsonrpc":"2.0","id":1,"method":"document.applyStyle","params":{"target":{"kind":"selection"},"style":"Heading 1"}}),
    )
    .await;
    assert_eq!(resp["error"]["code"], -32602);
    assert_eq!(resp["error"]["data"]["wshortCode"], "WSH-RT-0521");
    server.shutdown().await;
}

#[tokio::test]
async fn word_unknown_outcome_keeps_the_idempotency_entry_unknown() {
    let word = Arc::new(TestWord::with_outcome_unknown());
    let clock = Arc::new(TestClock::new(0));
    let core = Arc::new(Core::new(word.clone(), clock));
    let server = ApiServer::bind(
        core,
        0,
        vec!["https://addin.example".to_owned()],
        Duration::from_secs(3600),
    )
    .await
    .expect("bind");
    let base = format!("http://{}", server.local_addr());
    let token = pair_and_token(&base, server.pairing_code()).await;
    let request = json!({
        "jsonrpc":"2.0","id":1,"method":"document.applyStyle",
        "params":{"target":{"kind":"selection"},"style":"Heading 1","idempotencyKey":"idem-key-0002"}
    });

    let first = rpc_call(&base, &token, request.clone()).await;
    assert_eq!(
        first["error"]["data"]["wshortCode"], "WSH-WORD-0106",
        "first attempt: {first}"
    );
    assert_eq!(word.call_count(), 1);

    // The host table keeps the reservation unresolved: a retry with the same
    // key is Unknown and must not execute the document operation again.
    let second = rpc_call(&base, &token, request).await;
    assert_eq!(
        second["error"]["data"]["wshortCode"], "WSH-RT-0525",
        "retry must be idempotency-unknown: {second}"
    );
    assert_eq!(
        word.call_count(),
        1,
        "unknown outcome must not be re-executed"
    );

    server.shutdown().await;
}

#[tokio::test]
async fn rate_limit_enforced() {
    let (server, base) = start_server().await;
    let token = pair_and_token(&base, server.pairing_code()).await;
    let client = reqwest::Client::new();
    let mut saw_429_equiv = false;
    for i in 0..45 {
        let resp = client
            .post(format!("{base}/rpc"))
            .header("Host", base.trim_start_matches("http://"))
            .header("Origin", "https://addin.example")
            .header("Authorization", format!("Bearer {token}"))
            .json(&json!({"jsonrpc":"2.0","id":i,"method":"system.ping"}))
            .send()
            .await
            .expect("rpc");
        let body: Value = resp.json().await.expect("json");
        if body.get("error").is_some() && body["error"]["code"] == -32008 {
            saw_429_equiv = true;
            break;
        }
    }
    assert!(saw_429_equiv, "expected -32008 rate limit");
    server.shutdown().await;
}

#[tokio::test]
async fn word_status_reports_unavailable_capabilities() {
    let (server, base) = start_server_with_word(
        TestWord::unavailable(),
        vec!["https://addin.example".to_owned()],
    )
    .await;
    let token = pair_and_token(&base, server.pairing_code()).await;
    let resp = rpc_call(
        &base,
        &token,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "word.status",
            "params": {}
        }),
    )
    .await;

    let result = &resp["result"];
    assert_eq!(result["available"], false);
    assert_eq!(result["host"], "desktop-com");
    assert_eq!(result["capabilities"]["document.readContext"], false);
}

#[tokio::test]
async fn word_status_reports_available_capabilities() {
    let (server, base) = start_server().await;
    let token = pair_and_token(&base, server.pairing_code()).await;
    let resp = rpc_call(
        &base,
        &token,
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "word.status",
            "params": {}
        }),
    )
    .await;

    let result = &resp["result"];
    assert_eq!(result["available"], true);
    assert_eq!(result["host"], "desktop-com");
    assert_eq!(result["capabilities"]["document.readContext"], true);
}
