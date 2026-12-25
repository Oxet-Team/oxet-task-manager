use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::mem::size_of;
use std::slice;
use std::time::{Duration, Instant};

use tm_core::{
    CpuTimes, DataNeeds, IntegrationStatus, ProcessDetails, ProcessKey, ProcessReading,
    SystemReading, clean_description,
};
use windows::Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, HWND, LPARAM, UNICODE_STRING};
use windows::Win32::Security::{
    GetTokenInformation, LookupAccountSidW, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows::Win32::System::ProcessStatus::{
    GetPerformanceInfo, GetProcessMemoryInfo, PERFORMANCE_INFORMATION, PROCESS_MEMORY_COUNTERS,
    PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::SystemInformation::{
    GetSystemInfo, GlobalMemoryStatusEx, IMAGE_FILE_MACHINE, IMAGE_FILE_MACHINE_AMD64,
    IMAGE_FILE_MACHINE_ARM64, IMAGE_FILE_MACHINE_I386, IMAGE_FILE_MACHINE_UNKNOWN, MEMORYSTATUSEX,
    SYSTEM_INFO,
};
use windows::Win32::System::Threading::{
    GetPriorityClass, GetProcessHandleCount, GetProcessInformation, GetProcessIoCounters,
    GetProcessTimes, GetSystemTimes, IO_COUNTERS, IsWow64Process2, OpenProcess, OpenProcessToken,
    PROCESS_NAME_WIN32, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
    PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
    PROCESS_QUERY_LIMITED_INFORMATION, ProcessPowerThrottling, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_EXSTYLE, GetWindowLongW, GetWindowTextLengthW, GetWindowThreadProcessId,
    IsWindowVisible, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, PCWSTR, PWSTR};

use crate::devices::DeviceCatalog;
use crate::network::NetworkMonitor;
use crate::pdh::{PdhSample, PdhSampler};
use crate::services::ServiceCatalog;

#[derive(Debug, Clone, Default)]
struct StaticProcessDetails {
    user_name: Option<String>,
    architecture: Option<String>,
    platform: Option<String>,
}

/// Strings from an executable's version resource.
#[derive(Debug, Clone, Default)]
struct VersionInfo {
    publisher: Option<String>,
    description: Option<String>,
}

/// One complete raw collection from Windows.
#[derive(Debug, Clone)]
pub struct Collection {
    pub system: SystemReading,
    pub processes: Vec<ProcessReading>,
    /// Optional data in this collection. A counter that was just switched on
    /// is left out until it has real values.
    pub collected: DataNeeds,
}

#[derive(Debug, thiserror::Error)]
pub enum CollectError {
    #[error("Windows API call failed: {0}")]
    Windows(#[from] windows::core::Error),
}

/// Stateful Windows data source.
///
/// Keeps the PDH query open and caches publisher lookups by process identity
/// and executable path so the one-second sampler does not repeatedly parse
/// version resources.
pub struct WindowsCollector {
    pdh: Option<PdhSampler>,
    devices: DeviceCatalog,
    services: ServiceCatalog,
    network: Option<NetworkMonitor>,
    network_totals: HashMap<ProcessKey, u64>,
    windows_dir: Option<String>,
    path_by_key: HashMap<ProcessKey, Option<String>>,
    version_info_by_key: HashMap<ProcessKey, VersionInfo>,
    version_info_by_path: HashMap<String, VersionInfo>,
    static_details_by_key: HashMap<ProcessKey, StaticProcessDetails>,
    command_line_by_key: HashMap<ProcessKey, Option<String>>,
    /// What the last collection asked for.
    needs: DataNeeds,
    integration: IntegrationStatus,
    integration_refreshed: Option<Instant>,
}

impl Default for WindowsCollector {
    fn default() -> Self {
        Self::new(DataNeeds::ALL)
    }
}

impl WindowsCollector {
    pub fn new(needs: DataNeeds) -> Self {
        let network = needs
            .contains(DataNeeds::PROCESS_NETWORK)
            .then(start_network)
            .flatten();
        Self {
            pdh: PdhSampler::new(needs),
            devices: DeviceCatalog::new(),
            services: ServiceCatalog::new(),
            network,
            network_totals: HashMap::new(),
            windows_dir: std::env::var("SystemRoot")
                .ok()
                .map(|root| root.to_ascii_lowercase()),
            path_by_key: HashMap::new(),
            version_info_by_key: HashMap::new(),
            version_info_by_path: HashMap::new(),
            static_details_by_key: HashMap::new(),
            command_line_by_key: HashMap::new(),
            needs,
            integration: IntegrationStatus::default(),
            integration_refreshed: None,
        }
    }

    /// Collect system-wide and per-process counters.
    ///
    /// Processes that cannot be opened (protected or elevated processes) are
    /// still listed, with zero counters and no publisher.
    ///
    /// Data outside `needs` is not collected at all, and is left empty rather
    /// than zero.
    pub fn collect(&mut self, needs: DataNeeds) -> Result<Collection, CollectError> {
        self.apply_needs(needs);
        let pdh_sample = self
            .pdh
            .as_mut()
            .map(PdhSampler::sample)
            .unwrap_or_default();
        // Counters need a sample or two before they have values. Without PDH
        // they never will, which counts as unavailable instead of waiting.
        const PDH_DATA: DataNeeds = DataNeeds::GPU.union(DataNeeds::PRIVATE_RAM);
        let collected = match &self.pdh {
            Some(pdh) => needs.without(PDH_DATA.without(pdh.ready())),
            None => needs,
        };
        self.devices.refresh_if_needed();
        let mut system = collect_system(&pdh_sample)?;
        system.devices = self.devices.snapshot(&pdh_sample);
        if needs.contains(DataNeeds::SERVICES) {
            system.services = self.services.snapshot();
        }
        let refresh_integration = self
            .integration_refreshed
            .map(|last| last.elapsed() >= Duration::from_secs(2))
            .unwrap_or(true);
        if refresh_integration {
            self.integration = crate::integration::integration_status();
            self.integration_refreshed = Some(Instant::now());
        }
        system.integration = self.integration.clone();
        let network_window = self
            .network
            .as_ref()
            .and_then(NetworkMonitor::take_window_bytes);
        let processes = self.collect_processes(&pdh_sample, network_window.as_ref(), collected)?;
        Ok(Collection {
            system,
            processes,
            collected,
        })
    }

    /// Start or stop data sources when the layout's needs change.
    fn apply_needs(&mut self, needs: DataNeeds) {
        if needs == self.needs {
            return;
        }
        let wants_network = needs.contains(DataNeeds::PROCESS_NETWORK);
        if wants_network != self.needs.contains(DataNeeds::PROCESS_NETWORK) {
            // Dropping the monitor stops its ETW session.
            self.network = wants_network.then(start_network).flatten();
            self.network_totals.clear();
            self.integration_refreshed = None;
        }
        if let Some(pdh) = &mut self.pdh {
            pdh.set_needs(needs);
        }
        self.needs = needs;
    }

    fn collect_processes(
        &mut self,
        pdh: &PdhSample,
        network_window: Option<&HashMap<u32, u64>>,
        collected: DataNeeds,
    ) -> Result<Vec<ProcessReading>, CollectError> {
        // SAFETY: `TH32CS_SNAPPROCESS` with process ID 0 requests a snapshot of
        // all processes. The returned handle is owned by `OwnedHandle`.
        let snapshot =
            OwnedHandle::new(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)? });

        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };

        // SAFETY: The snapshot handle is valid and `entry.dwSize` is initialized.
        unsafe { Process32FirstW(snapshot.0, &mut entry as *mut PROCESSENTRY32W)? };

        let window_pids = collect_window_pids();
        let thread_counts = if collected.contains(DataNeeds::DETAILS) {
            collect_thread_counts()
        } else {
            HashMap::new()
        };
        let mut processes = Vec::with_capacity(256);
        let mut seen_keys = HashSet::with_capacity(256);

        loop {
            let pid = entry.th32ProcessID;
            let parent_pid = entry.th32ParentProcessID;
            let name = utf16_nul_terminated(&entry.szExeFile);
            let has_window = window_pids.contains(&pid);
            let reading = self.read_process(
                pid,
                parent_pid,
                name,
                has_window,
                pdh,
                &thread_counts,
                collected,
            );
            seen_keys.insert(reading.key);
            processes.push(reading);

            // SAFETY: The snapshot handle and entry buffer remain valid.
            if unsafe { Process32NextW(snapshot.0, &mut entry as *mut PROCESSENTRY32W) }.is_err() {
                break;
            }
        }

        self.version_info_by_key
            .retain(|key, _| seen_keys.contains(key));
        self.path_by_key.retain(|key, _| seen_keys.contains(key));
        self.static_details_by_key
            .retain(|key, _| seen_keys.contains(key));
        self.command_line_by_key
            .retain(|key, _| seen_keys.contains(key));
        self.network_totals.retain(|key, _| seen_keys.contains(key));

        if let Some(network_window) = network_window {
            for reading in &mut processes {
                let delta = network_window.get(&reading.key.pid).copied().unwrap_or(0);
                let total = self.network_totals.entry(reading.key).or_default();
                *total = total.saturating_add(delta);
                reading.network_bytes_total = Some(*total);
            }
        }

        Ok(processes)
    }

    #[allow(clippy::too_many_arguments)]
    fn read_process(
        &mut self,
        pid: u32,
        parent_pid: u32,
        name: String,
        has_window: bool,
        pdh: &PdhSample,
        thread_counts: &HashMap<u32, u32>,
        collected: DataNeeds,
    ) -> ProcessReading {
        let opened = open_process(pid);
        let counters = opened
            .as_ref()
            .map(|handle| query_process_counters(handle.0))
            .unwrap_or_default();

        let key = ProcessKey {
            pid,
            start_time_100ns: counters.creation_time_100ns,
        };

        let executable_path = match self.path_by_key.get(&key) {
            Some(cached) => cached.clone(),
            None => {
                let path = opened
                    .as_ref()
                    .and_then(|handle| query_full_image_path(handle.0));
                self.path_by_key.insert(key, path.clone());
                path
            }
        };

        let VersionInfo {
            publisher,
            description,
        } = match self.version_info_by_key.get(&key) {
            Some(cached) => cached.clone(),
            None => {
                let info = executable_path
                    .as_deref()
                    .map(|path| {
                        self.version_info_by_path
                            .entry(path.to_string())
                            .or_insert_with(|| version_info_for_path(path))
                            .clone()
                    })
                    .unwrap_or_default();
                self.version_info_by_key.insert(key, info.clone());
                info
            }
        };

        let is_windows_image = executable_path
            .as_deref()
            .is_some_and(|path| is_windows_path(path, self.windows_dir.as_deref()))
            || is_known_windows_process(&name);

        // Cached separately, so switching one on later still fills in
        // processes that were already running.
        let wants_details = collected.contains(DataNeeds::DETAILS);
        let static_details = if wants_details {
            self.static_details_by_key
                .entry(key)
                .or_insert_with(|| {
                    opened
                        .as_ref()
                        .map(|handle| query_static_process_details(handle.0))
                        .unwrap_or_default()
                })
                .clone()
        } else {
            StaticProcessDetails::default()
        };
        let command_line = if collected.contains(DataNeeds::COMMAND_LINE) {
            self.command_line_by_key
                .entry(key)
                .or_insert_with(|| {
                    opened
                        .as_ref()
                        .and_then(|handle| query_command_line(handle.0))
                })
                .clone()
        } else {
            None
        };
        let details_handle = opened.as_ref().filter(|_| wants_details);
        let handle_count = details_handle
            .and_then(|handle| query_handle_count(handle.0))
            .unwrap_or(0);
        let priority = details_handle.and_then(|handle| query_priority(handle.0));
        let private_working_set_bytes = if collected.contains(DataNeeds::PRIVATE_RAM) {
            private_ram(pid, pdh, counters.working_set_bytes)
        } else {
            None
        };
        let details = ProcessDetails {
            suspended: false,
            user_name: static_details.user_name,
            architecture: static_details.architecture,
            platform: static_details.platform,
            priority,
            cpu_time_100ns: counters.cpu_time_100ns,
            commit_bytes: counters.private_bytes,
            paged_pool_bytes: counters.paged_pool_bytes,
            nonpaged_pool_bytes: counters.nonpaged_pool_bytes,
            thread_count: thread_counts.get(&pid).copied().unwrap_or(0),
            handle_count,
            command_line,
        };

        ProcessReading {
            key,
            name,
            description,
            parent_pid,
            executable_path,
            is_windows_image,
            has_window,
            app_id: opened
                .as_ref()
                .and_then(|handle| query_app_user_model_id(handle.0)),
            publisher,
            efficiency_mode: counters.efficiency_mode,
            cpu_time_100ns: counters.cpu_time_100ns,
            working_set_bytes: counters.working_set_bytes,
            private_working_set_bytes,
            private_bytes: counters.private_bytes,
            disk_bytes_total: counters.disk_bytes_total,
            network_bytes_total: None,
            gpu_percent: collected
                .contains(DataNeeds::GPU)
                .then(|| pdh.gpu_percent_by_pid.get(&pid).copied())
                .flatten(),
            details,
        }
    }
}

