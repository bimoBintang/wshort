//! One OS thread, one `deno_core::JsRuntime`, one plugin.

use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use deno_core::{serde_v8, v8, JsRuntime, ModuleSpecifier, RuntimeOptions};
use serde_json::Value;
use tokio::sync::{mpsc, oneshot, watch};
use wshort_domain::WShortError;

use crate::bootstrap;
use crate::context::{HostTaskTracker, PluginContext, PluginId, PluginPhase};
use crate::error::{init_failed, script_failed, terminated};
use crate::ext;
use crate::loader::PluginModuleLoader;
use crate::runtime::{PluginSpec, QuarantineCause, RuntimeConfig, RuntimeLimits, ShutdownStatus};
use crate::watchdog::Watchdog;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminationReason {
    Timeout,
    HeapLimit,
    HostRequest,
    Shutdown,
}

impl TerminationReason {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Timeout => "timeout",
            Self::HeapLimit => "heap limit",
            Self::HostRequest => "host request",
            Self::Shutdown => "shutdown",
        }
    }
}

pub(crate) struct PluginState {
    id: PluginId,
    isolate: Mutex<Option<v8::IsolateHandle>>,
    terminated: std::sync::atomic::AtomicBool,
    reason: Mutex<Option<TerminationReason>>,
    cancel: watch::Sender<bool>,
    terminate_lock: Mutex<()>,
    watchdog: std::sync::atomic::AtomicU8,
}

pub(crate) struct WorkerCompletion {
    done: std::sync::atomic::AtomicBool,
    notify: tokio::sync::Notify,
}

impl WorkerCompletion {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            done: std::sync::atomic::AtomicBool::new(false),
            notify: tokio::sync::Notify::new(),
        })
    }
    pub(crate) fn is_done(&self) -> bool {
        self.done.load(std::sync::atomic::Ordering::Acquire)
    }
    pub(crate) fn finish(&self) {
        self.done.store(true, std::sync::atomic::Ordering::Release);
        self.notify.notify_waiters();
    }
    pub(crate) async fn wait(&self, timeout: Duration) -> bool {
        tokio::time::timeout(timeout, async {
            loop {
                if self.is_done() {
                    return;
                }
                let notified = self.notify.notified();
                if self.is_done() {
                    return;
                }
                notified.await;
            }
        })
        .await
        .is_ok()
    }
    pub(crate) async fn wait_forever(&self) {
        loop {
            if self.is_done() {
                return;
            }
            let notified = self.notify.notified();
            if self.is_done() {
                return;
            }
            notified.await;
        }
    }
}

struct WorkerExitGuard(Arc<WorkerCompletion>);
static ACTIVE_PLUGIN_THREADS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);
impl WorkerExitGuard {
    fn new(completion: Arc<WorkerCompletion>) -> Self {
        ACTIVE_PLUGIN_THREADS.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        Self(completion)
    }
}
impl Drop for WorkerExitGuard {
    fn drop(&mut self) {
        ACTIVE_PLUGIN_THREADS.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
        self.0.finish();
    }
}

impl PluginState {
    pub(crate) fn new(id: PluginId) -> Arc<Self> {
        let (cancel, _) = watch::channel(false);
        Arc::new(Self {
            id,
            isolate: Mutex::new(None),
            terminated: std::sync::atomic::AtomicBool::new(false),
            reason: Mutex::new(None),
            cancel,
            terminate_lock: Mutex::new(()),
            watchdog: std::sync::atomic::AtomicU8::new(WATCHDOG_IDLE),
        })
    }

    pub(crate) fn id(&self) -> &PluginId {
        &self.id
    }

    pub(crate) fn cancel_receiver(&self) -> watch::Receiver<bool> {
        self.cancel.subscribe()
    }

    pub(crate) fn set_isolate(&self, handle: v8::IsolateHandle) {
        let _guard = self
            .terminate_lock
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut slot = self.isolate.lock().unwrap_or_else(|e| e.into_inner());
        *slot = Some(handle);
    }

    pub(crate) fn clear_isolate(&self) {
        let _guard = self
            .terminate_lock
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut slot = self.isolate.lock().unwrap_or_else(|e| e.into_inner());
        *slot = None;
    }

