//! Loopback JSON-RPC API for add-in/tooling.
//!
//! UI desktop uses Tauri IPC in-process; this crate serves the add-in sandbox
//! over `127.0.0.1` (ADR-0009, Opsi A). It dispatches to `wshort-core` only.

#![forbid(unsafe_code)]

pub mod auth;
pub mod errors;
pub mod limits;
pub mod methods;
pub mod rpc;
pub mod server;
pub mod version;

pub use server::ApiServer;