/// Private RAM of a process, or its full RAM when Windows has no counter.
fn private_ram(pid: u32, pdh: &PdhSample, full: Option<u64>) -> Option<u64> {
    if pid == 0 {
        // The idle process uses none. Windows lists the total under PID 0 too.
        return None;
    }
    pdh.private_working_set_by_pid.get(&pid).copied().or(full)
}

fn start_network() -> Option<NetworkMonitor> {
    let network = NetworkMonitor::start();
    if network.is_none() {
        log::info!(
            "per-process network accounting is unavailable; starting a real-time ETW session requires elevation"
        );
    }
    network
}

fn collect_thread_counts() -> HashMap<u32, u32> {
    let mut counts = HashMap::new();
    let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) }) else {
        return counts;
    };
    let snapshot = OwnedHandle::new(snapshot);
    let mut entry = THREADENTRY32 {
        dwSize: size_of::<THREADENTRY32>() as u32,
        ..Default::default()
    };
    if unsafe { Thread32First(snapshot.0, &mut entry) }.is_err() {
        return counts;
    }
    loop {
        *counts.entry(entry.th32OwnerProcessID).or_insert(0) += 1;
        if unsafe { Thread32Next(snapshot.0, &mut entry) }.is_err() {
            break;
        }
    }
    counts
}

