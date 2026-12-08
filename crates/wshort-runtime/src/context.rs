//! Plugin identity, host grants, and host-owned operation tracking.

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::runtime::Handle;
use tokio::sync::{oneshot, watch, Notify};

use wshort_domain::WShortError;

/// Stable identity of a plugin runtime. Never accepted from plugin JavaScript.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PluginId(String);

impl PluginId {
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PluginId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl From<String> for PluginId {
    fn from(value: String) -> Self {
        Self(value)
    }
}
impl From<&str> for PluginId {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HostPermission {
    PluginState,
    SettingsRead,
    SettingsWrite,
}

/// Immutable grants supplied by trusted host configuration or user consent.
#[derive(Clone, Debug, Default)]
pub struct PermissionSet {
    grants: std::collections::HashSet<HostPermission>,
}

impl PermissionSet {
    #[must_use]
    pub fn from_host_grants(grants: impl IntoIterator<Item = HostPermission>) -> Self {
        Self {
            grants: grants.into_iter().collect(),
        }
    }
    #[must_use]
    pub fn allows(&self, permission: HostPermission) -> bool {
        self.grants.contains(&permission)
    }
}

/// Typed host methods. Parsing, permission checks, and dispatch share this table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HostMethod {
    HostEcho,
    HostPing,
    PluginStateGet,
    PluginStateSet,
    PluginStateDelete,
    SettingsGet,
    SettingsSet,
    CacheGet,
    CacheSet,
    CacheDelete,
    CacheClear,
}

#[derive(Clone, Copy, Debug)]
pub struct HostMethodDescriptor {
    pub method: HostMethod,
    pub wire_name: &'static str,
    pub permission: Option<HostPermission>,
    pub allowed_in_deactivate: bool,
}

pub const HOST_METHODS: &[HostMethodDescriptor] = &[
    HostMethodDescriptor {
        method: HostMethod::HostEcho,
        wire_name: "host.echo",
        permission: None,
        allowed_in_deactivate: false,
    },
    HostMethodDescriptor {
        method: HostMethod::HostPing,
        wire_name: "host.ping",
        permission: None,
        allowed_in_deactivate: false,
    },
    HostMethodDescriptor {
        method: HostMethod::PluginStateGet,
        wire_name: "plugin.state.get",
        permission: Some(HostPermission::PluginState),
        allowed_in_deactivate: true,
    },
    HostMethodDescriptor {
        method: HostMethod::PluginStateSet,
        wire_name: "plugin.state.set",
        permission: Some(HostPermission::PluginState),
        allowed_in_deactivate: true,
    },
    HostMethodDescriptor {
        method: HostMethod::PluginStateDelete,
        wire_name: "plugin.state.delete",
        permission: Some(HostPermission::PluginState),
        allowed_in_deactivate: true,
    },
    HostMethodDescriptor {
        method: HostMethod::SettingsGet,
        wire_name: "settings.get",
        permission: Some(HostPermission::SettingsRead),
        allowed_in_deactivate: false,
    },
    HostMethodDescriptor {
        method: HostMethod::SettingsSet,
        wire_name: "settings.set",
        permission: Some(HostPermission::SettingsWrite),
        allowed_in_deactivate: false,
    },
    HostMethodDescriptor {
        method: HostMethod::CacheGet,
        wire_name: "cache.get",
        permission: Some(HostPermission::PluginState),
        allowed_in_deactivate: true,
    },
    HostMethodDescriptor {
        method: HostMethod::CacheSet,
        wire_name: "cache.set",
        permission: Some(HostPermission::PluginState),
        allowed_in_deactivate: true,
    },
    HostMethodDescriptor {
        method: HostMethod::CacheDelete,
        wire_name: "cache.delete",
        permission: Some(HostPermission::PluginState),
        allowed_in_deactivate: true,
    },
    HostMethodDescriptor {
        method: HostMethod::CacheClear,
        wire_name: "cache.clear",
        permission: Some(HostPermission::PluginState),
        allowed_in_deactivate: true,
    },
];

impl HostMethod {
    pub fn parse(name: &str) -> Option<&'static HostMethodDescriptor> {
        HOST_METHODS
            .iter()
            .find(|d| d.wire_name == name)
            .map(|d| d.method.descriptor())
    }

