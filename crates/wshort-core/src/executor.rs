//! Use-case orchestration: validation, permission gates, idempotency, timeout.
//!
//! The core never touches COM, HTTP, V8, or the filesystem directly. Everything
//! external goes through a port (see `crate::ports`).

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Map, Value};

use wshort_domain::{
    new_trace_id, Capability, CapabilitySet, CommandId, CommandRegistry, CommandSpec, ContextField,
    ContextReadOptions, DocumentContext, DocumentInfo, DocumentOp, ExecutionResult, ExportOutcome,
    ImportOutcome, Permission, PermissionSet, Preset, Result, SelectionInfo, SelectionKind,
    WShortError,
};

use crate::idempotency::{Begin, IdempotencyConfig, IdempotencyKey, IdempotencyTable};
use crate::methods;
use crate::ports::{Clock, SettingsPort, WordPort};
use crate::subscription::{ContextEvent, SubscriptionManager};

/// Default request timeout from `docs/API_SPECIFICATION.md` section 8.
pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_millis(10_000);

/// Identity making a request. Plugins get the grants the host approved; the
/// desktop UI uses [`Principal::desktop`].
#[derive(Clone, Debug)]
pub struct Principal {
    id: String,
    permissions: PermissionSet,
}

impl Principal {
    /// A plugin principal with explicit grants.
    #[must_use]
    pub fn plugin(id: impl Into<String>, permissions: PermissionSet) -> Self {
        Self {
            id: id.into(),
            permissions,
        }
    }

    /// The trusted desktop UI: every permission.
    #[must_use]
    pub fn desktop() -> Self {
        Self {
            id: "desktop".to_owned(),
            permissions: PermissionSet::all(),
        }
    }

    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Fail closed when the grant is missing.
    pub fn require(&self, permission: Permission) -> Result<()> {
        if self.permissions.allows(permission) {
            return Ok(());
        }
        Err(WShortError::PermissionDenied {
            perm: permission.as_str().to_owned(),
            plugin: self.id.clone(),
        })
    }
}

/// Where a builtin command goes. Plugin-provided handlers arrive in a later
/// milestone; builtins route to a typed document method with default params.
#[derive(Clone, Debug)]
pub struct CommandRoute {
    method: &'static str,
    params: Value,
}

impl CommandRoute {
    /// Validate the method name now, so registration fails loudly.
    pub fn new(method: &'static str, params: Value) -> Result<Self> {
        if methods::descriptor(method).is_none() {
            return Err(WShortError::MethodNotFound {
                method: method.to_owned(),
            });
        }
        let params = match params {
            Value::Null => Value::Object(Map::new()),
            other => other,
        };
        if !params.is_object() {
            return Err(WShortError::InvalidParams {
                method: method.to_owned(),
                detail: "default command params must be a JSON object".to_owned(),
            });
        }
        Ok(Self { method, params })
    }

    #[must_use]
    pub fn method(&self) -> &'static str {
        self.method
    }

    #[must_use]
    pub fn params(&self) -> &Value {
        &self.params
    }
}

#[derive(Debug, Default)]
struct ShortcutState {
    index: wshort_shortcut::ShortcutIndex,
    meta: std::collections::BTreeMap<String, wshort_domain::ShortcutBinding>,
}

fn rebuild_shortcut_index(state: &mut ShortcutState) {
    state.index = wshort_shortcut::ShortcutIndex::new();
    for (id, meta) in &state.meta {
        if meta.disabled {
            continue;
        }
        if let Ok(ch) = wshort_shortcut::parse_chord(&meta.chord) {
            state.index.insert(wshort_shortcut::Binding {
                id: wshort_shortcut::BindingId(id.clone()),
                chord: ch,
                command: meta.command.clone(),
                priority: 0,
            });
        }
    }
}

/// Application facade. Cheap to wrap in `Arc` and share between transports.
pub struct Core {
    word: Arc<dyn WordPort>,
    clock: Arc<dyn Clock>,
    idempotency: IdempotencyTable,
    specs: CommandRegistry,
    routes: BTreeMap<CommandId, CommandRoute>,
    shortcuts: std::sync::Mutex<ShortcutState>,
    settings: Option<Arc<dyn SettingsPort>>,
    subscriptions: SubscriptionManager,
    request_timeout: Duration,
}