fn query_static_process_details(handle: HANDLE) -> StaticProcessDetails {
    let (architecture, platform) = query_architecture(handle);
    StaticProcessDetails {
        user_name: query_process_user(handle),
        architecture,
        platform,
    }
}

fn query_architecture(handle: HANDLE) -> (Option<String>, Option<String>) {
    let mut process_machine = IMAGE_FILE_MACHINE::default();
    let mut native_machine = IMAGE_FILE_MACHINE::default();
    // SAFETY: Both out-pointers are valid for the duration of the call.
    if unsafe { IsWow64Process2(handle, &mut process_machine, Some(&mut native_machine)) }.is_err()
    {
        return (None, None);
    }
    let machine = if process_machine == IMAGE_FILE_MACHINE_UNKNOWN {
        native_machine
    } else {
        process_machine
    };
    let architecture = match machine {
        IMAGE_FILE_MACHINE_AMD64 => "x64",
        IMAGE_FILE_MACHINE_ARM64 => "ARM64",
        IMAGE_FILE_MACHINE_I386 => "x86",
        _ => return (None, None),
    };
    let platform = if machine == IMAGE_FILE_MACHINE_I386 {
        "32-bit"
    } else {
        "64-bit"
    };
    (Some(architecture.to_string()), Some(platform.to_string()))
}

