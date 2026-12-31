//! Priorities that stay after a program closes.
//!
//! Only administrators can save them, so a small service does it and Oxet asks
//! the service. See `docs/adr/0006-priority-helper.md`.

#[cfg(windows)]
pub mod client;
#[cfg(windows)]
pub mod process;
pub mod protocol;
pub mod rules;
#[cfg(windows)]
pub mod setup;
#[cfg(windows)]
pub mod store;
