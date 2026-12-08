#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/mod.rs"]
mod support;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use wshort_api::ApiServer;
use wshort_core::{Core, PortFuture, SettingsPort};
use wshort_domain::{ConfigDiff, ExportOutcome, ImportOutcome, ImportValidation, Preset};

use support::{TestClock, TestWord};

#[derive(Debug)]
struct FakeSettings {
    apply_calls: AtomicUsize,
}

impl FakeSettings {
    fn new() -> Self {
        Self {
            apply_calls: AtomicUsize::new(0),
        }
    }
}

impl SettingsPort for FakeSettings {
    fn list_presets(&self) -> PortFuture<'_, Vec<Preset>> {
        Box::pin(async {
            Ok(vec![Preset {
                id: "p1".into(),
                name: "Preset 1".into(),
                description: Some("desc".into()),
                config_patch: json!({"general":{"theme":"dark"}}),
                bindings: vec![],
            }])
        })
    }

    fn get_preset(&self, id: &str) -> PortFuture<'_, Preset> {
        let id = id.to_owned();
        Box::pin(async move {
            if id != "p1" {
                return Err(wshort_domain::WShortError::InvalidParams {
                    method: "preset.get".to_owned(),
                    detail: format!("unknown preset '{id}'"),
                });
            }
            Ok(Preset {
                id,
                name: "Preset 1".into(),
                description: None,
                config_patch: json!({}),
                bindings: vec![],
            })
        })
    }

    fn apply_preset(&self, _preset: &Preset) -> PortFuture<'_, ()> {
        self.apply_calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Ok(()) })
    }

    fn delete_preset(&self, id: &str) -> PortFuture<'_, bool> {
        let ok = id == "p1";
        Box::pin(async move { Ok(ok) })
    }

    fn export_config(&self, include_plugins: bool) -> PortFuture<'_, ExportOutcome> {
        Box::pin(async move {
            let blob = if include_plugins {
                "cGx1Z2lucw=="
            } else {
                "bm8tcGx1Z2lucw=="
            };
            Ok(ExportOutcome {
                blob_base64: blob.into(),
            })
        })
    }

    fn import_config(&self, blob_base64: &str, dry_run: bool) -> PortFuture<'_, ImportOutcome> {
        let blob = blob_base64.to_owned();
        Box::pin(async move {
            if blob == "bad" {
                return Err(wshort_domain::WShortError::InvalidParams {
                    method: "config.import".to_owned(),
                    detail: "invalid base64".to_owned(),
                });
            }
            Ok(ImportOutcome {
                diff: ConfigDiff {
                    changed_keys: vec!["general.theme".into()],
                    added_bindings: 0,
                    removed_bindings: 0,
                },
                validation: ImportValidation {
                    ok: true,
                    errors: vec![],
                    warnings: vec![],
                },
                applied: Some(!dry_run),
            })
        })
    }

    fn reset_config(&self) -> PortFuture<'_, ()> {
        Box::pin(async { Ok(()) })
    }
}