    pub(crate) fn mark_terminated(&self, reason: TerminationReason) {
        let mut slot = self.reason.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_none() {
            *slot = Some(reason);
        }
        self.terminated
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = self.cancel.send_replace(true);
    }

    pub(crate) fn terminate(&self, reason: TerminationReason) {
        let _guard = self
            .terminate_lock
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        self.mark_terminated(reason);
        let handle = self
            .isolate
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(handle) = handle {
            handle.terminate_execution();
        }
    }

    pub(crate) fn terminate_current(&self) {
        let _guard = self
            .terminate_lock
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let handle = self
            .isolate
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(handle) = handle {
            handle.terminate_execution();
        }
    }

    pub(crate) fn reason(&self) -> Option<TerminationReason> {
        *self.reason.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn is_terminated(&self) -> bool {
        self.terminated.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub(crate) fn arm_watchdog(&self) -> bool {
        self.watchdog
            .compare_exchange(
                WATCHDOG_IDLE,
                WATCHDOG_RUNNING,
                std::sync::atomic::Ordering::SeqCst,
                std::sync::atomic::Ordering::SeqCst,
            )
            .is_ok()
    }

    pub(crate) fn disarm_watchdog(&self) -> bool {
        match self.watchdog.compare_exchange(
            WATCHDOG_RUNNING,
            WATCHDOG_IDLE,
            std::sync::atomic::Ordering::SeqCst,
            std::sync::atomic::Ordering::SeqCst,
        ) {
            Ok(WATCHDOG_RUNNING) => true,
            _ => false,
        }
    }

    pub(crate) fn fire_watchdog(&self) -> bool {
        self.watchdog
            .compare_exchange(
                WATCHDOG_RUNNING,
                WATCHDOG_FIRED,
                std::sync::atomic::Ordering::SeqCst,
                std::sync::atomic::Ordering::SeqCst,
            )
            .is_ok()
    }
}

const WATCHDOG_IDLE: u8 = 0;
const WATCHDOG_RUNNING: u8 = 1;
const WATCHDOG_FIRED: u8 = 2;

#[derive(Debug)]
pub(crate) enum Command {
    Eval {
        code: String,
        reply: oneshot::Sender<Result<Value, WShortError>>,
    },
    Call {
        method: String,
        params: Value,
        reply: oneshot::Sender<Result<Value, WShortError>>,
    },
    Shutdown {
        reply: oneshot::Sender<Result<Value, WShortError>>,
    },
}

#[derive(Clone)]
pub struct PluginHandle {
    pub id: PluginId,
    tx: mpsc::Sender<Command>,
    state: Arc<PluginState>,
    join: Arc<Mutex<Option<JoinHandle<()>>>>,
    limits: RuntimeLimits,
    pub(crate) completion: Arc<WorkerCompletion>,
    pub(crate) host_tasks: Arc<HostTaskTracker>,
    shutdown_started: Arc<std::sync::atomic::AtomicBool>,
    shutdown_result: Arc<Mutex<Option<ShutdownStatus>>>,
    shutdown_notify: Arc<tokio::sync::Notify>,
}

impl std::fmt::Debug for PluginHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginHandle")
            .field("id", &self.id)
            .field("terminated", &self.state.is_terminated())
            .finish_non_exhaustive()
    }
}

impl PluginHandle {
    pub(crate) fn new(
        id: PluginId,
        tx: mpsc::Sender<Command>,
        state: Arc<PluginState>,
        join: JoinHandle<()>,
        limits: RuntimeLimits,
        completion: Arc<WorkerCompletion>,
        host_tasks: Arc<HostTaskTracker>,
    ) -> Self {
        Self {
            id,
            tx,
            state,
            join: Arc::new(Mutex::new(Some(join))),
            limits,
            completion,
            host_tasks,
            shutdown_started: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            shutdown_result: Arc::new(Mutex::new(None)),
            shutdown_notify: Arc::new(tokio::sync::Notify::new()),
        }
    }

    pub fn terminate(&self, reason: TerminationReason) -> bool {
        self.state.terminate(reason);
        true
    }