impl Core {
    #[must_use]
    pub fn new(word: Arc<dyn WordPort>, clock: Arc<dyn Clock>) -> Self {
        Self::with_config(word, clock, IdempotencyConfig::default())
    }

    #[must_use]
    pub fn with_config(
        word: Arc<dyn WordPort>,
        clock: Arc<dyn Clock>,
        idempotency: IdempotencyConfig,
    ) -> Self {
        Self {
            idempotency: IdempotencyTable::new(Arc::clone(&clock), idempotency),
            word,
            clock,
            specs: CommandRegistry::new(),
            routes: BTreeMap::new(),
            shortcuts: std::sync::Mutex::new(ShortcutState::default()),
            settings: None,
            subscriptions: SubscriptionManager::new(),
            request_timeout: DEFAULT_REQUEST_TIMEOUT,
        }
    }

    #[must_use]
    pub fn with_settings(mut self, settings: Arc<dyn SettingsPort>) -> Self {
        self.settings = Some(settings);
        self
    }

    #[must_use]
    pub fn request_timeout(mut self, timeout: Duration) -> Self {
        self.request_timeout = timeout;
        self
    }

    #[must_use]
    pub fn capabilities(&self) -> CapabilitySet {
        self.word.capabilities()
    }

    #[must_use]
    pub fn commands(&self) -> Vec<&CommandSpec> {
        self.specs.list(None)
    }

    #[must_use]
    pub fn commands_by_category(
        &self,
        category: Option<wshort_domain::CommandCategory>,
    ) -> Vec<&CommandSpec> {
        self.specs.list(category)
    }

    /// Register the curated set of builtin commands.
    pub fn register_builtins(&mut self) -> Result<()> {
        crate::builtins::register_builtins(self)
    }

    /// Register a shortcut binding in the internal index.
    pub fn register_shortcut(&self, binding: wshort_shortcut::Binding) {
        let mut state = self.shortcuts.lock().unwrap_or_else(|e| e.into_inner());
        state.index.insert(binding);
    }

    /// Replace all shortcut bindings in the internal index.
    pub fn replace_shortcuts(&self, bindings: impl IntoIterator<Item = wshort_shortcut::Binding>) {
        let mut state = self.shortcuts.lock().unwrap_or_else(|e| e.into_inner());
        state.index = wshort_shortcut::ShortcutIndex::new();
        for binding in bindings {
            state.index.insert(binding);
        }
    }

    /// Resolve a chord to the highest-priority binding. Internal only; not exposed as JSON-RPC.
    #[must_use]
    pub fn resolve_shortcut(
        &self,
        chord: wshort_domain::Chord,
    ) -> Option<wshort_shortcut::Binding> {
        let state = self.shortcuts.lock().unwrap_or_else(|e| e.into_inner());
        state.index.resolve(chord).cloned()
    }

    /// Resolve a chord string (e.g. "Ctrl+Alt+1") to the highest-priority binding.
    pub fn resolve_shortcut_str(&self, chord: &str) -> Result<Option<wshort_shortcut::Binding>> {
        let chord =
            wshort_shortcut::parse_chord(chord).map_err(|e| WShortError::InvalidParams {
                method: "shortcut.resolve".to_owned(),
                detail: e.to_string(),
            })?;
        let state = self.shortcuts.lock().unwrap_or_else(|e| e.into_inner());
        Ok(state.index.resolve(chord).cloned())
    }

    #[must_use]
    pub fn shortcut_count(&self) -> usize {
        let state = self.shortcuts.lock().unwrap_or_else(|e| e.into_inner());
        state.index.len()
    }

    /// `shortcut.list`: list bindings (in-memory Phase D).
    pub fn list_shortcuts(
        &self,
        principal: &Principal,
        include_disabled: bool,
    ) -> Result<Vec<wshort_domain::ShortcutBinding>> {
        principal.require(Permission::Settings)?;
        let state = self.shortcuts.lock().unwrap_or_else(|e| e.into_inner());
        let mut out: Vec<wshort_domain::ShortcutBinding> = state
            .meta
            .values()
            .filter(|b| include_disabled || !b.disabled)
            .cloned()
            .collect();
        out.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(out)
    }

