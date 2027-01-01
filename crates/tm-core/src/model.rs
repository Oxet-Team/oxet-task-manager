//! Framework-free domain types shared by the collector and the UI.

use std::borrow::Cow;

use crate::parts::DataNeeds;
use crate::priority::{PermanentPriorities, Priority};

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

/// CPU device details shown on the Performance page.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CpuDeviceSnapshot {
    pub name: String,
    pub base_speed_mhz: u32,
    pub current_speed_mhz: Option<u32>,
    pub sockets: u32,
    pub cores: u32,
    pub logical_processors: u32,
    pub virtualization_enabled: Option<bool>,
    pub uptime_seconds: u64,
    pub per_core_percent: Vec<f32>,
}

/// One physical disk drive and its live activity.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DiskDeviceSnapshot {
    pub key: String,
    pub index: u32,
    pub model: String,
    pub bus_type: String,
    pub media_type: String,
    pub drive_letters: Vec<String>,
    pub capacity_bytes: Option<u64>,
    pub free_bytes: Option<u64>,
    pub active_percent: Option<f32>,
    pub read_bytes_per_sec: Option<f64>,
    pub write_bytes_per_sec: Option<f64>,
}

/// One network adapter and its live throughput.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NetworkDeviceSnapshot {
    pub key: String,
    pub title: String,
    pub name: String,
    pub description: String,
    pub status: String,
    pub is_up: bool,
    pub is_extra: bool,
    pub link_speed_bps: Option<u64>,
    pub utilization_percent: Option<f32>,
    pub send_bytes_per_sec: Option<f64>,
    pub receive_bytes_per_sec: Option<f64>,
}

/// One hardware GPU adapter and its live usage.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GpuDeviceSnapshot {
    pub key: String,
    pub index: u32,
    pub name: String,
    pub utilization_percent: Option<f32>,
    pub dedicated_memory_used_bytes: Option<u64>,
    pub dedicated_memory_limit_bytes: Option<u64>,
    pub shared_memory_used_bytes: Option<u64>,
    pub shared_memory_limit_bytes: Option<u64>,
    pub driver_version: Option<String>,
}

/// Best-effort detail fields for the Details view.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProcessDetails {
    pub suspended: bool,
    pub user_name: Option<String>,
    pub architecture: Option<String>,
    pub platform: Option<String>,
    pub priority: Option<Priority>,
    pub cpu_time_100ns: u64,
    pub commit_bytes: u64,
    pub paged_pool_bytes: u64,
    pub nonpaged_pool_bytes: u64,
    pub thread_count: u32,
    pub handle_count: u32,
    pub command_line: Option<String>,
}

/// State reported by the Windows Service Control Manager.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ServiceState {
    #[default]
    Unknown,
    Stopped,
    StartPending,
    StopPending,
    Running,
    ContinuePending,
    PausePending,
    Paused,
}

impl ServiceState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Unknown => "Unknown",
            Self::Stopped => "Stopped",
            Self::StartPending => "Starting",
            Self::StopPending => "Stopping",
            Self::Running => "Running",
            Self::ContinuePending => "Continuing",
            Self::PausePending => "Pausing",
            Self::Paused => "Paused",
        }
    }

    pub fn is_running(self) -> bool {
        matches!(self, Self::Running)
    }

    pub fn is_stopped(self) -> bool {
        matches!(self, Self::Stopped)
    }

    pub fn is_pending(self) -> bool {
        matches!(
            self,
            Self::StartPending | Self::StopPending | Self::ContinuePending | Self::PausePending
        )
    }
}

/// Connection state of a signed-in Windows user session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub enum SessionState {
    #[default]
    Active,
    Connected,
    Disconnected,
    Idle,
    Other,
}

impl SessionState {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Active => "Active",
            Self::Connected => "Connected",
            Self::Disconnected => "Disconnected",
            Self::Idle => "Idle",
            Self::Other => "Other",
        }
    }

    pub const fn is_active(self) -> bool {
        matches!(self, Self::Active | Self::Connected)
    }
}

/// One signed-in Windows user session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserSessionSnapshot {
    pub session_id: u32,
    pub user_name: String,
    pub domain: String,
    /// Station or remote client name, such as `Console` or an RDP host.
    pub client_name: String,
    pub state: SessionState,
    /// True when this is the session Oxet itself runs in.
    pub is_current: bool,
}