fn query_process_user(handle: HANDLE) -> Option<String> {
    let mut token = HANDLE::default();
    // SAFETY: `token` is a valid out-pointer and the process handle has query
    // rights; the token is closed on every return path.
    unsafe { OpenProcessToken(handle, TOKEN_QUERY, &mut token) }.ok()?;
    let mut needed = 0u32;
    let _ = unsafe { GetTokenInformation(token, TokenUser, None, 0, &mut needed) };
    if needed == 0 {
        unsafe {
            let _ = CloseHandle(token);
        }
        return None;
    }
    let mut buffer = vec![0u8; needed as usize];
    let result = unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            Some(buffer.as_mut_ptr() as *mut c_void),
            needed,
            &mut needed,
        )
    };
    unsafe {
        let _ = CloseHandle(token);
    }
    result.ok()?;
    if buffer.len() < size_of::<TOKEN_USER>() {
        return None;
    }
    // SAFETY: GetTokenInformation initializes TOKEN_USER at the start of the
    // buffer and its SID stays inside `buffer`.
    let token_user = unsafe { std::ptr::read_unaligned(buffer.as_ptr() as *const TOKEN_USER) };
    let mut name_len = 0u32;
    let mut domain_len = 0u32;
    let mut use_type = Default::default();
    let _ = unsafe {
        LookupAccountSidW(
            PCWSTR::null(),
            token_user.User.Sid,
            None,
            &mut name_len,
            None,
            &mut domain_len,
            &mut use_type,
        )
    };
    if name_len == 0 {
        return None;
    }
    let mut name = vec![0u16; name_len as usize];
    let mut domain = vec![0u16; domain_len.max(1) as usize];
    unsafe {
        LookupAccountSidW(
            PCWSTR::null(),
            token_user.User.Sid,
            Some(PWSTR(name.as_mut_ptr())),
            &mut name_len,
            Some(PWSTR(domain.as_mut_ptr())),
            &mut domain_len,
            &mut use_type,
        )
    }
    .ok()?;
    let name_len = (name_len as usize).min(name.len());
    let domain_len = (domain_len as usize).min(domain.len());
    let name = String::from_utf16_lossy(&name[..name_len])
        .trim_end_matches('\0')
        .to_string();
    let domain = String::from_utf16_lossy(&domain[..domain_len])
        .trim_end_matches('\0')
        .to_string();
    if name.is_empty() {
        None
    } else if domain.is_empty() {
        Some(name)
    } else {
        Some(format!("{domain}\\{name}"))
    }
}

fn query_command_line(handle: HANDLE) -> Option<String> {
    let mut size = 512usize;
    for _ in 0..4 {
        let mut buffer = vec![0u8; size];
        let mut returned = 0u32;
        // SAFETY: `buffer` is writable for `size` bytes and the process handle
        // has PROCESS_QUERY_LIMITED_INFORMATION.
        let status = unsafe {
            NtQueryInformationProcess(
                handle,
                ProcessCommandLineInformation,
                buffer.as_mut_ptr() as *mut c_void,
                size as u32,
                &mut returned,
            )
        };
        if status.0 >= 0 {
            if buffer.len() < size_of::<UNICODE_STRING>() {
                return None;
            }
            // SAFETY: ProcessCommandLineInformation returns a UNICODE_STRING
            // whose Buffer points inside the returned buffer.
            let command =
                unsafe { std::ptr::read_unaligned(buffer.as_ptr() as *const UNICODE_STRING) };
            if command.Buffer.is_null() || command.Length == 0 {
                return None;
            }
            let units = command.Length as usize / 2;
            let byte_len = units.saturating_mul(2);
            let buffer_start = buffer.as_ptr() as usize;
            let buffer_end = buffer_start.saturating_add(buffer.len());
            let text_start = command.Buffer.0 as usize;
            let text_end = text_start.saturating_add(byte_len);
            if text_start < buffer_start || text_end > buffer_end {
                // The UNICODE_STRING buffer is expected inside the returned
                // buffer; refuse unexpected pointers instead of dereferencing.
                return None;
            }
            // SAFETY: The pointer range was verified against the live buffer.
            let text = unsafe { slice::from_raw_parts(command.Buffer.0, units) };
            let text = String::from_utf16_lossy(text)
                .trim_end_matches('\0')
                .to_string();
            return (!text.is_empty()).then_some(text);
        }
        // STATUS_INFO_LENGTH_MISMATCH (0xC0000004) or STATUS_BUFFER_TOO_SMALL
        // (0xC0000023): grow and retry with the returned length.
        if matches!(status.0 as u32, 0xC000_0004 | 0xC000_0023) {
            size = (returned as usize).max(size * 2).min(64 * 1024);
            continue;
        }
        return None;
    }
    None
}

