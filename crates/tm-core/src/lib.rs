//! Framework-free domain model, rate calculations, and query helpers for Oxet
//! Task Manager.

mod format;
mod model;
mod query;
mod tracker;

pub use format::{
    format_bytes, format_disk_rate, format_gpu_percent, format_network_rate, format_percent,
    format_percent_header,
};
pub use model::{
    CpuTimes, ProcessKey, ProcessReading, ProcessSnapshot, Snapshot, SystemReading, SystemSnapshot,
};
pub use query::{ProcessSort, ProcessSortColumn, SortDirection, filter_processes, sort_processes};
pub use tracker::RateTracker;