impl UserSessionSnapshot {
    pub fn qualified_name(&self) -> String {
        if self.domain.is_empty() {
            self.user_name.clone()
        } else {
            format!("{}\\{}", self.domain, self.user_name)
        }
    }
}

/// Where Windows launches a startup app from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum StartupSource {
    /// `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`
    CurrentUserRun,
    /// `HKCU\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run`
    CurrentUserRun32,
    /// `HKLM\Software\Microsoft\Windows\CurrentVersion\Run`
    AllUsersRun,
    /// `HKLM\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run`
    AllUsersRun32,
    /// `%APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup`
    CurrentUserFolder,
    /// `%ProgramData%\Microsoft\Windows\Start Menu\Programs\Startup`
    AllUsersFolder,
    /// MSIX / UWP `StartupTask` under `AppModel\SystemAppData`.
    PackagedTask,
}

impl StartupSource {
    pub const fn label(self) -> &'static str {
        match self {
            Self::CurrentUserRun | Self::CurrentUserRun32 => "Registry (Current user)",
            Self::AllUsersRun | Self::AllUsersRun32 => "Registry (All users)",
            Self::CurrentUserFolder => "Startup folder (Current user)",
            Self::AllUsersFolder => "Startup folder (All users)",
            Self::PackagedTask => "Packaged app",
        }
    }

    pub const fn requires_admin(self) -> bool {
        matches!(
            self,
            Self::AllUsersRun | Self::AllUsersRun32 | Self::AllUsersFolder
        )
    }
}

/// Whether a startup app is enabled to run at sign-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub enum StartupStatus {
    #[default]
    Enabled,
    Disabled,
    EnabledByPolicy,
    DisabledByPolicy,
}

impl StartupStatus {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Enabled => "Enabled",
            Self::Disabled => "Disabled",
            Self::EnabledByPolicy => "Enabled (policy)",
            Self::DisabledByPolicy => "Disabled (policy)",
        }
    }

    pub const fn is_enabled(self) -> bool {
        matches!(self, Self::Enabled | Self::EnabledByPolicy)
    }

    pub const fn can_toggle(self) -> bool {
        matches!(self, Self::Enabled | Self::Disabled)
    }
}

/// Stable identifier for a Windows startup entry.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct StartupTarget {
    pub source: StartupSource,
    /// Registry value name, Startup folder file name, or `<PackageFamilyName>\<TaskId>`.
    pub entry: String,
}

/// One app configured to start with Windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartupAppSnapshot {
    pub target: StartupTarget,
    pub name: String,
    pub publisher: String,
    pub status: StartupStatus,
    /// Raw command line, shortcut path, or package task identifier.
    pub command: String,
    /// Resolved executable or file path when available, for Open file location.
    pub executable_path: Option<String>,
}

/// One installed Windows service and its current state.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ServiceSnapshot {
    pub name: String,
    pub display_name: String,
    pub description: String,
    pub group: String,
    pub pid: Option<u32>,
    pub state: ServiceState,
    pub accepts_stop: bool,
    pub accepts_pause: bool,
}

/// Per-process network data: what it takes to turn it on, or that it is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NetworkAccess {
    #[default]
    Unavailable,
    /// Needs one approval by an administrator.
    NeedsSetup,
    /// Can be on without asking anyone.
    Ready,
    /// Data is coming in.
    Active,
}

impl NetworkAccess {
    pub fn label(self) -> &'static str {
        match self {
            Self::Unavailable => "Unavailable",
            Self::NeedsSetup => "Needs administrator access",
            Self::Ready => "Ready",
            Self::Active => "Active",
        }
    }
}

/// Windows Task Manager replacement status.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum TaskManagerIntegration {
    #[default]
    Off,
    Active,
    Stale,
    Conflict(String),
}

impl TaskManagerIntegration {
    pub fn is_active(&self) -> bool {
        matches!(self, Self::Active)
    }
}

/// Integration status shown in Settings.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct IntegrationStatus {
    pub network_access: NetworkAccess,
    pub network_error_code: Option<u32>,
    /// Oxet itself runs as administrator.
    pub elevated: bool,
    /// Oxet and the desktop both run as administrator, so there are no normal
    /// rights to start a command with.
    pub everything_elevated: bool,
    pub task_manager: TaskManagerIntegration,
    pub priorities: PermanentPriorities,
}

