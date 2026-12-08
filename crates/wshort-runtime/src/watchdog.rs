//! Per-plugin watchdog for synchronous JavaScript.
//!
//! The watchdog is an OS thread because `terminate_execution()` must be called
//! while the plugin thread is blocked inside V8. Async host-op waits are handled
//! separately by the cancellation channel in `PluginState`.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use wshort_domain::WShortError;

use crate::error::init_failed;
use crate::plugin::{PluginState, TerminationReason};

enum WatchdogMessage {
    Arm { generation: u64, timeout: Duration },
    Disarm { generation: u64 },
    Stop,
}

pub(crate) struct Watchdog {
    tx: Sender<WatchdogMessage>,
    join: Option<JoinHandle<()>>,
}

impl Watchdog {
    pub(crate) fn start(state: Arc<PluginState>) -> Result<Self, WShortError> {
        let (tx, rx) = mpsc::channel();
        let name = format!("wshort-watchdog-{}", state.id());
        let join = thread::Builder::new()
            .name(name)
            .spawn(move || watchdog_loop(rx, state))
            .map_err(|e| init_failed("spawn watchdog", e))?;

        Ok(Self {
            tx,
            join: Some(join),
        })
    }

    pub(crate) fn arm(&self, generation: u64, timeout: Duration) -> bool {
        self.tx
            .send(WatchdogMessage::Arm {
                generation,
                timeout,
            })
            .is_ok()
    }

    pub(crate) fn disarm(&self, generation: u64) {
        let _ = self.tx.send(WatchdogMessage::Disarm { generation });
    }

    pub(crate) fn stop(mut self) {
        let _ = self.tx.send(WatchdogMessage::Stop);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn watchdog_loop(rx: Receiver<WatchdogMessage>, state: Arc<PluginState>) {
    let mut current: Option<(u64, Instant)> = None;

    loop {
        let wait = current
            .as_ref()
            .map(|(_, deadline)| deadline.saturating_duration_since(Instant::now()))
            .unwrap_or(Duration::from_secs(3600));

        match rx.recv_timeout(wait) {
            Ok(WatchdogMessage::Arm {
                generation,
                timeout,
            }) => {
                current = Some((generation, Instant::now() + timeout));
            }
            Ok(WatchdogMessage::Disarm { generation }) => {
                if current.is_some_and(|(armed, _)| armed == generation) {
                    current = None;
                }
            }
            Ok(WatchdogMessage::Stop) => break,
            Err(RecvTimeoutError::Timeout) => {
                if current.take().is_some() && state.fire_watchdog() {
                    state.mark_terminated(TerminationReason::Timeout);
                    state.terminate_current();
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}