fn query_handle_count(handle: HANDLE) -> Option<u32> {
    let mut count = 0u32;
    // SAFETY: `count` is writable and the handle has query access.
    unsafe { GetProcessHandleCount(handle, &mut count) }.ok()?;
    Some(count)
}

fn query_priority(handle: HANDLE) -> Option<String> {
    // SAFETY: GetPriorityClass reads the priority of an open process handle.
    let class = unsafe { GetPriorityClass(handle) };
    let label = match class {
        0x0000_0040 => "Idle",
        0x0000_4000 => "Below normal",
        0x0000_0020 => "Normal",
        0x0000_8000 => "Above normal",
        0x0000_0080 => "High",
        0x0000_0100 => "Realtime",
        _ => return None,
    };
    Some(label.to_string())
}

fn query_app_user_model_id(handle: HANDLE) -> Option<String> {
    let mut length = 0u32;
    // SAFETY: The first call queries the required buffer length.
    let status = unsafe { GetApplicationUserModelId(handle, &mut length, None) };
    const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
    if status.0 != ERROR_INSUFFICIENT_BUFFER || length == 0 {
        return None;
    }
    let mut buffer = vec![0u16; length as usize];
    // SAFETY: The buffer has capacity for `length` UTF-16 units.
    let status =
        unsafe { GetApplicationUserModelId(handle, &mut length, Some(PWSTR(buffer.as_mut_ptr()))) };
    if status.0 != 0 {
        return None;
    }
    let length = (length as usize).min(buffer.len());
    let value = String::from_utf16_lossy(&buffer[..length])
        .trim_end_matches('\0')
        .to_string();
    (!value.is_empty()).then_some(value)
}

fn collect_window_pids() -> HashSet<u32> {
    let mut pids: HashSet<u32> = HashSet::new();

    unsafe extern "system" fn enum_window(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: `lparam` is the pointer passed by `collect_window_pids` and
        // remains valid for the duration of `EnumWindows`.
        let pids = unsafe { &mut *(lparam.0 as *mut HashSet<u32>) };

        // SAFETY: `hwnd` is supplied by EnumWindows and valid for this callback.
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            return BOOL(1);
        }
        // SAFETY: `hwnd` is valid; GWL_EXSTYLE reads the extended style.
        let ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        if ex_style & WS_EX_TOOLWINDOW.0 != 0 {
            return BOOL(1);
        }
        // SAFETY: `hwnd` is valid; only windows with a non-empty title count.
        if unsafe { GetWindowTextLengthW(hwnd) } <= 0 {
            return BOOL(1);
        }
        let mut pid = 0u32;
        // SAFETY: `pid` is valid writable memory for the duration of the call.
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid as *mut u32)) };
        if pid != 0 {
            pids.insert(pid);
        }
        BOOL(1)
    }

    // SAFETY: The callback and lparam pointer remain valid until EnumWindows
    // returns. EnumWindows failure simply leaves the set empty/partial.
    unsafe {
        let _ = EnumWindows(
            Some(enum_window),
            LPARAM(&mut pids as *mut HashSet<u32> as isize),
        );
    }

    pids
}

fn is_windows_path(path: &str, windows_dir: Option<&str>) -> bool {
    let Some(windows_dir) = windows_dir else {
        return false;
    };
    let path = path.to_ascii_lowercase();
    let mut prefix = windows_dir.trim_end_matches('\\').to_string();
    prefix.push('\\');
    path.starts_with(&prefix)
}

fn is_known_windows_process(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "system"
            | "[system process]"
            | "system idle process"
            | "registry"
            | "memory compression"
            | "secure system"
            | "smss.exe"
            | "csrss.exe"
            | "wininit.exe"
            | "winlogon.exe"
            | "services.exe"
            | "lsass.exe"
            | "fontdrvhost.exe"
            | "dwm.exe"
    )
}