/// Device-level details for the Performance page.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DevicesSnapshot {
    pub cpu: CpuDeviceSnapshot,
    pub disks: Vec<DiskDeviceSnapshot>,
    pub networks: Vec<NetworkDeviceSnapshot>,
    pub gpus: Vec<GpuDeviceSnapshot>,
    pub memory_cached_bytes: Option<u64>,
    pub memory_modified_bytes: Option<u64>,
    pub memory_standby_bytes: Option<u64>,
}

/// Estimated power draw level for a process or process group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum PowerUsage {
    #[default]
    VeryLow,
    Low,
    Moderate,
    High,
    VeryHigh,
}

impl PowerUsage {
    pub const fn label(self) -> &'static str {
        match self {
            Self::VeryLow => "Very low",
            Self::Low => "Low",
            Self::Moderate => "Moderate",
            Self::High => "High",
            Self::VeryHigh => "Very high",
        }
    }

    /// Map a continuous estimated power score into a Task Manager-style level.
    pub fn from_score(score: f32) -> Self {
        let score = if score.is_finite() {
            score.max(0.0)
        } else {
            0.0
        };
        if score >= 35.0 {
            Self::VeryHigh
        } else if score >= 18.0 {
            Self::High
        } else if score >= 8.0 {
            Self::Moderate
        } else if score >= 2.0 {
            Self::Low
        } else {
            Self::VeryLow
        }
    }
}

/// Process isolation level reported by Windows token and protection info.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ProcessIsolation {
    AppContainer,
    Untrusted,
    Low,
    Restricted,
    PartiallySandboxed,
    Medium,
    High,
    System,
    Protected,
}

impl ProcessIsolation {
    pub const fn label(self) -> &'static str {
        match self {
            Self::AppContainer => "AppContainer",
            Self::Untrusted => "Untrusted",
            Self::Low => "Low",
            Self::Restricted => "Restricted",
            Self::PartiallySandboxed => "Partially sandboxed",
            Self::Medium => "Medium",
            Self::High => "High",
            Self::System => "System",
            Self::Protected => "Protected",
        }
    }

    pub const fn is_sandboxed(self) -> bool {
        matches!(
            self,
            Self::AppContainer
                | Self::Untrusted
                | Self::Low
                | Self::Restricted
                | Self::PartiallySandboxed
        )
    }

    /// Plain-language explanation shown in hover tooltips.
    pub const fn about(self) -> &'static str {
        match self {
            Self::AppContainer => {
                "Runs inside a Windows AppContainer sandbox with restricted file and system access."
            }
            Self::Untrusted => {
                "Runs at Untrusted integrity (strong sandbox, such as a browser renderer)."
            }
            Self::Low => "Runs at Low integrity (sandboxed from most user files and settings).",
            Self::Restricted => "Runs with a restricted Windows security token.",
            Self::PartiallySandboxed => {
                "Main process runs at Medium integrity, with sandboxed child processes. Expand the group to see each process."
            }
            Self::Medium => "Runs at Medium integrity (standard desktop app).",
            Self::High => "Runs at High integrity (elevated / administrator).",
            Self::System => "Runs at System integrity (Windows service or system component).",
            Self::Protected => {
                "Windows Protected Process (isolated so other apps cannot tamper with it)."
            }
        }
    }
}

/// One raw collection of system-wide counters.
#[derive(Debug, Clone, PartialEq)]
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
    /// Measured CPU package power in watts from Windows Energy Meter, when available.
    pub power_watts: Option<f32>,
    /// CPU, per-disk, per-adapter, and per-GPU details.
    pub devices: DevicesSnapshot,
    /// Windows service list and state.
    pub services: Vec<ServiceSnapshot>,
    /// Apps configured to start with Windows.
    pub startup_apps: Vec<StartupAppSnapshot>,
    /// Signed-in Windows user sessions.
    pub users: Vec<UserSessionSnapshot>,
    /// One-time integration status for Settings.
    pub integration: IntegrationStatus,
}

