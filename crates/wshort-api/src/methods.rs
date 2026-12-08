//! JSON-RPC method dispatch to `wshort-core`.

use std::sync::Arc;

use serde_json::{json, Map, Value};
use wshort_core::Core;
use wshort_domain::{CommandId, ContextField, ContextReadOptions, WShortError};

use crate::errors;
use crate::rpc::{RequestId, Response};
use crate::version;

pub struct ApiContext {
    pub core: Arc<Core>,
    pub session_id: String,
    pub server_version: String,
}

/// Caller trust class for method authorization.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caller {
    Host,
    Ui,
    Plugin,
}

fn method_allowed_for_ui(method: &str) -> bool {
    matches!(
        method,
        "initialize"
            | "system.ping"
            | "word.status"
            | "context.get"
            | "command.list"
            | "command.execute"
            | "preset.list"
            | "preset.apply"
            | "preset.remove"
            | "config.export"
            | "config.import"
            | "config.reset"
            | "shortcut.list"
            | "shortcut.set"
            | "shortcut.remove"
            | "shortcut.detectConflicts"
    )
}

fn method_allowed_for_plugin(_method: &str) -> bool {
    false
}

/// Dispatch with explicit caller authorization.
pub async fn dispatch_for_caller(
    ctx: &ApiContext,
    caller: Caller,
    id: &RequestId,
    method: &str,
    params: Value,
) -> Response {
    let allowed = match caller {
        Caller::Host => true,
        Caller::Ui => method_allowed_for_ui(method),
        Caller::Plugin => method_allowed_for_plugin(method),
    };
    if !allowed {
        return Response::failure(
            id.as_json(),
            errors::from_wshort(&WShortError::PermissionDenied {
                perm: format!("rpc.call:{method}"),
                plugin: format!("caller:{caller:?}"),
            }),
        );
    }
    let result = dispatch_inner(ctx, method, params).await;
    match result {
        Ok(value) => Response::success(id.as_json(), value),
        Err(err) => Response::failure(id.as_json(), errors::from_wshort(&err)),
    }
}

pub async fn dispatch(ctx: &ApiContext, id: &RequestId, method: &str, params: Value) -> Response {
    dispatch_for_caller(ctx, Caller::Host, id, method, params).await
}

async fn dispatch_inner(
    ctx: &ApiContext,
    method: &str,
    params: Value,
) -> Result<Value, WShortError> {
    match method {
        "initialize" => handle_initialize(ctx, params),
        "system.ping" => Ok(json!({ "pong": true })),
        "word.status" => handle_word_status(ctx),
        "context.get" => handle_context_get(ctx, params).await,
        "command.list" => handle_command_list(ctx, params),
        "command.execute" => handle_command_execute(ctx, params).await,
        "preset.list" => handle_preset_list(ctx, params).await,
        "preset.apply" => handle_preset_apply(ctx, params).await,
        "preset.remove" => handle_preset_remove(ctx, params).await,
        "config.export" => handle_config_export(ctx, params).await,
        "config.import" => handle_config_import(ctx, params).await,
        "config.reset" => handle_config_reset(ctx).await,
        "shortcut.list" => handle_shortcut_list(ctx, params),
        "shortcut.set" => handle_shortcut_set(ctx, params),
        "shortcut.remove" => handle_shortcut_remove(ctx, params),
        "shortcut.detectConflicts" => handle_shortcut_detect_conflicts(ctx, params),
        _ if wshort_core::descriptor(method).is_some() => {
            handle_document_op(ctx, method, params).await
        }
        _ => Err(WShortError::MethodNotFound {
            method: method.to_owned(),
        }),
    }
}

fn handle_initialize(ctx: &ApiContext, params: Value) -> Result<Value, WShortError> {
    let obj = params
        .as_object()
        .ok_or_else(|| WShortError::InvalidParams {
            method: "initialize".to_owned(),
            detail: "params must be an object".to_owned(),
        })?;
    let protocol_version = obj
        .get("protocolVersion")
        .and_then(Value::as_str)
        .ok_or_else(|| WShortError::InvalidParams {
            method: "initialize".to_owned(),
            detail: "protocolVersion is required".to_owned(),
        })?;
    version::check_protocol_version(protocol_version).map_err(|_| {
        WShortError::ApiVersionMismatch {
            plugin: "client".to_owned(),
            found: 0,
            required: version::PROTOCOL_VERSION.to_owned(),
        }
    })?;
    // Note: the above maps to ApiVersionMismatch; we also want -32010. errors.rs maps ApiVersionMismatch -> UNSUPPORTED_PROTOCOL. Good.

    let caps = ctx.core.capabilities();
    let capabilities: Map<String, Value> = caps
        .to_map()
        .into_iter()
        .map(|(k, v)| (k.to_owned(), Value::Bool(v)))
        .collect();

    Ok(json!({
        "serverVersion": ctx.server_version,
        "protocolVersion": version::PROTOCOL_VERSION,
        "sessionId": ctx.session_id,
        "capabilities": Value::Object(capabilities),
        "limits": {
            "maxPayloadBytes": crate::limits::MAX_PAYLOAD_BYTES,
            "requestTimeoutMs": wshort_core::DEFAULT_REQUEST_TIMEOUT.as_millis() as u64,
        }
    }))
}

