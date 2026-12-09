//! Runtime handle and per-plugin lifecycle.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use serde_json::Value;

use tokio::sync::{mpsc, oneshot, watch};
use wshort_domain::WShortError;

use crate::context::{HostTaskTracker, PermissionSet, PluginId, PluginStateQuota};
use crate::plugin::{
    spawn_plugin_thread, PluginHandle, PluginState, TerminationReason, WorkerCompletion,
};
// No separate runtime config inner type is needed for M2.

// Re-exported public configuration types are defined below to avoid a separate
// module for M2.

#[derive(Clone)]
pub struct RuntimeConfig {
    pub host: Arc<dyn crate::context::HostDispatcher>,
    pub cache: Arc<crate::cache::ModuleCache>,
    pub default_limits: RuntimeLimits,
    pub strike_policy: Arc<Mutex<wshort_plugin::StrikePolicy>>,
}

impl RuntimeConfig {
    #[must_use]
    pub fn new(host: Arc<dyn crate::context::HostDispatcher>) -> Self {
        Self {
            host,
            cache: Arc::new(crate::cache::ModuleCache::default()),
            default_limits: RuntimeLimits::default(),
            strike_policy: Arc::new(Mutex::new(wshort_plugin::StrikePolicy::with_defaults())),
        }
    }
}

#[derive(Clone, Debug)]
pub struct RuntimeLimits {
    pub heap_limit_bytes: usize,
    pub command_timeout: Duration,
    pub activation_timeout: Duration,
    pub deactivate_timeout: Duration,
    pub init_timeout: Duration,
    pub worker_termination_grace: Duration,
    pub host_task_wait_timeout: Duration,
    pub host_task_soft_timeout: Duration,
    pub shutdown_margin: Duration,
    pub max_module_bytes: usize,
    pub channel_capacity: usize,
}

impl Default for RuntimeLimits {
    fn default() -> Self {
        Self {
            heap_limit_bytes: 128 * 1024 * 1024,
            command_timeout: Duration::from_secs(5),
            activation_timeout: Duration::from_secs(3),
            deactivate_timeout: Duration::from_secs(3),
            init_timeout: Duration::from_secs(10),
            worker_termination_grace: Duration::from_secs(1),
            host_task_wait_timeout: Duration::from_secs(5),
            host_task_soft_timeout: Duration::from_secs(30),
            shutdown_margin: Duration::from_secs(2),
            max_module_bytes: 2 * 1024 * 1024,
            channel_capacity: 32,
        }
    }
}

#[derive(Clone)]
pub struct PluginSpec {
    pub id: PluginId,
    pub root: std::path::PathBuf,
    pub entry: std::path::PathBuf,
    pub permissions: PermissionSet,
    pub limits: Option<RuntimeLimits>,
    pub state_quota: Arc<PluginStateQuota>,
}

impl PluginSpec {
    pub fn new(
        id: PluginId,
        root: std::path::PathBuf,
        entry: std::path::PathBuf,
        permissions: PermissionSet,
    ) -> Self {
        Self {
            id,
            root,
            entry,
            permissions,
            limits: None,
            state_quota: Arc::new(PluginStateQuota::default()),
        }
    }
}

/// In-flight plugin workers: id -> (completion tracker, host task tracker).
type LoadingWorkers = HashMap<PluginId, (Arc<WorkerCompletion>, Arc<HostTaskTracker>)>;

struct RuntimeInner {
    plugins: RwLock<HashMap<PluginId, PluginHandle>>,
    loading: Mutex<HashMap<PluginId, watch::Sender<bool>>>,
    loading_workers: Mutex<LoadingWorkers>,
    quarantined: Mutex<HashSet<PluginId>>,
    shutting_down: std::sync::atomic::AtomicBool,
    shutdown_started: std::sync::atomic::AtomicBool,
    host_quarantine_count: std::sync::atomic::AtomicUsize,
    worker_quarantine_count: std::sync::atomic::AtomicUsize,
    state_quotas: Mutex<HashMap<PluginId, Arc<PluginStateQuota>>>,
    shutdown_report: Mutex<Option<ShutdownReport>>,
    shutdown_notify: tokio::sync::Notify,
    config: Arc<RuntimeConfig>,
}

#[derive(Clone)]
pub struct RuntimeHandle {
    inner: Arc<RuntimeInner>,
}

impl RuntimeHandle {
    #[must_use]
    pub fn new(config: RuntimeConfig) -> Self {
        Self {
            inner: Arc::new(RuntimeInner {
                plugins: RwLock::new(HashMap::new()),
                loading: Mutex::new(HashMap::new()),
                loading_workers: Mutex::new(HashMap::new()),
                quarantined: Mutex::new(HashSet::new()),
                shutting_down: std::sync::atomic::AtomicBool::new(false),
                shutdown_started: std::sync::atomic::AtomicBool::new(false),
                host_quarantine_count: std::sync::atomic::AtomicUsize::new(0),
                worker_quarantine_count: std::sync::atomic::AtomicUsize::new(0),
                state_quotas: Mutex::new(HashMap::new()),
                shutdown_report: Mutex::new(None),
                shutdown_notify: tokio::sync::Notify::new(),
                config: Arc::new(config),
            }),
        }
    }

    /// Record a plugin fault for WS-1107 strike/quarantine policy.
    #[must_use]
    pub fn record_plugin_fault(
        &self,
        plugin: &PluginId,
        error: &WShortError,
    ) -> wshort_plugin::StrikeOutcome {
        if !error.counts_toward_plugin_strike() {
            return wshort_plugin::StrikeOutcome {
                strikes_in_window: 0,
                quarantined: self.is_policy_quarantined(plugin),
            };
        }
        let outcome = self
            .inner
            .config
            .strike_policy
            .lock()
            .map(|mut policy| policy.record(plugin.as_str(), std::time::Instant::now()))
            .unwrap_or(wshort_plugin::StrikeOutcome {
                strikes_in_window: 0,
                quarantined: true,
            });
        if outcome.quarantined {
            tracing::warn!(
                plugin = %plugin,
                strikes = outcome.strikes_in_window,
                "plugin quarantined by strike policy"
            );
        }
        outcome
    }

