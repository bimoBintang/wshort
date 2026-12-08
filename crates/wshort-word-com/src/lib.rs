//! Word COM adapter (Host A, Windows).
//!
//! This crate implements `wshort_core::ports::WordPort` against Microsoft Word
//! via COM automation. Non-Windows targets compile a small unavailable stub so
//! the workspace remains buildable during cross-platform development.

#![cfg_attr(not(windows), forbid(unsafe_code))]
#![cfg_attr(windows, deny(unsafe_code))]

#[cfg(windows)]
mod windows_impl;

#[cfg(windows)]
pub use windows_impl::WordComAdapter;

/// Placeholder marker for non-Windows builds.
#[cfg(not(windows))]
pub struct WordComAdapter;

#[cfg(not(windows))]
impl WordComAdapter {
    #[must_use]
    pub fn unavailable() -> Self {
        Self
    }
}