    pub async fn eval(&self, code: impl Into<String>) -> Result<Value, WShortError> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.send(Command::Eval {
            code: code.into(),
            reply: reply_tx,
        })?;
        self.await_reply(reply_rx).await
    }

    pub async fn call(
        &self,
        method: impl Into<String>,
        params: Value,
    ) -> Result<Value, WShortError> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.send(Command::Call {
            method: method.into(),
            params,
            reply: reply_tx,
        })?;
        self.await_reply(reply_rx).await
    }

    pub async fn shutdown(&self) -> Result<ShutdownStatus, WShortError> {
        if !self
            .shutdown_started
            .swap(true, std::sync::atomic::Ordering::AcqRel)
        {
            let handle = self.clone();
            tokio::spawn(async move {
                let status = handle
                    .shutdown_inner()
                    .await
                    .unwrap_or(ShutdownStatus::Forced);
                if let Ok(mut cached) = handle.shutdown_result.lock() {
                    *cached = Some(status);
                }
                handle.shutdown_notify.notify_waiters();
            });
        }
        loop {
            let notified = self.shutdown_notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if let Ok(cached) = self.shutdown_result.lock() {
                if let Some(status) = cached.clone() {
                    return Ok(status);
                }
            }
            notified.await;
        }
    }

    async fn shutdown_inner(&self) -> Result<ShutdownStatus, WShortError> {
        let (reply_tx, reply_rx) = oneshot::channel();
        let graceful_budget = self.limits.command_timeout
            + self.limits.deactivate_timeout
            + self.limits.shutdown_margin;
        let graceful = if self
            .tx
            .try_send(Command::Shutdown { reply: reply_tx })
            .is_ok()
        {
            matches!(
                tokio::time::timeout(graceful_budget, reply_rx).await,
                Ok(Ok(Ok(_)))
            )
        } else {
            false
        };
        let forced = !graceful;
        if forced {
            self.state.terminate(TerminationReason::Shutdown);
        }
        let worker_done = self
            .completion
            .wait(self.limits.worker_termination_grace)
            .await;
        let tasks_done = self
            .host_tasks
            .wait_empty(self.limits.host_task_wait_timeout)
            .await;
        if worker_done {
            let join = self.join.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some(join) = join {
                let _ = tokio::task::spawn_blocking(move || join.join()).await;
            }
            self.state.clear_isolate();
        } else {
            // Never block an async runtime on an unconfirmed worker exit.
            self.join.lock().unwrap_or_else(|e| e.into_inner()).take();
        }
        if worker_done && tasks_done {
            Ok(if forced {
                ShutdownStatus::Forced
            } else {
                ShutdownStatus::Clean
            })
        } else {
            let cause = match (worker_done, tasks_done) {
                (false, false) => QuarantineCause::WorkerAndHostTasksStillRunning,
                (false, true) => QuarantineCause::WorkerNotStopped,
                (true, false) => QuarantineCause::HostTaskStillRunning,
                (true, true) => {
                    return Ok(if forced {
                        ShutdownStatus::Forced
                    } else {
                        ShutdownStatus::Clean
                    })
                }
            };
            Ok(ShutdownStatus::Quarantined(cause))
        }
    }

    fn send(&self, command: Command) -> Result<(), WShortError> {
        match self.tx.try_send(command) {
            Ok(()) => Ok(()),
            Err(mpsc::error::TrySendError::Full(_)) => Err(WShortError::RuntimeBusy {
                plugin: self.id.to_string(),
            }),
            Err(mpsc::error::TrySendError::Closed(_)) => Err(self.terminated_error()),
        }
    }

    async fn await_reply(
        &self,
        reply_rx: oneshot::Receiver<Result<Value, WShortError>>,
    ) -> Result<Value, WShortError> {
        match tokio::time::timeout(
            self.limits.command_timeout + Duration::from_secs(1),
            reply_rx,
        )
        .await
        {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(self.terminated_error()),
            Err(_) => {
                self.state.terminate(TerminationReason::Timeout);
                Err(self.terminated_error())
            }
        }
    }

    fn terminated_error(&self) -> WShortError {
        if let Some(reason) = self.state.reason() {
            terminated(&self.id, reason)
        } else {
            WShortError::RuntimeTerminated {
                plugin: self.id.to_string(),
                reason: "runtime channel closed".to_owned(),
            }
        }
    }
}