async fn start() -> (ApiServer, String, Arc<FakeSettings>) {
    let word = Arc::new(TestWord::new());
    let clock = Arc::new(TestClock::new(0));
    let mut core = Core::new(word, clock);
    core.register_builtins().unwrap();
    let settings = Arc::new(FakeSettings::new());
    let core = Arc::new(core.with_settings(settings.clone()));
    let server = ApiServer::bind(
        core,
        0,
        vec!["https://addin.example".to_owned()],
        Duration::from_secs(3600),
    )
    .await
    .expect("bind");
    let base = format!("http://{}", server.local_addr());
    (server, base, settings)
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
async fn context_get_supports_fields_and_max_preview_bytes() {
    let (server, base, _s) = start().await;
    let token = pair_and_token(&base, server.pairing_code()).await;
    let resp = rpc_call(
        &base,
        &token,
        json!({"jsonrpc":"2.0","id":1,"method":"context.get","params":{"fields":["selection"],"maxPreviewBytes":5}}),
    )
    .await;
    assert!(resp["error"].is_null(), "resp: {resp}");
    let r = &resp["result"];
    assert_eq!(r["document"]["name"], ""); // filtered
    assert!(r["selection"]["textPreview"].as_str().unwrap().len() <= 5);
    assert!(r["cursor"].is_null());
    server.shutdown().await;
}

#[tokio::test]
async fn command_list_filters_by_category() {
    let (server, base, _s) = start().await;
    let token = pair_and_token(&base, server.pairing_code()).await;
    let resp = rpc_call(
        &base,
        &token,
        json!({"jsonrpc":"2.0","id":1,"method":"command.list","params":{"category":"format"}}),
    )
    .await;
    assert!(resp["error"].is_null(), "resp: {resp}");
    let arr = resp["result"].as_array().unwrap();
    assert!(!arr.is_empty());
    assert!(arr.iter().all(|c| c["category"] == "format"));
    server.shutdown().await;
}

#[tokio::test]
async fn preset_list_apply_and_replay() {
    let (server, base, settings) = start().await;
    let token = pair_and_token(&base, server.pairing_code()).await;

    let list = rpc_call(
        &base,
        &token,
        json!({"jsonrpc":"2.0","id":1,"method":"preset.list","params":{}}),
    )
    .await;
    assert!(list["error"].is_null(), "resp: {list}");
    assert_eq!(list["result"][0]["id"], "p1");

    let req = json!({"jsonrpc":"2.0","id":2,"method":"preset.apply","params":{"id":"p1","idempotencyKey":"idem-preset-0001"}});
    let first = rpc_call(&base, &token, req.clone()).await;
    assert_eq!(first["result"]["ok"], true, "resp: {first}");
    assert_eq!(first["result"]["replayed"], false);
    let second = rpc_call(&base, &token, req).await;
    assert_eq!(second["result"]["replayed"], true);
    assert_eq!(settings.apply_calls.load(Ordering::SeqCst), 1);
    server.shutdown().await;
}

#[tokio::test]
async fn config_export_import_dry_run_and_invalid() {
    let (server, base, _s) = start().await;
    let token = pair_and_token(&base, server.pairing_code()).await;

    let exp = rpc_call(
        &base,
        &token,
        json!({"jsonrpc":"2.0","id":1,"method":"config.export","params":{"includePlugins":false}}),
    )
    .await;
    assert!(exp["error"].is_null(), "resp: {exp}");
    assert_eq!(exp["result"]["blobBase64"], "bm8tcGx1Z2lucw==");

    let dry = rpc_call(&base, &token, json!({"jsonrpc":"2.0","id":2,"method":"config.import","params":{"blobBase64":"ok","dryRun":true}})).await;
    assert!(dry["error"].is_null(), "resp: {dry}");
    assert_eq!(dry["result"]["applied"], false);
    assert_eq!(dry["result"]["diff"]["changedKeys"][0], "general.theme");

    let bad = rpc_call(&base, &token, json!({"jsonrpc":"2.0","id":3,"method":"config.import","params":{"blobBase64":"bad","dryRun":true}})).await;
    assert_eq!(bad["error"]["code"], -32602);
    server.shutdown().await;
}

async fn start_no_settings() -> (ApiServer, String) {
    let word = Arc::new(TestWord::new());
    let clock = Arc::new(TestClock::new(0));
    let mut core = Core::new(word, clock);
    core.register_builtins().unwrap();
    let core = Arc::new(core);
    let server = ApiServer::bind(
        core,
        0,
        vec!["https://addin.example".to_owned()],
        Duration::from_secs(3600),
    )
    .await
    .expect("bind");
    let base = format!("http://{}", server.local_addr());
    (server, base)
}

#[tokio::test]
async fn preset_apply_requires_idempotency_key() {
    let (server, base, _s) = start().await;
    let token = pair_and_token(&base, server.pairing_code()).await;
    let resp = rpc_call(
        &base,
        &token,
        json!({"jsonrpc":"2.0","id":1,"method":"preset.apply","params":{"id":"p1"}}),
    )
    .await;
    assert_eq!(resp["error"]["code"], -32602);
    assert_eq!(resp["error"]["data"]["wshortCode"], "WSH-RT-0521");
    server.shutdown().await;
}

#[tokio::test]
async fn preset_list_fails_without_settings_port() {
    let (server, base) = start_no_settings().await;
    let token = pair_and_token(&base, server.pairing_code()).await;
    let resp = rpc_call(
        &base,
        &token,
        json!({"jsonrpc":"2.0","id":1,"method":"preset.list","params":{}}),
    )
    .await;
    assert_eq!(resp["error"]["code"], -32004);
    assert_eq!(resp["error"]["data"]["wshortCode"], "WSH-SYS-0805");
    server.shutdown().await;
}

#[tokio::test]
async fn command_execute_runs_registered_builtin() {
    let (server, base, _s) = start().await;
    let token = pair_and_token(&base, server.pairing_code()).await;
    let resp = rpc_call(
        &base,
        &token,
        json!({"jsonrpc":"2.0","id":1,"method":"command.execute","params":{"id":"format.heading1","idempotencyKey":"idem-cmd-0001"}}),
    )
    .await;
    assert!(resp["error"].is_null(), "resp: {resp}");
    assert_eq!(resp["result"]["ok"], true);
    assert_eq!(resp["result"]["replayed"], false);
    server.shutdown().await;
}

#[tokio::test]
async fn shortcut_set_list_detect_remove() {
    let (server, base, _s) = start().await;
    let token = pair_and_token(&base, server.pairing_code()).await;

    let set = rpc_call(&base, &token, json!({"jsonrpc":"2.0","id":1,"method":"shortcut.set","params":{"binding":{"chord":"Ctrl+Alt+1","command":"format.heading1","scope":"application"}}})).await;
    assert!(set["error"].is_null(), "resp: {set}");
    assert_eq!(set["result"]["binding"]["command"], "format.heading1");
    assert!(set["result"]["conflicts"].as_array().unwrap().is_empty());

    let list = rpc_call(
        &base,
        &token,
        json!({"jsonrpc":"2.0","id":2,"method":"shortcut.list","params":{}}),
    )
    .await;
    assert_eq!(list["result"].as_array().unwrap().len(), 1);

    let conflict = rpc_call(&base, &token, json!({"jsonrpc":"2.0","id":3,"method":"shortcut.detectConflicts","params":{"bindings":[{"chord":"Ctrl+Alt+1","command":"a"},{"chord":"Ctrl+Alt+1","command":"b"}]}})).await;
    assert_eq!(conflict["result"].as_array().unwrap().len(), 2);

    let rm = rpc_call(&base, &token, json!({"jsonrpc":"2.0","id":4,"method":"shortcut.remove","params":{"id": set["result"]["binding"]["id"]}})).await;
    assert!(rm["error"].is_null(), "resp: {rm}");
    let list2 = rpc_call(
        &base,
        &token,
        json!({"jsonrpc":"2.0","id":5,"method":"shortcut.list","params":{}}),
    )
    .await;
    assert_eq!(list2["result"].as_array().unwrap().len(), 0);
    server.shutdown().await;
}
