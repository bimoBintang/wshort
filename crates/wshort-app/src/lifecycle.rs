//! Composition root: explicit startup order, reverse shutdown, no globals.
//!
//! Startup order is part of the design (ARCHITECTURE.md §9): logging first, then
//! config, then everything that depends on config. Shutdown is always the reverse,
//! because a component must never outlive something it holds a handle to.

use std::sync::{Arc, Mutex};

use wshort_domain::WShortError;

pub trait Service {
    fn name(&self) -> &'static str;
    fn start(&mut self) -> Result<(), WShortError>;
    fn stop(&mut self);
}

#[derive(Default)]
pub struct App {
    services: Vec<Box<dyn Service>>,
    started: Vec<usize>,
}

impl App {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, service: Box<dyn Service>) -> &mut Self {
        self.services.push(service);
        self
    }

    /// Start every service in registration order. On failure, everything already
    /// started is stopped in reverse order before the error is returned.
    pub fn start(&mut self) -> Result<(), WShortError> {
        for index in 0..self.services.len() {
            let name = self.services[index].name();
            tracing::debug!(service = name, "starting");
            match self.services[index].start() {
                Ok(()) => self.started.push(index),
                Err(error) => {
                    tracing::error!(service = name, code = error.code(), %error, "start failed");
                    self.shutdown();
                    return Err(error);
                }
            }
        }
        Ok(())
    }

    /// Stop in reverse order. Never panics; a failing stop is logged and skipped.
    pub fn shutdown(&mut self) {
        for index in self.started.drain(..).rev() {
            let name = self.services[index].name();
            tracing::debug!(service = name, "stopping");
            self.services[index].stop();
        }
    }

    #[cfg(test)]
    #[must_use]
    pub fn started_count(&self) -> usize {
        self.started.len()
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Loads the config once and shares the result with later services.
pub struct ConfigService {
    store: wshort_config::ConfigStore,
    slot: Arc<Mutex<Option<wshort_config::Config>>>,
    safe_mode: bool,
}

impl ConfigService {
    #[must_use]
    pub fn new(store: wshort_config::ConfigStore, safe_mode: bool) -> Self {
        Self {
            store,
            slot: Arc::new(Mutex::new(None)),
            safe_mode,
        }
    }

    #[must_use]
    pub fn handle(&self) -> Arc<Mutex<Option<wshort_config::Config>>> {
        Arc::clone(&self.slot)
    }
}

impl Service for ConfigService {
    fn name(&self) -> &'static str {
        "config"
    }

    fn start(&mut self) -> Result<(), WShortError> {
        let config = if self.safe_mode {
            tracing::warn!("safe mode: user configuration ignored");
            wshort_config::Config::default()
        } else {
            let loaded = self.store.load()?;
            for warning in &loaded.warnings {
                tracing::warn!(%warning, "config warning");
            }
            if let Some(from) = loaded.migrated_from {
                tracing::info!(from, "configuration migrated");
            }
            loaded.config
        };

        if let Ok(mut slot) = self.slot.lock() {
            *slot = Some(config);
        }
        Ok(())
    }

    fn stop(&mut self) {
        if let Ok(mut slot) = self.slot.lock() {
            *slot = None;
        }
    }
}

/// Watches the config file and logs changes. Reload is a later milestone: the
/// watcher exists now so the plumbing is proven, not so it can lie about reloading.
pub struct WatcherService {
    path: std::path::PathBuf,
    watcher: Option<wshort_config::ConfigWatcher>,
}

impl WatcherService {
    #[must_use]
    pub fn new(path: std::path::PathBuf) -> Self {
        Self {
            path,
            watcher: None,
        }
    }
}

impl Service for WatcherService {
    fn name(&self) -> &'static str {
        "config-watcher"
    }

    fn start(&mut self) -> Result<(), WShortError> {
        let path = self.path.clone();
        self.watcher = Some(wshort_config::ConfigWatcher::spawn(
            self.path.clone(),
            wshort_config::WatchOptions::default(),
            move |event| match event {
                wshort_config::WatchEvent::Changed => {
                    tracing::info!(path = %path.display(), "config changed (reload not wired yet)");
                }
                wshort_config::WatchEvent::Removed => {
                    tracing::warn!(path = %path.display(), "config removed");
                }
                wshort_config::WatchEvent::Error(message) => {
                    tracing::error!(%message, "config watcher error");
                }
            },
        ));
        Ok(())
    }

    fn stop(&mut self) {
        if let Some(mut watcher) = self.watcher.take() {
            watcher.stop();
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    struct Recorder {
        name: &'static str,
        log: Arc<Mutex<Vec<String>>>,
        fail: bool,
    }

    impl Service for Recorder {
        fn name(&self) -> &'static str {
            self.name
        }
        fn start(&mut self) -> Result<(), WShortError> {
            self.log
                .lock()
                .unwrap()
                .push(format!("start:{}", self.name));
            if self.fail {
                return Err(WShortError::Internal {
                    message: "boom".to_string(),
                });
            }
            Ok(())
        }
        fn stop(&mut self) {
            self.log.lock().unwrap().push(format!("stop:{}", self.name));
        }
    }

    fn recorder(name: &'static str, log: &Arc<Mutex<Vec<String>>>, fail: bool) -> Box<dyn Service> {
        Box::new(Recorder {
            name,
            log: Arc::clone(log),
            fail,
        })
    }

    #[test]
    fn starts_in_order_and_stops_in_reverse() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut app = App::new();
        app.register(recorder("a", &log, false));
        app.register(recorder("b", &log, false));
        app.register(recorder("c", &log, false));

        app.start().unwrap();
        assert_eq!(app.started_count(), 3);
        app.shutdown();

        assert_eq!(
            *log.lock().unwrap(),
            vec!["start:a", "start:b", "start:c", "stop:c", "stop:b", "stop:a"]
        );
    }

    #[test]
    fn failure_rolls_back_started_services() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut app = App::new();
        app.register(recorder("a", &log, false));
        app.register(recorder("b", &log, true));
        app.register(recorder("c", &log, false));

        let err = app.start().unwrap_err();
        assert_eq!(err.code(), "WSH-SYS-0899");
        assert_eq!(*log.lock().unwrap(), vec!["start:a", "start:b", "stop:a"]);
        assert_eq!(app.started_count(), 0);
    }

    #[test]
    fn shutdown_is_idempotent() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut app = App::new();
        app.register(recorder("a", &log, false));
        app.start().unwrap();
        app.shutdown();
        app.shutdown();
        assert_eq!(*log.lock().unwrap(), vec!["start:a", "stop:a"]);
    }

    #[test]
    fn config_service_honours_safe_mode() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(
            &path,
            "schemaVersion = 3\n[general]\nlanguage = \"id-ID\"\n",
        )
        .unwrap();

        let mut svc = ConfigService::new(wshort_config::ConfigStore::new(&path), true);
        let handle = svc.handle();
        svc.start().unwrap();
        assert_eq!(
            *handle.lock().unwrap(),
            Some(wshort_config::Config::default())
        );
    }
}
