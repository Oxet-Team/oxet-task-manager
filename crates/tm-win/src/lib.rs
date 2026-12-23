//! Windows data collection for Oxet Task Manager.
//!
//! M0/M1 use documented Win32 APIs plus PDH performance counters. Bulk
//! `NtQuerySystemInformation` collection can replace the per-process calls once
//! we have a measured baseline and a parity test suite.

#[cfg(not(windows))]
compile_error!("tm-win currently supports Windows only");

#[cfg(windows)]
mod actions;
#[cfg(windows)]
mod collector;
#[cfg(windows)]
mod devices;
#[cfg(windows)]
mod network;
#[cfg(windows)]
mod pdh;

#[cfg(windows)]
pub use actions::execute;
#[cfg(windows)]
pub use collector::{CollectError, Collection, WindowsCollector};