    /// Exhaustive mapping ensures every newly added enum method has a descriptor.
    pub fn descriptor(self) -> &'static HostMethodDescriptor {
        match self {
            Self::HostEcho => &HOST_METHODS[0],
            Self::HostPing => &HOST_METHODS[1],
            Self::PluginStateGet => &HOST_METHODS[2],
            Self::PluginStateSet => &HOST_METHODS[3],
            Self::PluginStateDelete => &HOST_METHODS[4],
            Self::SettingsGet => &HOST_METHODS[5],
            Self::SettingsSet => &HOST_METHODS[6],
            Self::CacheGet => &HOST_METHODS[7],
            Self::CacheSet => &HOST_METHODS[8],
            Self::CacheDelete => &HOST_METHODS[9],
            Self::CacheClear => &HOST_METHODS[10],
        }
    }
}

pub type HostFuture = Pin<Box<dyn Future<Output = Result<Value, WShortError>> + Send + 'static>>;

/// Host work is spawned on the host Tokio runtime and must not use the plugin
/// cancellation signal to interrupt a mutation. Dropping the response receiver
/// discards only the result; the operation continues to completion.
pub trait HostDispatcher: Send + Sync {
    fn call(
        &self,
        plugin: PluginId,
        permissions: PermissionSet,
        method: HostMethod,
        params: Value,
    ) -> HostFuture;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum PluginPhase {
    Active = 0,
    Deactivating = 1,
}

#[derive(Default)]
pub struct HostTaskTracker {
    count: AtomicUsize,
    notify: Notify,
    started: Mutex<HashMap<u64, Instant>>,
    next_id: AtomicUsize,
}

impl HostTaskTracker {
    pub fn spawn<T: Send + 'static>(
        self: &Arc<Self>,
        runtime: &Handle,
        future: impl Future<Output = T> + Send + 'static,
    ) -> oneshot::Receiver<T> {
        let (tx, rx) = oneshot::channel();
        let id = self.next_id.fetch_add(1, Ordering::Relaxed) as u64;
        self.count.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut started) = self.started.lock() {
            started.insert(id, Instant::now());
        }
        let completion = HostTaskCompletion {
            tracker: Arc::clone(self),
            id,
        };
        runtime.spawn(async move {
            let _completion = completion;
            let result = future.await;
            let _ = tx.send(result);
        });
        rx
    }

    pub fn count(&self) -> usize {
        self.count.load(Ordering::Acquire)
    }

    pub async fn wait_empty(&self, timeout: Duration) -> bool {
        tokio::time::timeout(timeout, async {
            loop {
                if self.count() == 0 {
                    return;
                }
                let notified = self.notify.notified();
                if self.count() == 0 {
                    return;
                }
                notified.await;
            }
        })
        .await
        .is_ok()
    }

    pub async fn wait_empty_forever(&self) {
        loop {
            if self.count() == 0 {
                return;
            }
            let notified = self.notify.notified();
            if self.count() == 0 {
                return;
            }
            notified.await;
        }
    }

    pub fn overdue_count(&self, threshold: Duration) -> usize {
        let Ok(started) = self.started.lock() else {
            return 0;
        };
        started
            .values()
            .filter(|at| at.elapsed() >= threshold)
            .count()
    }
}

struct HostTaskCompletion {
    tracker: Arc<HostTaskTracker>,
    id: u64,
}
impl Drop for HostTaskCompletion {
    fn drop(&mut self) {
        if let Ok(mut started) = self.tracker.started.lock() {
            started.remove(&self.id);
        }
        self.tracker.count.fetch_sub(1, Ordering::AcqRel);
        self.tracker.notify.notify_waiters();
    }
}

