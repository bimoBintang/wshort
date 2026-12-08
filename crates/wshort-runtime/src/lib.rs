//! Embedded `deno_core` runtime and the Rust/JS op bridge.
//!
//! M2 provides one isolate per plugin, each on its own OS thread. See
//! `docs/ADR/0015-per-plugin-isolate.md` for the design.

#![deny(unsafe_code)]

mod bootstrap;
mod cache;
mod context;
mod error;
mod ext;
mod host;
mod loader;
mod ops;
#[allow(unsafe_code)]
mod path_handle;
mod plugin;
mod protocol;
mod runtime;
mod watchdog;

pub use context::{
    HostDispatcher, HostFuture, HostMethod, HostMethodDescriptor, HostPermission, HostTaskTracker,
    PermissionSet, PluginContext, PluginId, PluginPhase, PluginStateQuota, HOST_METHODS,
};
pub use host::{
    host_permissions, load_directory, spec_from_discovered, LoadDirectoryReport, PluginLoadReport,
};
pub use plugin::PluginHandle;
pub use plugin::TerminationReason;
pub use protocol::{RpcError, RpcRequest, RpcResponse};
pub use runtime::{
    PluginSpec, QuarantineCause, RuntimeConfig, RuntimeHandle, RuntimeLimits, ShutdownReport,
    ShutdownStatus,
};

pub const CRATE_NAME: &str = "wshort-runtime";