    /// `shortcut.set`: upsert a binding, returning conflicts (Phase D: single chord only).
    pub fn set_shortcut(
        &self,
        principal: &Principal,
        mut binding: wshort_domain::ShortcutBinding,
    ) -> Result<(
        wshort_domain::ShortcutBinding,
        Vec<wshort_domain::ShortcutConflictInfo>,
    )> {
        principal.require(Permission::Settings)?;
        self.require_capability(Capability::ShortcutRegister)?;
        if binding.chord.trim().is_empty() {
            return Err(WShortError::InvalidParams {
                method: "shortcut.set".to_owned(),
                detail: "chord is required".to_owned(),
            });
        }
        if binding.command.trim().is_empty() {
            return Err(WShortError::InvalidParams {
                method: "shortcut.set".to_owned(),
                detail: "command is required".to_owned(),
            });
        }
        let _chord = wshort_shortcut::parse_chord(&binding.chord).map_err(|e| {
            WShortError::InvalidParams {
                method: "shortcut.set".to_owned(),
                detail: e.to_string(),
            }
        })?;
        let id = binding
            .id
            .clone()
            .unwrap_or_else(|| format!("{}::{}", binding.command, binding.chord));
        binding.id = Some(id.clone());

        let mut state = self.shortcuts.lock().unwrap_or_else(|e| e.into_inner());
        let mut conflicts = Vec::new();
        for (other_id, other) in &state.meta {
            if other_id == &id || other.disabled {
                continue;
            }
            if other.chord == binding.chord {
                conflicts.push(wshort_domain::ShortcutConflictInfo {
                    chord: binding.chord.clone(),
                    with_binding_id: other_id.clone(),
                    severity: "warning".to_owned(),
                });
            }
        }

        state.meta.insert(id.clone(), binding.clone());
        rebuild_shortcut_index(&mut state);
        Ok((binding, conflicts))
    }

    /// `shortcut.remove`
    pub fn remove_shortcut(&self, principal: &Principal, id: &str) -> Result<()> {
        principal.require(Permission::Settings)?;
        let mut state = self.shortcuts.lock().unwrap_or_else(|e| e.into_inner());
        state.meta.remove(id);
        rebuild_shortcut_index(&mut state);
        Ok(())
    }

    /// `shortcut.detectConflicts`: check conflicts for given bindings or current index.
    pub fn detect_shortcut_conflicts(
        &self,
        principal: &Principal,
        bindings: Option<Vec<wshort_domain::ShortcutBinding>>,
    ) -> Result<Vec<wshort_domain::ShortcutConflictInfo>> {
        principal.require(Permission::Settings)?;
        if let Some(source) = bindings {
            let mut out = Vec::new();
            for (i, a) in source.iter().enumerate() {
                for b in source.iter().skip(i + 1) {
                    if a.chord == b.chord {
                        let a_id = a.id.clone().unwrap_or_else(|| a.command.clone());
                        let b_id = b.id.clone().unwrap_or_else(|| b.command.clone());
                        out.push(wshort_domain::ShortcutConflictInfo {
                            chord: a.chord.clone(),
                            with_binding_id: b_id.clone(),
                            severity: "warning".to_owned(),
                        });
                        out.push(wshort_domain::ShortcutConflictInfo {
                            chord: b.chord.clone(),
                            with_binding_id: a_id,
                            severity: "warning".to_owned(),
                        });
                    }
                }
            }
            return Ok(out);
        }
        let state = self.shortcuts.lock().unwrap_or_else(|e| e.into_inner());
        // Use ShortcutIndex::duplicates() as the source of truth for current index conflicts.
        let mut out = Vec::new();
        for (_chord_id, group) in state.index.duplicates() {
            let chord = group
                .first()
                .and_then(|b| state.meta.get(&b.id.0).map(|m| m.chord.clone()))
                .unwrap_or_default();
            for b in &group {
                let other = group
                    .iter()
                    .find(|o| o.id != b.id)
                    .map(|o| o.id.0.clone())
                    .unwrap_or_default();
                out.push(wshort_domain::ShortcutConflictInfo {
                    chord: chord.clone(),
                    with_binding_id: other,
                    severity: "warning".to_owned(),
                });
            }
        }
        if out.is_empty() {
            let source: Vec<wshort_domain::ShortcutBinding> =
                state.meta.values().cloned().collect();
            drop(state);
            for (i, a) in source.iter().enumerate() {
                for b in source.iter().skip(i + 1) {
                    if a.chord == b.chord {
                        let a_id = a.id.clone().unwrap_or_else(|| a.command.clone());
                        let b_id = b.id.clone().unwrap_or_else(|| b.command.clone());
                        out.push(wshort_domain::ShortcutConflictInfo {
                            chord: a.chord.clone(),
                            with_binding_id: b_id.clone(),
                            severity: "warning".to_owned(),
                        });
                        out.push(wshort_domain::ShortcutConflictInfo {
                            chord: b.chord.clone(),
                            with_binding_id: a_id,
                            severity: "warning".to_owned(),
                        });
                    }
                }
            }
            return Ok(out);
        }
        Ok(out)
    }

