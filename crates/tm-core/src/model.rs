//! Framework-free domain types shared by the collector and the UI.

/// Stable identity for a process across samples.
///
/// A PID alone is not enough: Windows reuses PIDs, so CPU deltas and process
/// actions are keyed by PID plus the process creation timestamp.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProcessKey {
    pub pid: u32,
    pub start_time_100ns: u64,
}

/// Cumulative CPU times reported by `GetSystemTimes`, in 100 ns units.
///
/// `kernel_100ns` includes idle time, matching the Windows API contract.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CpuTimes {
    pub idle_100ns: u64,
    pub kernel_100ns: u64,
    pub user_100ns: u64,
}

impl CpuTimes {
    /// Total processor time across all logical processors.
    pub fn total_100ns(self) -> u64 {
        self.kernel_100ns.saturating_add(self.user_100ns)
    }
}

/// One raw collection of system-wide counters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SystemReading {
    pub cpu_times: CpuTimes,
    pub physical_total_bytes: u64,
    pub physical_available_bytes: u64,
    pub commit_total_bytes: u64,
    pub commit_limit_bytes: u64,
    pub process_count: u32,
    pub thread_count: u32,
    pub handle_count: u32,
    pub logical_processor_count: u32,
    /// Overall disk active time, when available.
    pub disk_busy_percent: Option<f32>,
    /// Busiest network adapter's link utilization, when available.
    pub network_percent: Option<f32>,
    /// Overall GPU engine utilization, when available.
    pub gpu_percent: Option<f32>,
}

/// One raw process reading. Time and byte counters are cumulative.
#[derive(Debug, Clone, PartialEq)]
pub struct ProcessReading {
    pub key: ProcessKey,
    pub name: String,
    pub parent_pid: u32,
    /// Full executable path, when the process can be opened.
    pub executable_path: Option<String>,
    /// True when the executable lives under the Windows directory or is a
    /// known protected system process without a readable image path.
    pub is_windows_image: bool,
    /// True when the process owns a visible, titled top-level app window.
    pub has_window: bool,
    /// AppUserModelID for packaged processes, when Windows exposes one.
    pub app_id: Option<String>,
    /// Company name from the executable's version resource, when available.
    pub publisher: Option<String>,
    /// Whether Windows has placed the process in Efficiency Mode (EcoQoS).
    pub efficiency_mode: bool,
    pub cpu_time_100ns: u64,
    /// Full working set (includes shared pages).
    pub working_set_bytes: u64,
    /// Private working set: what Windows Task Manager displays as Memory.
    pub private_working_set_bytes: u64,
    pub private_bytes: u64,
    /// Cumulative bytes read from and written to storage.
    pub disk_bytes_total: u64,
    /// Cumulative bytes sent and received over the network, when available.
    pub network_bytes_total: Option<u64>,
    /// Most recent per-process GPU utilization percentage, when available.
    pub gpu_percent: Option<f32>,
}

/// System-wide values ready for display.
#[derive(Debug, Clone, PartialEq)]
pub struct SystemSnapshot {
    /// Busy time as a percentage of total processor capacity, `0.0..=100.0`.
    pub cpu_percent: f32,
    pub physical_total_bytes: u64,
    pub physical_used_bytes: u64,
    pub commit_used_bytes: u64,
    pub commit_limit_bytes: u64,
    pub process_count: u32,
    pub thread_count: u32,
    pub handle_count: u32,
    pub logical_processor_count: u32,
    pub disk_busy_percent: Option<f32>,
    pub network_percent: Option<f32>,
    pub gpu_percent: Option<f32>,
}

impl SystemSnapshot {
    pub fn memory_used_percent(&self) -> f32 {
        percent(self.physical_used_bytes, self.physical_total_bytes)
    }

    pub fn commit_used_percent(&self) -> f32 {
        percent(self.commit_used_bytes, self.commit_limit_bytes)
    }
}

/// One process ready for display.
#[derive(Debug, Clone, PartialEq)]
pub struct ProcessSnapshot {
    pub key: ProcessKey,
    pub name: String,
    pub parent_pid: u32,
    pub executable_path: Option<String>,
    pub is_windows_image: bool,
    pub has_window: bool,
    pub app_id: Option<String>,
    pub publisher: Option<String>,
    pub efficiency_mode: bool,
    /// CPU time used during the last interval, normalized across all logical
    /// processors (`0.0..=100.0`).
    pub cpu_percent: f32,
    /// Full working set (includes shared pages).
    pub working_set_bytes: u64,
    /// Private working set: the value Task Manager's Memory column shows.
    pub private_working_set_bytes: u64,
    pub private_bytes: u64,
    /// Bytes read plus written per second over the last interval.
    pub disk_bytes_per_sec: f64,
    /// Network throughput in megabits per second, `None` until a baseline exists.
    pub network_megabits_per_sec: Option<f64>,
    /// GPU utilization percentage, `None` when GPU counters are unavailable.
    pub gpu_percent: Option<f32>,
}

/// A complete sample produced by [`crate::RateTracker`].
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub sequence: u64,
    pub system: SystemSnapshot,
    pub processes: Vec<ProcessSnapshot>,
}

fn percent(part: u64, whole: u64) -> f32 {
    if whole == 0 {
        return 0.0;
    }
    ((part.min(whole) as f64 / whole as f64) * 100.0) as f32
}