pub(crate) fn spawn_plugin_thread(
    id: PluginId,
    spec: PluginSpec,
    config: Arc<RuntimeConfig>,
    state: Arc<PluginState>,
    ready_tx: oneshot::Sender<Result<(), WShortError>>,
    activation_tx: oneshot::Sender<Result<(), WShortError>>,
    rx: mpsc::Receiver<Command>,
    completion: Arc<WorkerCompletion>,
    host_runtime: tokio::runtime::Handle,
    host_tasks: Arc<HostTaskTracker>,
) -> std::io::Result<JoinHandle<()>> {
    let name = format!("wshort-plugin-{id}");
    thread::Builder::new().name(name).spawn(move || {
        let _exit_guard = WorkerExitGuard::new(completion);
        let result = run_plugin_thread(
            id,
            spec,
            config,
            state,
            ready_tx,
            activation_tx,
            rx,
            host_runtime,
            host_tasks,
        );
        if let Err(error) = result {
            tracing::error!(target: "wshort.runtime", "{}", error);
        }
    })
}

#[cfg(test)]
pub(crate) fn active_worker_count() -> usize {
    ACTIVE_PLUGIN_THREADS.load(std::sync::atomic::Ordering::Acquire)
}

fn run_plugin_thread(
    id: PluginId,
    spec: PluginSpec,
    config: Arc<RuntimeConfig>,
    state: Arc<PluginState>,
    ready_tx: oneshot::Sender<Result<(), WShortError>>,
    activation_tx: oneshot::Sender<Result<(), WShortError>>,
    rx: mpsc::Receiver<Command>,
    host_runtime: tokio::runtime::Handle,
    host_tasks: Arc<HostTaskTracker>,
) -> Result<(), WShortError> {
    static INIT_PLATFORM: std::sync::Once = std::sync::Once::new();
    INIT_PLATFORM.call_once(|| {
        deno_core::JsRuntime::init_platform(None);
    });

    let tokio_runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .map_err(|e| init_failed("create tokio runtime", e))?;

    tokio_runtime.block_on(async move {
        let limits = spec
            .limits
            .clone()
            .unwrap_or_else(|| config.default_limits.clone());

        let loader = std::rc::Rc::new(PluginModuleLoader::new(
            spec.root.clone(),
            Arc::clone(&config.cache),
            limits.max_module_bytes,
        )?);
        let loader_for_denial = std::rc::Rc::clone(&loader);

        let entry_specifier = ModuleSpecifier::from_file_path(&spec.entry).map_err(|()| {
            WShortError::ModuleResolveDenied {
                specifier: spec.entry.display().to_string(),
                reason: "entry path is not a valid file URL".to_owned(),
            }
        })?;

        let mut create_params = v8::CreateParams::default();
        create_params = create_params.heap_limits(0, limits.heap_limit_bytes);

        let runtime_options = RuntimeOptions {
            module_loader: Some(loader),
            extensions: vec![ext::wshort_ext::init()],
            create_params: Some(create_params),
            ..Default::default()
        };

        let mut js = match JsRuntime::try_new(runtime_options) {
            Ok(runtime) => runtime,
            Err(error) => {
                let _ = ready_tx.send(Err(init_failed("create runtime", error)));
                return Ok(());
            }
        };

        let handle = js.v8_isolate().thread_safe_handle();
        state.set_isolate(handle);

        let heap_state = Arc::clone(&state);
        js.add_near_heap_limit_callback(move |current_limit, _initial_limit| {
            heap_state.mark_terminated(TerminationReason::HeapLimit);
            heap_state.terminate_current();
            current_limit.saturating_mul(2)
        });

        let watchdog = match Watchdog::start(Arc::clone(&state)) {
            Ok(watchdog) => watchdog,
            Err(error) => {
                let _ = ready_tx.send(Err(error));
                state.clear_isolate();
                return Ok(());
            }
        };

        if ready_tx.send(Ok(())).is_err() {
            watchdog.stop();
            state.clear_isolate();
            return Ok(());
        }

        let activation = async {
            if !state.arm_watchdog() {
                return Err(terminated(&id, TerminationReason::Timeout));
            }
            if !watchdog.arm(1, limits.activation_timeout) {
                state.disarm_watchdog();
                return Err(init_failed("arm watchdog", "watchdog channel closed"));
            }

            let plugin_context = PluginContext::new(
                id.clone(),
                spec.permissions.clone(),
                Arc::clone(&config.host),
                host_runtime.clone(),
                Arc::clone(&host_tasks),
                Arc::clone(&spec.state_quota),
                state.cancel_receiver(),
            );
            {
                let op_state = js.op_state();
                let mut op_state = op_state.borrow_mut();
                op_state.put(plugin_context.clone());
            }

            bootstrap::bootstrap(&mut js)?;

            let module_id = js
                .load_main_es_module(&entry_specifier)
                .await
                .map_err(|error| {
                    if let Some(denial) = loader_for_denial.take_denial() {
                        WShortError::ModuleResolveDenied {
                            specifier: entry_specifier.to_string(),
                            reason: denial,
                        }
                    } else {
                        init_failed("load module", error)
                    }
                })?;

            let evaluation = js.mod_evaluate(module_id);
            js.run_event_loop(Default::default())
                .await
                .map_err(|error| init_failed("run event loop", error))?;
            evaluation
                .await
                .map_err(|error| init_failed("evaluate module", error))?;

            let namespace = js
                .get_module_namespace(module_id)
                .map_err(|error| init_failed("module namespace", error))?;

            if let Some(_on_activate) = get_export(&mut js, &namespace, "onActivate") {
                let result =
                    call_export(&mut js, &namespace, "onActivate", serde_json::Value::Null).await;
                if let Err(error) = result {
                    return Err(error);
                }
                drain_host_tasks(
                    &mut js,
                    &plugin_context,
                    tokio::time::Instant::now() + limits.activation_timeout,
                )
                .await?;
            }

            Ok((js, namespace, plugin_context))
        }
        .await;

        let disarmed = state.disarm_watchdog();
        watchdog.disarm(1);

        let (mut js, namespace, plugin_context) = match activation {
            Ok(value) if disarmed && !state.is_terminated() => value,
            Ok(_) => {
                let _ = activation_tx.send(Err(terminated(&id, TerminationReason::Timeout)));
                watchdog.stop();
                state.clear_isolate();
                return Ok(());
            }
            Err(error) => {
                let _ = activation_tx.send(Err(error));
                watchdog.stop();
                state.clear_isolate();
                return Ok(());
            }
        };

        if activation_tx.send(Ok(())).is_err() {
            watchdog.stop();
            state.clear_isolate();
            return Ok(());
        }

        let loop_result = command_loop(
            &mut js,
            namespace,
            rx,
            Arc::clone(&state),
            watchdog,
            id.clone(),
            limits.clone(),
            plugin_context,
            Arc::clone(&config),
        )
        .await;

        let _ = loop_result;
        Ok(())
    })
}