#[derive(Default)]
pub struct PluginStateQuota {
    ops: Mutex<VecDeque<Instant>>,
    sizes: Mutex<HashMap<String, usize>>,
}

impl PluginStateQuota {
    pub fn check_rate(&self) -> bool {
        let Ok(mut ops) = self.ops.lock() else {
            return false;
        };
        let now = Instant::now();
        while ops
            .front()
            .is_some_and(|at| now.duration_since(*at) >= Duration::from_secs(60))
        {
            ops.pop_front();
        }
        if ops.len() >= 500 {
            return false;
        }
        ops.push_back(now);
        true
    }

    pub fn check_set(&self, key: &str, value: &Value) -> Result<(), String> {
        let value_size = serde_json::to_vec(value).map_err(|e| e.to_string())?.len();
        let sizes = self
            .sizes
            .lock()
            .map_err(|_| "state quota poisoned".to_owned())?;
        let current: usize = sizes.values().sum();
        let old = sizes.get(key).copied().unwrap_or(0);
        if current.saturating_sub(old).saturating_add(value_size) > 4 * 1024 * 1024 {
            return Err("serialized plugin state exceeds 4 MiB".to_owned());
        }
        Ok(())
    }

    pub fn commit_set(&self, key: String, value: &Value) {
        if let (Ok(mut sizes), Ok(bytes)) = (self.sizes.lock(), serde_json::to_vec(value)) {
            sizes.insert(key, bytes.len());
        }
    }
    pub fn commit_delete(&self, key: &str) {
        if let Ok(mut sizes) = self.sizes.lock() {
            sizes.remove(key);
        }
    }
}

/// Per-plugin quota for cache host methods (`cache.*`).
///
/// Enforced per plugin (not global) to contain noisy plugins. Storage also
/// applies a global safety cap (`max_cache_entries`).
#[derive(Default)]
pub struct PluginCacheQuota {
    ops: Mutex<VecDeque<Instant>>,
    sizes: Mutex<HashMap<String, usize>>,
}

impl PluginCacheQuota {
    const MAX_OPS_PER_MINUTE: usize = 500;
    const MAX_ENTRIES_PER_PLUGIN: usize = 256;
    const MAX_TOTAL_BYTES_PER_PLUGIN: usize = 2 * 1024 * 1024;

    /// Rate-limit cache operations per plugin.
    pub fn check_rate(&self) -> bool {
        let Ok(mut ops) = self.ops.lock() else {
            return false;
        };
        let now = Instant::now();
        while ops
            .front()
            .is_some_and(|at| now.duration_since(*at) >= Duration::from_secs(60))
        {
            ops.pop_front();
        }
        if ops.len() >= Self::MAX_OPS_PER_MINUTE {
            return false;
        }
        ops.push_back(now);
        true
    }

    /// Validate a cache set against per-plugin size/count limits.
    pub fn check_set(&self, key: &str, value: &serde_json::Value) -> Result<(), String> {
        let value_size = serde_json::to_vec(value).map_err(|e| e.to_string())?.len();
        let sizes = self
            .sizes
            .lock()
            .map_err(|_| "cache quota poisoned".to_owned())?;
        let current: usize = sizes.values().sum();
        let old = sizes.get(key).copied().unwrap_or(0);
        let next_total = current.saturating_sub(old).saturating_add(value_size);
        if next_total > Self::MAX_TOTAL_BYTES_PER_PLUGIN {
            return Err("serialized plugin cache exceeds 2 MiB per plugin".to_owned());
        }
        if old == 0 && sizes.len() >= Self::MAX_ENTRIES_PER_PLUGIN {
            return Err(format!(
                "plugin cache exceeds {} entries per plugin",
                Self::MAX_ENTRIES_PER_PLUGIN
            ));
        }
        Ok(())
    }