async fn handle_context_get(ctx: &ApiContext, params: Value) -> Result<Value, WShortError> {
    let principal = wshort_core::Principal::desktop();
    let opts = parse_context_read_options(params)?;
    let context = ctx.core.read_context(&principal, opts).await?;
    serde_json::to_value(context).map_err(|e| WShortError::Internal {
        message: format!("serialize context: {e}"),
    })
}

fn parse_context_read_options(params: Value) -> Result<ContextReadOptions, WShortError> {
    let obj = match params {
        Value::Null => {
            return Ok(ContextReadOptions {
                max_preview_bytes: ContextReadOptions::DEFAULT_MAX_PREVIEW_BYTES,
                fields: None,
            })
        }
        Value::Object(o) => o,
        _ => {
            return Err(WShortError::InvalidParams {
                method: "context.get".to_owned(),
                detail: "params must be an object".to_owned(),
            })
        }
    };
    let max_preview_bytes = match obj.get("maxPreviewBytes") {
        None | Some(Value::Null) => ContextReadOptions::DEFAULT_MAX_PREVIEW_BYTES,
        Some(Value::Number(n)) => n.as_u64().ok_or_else(|| WShortError::InvalidParams {
            method: "context.get".to_owned(),
            detail: "maxPreviewBytes must be a positive integer".to_owned(),
        })? as usize,
        Some(_) => {
            return Err(WShortError::InvalidParams {
                method: "context.get".to_owned(),
                detail: "maxPreviewBytes must be a positive integer".to_owned(),
            })
        }
    };
    let fields = match obj.get("fields") {
        None | Some(Value::Null) => None,
        Some(Value::Array(arr)) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                let s = item.as_str().ok_or_else(|| WShortError::InvalidParams {
                    method: "context.get".to_owned(),
                    detail: "fields items must be strings".to_owned(),
                })?;
                let field = match s {
                    "document" => ContextField::Document,
                    "selection" => ContextField::Selection,
                    "cursor" => ContextField::Cursor,
                    other => {
                        return Err(WShortError::InvalidParams {
                            method: "context.get".to_owned(),
                            detail: format!("unknown context field '{other}'"),
                        })
                    }
                };
                if !out.contains(&field) {
                    out.push(field);
                }
            }
            Some(out)
        }
        Some(_) => {
            return Err(WShortError::InvalidParams {
                method: "context.get".to_owned(),
                detail: "fields must be an array".to_owned(),
            })
        }
    };
    Ok(ContextReadOptions {
        fields,
        max_preview_bytes,
    })
}

fn handle_command_list(ctx: &ApiContext, params: Value) -> Result<Value, WShortError> {
    let category = match params {
        Value::Null => None,
        Value::Object(ref obj) => match obj.get("category") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => Some(parse_command_category(s)?),
            Some(_) => {
                return Err(WShortError::InvalidParams {
                    method: "command.list".to_owned(),
                    detail: "category must be a string".to_owned(),
                })
            }
        },
        _ => {
            return Err(WShortError::InvalidParams {
                method: "command.list".to_owned(),
                detail: "params must be an object".to_owned(),
            })
        }
    };
    let commands = ctx.core.commands_by_category(category);
    serde_json::to_value(commands).map_err(|e| WShortError::Internal {
        message: format!("serialize commands: {e}"),
    })
}

fn parse_command_category(s: &str) -> Result<wshort_domain::CommandCategory, WShortError> {
    match s {
        "format" => Ok(wshort_domain::CommandCategory::Format),
        "insert" => Ok(wshort_domain::CommandCategory::Insert),
        "reference" => Ok(wshort_domain::CommandCategory::Reference),
        "layout" => Ok(wshort_domain::CommandCategory::Layout),
        "plugin" => Ok(wshort_domain::CommandCategory::Plugin),
        "system" => Ok(wshort_domain::CommandCategory::System),
        other => Err(WShortError::InvalidParams {
            method: "command.list".to_owned(),
            detail: format!("unknown category '{other}'"),
        }),
    }
}