fn collect_system(pdh: &PdhSample) -> Result<SystemReading, CollectError> {
    let mut idle = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();

    // SAFETY: All three pointers are valid, writable FILETIME values for the
    // duration of the call.
    unsafe {
        GetSystemTimes(
            Some(&mut idle as *mut FILETIME),
            Some(&mut kernel as *mut FILETIME),
            Some(&mut user as *mut FILETIME),
        )?;
    }

    let mut memory = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `memory.dwLength` is initialized to the structure size and the
    // pointer is valid for the duration of the call.
    unsafe { GlobalMemoryStatusEx(&mut memory as *mut MEMORYSTATUSEX)? };

    let mut perf = PERFORMANCE_INFORMATION {
        cb: size_of::<PERFORMANCE_INFORMATION>() as u32,
        ..Default::default()
    };
    // SAFETY: `perf.cb` matches the size of PERFORMANCE_INFORMATION and the
    // structure is valid, writable memory for the duration of the call.
    unsafe {
        GetPerformanceInfo(
            &mut perf as *mut PERFORMANCE_INFORMATION,
            size_of::<PERFORMANCE_INFORMATION>() as u32,
        )?;
    }

    let mut system_info = SYSTEM_INFO::default();
    // SAFETY: `system_info` is valid, writable memory for the duration of the
    // call.
    unsafe { GetSystemInfo(&mut system_info as *mut SYSTEM_INFO) };

    let page_size = perf.PageSize as u64;
    let commit_total_bytes = (perf.CommitTotal as u64).saturating_mul(page_size);
    let commit_limit_bytes = (perf.CommitLimit as u64).saturating_mul(page_size);

    Ok(SystemReading {
        cpu_times: CpuTimes {
            idle_100ns: filetime_to_u64(idle),
            kernel_100ns: filetime_to_u64(kernel),
            user_100ns: filetime_to_u64(user),
        },
        physical_total_bytes: memory.ullTotalPhys,
        physical_available_bytes: memory.ullAvailPhys,
        commit_total_bytes,
        commit_limit_bytes,
        process_count: perf.ProcessCount,
        thread_count: perf.ThreadCount,
        handle_count: perf.HandleCount,
        logical_processor_count: system_info.dwNumberOfProcessors.max(1),
        disk_busy_percent: pdh.disk_busy_percent,
        network_percent: pdh.network_percent,
        gpu_percent: pdh.gpu_percent,
        devices: Default::default(),
        services: Vec::new(),
        integration: Default::default(),
    })
}

fn open_process(pid: u32) -> Option<OwnedHandle> {
    // SAFETY: `OpenProcess` is called with a limited-information query right.
    // Failure (for example access denied) is handled by returning None.
    unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
        .ok()
        .map(OwnedHandle::new)
}

#[derive(Debug, Default)]
struct ProcessCounters {
    creation_time_100ns: u64,
    cpu_time_100ns: u64,
    working_set_bytes: Option<u64>,
    private_bytes: u64,
    paged_pool_bytes: u64,
    nonpaged_pool_bytes: u64,
    disk_bytes_total: u64,
    efficiency_mode: bool,
}

fn query_process_counters(handle: HANDLE) -> ProcessCounters {
    let mut creation = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();

    // SAFETY: The process handle has query access and all FILETIME pointers
    // refer to valid, writable stack values.
    let times_ok = unsafe {
        GetProcessTimes(
            handle,
            &mut creation as *mut FILETIME,
            &mut exit as *mut FILETIME,
            &mut kernel as *mut FILETIME,
            &mut user as *mut FILETIME,
        )
    }
    .is_ok();

    let mut counters = PROCESS_MEMORY_COUNTERS_EX {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };

    // SAFETY: `PROCESS_MEMORY_COUNTERS_EX` begins with the
    // `PROCESS_MEMORY_COUNTERS` layout, `cb` is set to the extended size, and
    // the pointer is valid for the duration of the call.
    let memory_ok = unsafe {
        GetProcessMemoryInfo(
            handle,
            &mut counters as *mut PROCESS_MEMORY_COUNTERS_EX as *mut PROCESS_MEMORY_COUNTERS,
            size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        )
    }
    .is_ok();

    let mut io = IO_COUNTERS::default();
    // SAFETY: `io` is valid, writable memory for the duration of the call.
    let io_ok = unsafe { GetProcessIoCounters(handle, &mut io as *mut IO_COUNTERS) }.is_ok();

    ProcessCounters {
        creation_time_100ns: if times_ok {
            filetime_to_u64(creation)
        } else {
            0
        },
        cpu_time_100ns: if times_ok {
            filetime_to_u64(kernel).saturating_add(filetime_to_u64(user))
        } else {
            0
        },
        working_set_bytes: memory_ok.then_some(counters.WorkingSetSize as u64),
        private_bytes: if memory_ok {
            counters.PrivateUsage as u64
        } else {
            0
        },
        paged_pool_bytes: if memory_ok {
            counters.QuotaPagedPoolUsage as u64
        } else {
            0
        },
        nonpaged_pool_bytes: if memory_ok {
            counters.QuotaNonPagedPoolUsage as u64
        } else {
            0
        },
        disk_bytes_total: if io_ok {
            io.ReadTransferCount.saturating_add(io.WriteTransferCount)
        } else {
            0
        },
        efficiency_mode: is_efficiency_mode(handle),
    }
}

fn is_efficiency_mode(handle: HANDLE) -> bool {
    let mut state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: 0,
        StateMask: 0,
    };

    // SAFETY: `state` is valid, writable memory matching the requested
    // ProcessPowerThrottling information class size.
    let ok = unsafe {
        GetProcessInformation(
            handle,
            ProcessPowerThrottling,
            &mut state as *mut PROCESS_POWER_THROTTLING_STATE as *mut c_void,
            size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        )
    }
    .is_ok();

    ok && (state.StateMask & PROCESS_POWER_THROTTLING_EXECUTION_SPEED) != 0
}

fn query_full_image_path(handle: HANDLE) -> Option<String> {
    let mut buffer = vec![0u16; 32_768];
    let mut len = buffer.len() as u32;

    // SAFETY: The buffer is valid for `len` UTF-16 code units and the handle
    // has query access.
    unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut len,
        )
    }
    .ok()?;

    let len = (len as usize).min(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..len]))
}