fn record_plugin_fault(config: &RuntimeConfig, plugin: &PluginId, error: &WShortError) -> bool {
    if !error.counts_toward_plugin_strike() {
        return config
            .strike_policy
            .lock()
            .map(|policy| policy.is_quarantined(plugin.as_str()))
            .unwrap_or(true);
    }
    let outcome = config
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
    outcome.quarantined
}

async fn command_loop(
    js: &mut JsRuntime,
    namespace: v8::Global<v8::Object>,
    mut rx: mpsc::Receiver<Command>,
    state: Arc<PluginState>,
    watchdog: Watchdog,
    id: PluginId,
    limits: RuntimeLimits,
    plugin_context: PluginContext,
    config: Arc<RuntimeConfig>,
) -> Result<(), WShortError> {
    let mut cancel = state.cancel_receiver();
    let mut generation = 1_u64;

    loop {
        tokio::select! {
            command = rx.recv() => {
                let Some(command) = command else { break; };
                match command {
                    Command::Shutdown { reply } => {
                        generation += 1;
                        let armed = state.arm_watchdog() && watchdog.arm(generation, limits.deactivate_timeout);
                        if !armed { state.terminate(TerminationReason::Shutdown); }
                        plugin_context.set_phase(PluginPhase::Deactivating);
                        let result = deactivate_export(js, &namespace, &plugin_context, limits.deactivate_timeout, &state).await;
                        state.disarm_watchdog();
                        watchdog.disarm(generation);
                        let _ = reply.send(result.map(|_| Value::Null));
                        break;
                    }
                    Command::Eval { code, reply } => {
                        generation += 1;
                        if !state.arm_watchdog() {
                            let err = terminated(&state.id(), TerminationReason::Timeout);
                            let _ = record_plugin_fault(&config, &id, &err);
                            let _ = reply.send(Err(err));
                            break;
                        }
                        if !watchdog.arm(generation, limits.command_timeout) {
                            state.disarm_watchdog();
                            let err = init_failed("arm watchdog", "watchdog channel closed");
                            let _ = reply.send(Err(err));
                            break;
                        }

                        let deadline = tokio::time::Instant::now() + limits.command_timeout;
                        let result = match eval_js(js, &code).await {
                            Ok(value) => drain_host_tasks(js, &plugin_context, deadline).await.map(|()| value),
                            Err(error) => Err(error),
                        };
                        let disarmed = state.disarm_watchdog();
                        watchdog.disarm(generation);

                        if !disarmed || state.is_terminated() {
                            let err = terminated_error(&state, &id);
                            let _ = record_plugin_fault(&config, &id, &err);
                            let _ = reply.send(Err(err));
                            break;
                        }
                        let quarantined = if let Err(ref err) = result {
                            record_plugin_fault(&config, &id, err)
                        } else {
                            false
                        };
                        let _ = reply.send(result);
                        if quarantined {
                            state.terminate(TerminationReason::HostRequest);
                            break;
                        }
                    }
                    Command::Call { method, params, reply } => {
                        generation += 1;
                        if !state.arm_watchdog() {
                            let err = terminated(&state.id(), TerminationReason::Timeout);
                            let _ = record_plugin_fault(&config, &id, &err);
                            let _ = reply.send(Err(err));
                            break;
                        }
                        if !watchdog.arm(generation, limits.command_timeout) {
                            state.disarm_watchdog();
                            let err = init_failed("arm watchdog", "watchdog channel closed");
                            let _ = reply.send(Err(err));
                            break;
                        }

                        let deadline = tokio::time::Instant::now() + limits.command_timeout;
                        let result = match call_export(js, &namespace, &method, params).await {
                            Ok(value) => drain_host_tasks(js, &plugin_context, deadline).await.map(|()| value),
                            Err(error) => Err(error),
                        };
                        let disarmed = state.disarm_watchdog();
                        watchdog.disarm(generation);

                        if !disarmed || state.is_terminated() {
                            let err = terminated_error(&state, &id);
                            let _ = record_plugin_fault(&config, &id, &err);
                            let _ = reply.send(Err(err));
                            break;
                        }
                        let quarantined = if let Err(ref err) = result {
                            record_plugin_fault(&config, &id, err)
                        } else {
                            false
                        };
                        let _ = reply.send(result);
                        if quarantined {
                            state.terminate(TerminationReason::HostRequest);
                            break;
                        }
                    }
                }
            }
            _ = cancel.changed() => {
                break;
            }
        }
    }

    watchdog.stop();
    state.clear_isolate();
    Ok(())
}

