//! Config file watcher with debounce.
//!
//! Deliberately polling instead of OS notifications: the config is one small file, a
//! 500 ms stat is ~2 µs, and polling has no platform-specific edge cases (network drives,
//! editors that replace instead of write). Documented trade-off, see docs/ALGORITHMS.md.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime};

#[derive(Debug, Clone, Copy)]
pub struct WatchOptions {
    pub poll_interval: Duration,
    pub debounce: Duration,
}

impl Default for WatchOptions {
    fn default() -> Self {
        Self {
            poll_interval: Duration::from_millis(500),
            debounce: Duration::from_millis(300),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchEvent {
    Changed,
    Removed,
    Error(String),
}

pub struct ConfigWatcher {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl ConfigWatcher {
    pub fn spawn<F>(path: PathBuf, opts: WatchOptions, mut on_event: F) -> Self
    where
        F: FnMut(WatchEvent) + Send + 'static,
    {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        // Take the baseline synchronously: otherwise a delete that happens before the
        // thread's first statement is invisible (baseline would already be "missing").
        let mut last = signature(&path);

        let handle = thread::spawn(move || {
            while !stop_flag.load(Ordering::Relaxed) {
                thread::sleep(opts.poll_interval);
                let current = signature(&path);
                if current == last {
                    continue;
                }

                // Wait for the writer to settle before reacting. A write may be
                // observed mid-truncate; keep polling until the signature is
                // stable, then emit for the stable value. Dropping the event
                // here would lose a change that landed during the debounce.
                let mut settled = current;
                loop {
                    thread::sleep(opts.debounce);
                    let next = signature(&path);
                    if next == settled {
                        break;
                    }
                    settled = next;
                }

                if settled == last {
                    continue;
                }
                last = settled;

                let event = match settled {
                    None => WatchEvent::Removed,
                    Some(_) => WatchEvent::Changed,
                };
                on_event(event);
            }
        });

        Self {
            stop,
            handle: Some(handle),
        }
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for ConfigWatcher {
    fn drop(&mut self) {
        self.stop();
    }
}

/// (len, mtime, content hash). The hash makes detection independent of filesystem
/// timestamp granularity and of editors that preserve mtime. The file is tiny.
fn signature(path: &PathBuf) -> Option<(u64, SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    let bytes = std::fs::read(path).ok()?;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hash::hash(&bytes, &mut hasher);
    Some((meta.len(), modified, std::hash::Hasher::finish(&hasher)))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn fast() -> WatchOptions {
        WatchOptions {
            poll_interval: Duration::from_millis(20),
            debounce: Duration::from_millis(40),
        }
    }

    #[test]
    fn detects_change_and_stop_terminates() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "a = 1\n").unwrap();

        let (tx, rx) = mpsc::channel();
        let mut watcher = ConfigWatcher::spawn(path.clone(), fast(), move |e| {
            let _ = tx.send(e);
        });

        std::fs::write(&path, "a = 2\n").unwrap();
        let event = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(event, WatchEvent::Changed);

        watcher.stop();
    }

    #[test]
    fn detects_removal() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "a = 1\n").unwrap();

        let (tx, rx) = mpsc::channel();
        let _watcher = ConfigWatcher::spawn(path.clone(), fast(), move |e| {
            let _ = tx.send(e);
        });

        std::fs::remove_file(&path).unwrap();
        let event = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(event, WatchEvent::Removed);
    }

    #[test]
    fn no_event_when_file_is_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "a = 1\n").unwrap();

        let (tx, rx) = mpsc::channel();
        let _watcher = ConfigWatcher::spawn(path, fast(), move |e| {
            let _ = tx.send(e);
        });

        assert!(rx.recv_timeout(Duration::from_millis(150)).is_err());
    }
}