    /// Register a builtin command. The spec must describe the same permission
    /// and capability as the route; a mismatch is a startup bug, not a warning.
    pub fn register_command(&mut self, spec: CommandSpec, route: CommandRoute) -> Result<()> {
        let descriptor =
            methods::descriptor(route.method()).ok_or_else(|| WShortError::MethodNotFound {
                method: route.method().to_owned(),
            })?;
        if spec.permission != descriptor.permission
            || spec.capability != Some(descriptor.capability)
        {
            return Err(WShortError::ConfigInvalid {
                path: "command.route".to_owned(),
                message: format!(
                    "command {} does not match method {}",
                    spec.id, descriptor.name
                ),
            });
        }
        self.specs.register(spec.clone())?;
        self.routes.insert(spec.id, route);
        Ok(())
    }

    /// Subscribe to context updates (core-only, no JSON-RPC in Phase D).
    pub fn subscribe_context(&self) -> wshort_domain::SubscriptionId {
        self.subscriptions.subscribe()
    }

    pub fn unsubscribe_context(&self, id: &wshort_domain::SubscriptionId) -> bool {
        self.subscriptions.unsubscribe(id)
    }

    /// Publish a context snapshot to subscribers with coalescing (<= 8/sec).
    pub fn publish_context(&self, context: DocumentContext, now_ms: u64) -> Vec<ContextEvent> {
        self.subscriptions.publish(context, now_ms)
    }

    pub fn drain_context_events(&self, now_ms: u64) -> Vec<ContextEvent> {
        self.subscriptions.drain_ready(now_ms)
    }

    fn require_settings(&self) -> Result<&Arc<dyn SettingsPort>> {
        self.settings
            .as_ref()
            .ok_or_else(|| WShortError::CapabilityUnavailable {
                capability: "settings.store".to_owned(),
            })
    }

    /// `preset.list`: list available presets.
    pub async fn list_presets(&self, principal: &Principal) -> Result<Vec<Preset>> {
        principal.require(Permission::Settings)?;
        let settings = self.require_settings()?;
        match tokio::time::timeout(self.request_timeout, settings.list_presets()).await {
            Ok(result) => result,
            Err(_) => Err(self.timeout("preset.list")),
        }
    }

    /// `preset.remove`: delete a preset.
    pub async fn remove_preset(&self, principal: &Principal, id: &str) -> Result<bool> {
        principal.require(Permission::Settings)?;
        let settings = self.require_settings()?;
        match tokio::time::timeout(self.request_timeout, settings.delete_preset(id)).await {
            Ok(result) => result,
            Err(_) => Err(self.timeout("preset.remove")),
        }
    }

