//! Local API service lifecycle.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use wshort_api::ApiServer;
use wshort_core::{Clock, Core, PortFuture, WordPort};
use wshort_domain::{CapabilitySet, DocumentContext, DocumentOp, OpOutcome, WShortError};

use crate::lifecycle::Service;
use crate::paths;

#[derive(Debug, Default)]
struct UnavailableWordPort;

impl WordPort for UnavailableWordPort {
    fn capabilities(&self) -> CapabilitySet {
        CapabilitySet::none()
    }

    fn context(&self) -> PortFuture<'_, DocumentContext> {
        Box::pin(async {
            Err(WShortError::CapabilityUnavailable {
                capability: "document.readContext".to_owned(),
            })
        })
    }

    fn apply(&self, _op: DocumentOp) -> PortFuture<'_, OpOutcome> {
        Box::pin(async {
            Err(WShortError::CapabilityUnavailable {
                capability: "document.applyStyle".to_owned(),
            })
        })
    }
}

#[derive(Debug, Default)]
struct SystemClock;

impl Clock for SystemClock {
    fn now_ms(&self) -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64
    }
}

pub struct ApiService {
    config_path: PathBuf,
    enabled: bool,
    port: u16,
    allowed_origins: Vec<String>,
    token_ttl_minutes: u32,
    runtime: Option<tokio::runtime::Runtime>,
    server: Option<ApiServer>,
}

impl ApiService {
    #[must_use]
    pub fn from_config(config_path: &Path, config: &wshort_config::Config) -> Self {
        Self {
            config_path: config_path.to_path_buf(),
            enabled: config.api.enabled,
            port: config.api.port,
            allowed_origins: config.api.allowed_origins.clone(),
            token_ttl_minutes: config.api.token_ttl_minutes,
            runtime: None,
            server: None,
        }
    }

    #[must_use]
    pub fn local_port(&self) -> Option<u16> {
        self.server.as_ref().map(|s| s.local_addr().port())
    }

    fn runtime_json_path(&self) -> PathBuf {
        self.config_path
            .parent()
            .map(|p| p.join("runtime.json"))
            .unwrap_or_else(|| paths::data_dir().join("runtime.json"))
    }

    fn write_runtime_json(&self, port: u16) -> Result<(), WShortError> {
        let path = self.runtime_json_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| WShortError::Internal {
                message: format!("create runtime.json dir: {e}"),
            })?;
        }
        let body = serde_json::json!({
            "pid": std::process::id(),
            "port": port,
            "version": env!("CARGO_PKG_VERSION"),
        });
        let text = serde_json::to_string_pretty(&body).map_err(|e| WShortError::Internal {
            message: format!("serialize runtime.json: {e}"),
        })?;
        std::fs::write(&path, text).map_err(|e| WShortError::Internal {
            message: format!("write runtime.json: {e}"),
        })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }

    fn remove_runtime_json(&self) {
        let path = self.runtime_json_path();
        let _ = std::fs::remove_file(path);
    }
}

impl Service for ApiService {
    fn name(&self) -> &'static str {
        "api"
    }

    fn start(&mut self) -> Result<(), WShortError> {
        if !self.enabled {
            tracing::info!("local API disabled");
            return Ok(());
        }

        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .worker_threads(2)
            .build()
            .map_err(|e| WShortError::Internal {
                message: format!("api runtime: {e}"),
            })?;

        let word = Arc::new(UnavailableWordPort);
        let clock = Arc::new(SystemClock);
        let core = Arc::new(Core::new(word, clock));
        let ttl = Duration::from_secs(u64::from(self.token_ttl_minutes) * 60);
        let origins = self.allowed_origins.clone();
        let port = self.port;

        let server = rt.block_on(async move {
            ApiServer::bind(core, port, origins, ttl)
                .await
                .map_err(|e| WShortError::Internal {
                    message: format!("api bind: {e}"),
                })
        })?;

        let actual_port = server.local_addr().port();
        self.write_runtime_json(actual_port)?;
        tracing::info!(port = actual_port, "local API listening");

        self.runtime = Some(rt);
        self.server = Some(server);
        Ok(())
    }

    fn stop(&mut self) {
        if let (Some(server), Some(rt)) = (self.server.take(), self.runtime.take()) {
            rt.block_on(async {
                server.shutdown().await;
            });
            // runtime drops here
        } else {
            self.runtime.take();
        }
        self.remove_runtime_json();
    }
}