/// One raw process reading. Time and byte counters are cumulative.
#[derive(Debug, Clone, PartialEq)]
pub struct ProcessReading {
    pub key: ProcessKey,
    pub name: String,
    /// Software name from the version resource. Programs choose it themselves,
    /// so it is never used to identify or classify a process.
    pub description: Option<String>,
    pub parent_pid: u32,
    /// Windows session ID owning this process.
    pub session_id: u32,
    /// Full executable path. Parts of Windows itself have none.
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
    /// Full working set (includes shared pages). `None` when Windows denies
    /// access.
    pub working_set_bytes: Option<u64>,
    /// Private working set: what Windows Task Manager displays as Memory.
    pub private_working_set_bytes: Option<u64>,
    pub private_bytes: u64,
    /// Cumulative bytes read from and written to storage.
    pub disk_bytes_total: u64,
    /// Cumulative bytes sent and received over the network, when available.
    pub network_bytes_total: Option<u64>,
    /// Most recent per-process GPU utilization percentage, when available.
    pub gpu_percent: Option<f32>,
    /// Busiest GPU and engine when the process uses a GPU, such as `GPU 0 - 3D`.
    pub gpu_engine: Option<String>,
    /// Windows process isolation level, when requested and readable.
    pub isolation: Option<ProcessIsolation>,
    /// Detail-view fields; protected processes leave fields empty.
    pub details: ProcessDetails,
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
    /// Measured CPU package power in watts from Windows Energy Meter, when available.
    pub power_watts: Option<f32>,
    pub devices: DevicesSnapshot,
    /// Windows service list and state.
    pub services: Vec<ServiceSnapshot>,
    /// Apps configured to start with Windows.
    pub startup_apps: Vec<StartupAppSnapshot>,
    /// Signed-in Windows user sessions.
    pub users: Vec<UserSessionSnapshot>,
    /// One-time integration status for Settings.
    pub integration: IntegrationStatus,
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
    /// Software name from the version resource. Programs choose it themselves,
    /// so it is never used to identify or classify a process.
    pub description: Option<String>,
    pub parent_pid: u32,
    /// Windows session ID owning this process.
    pub session_id: u32,
    pub executable_path: Option<String>,
    pub is_windows_image: bool,
    pub has_window: bool,
    pub app_id: Option<String>,
    pub publisher: Option<String>,
    pub efficiency_mode: bool,
    /// CPU time used during the last interval, normalized across all logical
    /// processors (`0.0..=100.0`).
    pub cpu_percent: f32,
    /// Full working set (includes shared pages). `None` when Windows denies
    /// access.
    pub working_set_bytes: Option<u64>,
    /// Private working set: the value Task Manager's Memory column shows.
    pub private_working_set_bytes: Option<u64>,
    pub private_bytes: u64,
    /// Bytes read plus written per second over the last interval.
    pub disk_bytes_per_sec: f64,
    /// Network throughput in megabits per second, `None` until a baseline exists.
    pub network_megabits_per_sec: Option<f64>,
    /// GPU utilization percentage, `None` when GPU counters are unavailable.
    pub gpu_percent: Option<f32>,
    /// Busiest GPU and engine when the process uses a GPU, such as `GPU 0 - 3D`.
    pub gpu_engine: Option<String>,
    /// Estimated CPU power in watts, apportioned from the CPU energy meter by
    /// CPU share. `None` when Windows does not expose an energy meter.
    pub power_watts: Option<f32>,
    /// Instantaneous estimated power score derived from CPU, GPU, and disk.
    pub power_score: f32,
    /// Two-minute rolling estimated power score derived from recent samples.
    pub power_trend_score: f32,
    /// Windows process isolation level, when requested and readable.
    pub isolation: Option<ProcessIsolation>,
    /// Detail-view fields; protected processes leave fields empty.
    pub details: ProcessDetails,
}

impl ProcessSnapshot {
    /// Software name when there is one, otherwise the process name.
    pub fn display_name(&self) -> Cow<'_, str> {
        match &self.description {
            Some(description) => Cow::Borrowed(description),
            None => one_line(&self.name),
        }
    }

    /// Instantaneous estimated power usage level.
    pub fn power_usage(&self) -> PowerUsage {
        PowerUsage::from_score(self.power_score)
    }

    /// Two-minute rolling estimated power usage level.
    pub fn power_usage_trend(&self) -> PowerUsage {
        PowerUsage::from_score(self.power_trend_score)
    }
}

const MAX_DESCRIPTION_CHARS: usize = 120;