    /// `preset.apply`: apply preset atomically. Requires idempotency key.
    pub async fn apply_preset(
        &self,
        principal: &Principal,
        id: &str,
        idempotency_key: Option<&str>,
    ) -> Result<ExecutionResult> {
        let method = "preset.apply";
        principal.require(Permission::DocumentWrite)?;
        let settings = self.require_settings()?;

        let key = match idempotency_key {
            Some(raw) => IdempotencyKey::parse(method, raw)?,
            None => {
                return Err(WShortError::IdempotencyKeyRequired {
                    method: method.to_owned(),
                })
            }
        };
        let params = serde_json::json!({ "id": id });
        let hash = request_hash(method, &params)?;

        match self.idempotency.begin(principal.id(), method, &key, hash)? {
            Begin::Fresh => {}
            Begin::Replay(payload) => {
                let mut replay: ExecutionResult =
                    serde_json::from_str(&payload).map_err(|error| WShortError::Internal {
                        message: format!("stored idempotency result is corrupt: {error}"),
                    })?;
                replay.replayed = true;
                return Ok(replay);
            }
            Begin::Unknown => {
                return Err(WShortError::IdempotencyUnknown {
                    method: method.to_owned(),
                })
            }
            Begin::TooLarge => {
                return Err(WShortError::IdempotencyResultTooLarge {
                    method: method.to_owned(),
                })
            }
        }

        let started = self.clock.now_ms();
        let preset = match tokio::time::timeout(self.request_timeout, settings.get_preset(id)).await
        {
            Ok(Ok(p)) => p,
            Ok(Err(e)) => {
                self.idempotency.abort(principal.id(), method, &key);
                return Err(e);
            }
            Err(_) => {
                self.idempotency.abort(principal.id(), method, &key);
                return Err(self.timeout(method));
            }
        };

        match tokio::time::timeout(self.request_timeout, settings.apply_preset(&preset)).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                // Mutation may have partially run; keep reservation for IdempotencyUnknown.
                return Err(error);
            }
            Err(_) => return Err(self.timeout(method)),
        }

        let result = ExecutionResult {
            ok: true,
            method: method.to_owned(),
            trace_id: new_trace_id(),
            duration_ms: elapsed_ms(self.clock.as_ref(), started),
            affected: None,
            warnings: Vec::new(),
            replayed: false,
        };
        let payload = serde_json::to_string(&result).map_err(|error| WShortError::Internal {
            message: format!("could not serialize execution result: {error}"),
        })?;
        self.idempotency
            .complete(principal.id(), method, &key, &payload)?;
        Ok(result)
    }

    /// `config.export`: export config as base64 zip blob.
    pub async fn export_config(
        &self,
        principal: &Principal,
        include_plugins: bool,
    ) -> Result<ExportOutcome> {
        principal.require(Permission::Settings)?;
        let settings = self.require_settings()?;
        match tokio::time::timeout(
            self.request_timeout,
            settings.export_config(include_plugins),
        )
        .await
        {
            Ok(result) => result,
            Err(_) => Err(self.timeout("config.export")),
        }
    }

    /// `config.import`: import config from base64 zip blob.
    pub async fn import_config(
        &self,
        principal: &Principal,
        blob_base64: &str,
        dry_run: bool,
    ) -> Result<ImportOutcome> {
        principal.require(Permission::Settings)?;
        let settings = self.require_settings()?;
        match tokio::time::timeout(
            self.request_timeout,
            settings.import_config(blob_base64, dry_run),
        )
        .await
        {
            Ok(result) => result,
            Err(_) => Err(self.timeout("config.import")),
        }
    }

    /// `config.reset`: restore embedded default config.
    pub async fn reset_config(&self, principal: &Principal) -> Result<()> {
        principal.require(Permission::Settings)?;
        let settings = self.require_settings()?;
        match tokio::time::timeout(self.request_timeout, settings.reset_config()).await {
            Ok(result) => result,
            Err(_) => Err(self.timeout("config.reset")),
        }
    }

    /// `context.get`: read document state.
    pub async fn read_context(
        &self,
        principal: &Principal,
        opts: ContextReadOptions,
    ) -> Result<DocumentContext> {
        self.require_capability(Capability::DocumentReadContext)?;
        principal.require(Permission::DocumentRead)?;

        let mut ctx = match tokio::time::timeout(self.request_timeout, self.word.context()).await {
            Ok(result) => result?,
            Err(_) => return Err(self.timeout("context.get")),
        };

        let opts = opts.normalized();
        let max = opts.max_preview_bytes;
        if ctx.selection.text_preview.len() > max {
            let mut end = max;
            while end > 0 && !ctx.selection.text_preview.is_char_boundary(end) {
                end -= 1;
            }
            ctx.selection.text_preview.truncate(end);
        }

        if !opts.includes(ContextField::Document) {
            ctx.document = DocumentInfo {
                name: String::new(),
                path: None,
                read_only: ctx.document.read_only,
            };
        }
        if !opts.includes(ContextField::Selection) {
            ctx.selection = SelectionInfo {
                kind: SelectionKind::None,
                text_preview: String::new(),
                paragraph_index: None,
            };
        }
        if !opts.includes(ContextField::Cursor) {
            ctx.cursor = None;
        }

        Ok(ctx)
    }

    /// Execute one typed `document.*` method.
    ///
    /// Every method in [`methods::DOCUMENT_METHODS`] mutates the document, so
    /// an idempotency key is mandatory. A key is never generated here.
    pub async fn execute_document_op(
        &self,
        principal: &Principal,
        method: &str,
        params: Value,
        idempotency_key: Option<&str>,
    ) -> Result<ExecutionResult> {
        let descriptor =
            methods::descriptor(method).ok_or_else(|| WShortError::MethodNotFound {
                method: method.to_owned(),
            })?;

        self.require_capability(descriptor.capability)?;
        principal.require(descriptor.permission)?;

        let op = methods::parse_params(method, params.clone())?;
        let key = match idempotency_key {
            Some(raw) => IdempotencyKey::parse(method, raw)?,
            None => {
                return Err(WShortError::IdempotencyKeyRequired {
                    method: method.to_owned(),
                })
            }
        };
        let hash = request_hash(method, &params)?;

        match self.idempotency.begin(principal.id(), method, &key, hash)? {
            Begin::Fresh => {}
            Begin::Replay(payload) => {
                let mut replay: ExecutionResult =
                    serde_json::from_str(&payload).map_err(|error| WShortError::Internal {
                        message: format!("stored idempotency result is corrupt: {error}"),
                    })?;
                replay.replayed = true;
                return Ok(replay);
            }
            Begin::Unknown => {
                return Err(WShortError::IdempotencyUnknown {
                    method: method.to_owned(),
                })
            }
            Begin::TooLarge => {
                return Err(WShortError::IdempotencyResultTooLarge {
                    method: method.to_owned(),
                })
            }
        }

        self.run(principal, method, op, &key).await
    }

    /// Execute a registered builtin command. Request params override the
    /// command defaults, then the same executor runs.
    pub async fn execute_command(
        &self,
        principal: &Principal,
        id: &CommandId,
        params: Value,
        idempotency_key: Option<&str>,
    ) -> Result<ExecutionResult> {
        let route = self
            .routes
            .get(id)
            .ok_or_else(|| WShortError::MethodNotFound {
                method: id.to_string(),
            })?;
        if self.specs.get(id).is_none() {
            return Err(WShortError::Internal {
                message: format!("command {id} has a route but no spec"),
            });
        }
        let params =
            merge_params(route.params(), params).map_err(|detail| WShortError::InvalidParams {
                method: format!("command.execute:{id}"),
                detail,
            })?;
        self.execute_document_op(principal, route.method(), params, idempotency_key)
            .await
    }

    async fn run(
        &self,
        principal: &Principal,
        method: &str,
        op: DocumentOp,
        key: &IdempotencyKey,
    ) -> Result<ExecutionResult> {
        let started = self.clock.now_ms();
        let timeout = self.method_timeout(method);
        let outcome = match tokio::time::timeout(timeout, self.word.apply(op)).await {
            Ok(Ok(outcome)) => outcome,
            Ok(Err(error)) => {
                // The mutation may have partially run. Keep the reservation so a
                // retry with the same key reports `IdempotencyUnknown`.
                return Err(error);
            }
            Err(_) => return Err(self.timeout(method)),
        };

        let result = ExecutionResult {
            ok: true,
            method: method.to_owned(),
            trace_id: new_trace_id(),
            duration_ms: elapsed_ms(self.clock.as_ref(), started),
            affected: outcome.affected,
            warnings: outcome.warnings,
            replayed: false,
        };
        let payload = serde_json::to_string(&result).map_err(|error| WShortError::Internal {
            message: format!("could not serialize execution result: {error}"),
        })?;
        self.idempotency
            .complete(principal.id(), method, key, &payload)?;
        Ok(result)
    }

    fn require_capability(&self, capability: Capability) -> Result<()> {
        if self.word.capabilities().supports(capability) {
            return Ok(());
        }
        Err(WShortError::CapabilityUnavailable {
            capability: capability.as_str().to_owned(),
        })
    }

    fn method_timeout(&self, method: &str) -> Duration {
        match method {
            "document.updateFields" => Duration::from_millis(120_000),
            _ => self.request_timeout,
        }
    }

    fn timeout(&self, op: &str) -> WShortError {
        WShortError::Timeout {
            ms: self
                .method_timeout(op)
                .as_millis()
                .min(u128::from(u64::MAX)) as u64,
            op: op.to_owned(),
        }
    }
}