    #[must_use]
    pub fn is_policy_quarantined(&self, plugin: &PluginId) -> bool {
        self.inner
            .config
            .strike_policy
            .lock()
            .map(|policy| policy.is_quarantined(plugin.as_str()))
            .unwrap_or(true)
    }

    pub fn clear_plugin_strikes(&self, plugin: &PluginId) {
        if let Ok(mut policy) = self.inner.config.strike_policy.lock() {
            policy.clear(plugin.as_str());
        }
    }

    pub async fn load_plugin(&self, mut spec: PluginSpec) -> Result<PluginHandle, WShortError> {
        if self.inner.shutting_down.load(Ordering::Acquire) {
            return Err(WShortError::RuntimeShuttingDown);
        }
        if spec.id.as_str().is_empty() {
            return Err(WShortError::ConfigInvalid {
                path: "plugin".to_owned(),
                message: "plugin id must not be empty".to_owned(),
            });
        }

        let limits = spec
            .limits
            .clone()
            .unwrap_or_else(|| self.inner.config.default_limits.clone());
        if let Ok(mut quotas) = self.inner.state_quotas.lock() {
            let quota = quotas
                .entry(spec.id.clone())
                .or_insert_with(|| Arc::clone(&spec.state_quota));
            spec.state_quota = Arc::clone(quota);
        }

        let host_runtime =
            tokio::runtime::Handle::try_current().map_err(|_| WShortError::RuntimeInitFailed {
                message: "load_plugin must run inside a Tokio runtime".to_owned(),
            })?;

        if self.inner.worker_quarantine_count.load(Ordering::Acquire) >= 3
            || self.inner.host_quarantine_count.load(Ordering::Acquire) >= 3
        {
            return Err(WShortError::RuntimeUnhealthy);
        }
        if self
            .inner
            .quarantined
            .lock()
            .map(|q| q.contains(&spec.id))
            .unwrap_or(true)
            || self
                .inner
                .config
                .strike_policy
                .lock()
                .map(|p| p.is_quarantined(spec.id.as_str()))
                .unwrap_or(true)
        {
            return Err(WShortError::PluginQuarantined {
                plugin: spec.id.to_string(),
            });
        }
        if self
            .inner
            .plugins
            .read()
            .map(|p| p.contains_key(&spec.id))
            .unwrap_or(true)
        {
            return Err(WShortError::PluginAlreadyLoaded {
                plugin: spec.id.to_string(),
            });
        }
        let (load_cancel_tx, mut load_cancel_rx) = watch::channel(false);
        {
            let mut loading = self
                .inner
                .loading
                .lock()
                .map_err(|_| WShortError::Internal {
                    message: "loading map poisoned".to_owned(),
                })?;
            // Recheck while holding the same lock shutdown uses to snapshot and
            // cancel reservations. This closes the gap after the fast-path check.
            if self.inner.shutting_down.load(Ordering::Acquire) {
                return Err(WShortError::RuntimeShuttingDown);
            }
            if loading.contains_key(&spec.id) {
                return Err(WShortError::RuntimeBusy {
                    plugin: spec.id.to_string(),
                });
            }
            loading.insert(spec.id.clone(), load_cancel_tx.clone());
        }

        let (tx, rx) = mpsc::channel(limits.channel_capacity);
        let (ready_tx, ready_rx) = oneshot::channel();
        let (activation_tx, activation_rx) = oneshot::channel();
        let state = PluginState::new(spec.id.clone());
        let completion = WorkerCompletion::new();
        let host_tasks = Arc::new(HostTaskTracker::default());

        let join = spawn_plugin_thread(
            spec.id.clone(),
            spec.clone(),
            Arc::clone(&self.inner.config),
            Arc::clone(&state),
            ready_tx,
            activation_tx,
            rx,
            Arc::clone(&completion),
            host_runtime.clone(),
            Arc::clone(&host_tasks),
        )
        .map_err(|error| WShortError::RuntimeInitFailed {
            message: format!("spawn plugin thread: {error}"),
        })?;

        if let Ok(mut workers) = self.inner.loading_workers.lock() {
            workers.insert(
                spec.id.clone(),
                (Arc::clone(&completion), Arc::clone(&host_tasks)),
            );
        }

        let mut reservation = LoadReservationGuard::new(
            Arc::clone(&self.inner),
            spec.id.clone(),
            load_cancel_tx.clone(),
            Arc::clone(&state),
            Arc::clone(&completion),
            Arc::clone(&host_tasks),
            host_runtime.clone(),
        );

        let ready = tokio::select! {
            ready = tokio::time::timeout(limits.init_timeout, ready_rx) => ready,
            _ = load_cancel_rx.changed() => { state.terminate(TerminationReason::Shutdown); return Err(WShortError::RuntimeShuttingDown); }
        };
        match ready {
            Ok(Ok(Ok(()))) => {}
            Ok(Ok(Err(error))) => {
                let _ = self.record_plugin_fault(&spec.id, &error);
                if completion.wait(limits.worker_termination_grace).await {
                    let _ = tokio::task::spawn_blocking(move || join.join()).await;
                }
                return Err(error);
            }
            Ok(Err(_)) => {
                let error = WShortError::RuntimeInitFailed {
                    message: format!("plugin thread exited before readiness: {}", spec.id),
                };
                let _ = self.record_plugin_fault(&spec.id, &error);
                return Err(error);
            }
            Err(_) => {
                state.terminate(TerminationReason::Timeout);
                let error = WShortError::RuntimeInitFailed {
                    message: format!("plugin init timed out: {}", spec.id),
                };
                let _ = self.record_plugin_fault(&spec.id, &error);
                return Err(error);
            }
        }

        let handle = PluginHandle::new(
            spec.id.clone(),
            tx,
            state,
            join,
            limits.clone(),
            Arc::clone(&completion),
            Arc::clone(&host_tasks),
        );

        {
            let mut plugins = self
                .inner
                .plugins
                .write()
                .map_err(|_| WShortError::Internal {
                    message: "plugin map poisoned".to_owned(),
                })?;
            plugins.insert(spec.id.clone(), handle.clone());
        }
        let activation = tokio::select! {
            activation = tokio::time::timeout(limits.activation_timeout, activation_rx) => activation,
            _ = load_cancel_rx.changed() => { handle.terminate(TerminationReason::Shutdown); handle.shutdown().await?; return Err(WShortError::RuntimeShuttingDown); }
        };
        match activation {
            Ok(Ok(Ok(()))) => {
                reservation.disarm();
                Ok(handle)
            }
            Ok(Ok(Err(error))) => {
                let _ = self.record_plugin_fault(&spec.id, &error);
                let status = handle.shutdown().await?;
                let mut plugins =
                    self.inner
                        .plugins
                        .write()
                        .map_err(|_| WShortError::Internal {
                            message: "plugin map poisoned".to_owned(),
                        })?;
                plugins.remove(&spec.id);
                drop(plugins);
                self.record_shutdown_status(
                    &spec.id,
                    status,
                    &completion,
                    &host_tasks,
                    &host_runtime,
                );
                Err(error)
            }
            Ok(Err(_)) => {
                let error = WShortError::RuntimeInitFailed {
                    message: format!("plugin thread exited during activation: {}", spec.id),
                };
                let _ = self.record_plugin_fault(&spec.id, &error);
                let status = handle.shutdown().await?;
                let mut plugins =
                    self.inner
                        .plugins
                        .write()
                        .map_err(|_| WShortError::Internal {
                            message: "plugin map poisoned".to_owned(),
                        })?;
                plugins.remove(&spec.id);
                drop(plugins);
                self.record_shutdown_status(
                    &spec.id,
                    status,
                    &completion,
                    &host_tasks,
                    &host_runtime,
                );
                Err(error)
            }
            Err(_) => {
                handle.terminate(TerminationReason::Timeout);
                let error = WShortError::RuntimeTerminated {
                    plugin: spec.id.to_string(),
                    reason: "activation timeout".to_owned(),
                };
                let _ = self.record_plugin_fault(&spec.id, &error);
                let status = handle.shutdown().await?;
                let mut plugins =
                    self.inner
                        .plugins
                        .write()
                        .map_err(|_| WShortError::Internal {
                            message: "plugin map poisoned".to_owned(),
                        })?;
                plugins.remove(&spec.id);
                drop(plugins);
                self.record_shutdown_status(
                    &spec.id,
                    status,
                    &completion,
                    &host_tasks,
                    &host_runtime,
                );
                Err(error)
            }
        }
    }

