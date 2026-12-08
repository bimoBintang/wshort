//! Application layer: use cases and orchestration.
//!
//! The core owns the ports (`WordPort`, `Clock`), gates every call on a
//! capability and a permission, enforces idempotency for mutations, and maps
//! adapter failures to the stable `WSH-*` taxonomy. It does not call COM, HTTP,
//! V8, or the filesystem directly.
//!
//! Status: first vertical slice. Typed `document.*` methods and builtin
//! `command.execute` routes are implemented; the local JSON-RPC transport and
//! the remaining catalog methods follow in M3/M5.

#![forbid(unsafe_code)]

pub mod builtins;
pub mod executor;
pub mod idempotency;
pub mod methods;
pub mod ports;
pub mod subscription;

pub use builtins::register_builtins;
pub use executor::{CommandRoute, Core, Principal, DEFAULT_REQUEST_TIMEOUT};
pub use idempotency::{Begin, IdempotencyConfig, IdempotencyKey, IdempotencyTable};
pub use methods::{descriptor, DocumentMethod, DOCUMENT_METHODS};
pub use ports::{Clock, PortFuture, SettingsPort, WordPort};

pub use subscription::{ContextEvent, SubscriptionManager};