/// Characters that change the direction of the text around them.
fn is_direction_mark(c: char) -> bool {
    matches!(
        c,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

/// Characters nobody can see, or that change how the text around them looks.
pub(crate) fn is_hidden(c: char) -> bool {
    is_direction_mark(c)
        || matches!(
            c,
            '\u{00AD}'
                | '\u{034F}'
                | '\u{115F}'..='\u{1160}'
                | '\u{17B4}'..='\u{17B5}'
                | '\u{180B}'..='\u{180F}'
                | '\u{200B}'..='\u{200D}'
                | '\u{2028}'..='\u{2029}'
                | '\u{2060}'..='\u{2065}'
                | '\u{206A}'..='\u{206F}'
                | '\u{3164}'
                | '\u{FE00}'..='\u{FE0F}'
                | '\u{FEFF}'
                | '\u{FFA0}'
                | '\u{FFF0}'..='\u{FFFB}'
                | '\u{E0000}'..='\u{E0FFF}'
        )
}

/// Text as it really is: hidden characters are written out, such as
/// `\u{202E}`. For anything a person agrees to.
pub fn reveal(raw: &str) -> Cow<'_, str> {
    if !raw.chars().any(|c| c.is_control() || is_hidden(c)) {
        return Cow::Borrowed(raw);
    }
    let mut shown = String::with_capacity(raw.len() + 16);
    for c in raw.chars() {
        if c.is_control() || is_hidden(c) {
            shown.extend(c.escape_unicode());
        } else {
            shown.push(c);
        }
    }
    Cow::Owned(shown)
}

/// Text that stays on one line and cannot reorder or break the text around
/// it. Runs of breaks and control characters become one space.
pub fn one_line(raw: &str) -> Cow<'_, str> {
    if !raw.chars().any(|c| c.is_control() || is_direction_mark(c)) {
        return Cow::Borrowed(raw);
    }
    let mut line = String::with_capacity(raw.len());
    for c in raw.chars().filter(|c| !is_direction_mark(*c)) {
        if !c.is_control() {
            line.push(c);
        } else if !line.ends_with(' ') {
            line.push(' ');
        }
    }
    Cow::Owned(line)
}

/// Turn a version-resource description into one short line. `None` when
/// nothing in it can be seen.
pub fn clean_description(raw: &str) -> Option<String> {
    let is_invisible = |c: char| {
        c.is_whitespace()
            || matches!(c, '\u{200B}'..='\u{200D}' | '\u{2060}'..='\u{2064}' | '\u{FEFF}')
    };
    let line = one_line(raw)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let short: String = line.chars().take(MAX_DESCRIPTION_CHARS).collect();
    let short = short.trim_end();
    (!short.chars().all(is_invisible)).then(|| short.to_string())
}

/// A complete sample produced by [`crate::RateTracker`].
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub sequence: u64,
    /// Optional data this sample contains. Anything else was not collected,
    /// which is different from being unavailable.
    pub collected: DataNeeds,
    pub system: SystemSnapshot,
    pub processes: Vec<ProcessSnapshot>,
}

fn percent(part: u64, whole: u64) -> f32 {
    if whole == 0 {
        return 0.0;
    }
    ((part.min(whole) as f64 / whole as f64) * 100.0) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptions_become_one_safe_line() {
        assert_eq!(
            clean_description("Web\r\n Browser\t").as_deref(),
            Some("Web Browser")
        );
        assert_eq!(
            clean_description("a\u{202E}exe.txt").as_deref(),
            Some("aexe.txt")
        );
        assert_eq!(
            clean_description(&"x".repeat(500)).unwrap().chars().count(),
            120
        );
        assert_eq!(clean_description(" \u{200F}\n"), None);
    }

    #[test]
    fn invisible_descriptions_are_ignored() {
        assert_eq!(clean_description("\u{200B}\u{2060}"), None);
        assert_eq!(clean_description("a\u{061C}b").as_deref(), Some("ab"));
    }

    #[test]
    fn one_line_keeps_the_text_but_not_its_breaks() {
        assert_eq!(
            one_line("python -c \"import os\r\nprint(1)\""),
            "python -c \"import os print(1)\""
        );
        // Plain text is not copied.
        assert!(matches!(
            one_line("notepad.exe  a"),
            std::borrow::Cow::Borrowed(_)
        ));
    }
}
