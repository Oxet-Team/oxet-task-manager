use std::mem::size_of;

use tm_core::{CpuTimes, ProcessKey, ProcessReading, SystemReading};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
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
    GetProcessTimes, GetSystemTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};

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

/// Collect system-wide and per-process counters.
///
/// Processes that cannot be opened (protected or elevated processes) are still
/// listed, with their cumulative CPU counters reported as zero.
pub fn collect() -> Result<Collection, CollectError> {
    let system = collect_system()?;
    let processes = collect_processes()?;
    Ok(Collection { system, processes })
}

fn collect_system() -> Result<SystemReading, CollectError> {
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
    })
}

fn collect_processes() -> Result<Vec<ProcessReading>, CollectError> {
    // SAFETY: `TH32CS_SNAPPROCESS` with process ID 0 requests a snapshot of all
    // processes. The returned handle is owned by `OwnedHandle`.
    let snapshot = OwnedHandle::new(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)? });

    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };

    // SAFETY: The snapshot handle is valid and `entry.dwSize` is initialized.
    unsafe { Process32FirstW(snapshot.0, &mut entry as *mut PROCESSENTRY32W)? };

    let mut processes = Vec::with_capacity(256);
    loop {
        let pid = entry.th32ProcessID;
        let name = utf16_nul_terminated(&entry.szExeFile);

        let counters = query_process_counters(pid).unwrap_or_default();

        processes.push(ProcessReading {
            key: ProcessKey {
                pid,
                start_time_100ns: counters.creation_time_100ns,
            },
            name,
            cpu_time_100ns: counters.cpu_time_100ns,
            working_set_bytes: counters.working_set_bytes,
            private_bytes: counters.private_bytes,
        });

        // SAFETY: The snapshot handle and entry buffer remain valid.
        if unsafe { Process32NextW(snapshot.0, &mut entry as *mut PROCESSENTRY32W) }.is_err() {
            break;
        }
    }

    Ok(processes)
}

#[derive(Debug, Default)]
struct ProcessCounters {
    creation_time_100ns: u64,
    cpu_time_100ns: u64,
    working_set_bytes: u64,
    private_bytes: u64,
}

fn query_process_counters(pid: u32) -> Option<ProcessCounters> {
    // SAFETY: `OpenProcess` is called with a limited-information query right.
    // Failure (for example access denied) is handled by returning None.
    let handle = OwnedHandle::new(
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?,
    );

    let mut creation = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();

    // SAFETY: The process handle has query access and all FILETIME pointers
    // refer to valid, writable stack values.
    unsafe {
        GetProcessTimes(
            handle.0,
            &mut creation as *mut FILETIME,
            &mut exit as *mut FILETIME,
            &mut kernel as *mut FILETIME,
            &mut user as *mut FILETIME,
        )
    }
    .ok()?;

    let mut counters = PROCESS_MEMORY_COUNTERS_EX {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };

    // SAFETY: `PROCESS_MEMORY_COUNTERS_EX` begins with the
    // `PROCESS_MEMORY_COUNTERS` layout, `cb` is set to the extended size, and
    // the pointer is valid for the duration of the call.
    let memory_ok = unsafe {
        GetProcessMemoryInfo(
            handle.0,
            &mut counters as *mut PROCESS_MEMORY_COUNTERS_EX as *mut PROCESS_MEMORY_COUNTERS,
            size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        )
    }
    .is_ok();

    Some(ProcessCounters {
        creation_time_100ns: filetime_to_u64(creation),
        cpu_time_100ns: filetime_to_u64(kernel).saturating_add(filetime_to_u64(user)),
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
    })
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
        let collection = collect().expect("collection should succeed");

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
}