    pub fn get(&self, id: &PluginId) -> Option<PluginHandle> {
        self.inner
            .plugins
            .read()
            .ok()
            .and_then(|plugins| plugins.get(id).cloned())
    }

    pub async fn eval(&self, id: &PluginId, code: &str) -> Result<Value, WShortError> {
        if self.inner.shutting_down.load(Ordering::Acquire) {
            return Err(WShortError::RuntimeShuttingDown);
        }
        self.ensure_healthy()?;
        let handle = self.get(id).ok_or_else(|| WShortError::RuntimeTerminated {
            plugin: id.to_string(),
            reason: "plugin is not loaded".to_owned(),
        })?;
        handle.eval(code).await
    }

    pub async fn call(
        &self,
        id: &PluginId,
        method: &str,
        params: Value,
    ) -> Result<Value, WShortError> {
        if self.inner.shutting_down.load(Ordering::Acquire) {
            return Err(WShortError::RuntimeShuttingDown);
        }
        self.ensure_healthy()?;
        let handle = self.get(id).ok_or_else(|| WShortError::RuntimeTerminated {
            plugin: id.to_string(),
            reason: "plugin is not loaded".to_owned(),
        })?;
        handle.call(method, params).await
    }

    fn ensure_healthy(&self) -> Result<(), WShortError> {
        if self.inner.worker_quarantine_count.load(Ordering::Acquire) >= 3
            || self.inner.host_quarantine_count.load(Ordering::Acquire) >= 3
        {
            Err(WShortError::RuntimeUnhealthy)
        } else {
            Ok(())
        }
    }

    pub async fn unload_plugin(&self, id: &PluginId) -> Result<ShutdownStatus, WShortError> {
        let loading = self
            .inner
            .loading
            .lock()
            .ok()
            .and_then(|loading| loading.get(id).cloned());
        if let Some(cancel) = loading {
            cancel.send_replace(true);
            let tracked = self
                .inner
                .loading_workers
                .lock()
                .ok()
                .and_then(|workers| workers.get(id).cloned());
            if let Some((completion, host_tasks)) = tracked {
                let worker_done = completion
                    .wait(self.inner.config.default_limits.worker_termination_grace)
                    .await;
                let tasks_done = host_tasks
                    .wait_empty(self.inner.config.default_limits.host_task_wait_timeout)
                    .await;
                let status = match (worker_done, tasks_done) {
                    (true, true) => ShutdownStatus::Clean,
                    (false, false) => {
                        ShutdownStatus::Quarantined(QuarantineCause::WorkerAndHostTasksStillRunning)
                    }
                    (false, true) => ShutdownStatus::Quarantined(QuarantineCause::WorkerNotStopped),
                    (true, false) => {
                        ShutdownStatus::Quarantined(QuarantineCause::HostTaskStillRunning)
                    }
                };
                self.record_shutdown_status(
                    id,
                    status.clone(),
                    &completion,
                    &host_tasks,
                    &tokio::runtime::Handle::current(),
                );
                return Ok(status);
            }
            return Ok(ShutdownStatus::Forced);
        }
        let handle = {
            let plugins = self
                .inner
                .plugins
                .read()
                .map_err(|_| WShortError::Internal {
                    message: "plugin map poisoned".to_owned(),
                })?;
            plugins.get(id).cloned()
        };

        if let Some(handle) = handle {
            let status = handle.shutdown().await?;
            if let Ok(mut plugins) = self.inner.plugins.write() {
                plugins.remove(id);
            }
            self.record_shutdown_status(
                id,
                status.clone(),
                &handle.completion,
                &handle.host_tasks,
                &tokio::runtime::Handle::current(),
            );
            Ok(status)
        } else {
            Ok(ShutdownStatus::Clean)
        }
    }