async fn handle_command_execute(ctx: &ApiContext, params: Value) -> Result<Value, WShortError> {
    let obj = params
        .as_object()
        .ok_or_else(|| WShortError::InvalidParams {
            method: "command.execute".to_owned(),
            detail: "params must be an object".to_owned(),
        })?;
    let id = obj
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| WShortError::InvalidParams {
            method: "command.execute".to_owned(),
            detail: "id is required".to_owned(),
        })?;
    let command_id = CommandId::parse(id).map_err(|e| WShortError::InvalidParams {
        method: "command.execute".to_owned(),
        detail: e.to_string(),
    })?;
    let command_params = obj.get("params").cloned().unwrap_or(Value::Null);
    let idempotency_key = obj.get("idempotencyKey").and_then(Value::as_str);
    let principal = wshort_core::Principal::desktop();
    let result = ctx
        .core
        .execute_command(&principal, &command_id, command_params, idempotency_key)
        .await?;
    serde_json::to_value(result).map_err(|e| WShortError::Internal {
        message: format!("serialize result: {e}"),
    })
}

async fn handle_document_op(
    ctx: &ApiContext,
    method: &str,
    params: Value,
) -> Result<Value, WShortError> {
    let mut obj = params
        .as_object()
        .cloned()
        .ok_or_else(|| WShortError::InvalidParams {
            method: method.to_owned(),
            detail: "params must be an object".to_owned(),
        })?;
    let idempotency_key = obj
        .remove("idempotencyKey")
        .and_then(|v| v.as_str().map(ToOwned::to_owned));
    let cleaned = Value::Object(obj);
    let principal = wshort_core::Principal::desktop();
    let result = ctx
        .core
        .execute_document_op(&principal, method, cleaned, idempotency_key.as_deref())
        .await?;
    serde_json::to_value(result).map_err(|e| WShortError::Internal {
        message: format!("serialize result: {e}"),
    })
}

async fn handle_preset_list(ctx: &ApiContext, _params: Value) -> Result<Value, WShortError> {
    let principal = wshort_core::Principal::desktop();
    let presets = ctx.core.list_presets(&principal).await?;
    serde_json::to_value(presets).map_err(|e| WShortError::Internal {
        message: format!("serialize presets: {e}"),
    })
}

async fn handle_preset_apply(ctx: &ApiContext, params: Value) -> Result<Value, WShortError> {
    let obj = params
        .as_object()
        .ok_or_else(|| WShortError::InvalidParams {
            method: "preset.apply".to_owned(),
            detail: "params must be an object".to_owned(),
        })?;
    let id = obj
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| WShortError::InvalidParams {
            method: "preset.apply".to_owned(),
            detail: "id is required".to_owned(),
        })?;
    let idempotency_key = obj.get("idempotencyKey").and_then(Value::as_str);
    let principal = wshort_core::Principal::desktop();
    let result = ctx
        .core
        .apply_preset(&principal, id, idempotency_key)
        .await?;
    serde_json::to_value(result).map_err(|e| WShortError::Internal {
        message: format!("serialize result: {e}"),
    })
}

async fn handle_config_export(ctx: &ApiContext, params: Value) -> Result<Value, WShortError> {
    let include_plugins = match params {
        Value::Null => false,
        Value::Object(ref obj) => match obj.get("includePlugins") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(b)) => *b,
            Some(_) => {
                return Err(WShortError::InvalidParams {
                    method: "config.export".to_owned(),
                    detail: "includePlugins must be a boolean".to_owned(),
                })
            }
        },
        _ => {
            return Err(WShortError::InvalidParams {
                method: "config.export".to_owned(),
                detail: "params must be an object".to_owned(),
            })
        }
    };
    let principal = wshort_core::Principal::desktop();
    let out = ctx.core.export_config(&principal, include_plugins).await?;
    serde_json::to_value(out).map_err(|e| WShortError::Internal {
        message: format!("serialize export: {e}"),
    })
}

async fn handle_config_import(ctx: &ApiContext, params: Value) -> Result<Value, WShortError> {
    let obj = params
        .as_object()
        .ok_or_else(|| WShortError::InvalidParams {
            method: "config.import".to_owned(),
            detail: "params must be an object".to_owned(),
        })?;
    let blob_base64 = obj
        .get("blobBase64")
        .and_then(Value::as_str)
        .ok_or_else(|| WShortError::InvalidParams {
            method: "config.import".to_owned(),
            detail: "blobBase64 is required".to_owned(),
        })?;
    let dry_run = match obj.get("dryRun") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => {
            return Err(WShortError::InvalidParams {
                method: "config.import".to_owned(),
                detail: "dryRun must be a boolean".to_owned(),
            })
        }
    };
    let principal = wshort_core::Principal::desktop();
    let out = ctx
        .core
        .import_config(&principal, blob_base64, dry_run)
        .await?;
    serde_json::to_value(out).map_err(|e| WShortError::Internal {
        message: format!("serialize import: {e}"),
    })
}

