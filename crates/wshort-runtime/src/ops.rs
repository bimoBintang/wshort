//! `deno_core` ops exposed to plugin JavaScript.

use std::cell::RefCell;
use std::rc::Rc;

use deno_core::{op2, OpState};
use serde_json::Value;

use crate::context::{HostMethod, PluginContext, PluginPhase};
use crate::protocol::{RpcRequest, RpcResponse};

#[op2(fast)]
pub fn op_wshort_log(state: Rc<RefCell<OpState>>, level: u32, #[string] message: &str) {
    let (budget, plugin_id) = {
        let Ok(state) = state.try_borrow() else {
            return;
        };
        let Some(context) = state.try_borrow::<PluginContext>() else {
            return;
        };
        (context.log_budget.clone(), context.id.to_string())
    };
    if !budget.allow(message.len()) {
        let dropped = budget.dropped();
        // Rate-limit the warning itself: first drop and then every 1024 drops.
        if dropped == 1 || dropped % 1024 == 0 {
            tracing::warn!(
                target: "wshort.plugin",
                plugin = %plugin_id,
                dropped,
                "plugin log lines dropped by rate limit"
            );
        }
        return;
    }

    match level {
        1 => tracing::warn!(target: "wshort.plugin", plugin = %plugin_id, "{}", message),
        2 => tracing::error!(target: "wshort.plugin", plugin = %plugin_id, "{}", message),
        _ => tracing::info!(target: "wshort.plugin", plugin = %plugin_id, "{}", message),
    }
}

#[op2]
#[serde]
pub async fn op_wshort_rpc(
    state: Rc<RefCell<OpState>>,
    #[serde] request: RpcRequest,
) -> RpcResponse {
    let context = {
        let Ok(state) = state.try_borrow() else {
            return RpcResponse::error("WSH-RT-0501", "op state is already borrowed");
        };
        state.try_borrow::<PluginContext>().cloned()
    };
    let Some(context) = context else {
        return RpcResponse::error("WSH-RT-0504", "plugin context is missing");
    };

    let Some(descriptor) = HostMethod::parse(&request.method) else {
        return RpcResponse::error(
            "WSH-RT-0509",
            format!("unknown host method: {}", request.method),
        );
    };
    if *context.cancel.borrow() {
        return RpcResponse::error("WSH-RT-0502", "plugin runtime terminated");
    }
    if let Some(permission) = descriptor.permission {
        if !context.permissions.allows(permission) {
            return RpcResponse::error(
                "WSH-SEC-0703",
                format!(
                    "permission denied for {permission:?} (plugin {})",
                    context.id
                ),
            );
        }
    }
    if context.phase() == PluginPhase::Deactivating && !descriptor.allowed_in_deactivate {
        return RpcResponse::error(
            "WSH-SEC-0703",
            format!(
                "method {} is not allowed during deactivation (plugin {})",
                request.method, context.id
            ),
        );
    }

    let context_for_task = context.clone();
    let method = descriptor.method;
    const MAX_PARAMS_BYTES: usize = 256 * 1024;
    if request.params.len() > MAX_PARAMS_BYTES {
        return RpcResponse::error("WSH-RT-0501", "params exceed size limit");
    }
    let params = match serde_json::from_str::<Value>(&request.params) {
        Ok(value) => value,
        Err(error) => {
            return RpcResponse::error("WSH-RT-0501", format!("invalid params JSON: {error}"));
        }
    };
    let method_name = request.method;
    let work = async move {
        if *context_for_task.cancel.borrow() {
            return Err(wshort_domain::WShortError::RuntimeTerminated {
                plugin: context_for_task.id.to_string(),
                reason: "plugin runtime terminated before host dispatch".to_owned(),
            });
        }
        if matches!(
            method,
            HostMethod::PluginStateGet | HostMethod::PluginStateSet | HostMethod::PluginStateDelete
        ) {
            let _serial = context_for_task.state_serial.lock().await;
            if !context_for_task.state_quota.check_rate() {
                return Err(wshort_domain::WShortError::PluginStateQuotaExceeded {
                    plugin: context_for_task.id.to_string(),
                    detail: "500 operations per rolling 60 seconds".to_owned(),
                });
            }
            let key = state_key(&params, &context_for_task.id)?;
            let value = if method == HostMethod::PluginStateSet {
                params.get("value").cloned()
            } else {
                None
            };
            if let Some(value) = &value {
                if let Err(detail) = context_for_task.state_quota.check_set(&key, value) {
                    return Err(wshort_domain::WShortError::PluginStateQuotaExceeded {
                        plugin: context_for_task.id.to_string(),
                        detail,
                    });
                }
            }
            let result = context_for_task
                .host
                .call(
                    context_for_task.id.clone(),
                    context_for_task.permissions.clone(),
                    method,
                    params,
                )
                .await;
            if result.is_ok() {
                if let Some(value) = value {
                    context_for_task.state_quota.commit_set(key.clone(), &value);
                }
                if method == HostMethod::PluginStateDelete {
                    context_for_task.state_quota.commit_delete(&key);
                }
            }
            result
        } else if matches!(
            method,
            HostMethod::CacheGet
                | HostMethod::CacheSet
                | HostMethod::CacheDelete
                | HostMethod::CacheClear
        ) {
            let _serial = context_for_task.state_serial.lock().await;
            if !context_for_task.cache_quota.check_rate() {
                return Err(wshort_domain::WShortError::PluginStateQuotaExceeded {
                    plugin: context_for_task.id.to_string(),
                    detail: "500 cache operations per rolling 60 seconds".to_owned(),
                });
            }
            let require_key = !matches!(method, HostMethod::CacheClear);
            let cache_key = cache_quota_key(&params, &context_for_task.id, require_key)?;
            let value = if method == HostMethod::CacheSet {
                params.get("value").cloned()
            } else {
                None
            };
            if let Some(value) = &value {
                if let Err(detail) = context_for_task.cache_quota.check_set(&cache_key, value) {
                    return Err(wshort_domain::WShortError::PluginStateQuotaExceeded {
                        plugin: context_for_task.id.to_string(),
                        detail,
                    });
                }
            }
            let result = context_for_task
                .host
                .call(
                    context_for_task.id.clone(),
                    context_for_task.permissions.clone(),
                    method,
                    params,
                )
                .await;
            if result.is_ok() {
                match method {
                    HostMethod::CacheSet => {
                        if let Some(value) = value {
                            context_for_task
                                .cache_quota
                                .commit_set(cache_key.clone(), &value);
                        }
                    }
                    HostMethod::CacheDelete => {
                        context_for_task.cache_quota.commit_delete(&cache_key);
                    }
                    HostMethod::CacheClear => {
                        context_for_task.cache_quota.commit_clear();
                    }
                    _ => {}
                }
            }
            result
        } else {
            context_for_task
                .host
                .call(
                    context_for_task.id.clone(),
                    context_for_task.permissions.clone(),
                    method,
                    params,
                )
                .await
        }
    };

    let mut cancel = context.cancel.clone();
    let response = context.host_tasks.spawn(&context.host_runtime, work);
    if *cancel.borrow() {
        return RpcResponse::error(
            "WSH-RT-0502",
            format!("plugin runtime terminated; host operation {method_name} may still complete"),
        );
    }
    tokio::select! {
        result = response => match result {
            Ok(Ok(value)) => RpcResponse::ok(value),
            Ok(Err(error)) => RpcResponse::error(error.code(), error.to_string()),
            Err(_) => RpcResponse::error("WSH-RT-0501", "host operation task exited without a response"),
        },
        _ = cancel.changed() => RpcResponse::error("WSH-RT-0502", format!("plugin runtime terminated; host operation {method_name} may still complete")),
    }
}