fn version_info_for_path(path: &str) -> VersionInfo {
    let Some(block) = version_block(path) else {
        return VersionInfo::default();
    };
    let translations = version_translations(&block);
    let find = |field: &str| {
        translations.iter().find_map(|&(language, code_page)| {
            query_version_string(&block, language, code_page, field)
        })
    };
    VersionInfo {
        publisher: find("CompanyName"),
        description: find("FileDescription").and_then(|raw| clean_description(&raw)),
    }
}

fn version_block(path: &str) -> Option<Vec<u8>> {
    let wide_path = wide_string(path);
    // SAFETY: The path is nul-terminated UTF-16. A zero size means there is no
    // version resource or the file cannot be read.
    let size = unsafe { GetFileVersionInfoSizeW(PCWSTR(wide_path.as_ptr()), None) };
    if size == 0 {
        return None;
    }

    let mut block = vec![0u8; size as usize];
    // SAFETY: `block` is at least `size` bytes and writable.
    unsafe {
        GetFileVersionInfoW(
            PCWSTR(wide_path.as_ptr()),
            None,
            size,
            block.as_mut_ptr().cast::<c_void>(),
        )
    }
    .ok()?;
    Some(block)
}

/// Language and code page pairs to try, best first.
fn version_translations(block: &[u8]) -> Vec<(u16, u16)> {
    let mut translations = Vec::new();
    let translations_query = wide_string(r"\VarFileInfo\Translation");
    let mut translations_ptr = std::ptr::null_mut();
    let mut translations_len = 0u32;
    // SAFETY: `block` is a version resource returned by the API, and the
    // sub-block string is nul-terminated.
    let has_translations = unsafe {
        VerQueryValueW(
            block.as_ptr().cast::<c_void>(),
            PCWSTR(translations_query.as_ptr()),
            &mut translations_ptr,
            &mut translations_len,
        )
    }
    .as_bool();

    if has_translations && !translations_ptr.is_null() && translations_len >= 4 {
        // SAFETY: Translation returns pairs of u16 (language, code page), and
        // `translations_len` is a byte count.
        let pairs = unsafe {
            slice::from_raw_parts(
                translations_ptr as *const u16,
                translations_len as usize / 2,
            )
        };
        translations.extend(
            pairs
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| (pair[0], pair[1])),
        );
    }

    // Some resources omit the translation table; try common English entries.
    translations.extend([(0x0409, 0x04b0), (0x0409, 0x04e4), (0x0409, 0x0000)]);
    translations
}

fn query_version_string(
    block: &[u8],
    language: u16,
    code_page: u16,
    field: &str,
) -> Option<String> {
    let query = wide_string(&format!(
        "\\StringFileInfo\\{language:04x}{code_page:04x}\\{field}"
    ));
    let mut value_ptr = std::ptr::null_mut();
    let mut value_len = 0u32;
    // SAFETY: `block` is a valid version resource and the sub-block string is
    // nul-terminated.
    let ok = unsafe {
        VerQueryValueW(
            block.as_ptr().cast::<c_void>(),
            PCWSTR(query.as_ptr()),
            &mut value_ptr,
            &mut value_len,
        )
    }
    .as_bool();

    if !ok || value_ptr.is_null() || value_len == 0 {
        return None;
    }

    // SAFETY: For string values, `value_len` is the number of UTF-16 code
    // units in the returned buffer.
    let units = unsafe { slice::from_raw_parts(value_ptr as *const u16, value_len as usize) };
    let value = String::from_utf16_lossy(units)
        .trim_matches('\0')
        .trim()
        .to_string();
    (!value.is_empty()).then_some(value)
}

struct OwnedHandle(HANDLE);

impl OwnedHandle {
    fn new(handle: HANDLE) -> Self {
        Self(handle)
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: We own this handle and close it exactly once.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn filetime_to_u64(value: FILETIME) -> u64 {
    ((value.dwHighDateTime as u64) << 32) | value.dwLowDateTime as u64
}

fn utf16_nul_terminated(buffer: &[u16]) -> String {
    let len = buffer
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..len])
}