/// FNV-1a over method and canonical params. Identical requests replay;
/// different params under one key conflict.
///
/// Canonicalization sorts object keys explicitly: the workspace may enable
/// `serde_json/preserve_order`, so `Value::to_string` alone is not canonical
/// across builds.
fn request_hash(method: &str, params: &Value) -> Result<u64> {
    let encoded = canonical_json(params)?;
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in method
        .bytes()
        .chain(std::iter::once(0))
        .chain(encoded.bytes())
    {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    Ok(hash)
}

fn canonical_json(value: &Value) -> Result<String> {
    let internal = |error: serde_json::Error| WShortError::Internal {
        message: format!("could not canonicalize params: {error}"),
    };
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort_unstable();
            let mut encoded = String::from("{");
            for (index, key) in keys.into_iter().enumerate() {
                if index > 0 {
                    encoded.push(',');
                }
                encoded.push_str(&serde_json::to_string(key).map_err(internal)?);
                encoded.push(':');
                encoded.push_str(&canonical_json(&map[key])?);
            }
            encoded.push('}');
            Ok(encoded)
        }
        Value::Array(items) => {
            let mut encoded = String::from("[");
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    encoded.push(',');
                }
                encoded.push_str(&canonical_json(item)?);
            }
            encoded.push(']');
            Ok(encoded)
        }
        scalar => serde_json::to_string(scalar).map_err(internal),
    }
}

