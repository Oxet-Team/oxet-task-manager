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
mod integration;
#[cfg(windows)]
mod network;
#[cfg(windows)]
mod own_command;
#[cfg(windows)]
mod pdh;
#[cfg(windows)]
mod priority_helper;
mod process_list;
#[cfg(windows)]
mod services;
#[cfg(windows)]
mod startup;
#[cfg(windows)]
mod users;

#[cfg(windows)]
pub use actions::{execute, wait_for_process_exit};
#[cfg(windows)]
pub use collector::{CollectError, Collection, WindowsCollector};
#[cfg(windows)]
pub use integration::{
    clear_integration_result, integration_status, read_integration_result,
    remove_task_manager_replacement_for_current_exe, set_task_manager_replacement,
    write_integration_result,
};