    /// Record a successful cache set.
    pub fn commit_set(&self, key: String, value: &serde_json::Value) {
        if let (Ok(mut sizes), Ok(bytes)) = (self.sizes.lock(), serde_json::to_vec(value)) {
            sizes.insert(key, bytes.len());
        }
    }

    /// Record a successful cache delete.
    pub fn commit_delete(&self, key: &str) {
        if let Ok(mut sizes) = self.sizes.lock() {
            sizes.remove(key);
        }
    }

    /// Record a successful namespace clear.
    pub fn commit_clear(&self) {
        if let Ok(mut sizes) = self.sizes.lock() {
            sizes.clear();
        }
    }
}

/// Host-side token bucket for plugin console output. Time comes from the host
/// clock, not from JavaScript.
pub struct LogBudget {
    state: Mutex<LogBudgetState>,
    line_limit: usize,
    byte_limit: usize,
}

struct LogBudgetState {
    window_start: Instant,
    lines: usize,
    bytes: usize,
    dropped: u64,
}

impl Default for LogBudget {
    fn default() -> Self {
        Self::new(1000, 256 * 1024)
    }
}

impl LogBudget {
    #[must_use]
    pub fn new(line_limit: usize, byte_limit: usize) -> Self {
        Self {
            state: Mutex::new(LogBudgetState {
                window_start: Instant::now(),
                lines: 0,
                bytes: 0,
                dropped: 0,
            }),
            line_limit,
            byte_limit,
        }
    }

    /// Returns true when the line may be emitted.
    pub fn allow(&self, bytes: usize) -> bool {
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        let now = Instant::now();
        if now.duration_since(state.window_start) >= Duration::from_secs(1) {
            state.window_start = now;
            state.lines = 0;
            state.bytes = 0;
        }
        if state.lines >= self.line_limit || state.bytes.saturating_add(bytes) > self.byte_limit {
            state.dropped = state.dropped.saturating_add(1);
            return false;
        }
        state.lines += 1;
        state.bytes += bytes;
        true
    }

    #[must_use]
    pub fn dropped(&self) -> u64 {
        self.state
            .lock()
            .map(|state| state.dropped)
            .unwrap_or_default()
    }
}

/// Per-isolate state inserted into deno_core's OpState.
#[derive(Clone)]
pub struct PluginContext {
    pub id: PluginId,
    pub permissions: PermissionSet,
    pub host: Arc<dyn HostDispatcher>,
    pub host_runtime: Handle,
    pub host_tasks: Arc<HostTaskTracker>,
    pub state_quota: Arc<PluginStateQuota>,
    pub cache_quota: Arc<PluginCacheQuota>,
    pub log_budget: Arc<LogBudget>,
    pub state_serial: Arc<tokio::sync::Mutex<()>>,
    pub cancel: watch::Receiver<bool>,
    phase: Arc<AtomicU8>,
}

impl PluginContext {
    pub fn new(
        id: PluginId,
        permissions: PermissionSet,
        host: Arc<dyn HostDispatcher>,
        host_runtime: Handle,
        host_tasks: Arc<HostTaskTracker>,
        state_quota: Arc<PluginStateQuota>,
        cancel: watch::Receiver<bool>,
    ) -> Self {
        Self {
            id,
            permissions,
            host,
            host_runtime,
            host_tasks,
            state_quota,
            cache_quota: Arc::new(PluginCacheQuota::default()),
            log_budget: Arc::new(LogBudget::default()),
            state_serial: Arc::new(tokio::sync::Mutex::new(())),
            cancel,
            phase: Arc::new(AtomicU8::new(PluginPhase::Active as u8)),
        }
    }
    pub fn phase(&self) -> PluginPhase {
        if self.phase.load(Ordering::Acquire) == PluginPhase::Deactivating as u8 {
            PluginPhase::Deactivating
        } else {
            PluginPhase::Active
        }
    }
    pub fn set_phase(&self, phase: PluginPhase) {
        self.phase.store(phase as u8, Ordering::Release);
    }
}