    pub async fn shutdown(&self) -> ShutdownReport {
        self.inner.shutting_down.store(true, Ordering::Release);
        if !self.inner.shutdown_started.swap(true, Ordering::AcqRel) {
            let runtime = self.clone();
            tokio::spawn(async move {
                let report = runtime.shutdown_impl().await;
                if let Ok(mut saved) = runtime.inner.shutdown_report.lock() {
                    *saved = Some(report);
                }
                runtime.inner.shutdown_notify.notify_waiters();
            });
        }
        loop {
            let notified = self.inner.shutdown_notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if let Ok(report) = self.inner.shutdown_report.lock() {
                if let Some(report) = report.clone() {
                    return report;
                }
            }
            notified.await;
        }
    }

    async fn shutdown_impl(&self) -> ShutdownReport {
        let loading_ids: Vec<PluginId> = self
            .inner
            .loading
            .lock()
            .map(|loading| loading.keys().cloned().collect())
            .unwrap_or_default();
        let loading_records: HashMap<PluginId, (Arc<WorkerCompletion>, Arc<HostTaskTracker>)> =
            self.inner
                .loading_workers
                .lock()
                .map(|workers| workers.clone())
                .unwrap_or_default();
        if let Ok(loading) = self.inner.loading.lock() {
            for cancel in loading.values() {
                cancel.send_replace(true);
            }
        }
        let ids: Vec<PluginId> = self
            .inner
            .plugins
            .read()
            .map(|plugins| plugins.keys().cloned().collect())
            .unwrap_or_default();

        let mut tasks = Vec::new();
        for id in &ids {
            let runtime = self.clone();
            let id = id.clone();
            tasks.push(tokio::spawn(async move {
                runtime
                    .unload_plugin(&id)
                    .await
                    .unwrap_or(ShutdownStatus::Forced)
            }));
        }
        let mut results = HashMap::new();
        for (id, task) in ids.iter().zip(tasks) {
            results.insert(
                id.clone(),
                task.await.unwrap_or(ShutdownStatus::Quarantined(
                    QuarantineCause::WorkerNotStopped,
                )),
            );
        }
        let mut loading_tasks = Vec::new();
        for id in &loading_ids {
            if ids.contains(id) {
                continue;
            }
            if let Some((completion, host_tasks)) = loading_records.get(id).cloned() {
                let runtime = self.clone();
                let id = id.clone();
                loading_tasks.push(tokio::spawn(async move {
                    let worker_done = completion
                        .wait(runtime.inner.config.default_limits.worker_termination_grace)
                        .await;
                    let tasks_done = host_tasks
                        .wait_empty(runtime.inner.config.default_limits.host_task_wait_timeout)
                        .await;
                    let status = match (worker_done, tasks_done) {
                        (true, true) => ShutdownStatus::Clean,
                        (false, false) => ShutdownStatus::Quarantined(
                            QuarantineCause::WorkerAndHostTasksStillRunning,
                        ),
                        (false, true) => {
                            ShutdownStatus::Quarantined(QuarantineCause::WorkerNotStopped)
                        }
                        (true, false) => {
                            ShutdownStatus::Quarantined(QuarantineCause::HostTaskStillRunning)
                        }
                    };
                    runtime.record_shutdown_status(
                        &id,
                        status.clone(),
                        &completion,
                        &host_tasks,
                        &tokio::runtime::Handle::current(),
                    );
                    (id, status)
                }));
            }
        }
        for task in loading_tasks {
            if let Ok((id, status)) = task.await {
                results.insert(id, status);
            }
        }
        for id in loading_ids {
            results.entry(id).or_insert(ShutdownStatus::Forced);
        }
        ShutdownReport { plugins: results }
    }

