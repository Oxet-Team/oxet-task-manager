//! Windows data collection for Oxet Task Manager.
//!
//! M0 uses documented Win32 APIs to build the first working collector. Bulk
//! `NtQuerySystemInformation` collection can replace this implementation once
//! we have a measured baseline and a parity test suite.

#[cfg(not(windows))]
compile_error!("tm-win currently supports Windows only");

#[cfg(windows)]
mod collector;

#[cfg(windows)]
pub use collector::{CollectError, Collection, collect};