fn terminated_error(state: &PluginState, id: &PluginId) -> WShortError {
    if let Some(reason) = state.reason() {
        terminated(id, reason)
    } else {
        WShortError::RuntimeTerminated {
            plugin: id.to_string(),
            reason: "runtime terminated".to_owned(),
        }
    }
}

async fn eval_js(js: &mut JsRuntime, code: &str) -> Result<Value, WShortError> {
    let promise = js
        .execute_script("wshort:eval", code.to_owned())
        .map_err(|error| script_failed(error))?;
    let value = js
        .resolve(promise)
        .await
        .map_err(|error| script_failed(error))?;
    value_to_json(js, value)
}

async fn drain_host_tasks(
    js: &mut JsRuntime,
    context: &PluginContext,
    deadline: tokio::time::Instant,
) -> Result<(), WShortError> {
    loop {
        if context.host_tasks.count() == 0 {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return Ok(());
            }
            tokio::time::timeout(remaining, js.run_event_loop(Default::default()))
                .await
                .map_err(|_| WShortError::OutstandingHostOps {
                    plugin: context.id.to_string(),
                })?
                .map_err(script_failed)?;
            return Ok(());
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err(WShortError::OutstandingHostOps {
                plugin: context.id.to_string(),
            });
        }
        tokio::select! {
            result = js.run_event_loop(Default::default()) => result.map_err(script_failed)?,
            empty = context.host_tasks.wait_empty(remaining) => {
                if !empty { return Err(WShortError::OutstandingHostOps { plugin: context.id.to_string() }); }
            }
        }
    }
}