fn merge_params(defaults: &Value, overrides: Value) -> std::result::Result<Value, String> {
    match (defaults, overrides) {
        (Value::Object(base), Value::Object(extra)) => {
            let mut merged = base.clone();
            for (key, value) in extra {
                merged.insert(key, value);
            }
            Ok(Value::Object(merged))
        }
        (Value::Object(base), Value::Null) => Ok(Value::Object(base.clone())),
        (_, _) => Err("command params must be a JSON object".to_owned()),
    }
}

fn elapsed_ms(clock: &dyn Clock, started: u64) -> u32 {
    let elapsed = clock.now_ms().saturating_sub(started);
    elapsed.min(u64::from(u32::MAX)) as u32
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn request_hash_is_stable_and_order_insensitive() {
        let a = serde_json::json!({ "target": { "kind": "selection" }, "style": "x" });
        let b = serde_json::json!({ "style": "x", "target": { "kind": "selection" } });
        assert_eq!(
            request_hash("m", &a).unwrap(),
            request_hash("m", &b).unwrap()
        );
        assert_ne!(
            request_hash("m", &a).unwrap(),
            request_hash("n", &a).unwrap()
        );
        let c = serde_json::json!({ "target": { "kind": "selection" }, "style": "y" });
        assert_ne!(
            request_hash("m", &a).unwrap(),
            request_hash("m", &c).unwrap()
        );
    }

    #[test]
    fn merge_params_overrides_defaults() {
        let merged = merge_params(
            &serde_json::json!({ "target": { "kind": "selection" }, "style": "Heading 1" }),
            serde_json::json!({ "style": "Heading 2" }),
        )
        .unwrap();
        assert_eq!(merged["style"], "Heading 2");
        assert_eq!(merged["target"]["kind"], "selection");
    }

    #[test]
    fn merge_params_rejects_non_objects() {
        assert!(merge_params(&serde_json::json!({}), serde_json::json!(3)).is_err());
    }

    #[test]
    fn principal_fails_closed() {
        let plugin = Principal::plugin("p", PermissionSet::from_grants([Permission::DocumentRead]));
        assert!(plugin.require(Permission::DocumentRead).is_ok());
        assert_eq!(
            plugin
                .require(Permission::DocumentWrite)
                .unwrap_err()
                .code(),
            "WSH-SEC-0703"
        );
        assert!(Principal::desktop()
            .require(Permission::PluginManage)
            .is_ok());
    }

    #[test]
    fn command_route_rejects_unknown_method() {
        let error = CommandRoute::new("document.nope", serde_json::json!({})).unwrap_err();
        assert_eq!(error.code(), "WSH-SYS-0804");
    }
}