    fn record_shutdown_status(
        &self,
        id: &PluginId,
        status: ShutdownStatus,
        completion: &Arc<WorkerCompletion>,
        host_tasks: &Arc<HostTaskTracker>,
        host_runtime: &tokio::runtime::Handle,
    ) {
        if let ShutdownStatus::Quarantined(cause) = status {
            let mut newly_inserted = false;
            if let Ok(mut quarantined) = self.inner.quarantined.lock() {
                newly_inserted = quarantined.insert(id.clone());
            }
            if !newly_inserted {
                return;
            }
            let worker_pending = matches!(
                cause,
                QuarantineCause::WorkerNotStopped | QuarantineCause::WorkerAndHostTasksStillRunning
            );
            let host_pending = matches!(
                cause,
                QuarantineCause::HostTaskStillRunning
                    | QuarantineCause::WorkerAndHostTasksStillRunning
            );
            if worker_pending {
                self.inner
                    .worker_quarantine_count
                    .fetch_add(1, Ordering::AcqRel);
            }
            if host_pending {
                self.inner
                    .host_quarantine_count
                    .fetch_add(1, Ordering::AcqRel);
            }
            let inner = Arc::clone(&self.inner);
            let id = id.clone();
            let completion = Arc::clone(completion);
            let host_tasks = Arc::clone(host_tasks);
            let soft_timeout = self.inner.config.default_limits.host_task_soft_timeout;
            host_runtime.spawn(async move {
                if host_pending {
                    tokio::select! {
                        _ = tokio::time::sleep(soft_timeout) => {
                            let overdue = host_tasks.overdue_count(soft_timeout);
                            if overdue > 0 { tracing::error!(plugin = %id, overdue, "host operation exceeded soft timeout; task remains tracked"); }
                        }
                        _ = host_tasks.wait_empty_forever() => {}
                    }
                }
                completion.wait_forever().await;
                host_tasks.wait_empty_forever().await;
                if let Ok(mut quarantined) = inner.quarantined.lock() { quarantined.remove(&id); }
                if worker_pending { inner.worker_quarantine_count.fetch_sub(1, Ordering::AcqRel); }
                if host_pending { inner.host_quarantine_count.fetch_sub(1, Ordering::AcqRel); }
            });
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuarantineCause {
    WorkerNotStopped,
    HostTaskStillRunning,
    WorkerAndHostTasksStillRunning,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShutdownStatus {
    Clean,
    Forced,
    Quarantined(QuarantineCause),
}
#[derive(Clone, Debug, Default)]
pub struct ShutdownReport {
    pub plugins: HashMap<PluginId, ShutdownStatus>,
}

struct LoadReservationGuard {
    inner: Arc<RuntimeInner>,
    id: PluginId,
    cancel: watch::Sender<bool>,
    state: Arc<PluginState>,
    completion: Arc<WorkerCompletion>,
    host_tasks: Arc<HostTaskTracker>,
    host_runtime: tokio::runtime::Handle,
    armed: bool,
}
impl LoadReservationGuard {
    fn new(
        inner: Arc<RuntimeInner>,
        id: PluginId,
        cancel: watch::Sender<bool>,
        state: Arc<PluginState>,
        completion: Arc<WorkerCompletion>,
        host_tasks: Arc<HostTaskTracker>,
        host_runtime: tokio::runtime::Handle,
    ) -> Self {
        Self {
            inner,
            id,
            cancel,
            state,
            completion,
            host_tasks,
            host_runtime,
            armed: true,
        }
    }
    fn disarm(&mut self) {
        self.armed = false;
        if let Ok(mut loading) = self.inner.loading.lock() {
            loading.remove(&self.id);
        }
        if let Ok(mut workers) = self.inner.loading_workers.lock() {
            workers.remove(&self.id);
        }
    }
}
impl Drop for LoadReservationGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        self.cancel.send_replace(true);
        self.state.terminate(TerminationReason::Shutdown);
        if let Ok(mut plugins) = self.inner.plugins.write() {
            plugins.remove(&self.id);
        }
        if let Ok(mut loading) = self.inner.loading.lock() {
            loading.remove(&self.id);
        }
        if let Ok(mut workers) = self.inner.loading_workers.lock() {
            workers.remove(&self.id);
        }
        let worker_pending = !self.completion.is_done();
        let host_pending = self.host_tasks.count() > 0;
        // A dropped load that has already exited cleanly needs no quarantine.
        // This avoids briefly rejecting a retry after an ordinary init error.
        if !worker_pending && !host_pending {
            return;
        }
        let was_new = self
            .inner
            .quarantined
            .lock()
            .map(|mut q| q.insert(self.id.clone()))
            .unwrap_or(false);
        // A prior shutdown path already installed the reaper for this ID.
        if !was_new {
            return;
        }
        if worker_pending {
            self.inner
                .worker_quarantine_count
                .fetch_add(1, Ordering::AcqRel);
        }
        if host_pending {
            self.inner
                .host_quarantine_count
                .fetch_add(1, Ordering::AcqRel);
        }
        let inner = Arc::clone(&self.inner);
        let id = self.id.clone();
        let completion = Arc::clone(&self.completion);
        let host_tasks = Arc::clone(&self.host_tasks);
        self.host_runtime.spawn(async move {
            completion.wait_forever().await;
            host_tasks.wait_empty_forever().await;
            if let Ok(mut q) = inner.quarantined.lock() {
                q.remove(&id);
            }
            if was_new && worker_pending {
                inner.worker_quarantine_count.fetch_sub(1, Ordering::AcqRel);
            }
            if was_new && host_pending {
                inner.host_quarantine_count.fetch_sub(1, Ordering::AcqRel);
            }
        });
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::await_holding_lock
)]
mod tests {
    use super::*;
    use crate::context::{HostFuture, HostMethod, HostPermission};
    use serde_json::json;
    use std::future::pending;
    use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};

    static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    struct TestHost {
        never: AtomicBool,
        delay: Duration,
    }
    impl crate::context::HostDispatcher for TestHost {
        fn call(
            &self,
            plugin: PluginId,
            _permissions: PermissionSet,
            method: HostMethod,
            params: Value,
        ) -> HostFuture {
            let never = self.never.load(AtomicOrdering::Acquire);
            let delay = self.delay;
            Box::pin(async move {
                if never {
                    return pending::<Result<Value, WShortError>>().await;
                }
                if !delay.is_zero() {
                    tokio::time::sleep(delay).await;
                }
                Ok(match method {
                    HostMethod::HostEcho => params,
                    HostMethod::HostPing => json!({ "pong": true }),
                    HostMethod::PluginStateGet => json!({ "plugin": plugin.as_str() }),
                    HostMethod::PluginStateSet
                    | HostMethod::PluginStateDelete
                    | HostMethod::SettingsGet
                    | HostMethod::SettingsSet
                    | HostMethod::CacheGet
                    | HostMethod::CacheSet
                    | HostMethod::CacheDelete
                    | HostMethod::CacheClear => Value::Null,
                })
            })
        }
    }

    fn test_runtime(
        host: Arc<dyn crate::context::HostDispatcher>,
    ) -> (RuntimeHandle, RuntimeLimits) {
        let limits = RuntimeLimits {
            command_timeout: Duration::from_millis(300),
            activation_timeout: Duration::from_millis(300),
            deactivate_timeout: Duration::from_millis(100),
            init_timeout: Duration::from_secs(2),
            worker_termination_grace: Duration::from_millis(150),
            host_task_wait_timeout: Duration::from_millis(80),
            host_task_soft_timeout: Duration::from_millis(500),
            shutdown_margin: Duration::from_millis(100),
            ..RuntimeLimits::default()
        };
        let mut config = RuntimeConfig::new(host);
        config.default_limits = limits.clone();
        (RuntimeHandle::new(config), limits)
    }

    fn plugin_spec(
        root: &std::path::Path,
        source: &str,
        id: &str,
        permissions: PermissionSet,
    ) -> PluginSpec {
        let entry = root.join("main.js");
        std::fs::write(&entry, source).unwrap();
        let mut spec = PluginSpec::new(PluginId::new(id), root.to_path_buf(), entry, permissions);
        spec.limits = None;
        spec
    }

    #[tokio::test]
    async fn load_unload_100_times_releases_worker_threads_and_ids() {
        let _serial = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let temp = tempfile::tempdir().unwrap();
        let (runtime, _) = test_runtime(Arc::new(TestHost {
            never: AtomicBool::new(false),
            delay: Duration::ZERO,
        }));
        for _ in 0..5 {
            let spec = plugin_spec(
                temp.path(),
                "export const value = 1;",
                "warmup",
                PermissionSet::default(),
            );
            let handle = runtime.load_plugin(spec).await.unwrap();
            let _ = runtime.unload_plugin(&handle.id).await.unwrap();
        }
        let rss_before = peak_rss_bytes();
        let baseline = crate::plugin::active_worker_count();
        for iteration in 0..100 {
            let spec = plugin_spec(
                temp.path(),
                "export const value = 1;",
                "cycle",
                PermissionSet::default(),
            );
            let handle = runtime
                .load_plugin(spec)
                .await
                .unwrap_or_else(|e| panic!("iteration {iteration}: {e}"));
            assert_eq!(
                runtime.unload_plugin(&handle.id).await.unwrap(),
                ShutdownStatus::Clean
            );
            assert_eq!(crate::plugin::active_worker_count(), baseline);
        }
        let rss_after = peak_rss_bytes();
        assert!(
            rss_after <= rss_before.saturating_add(96 * 1024 * 1024),
            "peak RSS grew from {rss_before} to {rss_after} bytes"
        );
        assert!(runtime.shutdown().await.plugins.is_empty());
    }

    #[tokio::test]
    async fn fire_and_forget_host_op_is_drained_before_command_returns() {
        let _serial = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let temp = tempfile::tempdir().unwrap();
        let (runtime, _) = test_runtime(Arc::new(TestHost {
            never: AtomicBool::new(false),
            delay: Duration::from_millis(40),
        }));
        let handle = runtime.load_plugin(plugin_spec(temp.path(), "import { invoke } from 'wshort:api'; export function run(){ invoke('host.ping'); return 'done'; }", "drain", PermissionSet::default())).await.unwrap();
        assert_eq!(
            runtime.call(&handle.id, "run", Value::Null).await.unwrap(),
            json!("done")
        );
        assert_eq!(
            runtime.unload_plugin(&handle.id).await.unwrap(),
            ShutdownStatus::Clean
        );
    }

    #[tokio::test]
    async fn never_settling_promise_without_host_op_returns_script_error() {
        let _serial = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let temp = tempfile::tempdir().unwrap();
        let (runtime, _) = test_runtime(Arc::new(TestHost {
            never: AtomicBool::new(false),
            delay: Duration::ZERO,
        }));
        let handle = runtime
            .load_plugin(plugin_spec(
                temp.path(),
                "export function hang(){ return new Promise(() => {}); }",
                "promise",
                PermissionSet::default(),
            ))
            .await
            .unwrap();
        let started = tokio::time::Instant::now();
        let error = runtime
            .call(&handle.id, "hang", Value::Null)
            .await
            .unwrap_err();
        assert_eq!(error.code(), "WSH-RT-0501");
        assert!(started.elapsed() < Duration::from_millis(250));
        let _ = runtime.unload_plugin(&handle.id).await;
    }

    #[tokio::test]
    async fn dropped_load_future_cancels_worker_and_reaper_releases_reservation() {
        let _serial = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let temp = tempfile::tempdir().unwrap();
        let (runtime, _) = test_runtime(Arc::new(TestHost {
            never: AtomicBool::new(false),
            delay: Duration::ZERO,
        }));
        let spec = plugin_spec(
            temp.path(),
            "while (true) {}",
            "cancel-load",
            PermissionSet::default(),
        );
        let task = {
            let runtime = runtime.clone();
            tokio::spawn(async move { runtime.load_plugin(spec).await })
        };
        tokio::time::sleep(Duration::from_millis(30)).await;
        task.abort();
        let _ = task.await;
        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let clear = !runtime
                    .inner
                    .quarantined
                    .lock()
                    .unwrap()
                    .contains(&PluginId::new("cancel-load"));
                if clear && crate::plugin::active_worker_count() == 0 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        let loaded = runtime
            .load_plugin(plugin_spec(
                temp.path(),
                "export const ok=1;",
                "cancel-load",
                PermissionSet::default(),
            ))
            .await
            .unwrap();
        assert_eq!(
            runtime.unload_plugin(&loaded.id).await.unwrap(),
            ShutdownStatus::Clean
        );
    }

    #[tokio::test]
    async fn pending_host_task_keeps_id_quarantined_after_waiter_is_cancelled() {
        let _serial = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let temp = tempfile::tempdir().unwrap();
        let host = Arc::new(TestHost {
            never: AtomicBool::new(true),
            delay: Duration::ZERO,
        });
        let host_dispatcher: Arc<dyn crate::context::HostDispatcher> = host.clone();
        let (runtime, _) = test_runtime(host_dispatcher);
        let spec = plugin_spec(temp.path(), "import { invoke } from 'wshort:api'; export async function run(){ return await invoke('host.ping'); }", "stuck", PermissionSet::default());
        let handle = runtime.load_plugin(spec).await.unwrap();
        let id = handle.id.clone();
        let call = {
            let runtime = runtime.clone();
            let id = id.clone();
            tokio::spawn(async move { runtime.call(&id, "run", Value::Null).await })
        };
        tokio::time::sleep(Duration::from_millis(30)).await;
        handle.terminate(TerminationReason::HostRequest);
        assert!(call.await.unwrap().is_err());
        assert_eq!(
            runtime.unload_plugin(&id).await.unwrap(),
            ShutdownStatus::Quarantined(QuarantineCause::HostTaskStillRunning)
        );
        let reload = runtime
            .load_plugin(plugin_spec(
                temp.path(),
                "export const value=1;",
                "stuck",
                PermissionSet::default(),
            ))
            .await;
        assert!(matches!(reload, Err(WShortError::PluginQuarantined { .. })));
        // The currently pending future is deliberately retained by the host runtime; dropping
        // the test runtime ends it. The quarantine therefore must not be released early.
    }

    struct SlowHost {
        completed: Arc<std::sync::atomic::AtomicUsize>,
    }
    impl crate::context::HostDispatcher for SlowHost {
        fn call(
            &self,
            _plugin: PluginId,
            _permissions: PermissionSet,
            _method: HostMethod,
            _params: Value,
        ) -> HostFuture {
            let completed = Arc::clone(&self.completed);
            Box::pin(async move {
                tokio::time::sleep(Duration::from_millis(900)).await;
                completed.fetch_add(1, AtomicOrdering::AcqRel);
                Ok(Value::Null)
            })
        }
    }

    #[tokio::test]
    async fn reaper_releases_id_after_detached_host_mutation_completes() {
        let _serial = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let temp = tempfile::tempdir().unwrap();
        let completed = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (runtime, _) = test_runtime(Arc::new(SlowHost {
            completed: Arc::clone(&completed),
        }));
        let handle = runtime.load_plugin(plugin_spec(temp.path(), "import { invoke } from 'wshort:api'; export async function run(){ await invoke('host.ping'); return 'done'; }", "late", PermissionSet::default())).await.unwrap();
        let id = handle.id.clone();
        let call = {
            let runtime = runtime.clone();
            let id = id.clone();
            tokio::spawn(async move { runtime.call(&id, "run", Value::Null).await })
        };
        tokio::time::sleep(Duration::from_millis(20)).await;
        handle.terminate(TerminationReason::HostRequest);
        assert!(call.await.unwrap().is_err());
        assert_eq!(
            runtime.unload_plugin(&id).await.unwrap(),
            ShutdownStatus::Quarantined(QuarantineCause::HostTaskStillRunning)
        );
        tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                if completed.load(AtomicOrdering::Acquire) == 1
                    && !runtime.inner.quarantined.lock().unwrap().contains(&id)
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        let reloaded = runtime
            .load_plugin(plugin_spec(
                temp.path(),
                "export const value=1;",
                "late",
                PermissionSet::default(),
            ))
            .await
            .unwrap();
        assert_eq!(
            runtime.unload_plugin(&reloaded.id).await.unwrap(),
            ShutdownStatus::Clean
        );
    }

    #[tokio::test]
    async fn plugin_state_identity_and_deactivate_phase_are_host_enforced() {
        let _serial = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let temp = tempfile::tempdir().unwrap();
        let (runtime, _) = test_runtime(Arc::new(TestHost {
            never: AtomicBool::new(false),
            delay: Duration::ZERO,
        }));
        let permissions = PermissionSet::from_host_grants([
            HostPermission::PluginState,
            HostPermission::SettingsRead,
        ]);
        let source = "import { invoke } from 'wshort:api'; export function read(){return invoke('plugin.state.get',{key:'k',pluginId:'spoof'});} export async function onDeactivate(){try {await invoke('settings.get'); throw new Error('settings allowed');} catch(e){if(e.code !== 'WSH-SEC-0703') throw e;} const s=await invoke('plugin.state.get',{key:'k',pluginId:'spoof'}); if(s.plugin !== 'identity') throw new Error('identity spoofed');}";
        let handle = runtime
            .load_plugin(plugin_spec(temp.path(), source, "identity", permissions))
            .await
            .unwrap();
        assert_eq!(
            runtime.call(&handle.id, "read", Value::Null).await.unwrap(),
            json!({"plugin":"identity"})
        );
        assert_eq!(
            runtime.unload_plugin(&handle.id).await.unwrap(),
            ShutdownStatus::Clean
        );
    }

    #[tokio::test]
    async fn shutdown_is_idempotent_and_rejects_new_calls() {
        let _serial = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let temp = tempfile::tempdir().unwrap();
        let host = Arc::new(TestHost {
            never: AtomicBool::new(false),
            delay: Duration::from_millis(40),
        });
        let (runtime, _) = test_runtime(host);
        let handle = runtime.load_plugin(plugin_spec(temp.path(), "import { invoke } from 'wshort:api'; export async function run(){ return invoke('host.ping'); }", "shutdown", PermissionSet::default())).await.unwrap();
        let call = {
            let runtime = runtime.clone();
            let id = handle.id.clone();
            tokio::spawn(async move { runtime.call(&id, "run", Value::Null).await })
        };
        tokio::time::sleep(Duration::from_millis(10)).await;
        let (first, second) = tokio::join!(runtime.shutdown(), runtime.shutdown());
        assert_eq!(first.plugins, second.plugins);
        assert!(call.await.unwrap().is_ok());
        assert_eq!(
            runtime
                .call(&handle.id, "run", Value::Null)
                .await
                .unwrap_err()
                .code(),
            "WSH-RT-0510"
        );
        let rejected = runtime
            .load_plugin(plugin_spec(
                temp.path(),
                "export const x=1;",
                "after-shutdown",
                PermissionSet::default(),
            ))
            .await;
        assert!(matches!(rejected, Err(WShortError::RuntimeShuttingDown)));
    }

    #[test]
    fn method_descriptor_and_plugin_state_quotas_are_bounded() {
        let state_get = HostMethod::parse("plugin.state.get").unwrap();
        assert_eq!(state_get.permission, Some(HostPermission::PluginState));
        assert!(state_get.allowed_in_deactivate);
        let settings = HostMethod::parse("settings.set").unwrap();
        assert!(!settings.allowed_in_deactivate);
        assert!(HostMethod::parse("missing.method").is_none());
        let quota = PluginStateQuota::default();
        assert!(quota.check_set("x", &json!("value")).is_ok());
        assert!(quota
            .check_set("x", &json!("x".repeat(4 * 1024 * 1024)))
            .is_err());
        for _ in 0..500 {
            assert!(quota.check_rate());
        }
        assert!(!quota.check_rate());
        let mut names = std::collections::HashSet::new();
        for descriptor in crate::context::HOST_METHODS {
            assert!(names.insert(descriptor.wire_name));
            assert_eq!(
                HostMethod::parse(descriptor.wire_name).unwrap().method,
                descriptor.method
            );
        }
    }

    struct CountingHost {
        calls: Arc<std::sync::atomic::AtomicUsize>,
    }
    impl crate::context::HostDispatcher for CountingHost {
        fn call(
            &self,
            _plugin: PluginId,
            _permissions: PermissionSet,
            _method: HostMethod,
            _params: Value,
        ) -> HostFuture {
            self.calls.fetch_add(1, AtomicOrdering::AcqRel);
            Box::pin(async { Ok(Value::Null) })
        }
    }

    #[tokio::test]
    async fn infinite_loop_command_is_terminated_and_id_is_reusable() {
        let _serial = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let temp = tempfile::tempdir().unwrap();
        let (runtime, _) = test_runtime(Arc::new(TestHost {
            never: AtomicBool::new(false),
            delay: Duration::ZERO,
        }));
        let handle = runtime
            .load_plugin(plugin_spec(
                temp.path(),
                "export function spin(){ while(true){} }",
                "spin",
                PermissionSet::default(),
            ))
            .await
            .unwrap();
        let started = tokio::time::Instant::now();
        let error = runtime
            .call(&handle.id, "spin", Value::Null)
            .await
            .unwrap_err();
        assert!(
            matches!(error.code(), "WSH-RT-0501" | "WSH-RT-0502"),
            "unexpected termination error: {error}"
        );
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "watchdog must fire near the configured command timeout"
        );

        // The terminated worker must release the id so a fixed plugin can load.
        let _ = runtime.unload_plugin(&handle.id).await;
        let reload = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let spec = plugin_spec(
                    temp.path(),
                    "export const ok = 1;",
                    "spin",
                    PermissionSet::default(),
                );
                match runtime.load_plugin(spec).await {
                    Ok(handle) => break handle,
                    Err(_) => tokio::time::sleep(Duration::from_millis(20)).await,
                }
            }
        })
        .await
        .expect("terminated plugin id must become reusable");
        assert_eq!(
            runtime.unload_plugin(&reload.id).await.unwrap(),
            ShutdownStatus::Clean
        );
    }

    #[tokio::test]
    async fn termination_cannot_be_caught_or_run_finally_side_effects() {
        let _serial = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let temp = tempfile::tempdir().unwrap();
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let host = Arc::new(CountingHost {
            calls: Arc::clone(&calls),
        });
        let (runtime, _) = test_runtime(host);
        let source = "import { invoke } from 'wshort:api'; export function spin(){ try { while(true){} } catch(e) { invoke('host.ping'); } finally { invoke('host.ping'); } }";
        let handle = runtime
            .load_plugin(plugin_spec(
                temp.path(),
                source,
                "catchy",
                PermissionSet::default(),
            ))
            .await
            .unwrap();
        let error = runtime
            .call(&handle.id, "spin", Value::Null)
            .await
            .unwrap_err();
        assert!(
            matches!(error.code(), "WSH-RT-0501" | "WSH-RT-0502"),
            "unexpected termination error: {error}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(
            calls.load(AtomicOrdering::Acquire),
            0,
            "catch/finally must not reach the host after termination"
        );
        let _ = runtime.unload_plugin(&handle.id).await;
    }

    #[tokio::test]
    async fn heap_limit_stops_runaway_allocation_without_killing_the_host() {
        let _serial = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let temp = tempfile::tempdir().unwrap();
        let (runtime, limits) = test_runtime(Arc::new(TestHost {
            never: AtomicBool::new(false),
            delay: Duration::ZERO,
        }));
        let mut spec = plugin_spec(
            temp.path(),
            "export function grow(){ const a=[]; for(;;){ a.push('x'.repeat(1<<20)); } }",
            "heap",
            PermissionSet::default(),
        );
        spec.limits = Some(RuntimeLimits {
            heap_limit_bytes: 32 * 1024 * 1024,
            command_timeout: Duration::from_secs(2),
            ..limits
        });
        let handle = runtime.load_plugin(spec).await.unwrap();
        let error = runtime
            .call(&handle.id, "grow", Value::Null)
            .await
            .unwrap_err();
        assert!(
            error.code().starts_with("WSH-RT-05"),
            "unexpected heap error: {error}"
        );
        let _ = runtime.unload_plugin(&handle.id).await;

        // The rest of the runtime stays usable after a heap termination.
        let healthy = runtime
            .load_plugin(plugin_spec(
                temp.path(),
                "export const ok = 1;",
                "after-heap",
                PermissionSet::default(),
            ))
            .await
            .unwrap();
        assert_eq!(
            runtime.unload_plugin(&healthy.id).await.unwrap(),
            ShutdownStatus::Clean
        );
    }

    #[tokio::test]
    async fn unknown_host_methods_are_denied_by_the_global_allowlist() {
        let _serial = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let temp = tempfile::tempdir().unwrap();
        let (runtime, _) = test_runtime(Arc::new(TestHost {
            never: AtomicBool::new(false),
            delay: Duration::ZERO,
        }));
        let source = "import { invoke } from 'wshort:api'; export async function probe(){ try { await invoke('host.evil'); return 'allowed'; } catch(e) { return e.code; } }";
        let handle = runtime
            .load_plugin(plugin_spec(
                temp.path(),
                source,
                "allowlist",
                PermissionSet::default(),
            ))
            .await
            .unwrap();
        assert_eq!(
            runtime
                .call(&handle.id, "probe", Value::Null)
                .await
                .unwrap(),
            json!("WSH-RT-0509")
        );
        assert_eq!(
            runtime.unload_plugin(&handle.id).await.unwrap(),
            ShutdownStatus::Clean
        );
    }

    #[cfg(unix)]
    #[allow(unsafe_code)]
    fn peak_rss_bytes() -> usize {
        let mut usage = std::mem::MaybeUninit::<libc::rusage>::zeroed();
        // SAFETY: getrusage initializes the supplied rusage structure on success.
        let status = unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) };
        if status != 0 {
            return usize::MAX;
        }
        // SAFETY: successful getrusage initialized `usage`.
        let bytes = unsafe { usage.assume_init() }.ru_maxrss as usize;
        #[cfg(target_os = "macos")]
        {
            bytes
        }
        #[cfg(not(target_os = "macos"))]
        {
            bytes.saturating_mul(1024)
        }
    }

    #[cfg(windows)]
    #[allow(unsafe_code)]
    fn peak_rss_bytes() -> usize {
        use windows_sys::Win32::System::ProcessStatus::{
            GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
        };
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        let mut counters = PROCESS_MEMORY_COUNTERS {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            ..Default::default()
        };
        // SAFETY: the structure is writable and the size matches the API contract.
        let result =
            unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
        if result == 0 {
            return usize::MAX;
        }
        counters.PeakWorkingSetSize
    }
}
