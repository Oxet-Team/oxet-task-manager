use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::mem::size_of;
use std::slice;

use tm_core::{CpuTimes, ProcessKey, ProcessReading, SystemReading};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::{
    GetPerformanceInfo, GetProcessMemoryInfo, PERFORMANCE_INFORMATION, PROCESS_MEMORY_COUNTERS,
    PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::SystemInformation::{
    GetSystemInfo, GlobalMemoryStatusEx, MEMORYSTATUSEX, SYSTEM_INFO,
};
use windows::Win32::System::Threading::{
    GetProcessInformation, GetProcessIoCounters, GetProcessTimes, GetSystemTimes, IO_COUNTERS,
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
    PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
    PROCESS_QUERY_LIMITED_INFORMATION, ProcessPowerThrottling, QueryFullProcessImageNameW,
};
use windows::core::{PCWSTR, PWSTR};

use crate::network::NetworkMonitor;
use crate::pdh::{PdhSample, PdhSampler};

/// One complete raw collection from Windows.
#[derive(Debug, Clone)]
pub struct Collection {
    pub system: SystemReading,
    pub processes: Vec<ProcessReading>,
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
    network: Option<NetworkMonitor>,
    network_totals: HashMap<ProcessKey, u64>,
    publisher_by_key: HashMap<ProcessKey, Option<String>>,
    publisher_by_path: HashMap<String, Option<String>>,
}

impl Default for WindowsCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl WindowsCollector {
    pub fn new() -> Self {
        let network = NetworkMonitor::start();
        if network.is_none() {
            log::info!(
                "per-process network accounting is unavailable; starting a real-time ETW session requires elevation"
            );
        }
        Self {
            pdh: PdhSampler::new(),
            network,
            network_totals: HashMap::new(),
            publisher_by_key: HashMap::new(),
            publisher_by_path: HashMap::new(),
        }
    }

    /// Collect system-wide and per-process counters.
    ///
    /// Processes that cannot be opened (protected or elevated processes) are
    /// still listed, with zero counters and no publisher.
    pub fn collect(&mut self) -> Result<Collection, CollectError> {
        let pdh_sample = self
            .pdh
            .as_mut()
            .map(PdhSampler::sample)
            .unwrap_or_default();
        let system = collect_system(&pdh_sample)?;
        let network_window = self
            .network
            .as_ref()
            .and_then(NetworkMonitor::take_window_bytes);
        let processes = self.collect_processes(&pdh_sample, network_window.as_ref())?;
        Ok(Collection { system, processes })
    }

    fn collect_processes(
        &mut self,
        pdh: &PdhSample,
        network_window: Option<&HashMap<u32, u64>>,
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

        let mut processes = Vec::with_capacity(256);
        let mut seen_keys = HashSet::with_capacity(256);

        loop {
            let pid = entry.th32ProcessID;
            let name = utf16_nul_terminated(&entry.szExeFile);
            let reading = self.read_process(pid, name, pdh);
            seen_keys.insert(reading.key);
            processes.push(reading);

            // SAFETY: The snapshot handle and entry buffer remain valid.
            if unsafe { Process32NextW(snapshot.0, &mut entry as *mut PROCESSENTRY32W) }.is_err() {
                break;
            }
        }

        self.publisher_by_key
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

    fn read_process(&mut self, pid: u32, name: String, pdh: &PdhSample) -> ProcessReading {
        let opened = open_process(pid);
        let counters = opened
            .as_ref()
            .map(|handle| query_process_counters(handle.0))
            .unwrap_or_default();

        let key = ProcessKey {
            pid,
            start_time_100ns: counters.creation_time_100ns,
        };

        let publisher = match self.publisher_by_key.get(&key) {
            Some(cached) => cached.clone(),
            None => {
                let publisher = opened.as_ref().and_then(|handle| {
                    let path = query_full_image_path(handle.0)?;
                    self.publisher_by_path
                        .entry(path.clone())
                        .or_insert_with(|| publisher_for_path(&path))
                        .clone()
                });
                self.publisher_by_key.insert(key, publisher.clone());
                publisher
            }
        };

        ProcessReading {
            key,
            name,
            publisher,
            efficiency_mode: counters.efficiency_mode,
            cpu_time_100ns: counters.cpu_time_100ns,
            working_set_bytes: counters.working_set_bytes,
            private_bytes: counters.private_bytes,
            disk_bytes_total: counters.disk_bytes_total,
            network_bytes_total: None,
            gpu_percent: pdh.gpu_percent_by_pid.get(&pid).copied(),
        }
    }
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
    working_set_bytes: u64,
    private_bytes: u64,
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
        working_set_bytes: if memory_ok {
            counters.WorkingSetSize as u64
        } else {
            0
        },
        private_bytes: if memory_ok {
            counters.PrivateUsage as u64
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

fn publisher_for_path(path: &str) -> Option<String> {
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
        for pair in pairs.as_chunks::<2>().0 {
            if let Some(publisher) = query_company_name(&block, pair[0], pair[1]) {
                return Some(publisher);
            }
        }
    }

    // Some resources omit the translation table; try common English entries.
    [(0x0409u16, 0x04b0u16), (0x0409, 0x04e4), (0x0409, 0x0000)]
        .into_iter()
        .find_map(|(language, code_page)| query_company_name(&block, language, code_page))
}

fn query_company_name(block: &[u8], language: u16, code_page: u16) -> Option<String> {
    let query = wide_string(&format!(
        "\\StringFileInfo\\{language:04x}{code_page:04x}\\CompanyName"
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
    let publisher = String::from_utf16_lossy(units)
        .trim_matches('\0')
        .trim()
        .to_string();
    (!publisher.is_empty()).then_some(publisher)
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
        let mut collector = WindowsCollector::new();
        let collection = collector.collect().expect("collection should succeed");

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
        assert!(current.working_set_bytes > 0);
    }

    #[test]
    fn publisher_lookup_reads_a_system_executable_when_present() {
        let system_root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let candidate = std::path::PathBuf::from(system_root)
            .join("System32")
            .join("kernel32.dll");
        if candidate.is_file() {
            let publisher = publisher_for_path(&candidate.to_string_lossy());
            if let Some(publisher) = publisher {
                assert!(!publisher.trim().is_empty());
            }
        }
    }
}