async fn deactivate_export(
    js: &mut JsRuntime,
    namespace: &v8::Global<v8::Object>,
    context: &PluginContext,
    timeout: Duration,
    state: &PluginState,
) -> Result<(), WShortError> {
    context.set_phase(PluginPhase::Deactivating);
    if get_export(js, namespace, "onDeactivate").is_none() {
        return Ok(());
    }
    let deadline = tokio::time::Instant::now() + timeout;
    match tokio::time::timeout(timeout, async {
        call_export(js, namespace, "onDeactivate", Value::Null).await?;
        drain_host_tasks(js, context, deadline).await
    })
    .await
    {
        Ok(result) => result,
        Err(_) => {
            state.terminate(TerminationReason::Timeout);
            Err(WShortError::Timeout {
                ms: timeout.as_millis() as u64,
                op: "plugin onDeactivate".to_owned(),
            })
        }
    }
}

fn get_export(
    js: &mut JsRuntime,
    namespace: &v8::Global<v8::Object>,
    name: &str,
) -> Option<v8::Global<v8::Function>> {
    deno_core::scope!(scope, js);
    let namespace = v8::Local::new(scope, namespace);
    let object = namespace.to_object(scope)?;
    let key = v8::String::new(scope, name)?;
    let value = object.get(scope, key.into())?;
    let function = v8::Local::<v8::Function>::try_from(value).ok()?;
    Some(v8::Global::new(scope, function))
}

async fn call_export(
    js: &mut JsRuntime,
    namespace: &v8::Global<v8::Object>,
    name: &str,
    params: Value,
) -> Result<Value, WShortError> {
    let (function, args) = {
        deno_core::scope!(scope, js);
        let namespace_local = v8::Local::new(scope, namespace);
        let object = namespace_local
            .to_object(scope)
            .ok_or_else(|| script_failed("plugin namespace is not an object"))?;
        let key = v8::String::new(scope, name)
            .ok_or_else(|| script_failed("could not allocate property name"))?;
        let value = object
            .get(scope, key.into())
            .ok_or_else(|| script_failed(format!("export {name} is missing")))?;
        let function = v8::Local::<v8::Function>::try_from(value)
            .map_err(|_| script_failed(format!("export {name} is not a function")))?;
        let function = v8::Global::new(scope, function);

        let arg_values = if params.is_array() {
            params.as_array().cloned().unwrap_or_default()
        } else {
            vec![params]
        };

        let mut args = Vec::with_capacity(arg_values.len());
        for arg in arg_values {
            let value = serde_v8::to_v8(scope, &arg).map_err(|error| script_failed(error))?;
            args.push(v8::Global::new(scope, value));
        }

        (function, args)
    };

    let future = js.call_with_args(&function, &args);
    let future = Box::pin(future);
    let result = js
        .with_event_loop_promise(future, Default::default())
        .await
        .map_err(|error| script_failed(error))?;
    value_to_json(js, result)
}

fn value_to_json(js: &mut JsRuntime, value: v8::Global<v8::Value>) -> Result<Value, WShortError> {
    deno_core::scope!(scope, js);
    let value = v8::Local::new(scope, value);
    if value.is_undefined() || value.is_null() {
        return Ok(Value::Null);
    }
    serde_v8::from_v8(scope, value).map_err(|error| script_failed(error))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod worker_completion_tests {
    use super::*;

    #[test]
    fn worker_exit_guard_signals_completion_during_unwind() {
        let completion = WorkerCompletion::new();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe({
            let completion = Arc::clone(&completion);
            move || {
                let _guard = WorkerExitGuard::new(completion);
                panic!("test panic");
            }
        }));
        assert!(result.is_err());
        assert!(completion.is_done());
    }
}