fn state_key(
    params: &Value,
    plugin: &crate::context::PluginId,
) -> Result<String, wshort_domain::WShortError> {
    params
        .get("key")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| wshort_domain::WShortError::PluginStateQuotaExceeded {
            plugin: plugin.to_string(),
            detail: "plugin.state.* requires a non-empty key".to_owned(),
        })
}

fn cache_quota_key(
    params: &Value,
    plugin: &crate::context::PluginId,
    require_key: bool,
) -> Result<String, wshort_domain::WShortError> {
    let namespace = params
        .get("namespace")
        .and_then(Value::as_str)
        .unwrap_or("");
    let key = params.get("key").and_then(Value::as_str).unwrap_or("");
    validate_cache_segment("namespace", namespace, plugin)?;
    if require_key {
        validate_cache_segment("key", key, plugin)?;
    }
    Ok(format!("{namespace}\0{key}"))
}

/// Validate a plugin-supplied cache namespace/key segment.
///
/// Rules (per production hardening): non-empty, max 128 chars, no NUL/control chars,
/// and only ASCII alnum/`._:-` to keep storage keys predictable.
fn validate_cache_segment(
    field: &str,
    value: &str,
    plugin: &crate::context::PluginId,
) -> Result<(), wshort_domain::WShortError> {
    let ok = !value.is_empty()
        && value.len() <= 128
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '-'));
    if ok {
        return Ok(());
    }
    Err(wshort_domain::WShortError::InvalidParams {
        method: format!("cache.{field}"),
        detail: format!(
            "plugin {} supplied invalid cache {field}: must be 1..=128 chars of ASCII alnum/._:-",
            plugin
        ),
    })
}
