//! Plugin lifecycle state machine.
//!
//! Transitions are explicit data, not scattered `if`s, so an illegal move is a
//! typed error and every change is recorded. This layer owns no I/O and does
//! not start the runtime.

use serde::{Deserialize, Serialize};
use wshort_domain::{Result, WShortError};

/// Lifecycle states from `docs/SYSTEM_DESIGN.md` section 3.3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginState {
    Discovered,
    Validated,
    Loaded,
    Initialized,
    Active,
    Disabled,
    Blocked,
    Failed,
    Rejected,
    Unloaded,
}

impl PluginState {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Discovered => "discovered",
            Self::Validated => "validated",
            Self::Loaded => "loaded",
            Self::Initialized => "initialized",
            Self::Active => "active",
            Self::Disabled => "disabled",
            Self::Blocked => "blocked",
            Self::Failed => "failed",
            Self::Rejected => "rejected",
            Self::Unloaded => "unloaded",
        }
    }

    /// Whether the state machine may move from `self` to `next`.
    #[must_use]
    pub fn can_transition_to(self, next: Self) -> bool {
        matches!(
            (self, next),
            (
                Self::Discovered,
                Self::Validated | Self::Rejected | Self::Unloaded
            ) | (
                Self::Validated,
                Self::Loaded | Self::Blocked | Self::Rejected | Self::Unloaded
            ) | (
                Self::Loaded,
                Self::Initialized | Self::Failed | Self::Unloaded
            ) | (
                Self::Initialized,
                Self::Active | Self::Failed | Self::Unloaded
            ) | (Self::Active, Self::Disabled | Self::Failed | Self::Unloaded)
                | (Self::Disabled, Self::Loaded | Self::Unloaded)
                | (Self::Failed, Self::Disabled | Self::Unloaded)
                | (Self::Blocked, Self::Validated | Self::Unloaded)
                | (Self::Rejected, Self::Unloaded)
        )
    }
}

/// One recorded state change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transition {
    pub from: PluginState,
    pub to: PluginState,
    pub reason: String,
}

/// Mutable state machine for a single plugin.
#[derive(Debug, Clone)]
pub struct Lifecycle {
    plugin_id: String,
    state: PluginState,
    history: Vec<Transition>,
}

impl Lifecycle {
    #[must_use]
    pub fn new(plugin_id: impl Into<String>) -> Self {
        Self {
            plugin_id: plugin_id.into(),
            state: PluginState::Discovered,
            history: Vec::new(),
        }
    }

    #[must_use]
    pub fn plugin_id(&self) -> &str {
        &self.plugin_id
    }

    #[must_use]
    pub fn state(&self) -> PluginState {
        self.state
    }

    #[must_use]
    pub fn history(&self) -> &[Transition] {
        &self.history
    }

    /// Apply a transition, or fail closed without changing state.
    pub fn transition(&mut self, next: PluginState, reason: impl Into<String>) -> Result<()> {
        if !self.state.can_transition_to(next) {
            return Err(WShortError::PluginIllegalTransition {
                plugin: self.plugin_id.clone(),
                from: self.state.as_str().to_owned(),
                to: next.as_str().to_owned(),
            });
        }
        let reason = reason.into();
        tracing::info!(
            plugin = %self.plugin_id,
            from = self.state.as_str(),
            to = next.as_str(),
            reason = %reason,
            "plugin.state_changed"
        );
        self.history.push(Transition {
            from: self.state,
            to: next,
            reason,
        });
        self.state = next;
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn happy_path_reaches_active() {
        let mut lifecycle = Lifecycle::new("@a/b");
        for state in [
            PluginState::Validated,
            PluginState::Loaded,
            PluginState::Initialized,
            PluginState::Active,
        ] {
            lifecycle.transition(state, "ok").unwrap();
        }
        assert_eq!(lifecycle.state(), PluginState::Active);
        assert_eq!(lifecycle.history().len(), 4);
    }

    #[test]
    fn illegal_transition_is_rejected_without_mutation() {
        let mut lifecycle = Lifecycle::new("@a/b");
        let error = lifecycle
            .transition(PluginState::Active, "skip")
            .unwrap_err();
        assert_eq!(error.code(), "WSH-PLUG-0407");
        assert_eq!(lifecycle.state(), PluginState::Discovered);
        assert!(lifecycle.history().is_empty());
    }

    #[test]
    fn rejection_and_block_paths_are_explicit() {
        let mut rejected = Lifecycle::new("@a/bad");
        rejected
            .transition(PluginState::Rejected, "bad manifest")
            .unwrap();
        assert!(!rejected.state().can_transition_to(PluginState::Validated));
        rejected
            .transition(PluginState::Unloaded, "cleanup")
            .unwrap();

        let mut blocked = Lifecycle::new("@a/blocked");
        blocked.transition(PluginState::Validated, "ok").unwrap();
        blocked
            .transition(PluginState::Blocked, "missing dep")
            .unwrap();
        blocked
            .transition(PluginState::Validated, "dep appeared")
            .unwrap();
        assert_eq!(blocked.state(), PluginState::Validated);
    }

    #[test]
    fn unloaded_is_terminal() {
        let mut lifecycle = Lifecycle::new("@a/b");
        lifecycle
            .transition(PluginState::Unloaded, "shutdown")
            .unwrap();
        for target in [
            PluginState::Discovered,
            PluginState::Validated,
            PluginState::Active,
        ] {
            assert!(lifecycle.transition(target, "again").is_err());
        }
    }

    #[test]
    fn state_names_match_the_wire_contract() {
        assert_eq!(PluginState::Discovered.as_str(), "discovered");
        assert_eq!(
            serde_json::to_string(&PluginState::Active).unwrap(),
            "\"active\""
        );
    }
}