fn handle_shortcut_list(ctx: &ApiContext, params: Value) -> Result<Value, WShortError> {
    let include_disabled = match params {
        Value::Null => false,
        Value::Object(ref obj) => match obj.get("includeDisabled") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(b)) => *b,
            Some(_) => {
                return Err(WShortError::InvalidParams {
                    method: "shortcut.list".to_owned(),
                    detail: "includeDisabled must be a boolean".to_owned(),
                })
            }
        },
        _ => {
            return Err(WShortError::InvalidParams {
                method: "shortcut.list".to_owned(),
                detail: "params must be an object".to_owned(),
            })
        }
    };
    let principal = wshort_core::Principal::desktop();
    let bindings = ctx.core.list_shortcuts(&principal, include_disabled)?;
    serde_json::to_value(bindings).map_err(|e| WShortError::Internal {
        message: format!("serialize bindings: {e}"),
    })
}

fn handle_shortcut_set(ctx: &ApiContext, params: Value) -> Result<Value, WShortError> {
    let obj = params
        .as_object()
        .ok_or_else(|| WShortError::InvalidParams {
            method: "shortcut.set".to_owned(),
            detail: "params must be an object".to_owned(),
        })?;
    let binding_val = obj
        .get("binding")
        .cloned()
        .ok_or_else(|| WShortError::InvalidParams {
            method: "shortcut.set".to_owned(),
            detail: "binding is required".to_owned(),
        })?;
    let binding: wshort_domain::ShortcutBinding =
        serde_json::from_value(binding_val).map_err(|e| WShortError::InvalidParams {
            method: "shortcut.set".to_owned(),
            detail: format!("invalid binding: {e}"),
        })?;
    let principal = wshort_core::Principal::desktop();
    let (binding, conflicts) = ctx.core.set_shortcut(&principal, binding)?;
    Ok(serde_json::json!({ "binding": binding, "conflicts": conflicts }))
}

fn handle_shortcut_remove(ctx: &ApiContext, params: Value) -> Result<Value, WShortError> {
    let obj = params
        .as_object()
        .ok_or_else(|| WShortError::InvalidParams {
            method: "shortcut.remove".to_owned(),
            detail: "params must be an object".to_owned(),
        })?;
    let id = obj
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| WShortError::InvalidParams {
            method: "shortcut.remove".to_owned(),
            detail: "id is required".to_owned(),
        })?;
    let principal = wshort_core::Principal::desktop();
    ctx.core.remove_shortcut(&principal, id)?;
    Ok(serde_json::json!({}))
}

fn handle_shortcut_detect_conflicts(ctx: &ApiContext, params: Value) -> Result<Value, WShortError> {
    let bindings = match params {
        Value::Null => None,
        Value::Object(ref obj) => {
            // probeOs accepted but ignored in Phase D
            match obj.get("bindings") {
                None | Some(Value::Null) => None,
                Some(v) => Some(
                    serde_json::from_value::<Vec<wshort_domain::ShortcutBinding>>(v.clone())
                        .map_err(|e| WShortError::InvalidParams {
                            method: "shortcut.detectConflicts".to_owned(),
                            detail: format!("invalid bindings: {e}"),
                        })?,
                ),
            }
        }
        _ => {
            return Err(WShortError::InvalidParams {
                method: "shortcut.detectConflicts".to_owned(),
                detail: "params must be an object".to_owned(),
            })
        }
    };
    let principal = wshort_core::Principal::desktop();
    let conflicts = ctx.core.detect_shortcut_conflicts(&principal, bindings)?;
    serde_json::to_value(conflicts).map_err(|e| WShortError::Internal {
        message: format!("serialize conflicts: {e}"),
    })
}

async fn handle_preset_remove(ctx: &ApiContext, params: Value) -> Result<Value, WShortError> {
    let obj = params
        .as_object()
        .ok_or_else(|| WShortError::InvalidParams {
            method: "preset.remove".to_owned(),
            detail: "params must be an object".to_owned(),
        })?;
    let id = obj
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| WShortError::InvalidParams {
            method: "preset.remove".to_owned(),
            detail: "id is required".to_owned(),
        })?;
    let principal = wshort_core::Principal::desktop();
    let deleted = ctx.core.remove_preset(&principal, id).await?;
    Ok(serde_json::json!({ "deleted": deleted }))
}

async fn handle_config_reset(ctx: &ApiContext) -> Result<Value, WShortError> {
    let principal = wshort_core::Principal::desktop();
    ctx.core.reset_config(&principal).await?;
    Ok(serde_json::json!({ "ok": true }))
}

fn handle_word_status(ctx: &ApiContext) -> Result<Value, WShortError> {
    let caps = ctx.core.capabilities();
    let available = caps.supports(wshort_domain::Capability::DocumentReadContext);
    Ok(json!({
        "available": available,
        "host": "desktop-com",
        "capabilities": caps.to_map(),
    }))
}