fn wide_string(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Threading::GetCurrentProcessId;

    #[test]
    fn filetime_combines_high_and_low_parts() {
        let value = FILETIME {
            dwLowDateTime: 0x89AB_CDEF,
            dwHighDateTime: 0x0123_4567,
        };
        assert_eq!(filetime_to_u64(value), 0x0123_4567_89AB_CDEF);
    }

    #[test]
    fn utf16_name_stops_at_first_nul() {
        let raw = [b'a' as u16, b'b' as u16, 0, b'c' as u16];
        assert_eq!(utf16_nul_terminated(&raw), "ab");
        assert_eq!(utf16_nul_terminated(&[b'x' as u16]), "x");
    }

    #[test]
    fn collection_finds_the_current_process_and_positive_memory_totals() {
        // SAFETY: `GetCurrentProcessId` has no preconditions.
        let current_pid = unsafe { GetCurrentProcessId() };
        let mut collector = WindowsCollector::new(DataNeeds::ALL);
        let collection = collector
            .collect(DataNeeds::ALL)
            .expect("collection should succeed");

        assert!(collection.system.physical_total_bytes > 0);
        assert!(collection.system.commit_limit_bytes > 0);
        assert!(collection.system.logical_processor_count >= 1);
        assert!(!collection.processes.is_empty());

        let current = collection
            .processes
            .iter()
            .find(|process| process.key.pid == current_pid)
            .expect("current process should be present");
        assert!(current.name.to_ascii_lowercase().ends_with(".exe"));
        assert!(current.working_set_bytes.is_some_and(|bytes| bytes > 0));
        assert!(current.details.thread_count > 0);
        assert!(current.details.handle_count > 0);
        assert!(current.details.architecture.is_some());
        assert!(current.details.command_line.is_some());
        assert!(!collection.system.services.is_empty());
    }

    #[test]
    fn windows_paths_and_hardcoded_system_names_are_recognised() {
        assert!(is_windows_path(
            r"C:\Windows\System32\svchost.exe",
            Some(r"c:\windows")
        ));
        assert!(!is_windows_path(
            r"C:\Program Files\App\app.exe",
            Some(r"c:\windows")
        ));
        assert!(!is_windows_path(
            r"C:\WindowsApps\App\app.exe",
            Some(r"c:\windows")
        ));
        assert!(is_known_windows_process("System"));
        assert!(!is_known_windows_process("svchost.exe"));
    }

    #[test]
    fn version_info_reads_a_system_file_when_present() {
        let system_root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let candidate = std::path::PathBuf::from(system_root)
            .join("System32")
            .join("kernel32.dll");
        if candidate.is_file() {
            let info = version_info_for_path(&candidate.to_string_lossy());
            for value in [info.publisher, info.description] {
                assert!(!value.expect("kernel32 has version info").trim().is_empty());
            }
        }
    }

    fn own_process(collection: &Collection) -> &ProcessReading {
        // SAFETY: `GetCurrentProcessId` has no preconditions.
        let pid = unsafe { GetCurrentProcessId() };
        collection
            .processes
            .iter()
            .find(|process| process.key.pid == pid)
            .expect("current process should be present")
    }

    #[test]
    fn the_idle_process_does_not_report_the_total() {
        // Windows lists the total of all processes under PID 0 as well.
        let pdh = PdhSample {
            private_working_set_by_pid: HashMap::from([(0, 6_000_000_000), (7, 5_000)]),
            ..Default::default()
        };
        assert_eq!(private_ram(0, &pdh, None), None);
        assert_eq!(private_ram(7, &pdh, Some(9_000)), Some(5_000));
        assert_eq!(private_ram(8, &pdh, Some(9_000)), Some(9_000));
    }

    #[test]
    fn skipped_data_is_absent_not_zero() {
        let mut collector = WindowsCollector::new(DataNeeds::NONE);
        let collection = collector.collect(DataNeeds::NONE).unwrap();
        assert_eq!(collection.collected, DataNeeds::NONE);
        assert!(collection.system.services.is_empty());
        assert_eq!(collection.system.gpu_percent, None);
        let own = own_process(&collection);
        assert_eq!(own.private_working_set_bytes, None);
        assert_eq!(own.gpu_percent, None);
        assert_eq!(own.network_bytes_total, None);
        assert_eq!(own.details.user_name, None);
        assert_eq!(own.details.priority, None);
        assert_eq!(own.details.command_line, None);
        // Always collected.
        assert!(own.working_set_bytes.is_some_and(|bytes| bytes > 0));
        assert!(own.cpu_time_100ns > 0);
        assert!(own.executable_path.is_some());
    }

    #[test]
    fn data_returns_for_processes_already_running() {
        let mut collector = WindowsCollector::new(DataNeeds::NONE);
        collector.collect(DataNeeds::NONE).unwrap();
        for _ in 0..2 {
            collector.collect(DataNeeds::ALL).unwrap();
            std::thread::sleep(Duration::from_millis(100));
        }
        let collection = collector.collect(DataNeeds::ALL).unwrap();
        assert_eq!(collection.collected, DataNeeds::ALL);
        assert!(!collection.system.services.is_empty());
        let own = own_process(&collection);
        assert!(own.details.command_line.is_some());
        assert!(own.details.architecture.is_some());
        assert!(own.details.thread_count > 0);
        assert!(own.private_working_set_bytes.is_some());
    }

    #[test]
    fn rates_are_not_reported_before_they_are_ready() {
        let mut collector = WindowsCollector::new(DataNeeds::NONE);
        collector.collect(DataNeeds::NONE).unwrap();
        let first = collector.collect(DataNeeds::ALL).unwrap();
        assert!(!first.collected.contains(DataNeeds::GPU));
        assert!(first.collected.contains(DataNeeds::DETAILS));
        // Turning something off again takes effect at once.
        let off = collector.collect(DataNeeds::DETAILS).unwrap();
        assert_eq!(off.collected, DataNeeds::DETAILS);
        assert_eq!(own_process(&off).private_working_set_bytes, None);
    }
}
