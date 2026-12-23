//! Windows Service Control Manager enumeration for the Services view.

use std::collections::HashMap;
use std::mem::size_of;
use std::time::{Duration, Instant};

use tm_core::{ServiceSnapshot, ServiceState};
use windows::Win32::System::Services::{
    CloseServiceHandle, ENUM_SERVICE_STATUS_PROCESSW, EnumServicesStatusExW, OpenSCManagerW,
    OpenServiceW, QUERY_SERVICE_CONFIGW, QueryServiceConfig2W, QueryServiceConfigW,
    SC_ENUM_PROCESS_INFO, SC_MANAGER_CONNECT, SC_MANAGER_ENUMERATE_SERVICE,
    SERVICE_ACCEPT_PAUSE_CONTINUE, SERVICE_ACCEPT_STOP, SERVICE_CONFIG_DESCRIPTION,
    SERVICE_DESCRIPTIONW, SERVICE_STATE_ALL, SERVICE_WIN32,
};
use windows::core::{PCWSTR, PWSTR};

const ERROR_MORE_DATA: u32 = 234;
const ERROR_NO_MORE_ITEMS: u32 = 259;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;

#[derive(Debug, Clone, Default)]
struct ServiceMetadata {
    description: String,
    group: String,
}

/// Cached service metadata with a periodic state refresh.
pub struct ServiceCatalog {
    services: Vec<ServiceSnapshot>,
    metadata: HashMap<String, ServiceMetadata>,
    last_refresh: Option<Instant>,
}

impl Default for ServiceCatalog {
    fn default() -> Self {
        Self::new()
    }
}

impl ServiceCatalog {
    pub fn new() -> Self {
        Self {
            services: Vec::new(),
            metadata: HashMap::new(),
            last_refresh: None,
        }
    }

    /// Refresh status at most every two seconds. Metadata is loaded once per
    /// service name and then reused.
    pub fn snapshot(&mut self) -> Vec<ServiceSnapshot> {
        let due = self
            .last_refresh
            .map(|last| last.elapsed() >= Duration::from_secs(2))
            .unwrap_or(true);
        if due {
            self.refresh();
            self.last_refresh = Some(Instant::now());
        }
        self.services.clone()
    }

    fn refresh(&mut self) {
        let Ok(scm) = (unsafe {
            OpenSCManagerW(
                PCWSTR::null(),
                PCWSTR::null(),
                SC_MANAGER_CONNECT | SC_MANAGER_ENUMERATE_SERVICE,
            )
        }) else {
            return;
        };

        let entries = match enumerate_services(scm) {
            Some(entries) => entries,
            None => {
                unsafe {
                    let _ = CloseServiceHandle(scm);
                }
                return;
            }
        };

        let mut services = Vec::with_capacity(entries.len());
        for entry in entries {
            let name = entry.name;
            let display_name = entry.display_name;
            let status = entry.status;
            let metadata = if let Some(metadata) = self.metadata.get(&name) {
                metadata.clone()
            } else {
                let metadata = load_metadata(scm, &name);
                self.metadata.insert(name.clone(), metadata.clone());
                metadata
            };
            let pid = (status.dwProcessId != 0).then_some(status.dwProcessId);
            services.push(ServiceSnapshot {
                name,
                display_name: if display_name.is_empty() {
                    String::new()
                } else {
                    display_name
                },
                description: metadata.description,
                group: metadata.group,
                pid,
                state: service_state(status.dwCurrentState.0),
                accepts_stop: status.dwControlsAccepted & SERVICE_ACCEPT_STOP != 0,
                accepts_pause: status.dwControlsAccepted & SERVICE_ACCEPT_PAUSE_CONTINUE != 0,
            });
        }

        unsafe {
            let _ = CloseServiceHandle(scm);
        }
        self.metadata
            .retain(|name, _| services.iter().any(|s| &s.name == name));
        services.sort_by(|a, b| {
            a.display_name
                .to_ascii_lowercase()
                .cmp(&b.display_name.to_ascii_lowercase())
                .then_with(|| a.name.cmp(&b.name))
        });
        self.services = services;
    }
}

struct EnumeratedService {
    name: String,
    display_name: String,
    status: windows::Win32::System::Services::SERVICE_STATUS_PROCESS,
}

/// Enumerate process information for all Win32 services. Returns an empty
/// vector on access failure; the UI keeps the previous sample.
fn enumerate_services(
    scm: windows::Win32::System::Services::SC_HANDLE,
) -> Option<Vec<EnumeratedService>> {
    let mut needed = 0u32;
    let mut count = 0u32;
    let mut resume = 0u32;
    let first = unsafe {
        EnumServicesStatusExW(
            scm,
            SC_ENUM_PROCESS_INFO,
            SERVICE_WIN32,
            SERVICE_STATE_ALL,
            None,
            &mut needed,
            &mut count,
            Some(&mut resume),
            PCWSTR::null(),
        )
    };
    if let Err(error) = first {
        let code = error.code().0 as u32 & 0xFFFF;
        if code != ERROR_MORE_DATA && code != ERROR_INSUFFICIENT_BUFFER {
            if code == ERROR_NO_MORE_ITEMS {
                return Some(Vec::new());
            }
            return None;
        }
    }

    let mut buffer =
        vec![0u8; (needed as usize).max(size_of::<ENUM_SERVICE_STATUS_PROCESSW>()) + 4096];
    loop {
        let mut bytes_needed = 0u32;
        let mut returned = 0u32;
        let mut handle = 0u32;
        let result = unsafe {
            EnumServicesStatusExW(
                scm,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_STATE_ALL,
                Some(&mut buffer),
                &mut bytes_needed,
                &mut returned,
                Some(&mut handle),
                PCWSTR::null(),
            )
        };
        match result {
            Ok(()) => {
                let stride = size_of::<ENUM_SERVICE_STATUS_PROCESSW>();
                let mut entries = Vec::with_capacity(returned as usize);
                for index in 0..returned as usize {
                    let offset = index * stride;
                    if offset + stride > buffer.len() {
                        break;
                    }
                    // SAFETY: EnumServicesStatusExW filled the buffer with
                    // `returned` aligned ENUM_SERVICE_STATUS_PROCESSW records.
                    // Copy the strings while the buffer that owns them is alive.
                    let entry = unsafe {
                        std::ptr::read_unaligned(
                            buffer.as_ptr().add(offset) as *const ENUM_SERVICE_STATUS_PROCESSW
                        )
                    };
                    entries.push(EnumeratedService {
                        name: pwstr_to_string(entry.lpServiceName),
                        display_name: pwstr_to_string(entry.lpDisplayName),
                        status: entry.ServiceStatusProcess,
                    });
                }
                return Some(entries);
            }
            Err(error) => {
                let code = error.code().0 as u32 & 0xFFFF;
                if code == ERROR_MORE_DATA || code == ERROR_INSUFFICIENT_BUFFER {
                    let target = (bytes_needed as usize).max(buffer.len() * 2).max(4096);
                    if target <= buffer.len() {
                        return None;
                    }
                    buffer.resize(target, 0);
                    continue;
                }
                if code == ERROR_NO_MORE_ITEMS {
                    return Some(Vec::new());
                }
                return None;
            }
        }
    }
}

fn load_metadata(scm: windows::Win32::System::Services::SC_HANDLE, name: &str) -> ServiceMetadata {
    let Ok(wide_name) = wide_string(name) else {
        return ServiceMetadata::default();
    };
    let Ok(service) = (unsafe { OpenServiceW(scm, PCWSTR(wide_name.as_ptr()), 0x0001) }) else {
        return ServiceMetadata::default();
    };

    let description = query_description(service).unwrap_or_default();
    let group = query_group(service).unwrap_or_default();

    unsafe {
        let _ = CloseServiceHandle(service);
    }
    ServiceMetadata { description, group }
}

fn query_description(service: windows::Win32::System::Services::SC_HANDLE) -> Option<String> {
    let mut needed = 0u32;
    let first =
        unsafe { QueryServiceConfig2W(service, SERVICE_CONFIG_DESCRIPTION, None, &mut needed) };
    if first.is_ok() || needed == 0 {
        return None;
    }
    let code = first.err()?.code().0 as u32 & 0xFFFF;
    if code != ERROR_INSUFFICIENT_BUFFER {
        return None;
    }
    let mut buffer = vec![0u8; needed as usize];
    unsafe {
        QueryServiceConfig2W(
            service,
            SERVICE_CONFIG_DESCRIPTION,
            Some(&mut buffer),
            &mut needed,
        )
    }
    .ok()?;
    if buffer.len() < size_of::<SERVICE_DESCRIPTIONW>() {
        return None;
    }
    // SAFETY: QueryServiceConfig2W initializes a SERVICE_DESCRIPTIONW at the
    // start of the buffer, with lpDescription pointing inside the buffer.
    let description =
        unsafe { std::ptr::read_unaligned(buffer.as_ptr() as *const SERVICE_DESCRIPTIONW) };
    let text = pwstr_to_string(description.lpDescription);
    (!text.is_empty()).then_some(text)
}

fn query_group(service: windows::Win32::System::Services::SC_HANDLE) -> Option<String> {
    let mut needed = 0u32;
    let first = unsafe { QueryServiceConfigW(service, None, 0, &mut needed) };
    if first.is_ok() || needed == 0 {
        return None;
    }
    let code = first.err()?.code().0 as u32 & 0xFFFF;
    if code != ERROR_INSUFFICIENT_BUFFER {
        return None;
    }
    let mut buffer = vec![0u8; needed as usize];
    unsafe {
        QueryServiceConfigW(
            service,
            Some(buffer.as_mut_ptr() as *mut QUERY_SERVICE_CONFIGW),
            needed,
            &mut needed,
        )
    }
    .ok()?;
    if buffer.len() < size_of::<QUERY_SERVICE_CONFIGW>() {
        return None;
    }
    // SAFETY: QueryServiceConfigW initializes QUERY_SERVICE_CONFIGW at the
    // start of the buffer; lpLoadOrderGroup points inside the same buffer.
    let config =
        unsafe { std::ptr::read_unaligned(buffer.as_ptr() as *const QUERY_SERVICE_CONFIGW) };
    let group = pwstr_to_string(config.lpLoadOrderGroup);
    (!group.is_empty()).then_some(group)
}

fn service_state(raw: u32) -> ServiceState {
    match raw {
        1 => ServiceState::Stopped,
        2 => ServiceState::StartPending,
        3 => ServiceState::StopPending,
        4 => ServiceState::Running,
        5 => ServiceState::ContinuePending,
        6 => ServiceState::PausePending,
        7 => ServiceState::Paused,
        _ => ServiceState::Unknown,
    }
}

fn wide_string(value: &str) -> Result<Vec<u16>, ()> {
    if value.is_empty() {
        return Err(());
    }
    Ok(value.encode_utf16().chain(std::iter::once(0)).collect())
}

fn pwstr_to_string(value: PWSTR) -> String {
    if value.is_null() {
        return String::new();
    }
    // SAFETY: SCM-returned PWSTR values are NUL-terminated for the lifetime of
    // the enumeration buffer.
    unsafe { value.to_string().unwrap_or_default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enumerates_windows_services_with_states() {
        let mut catalog = ServiceCatalog::new();
        let services = catalog.snapshot();
        assert!(!services.is_empty(), "expected installed Win32 services");
        assert!(services.iter().any(|service| !service.name.is_empty()));
        assert!(
            services
                .iter()
                .any(|service| service.state == ServiceState::Running)
        );
        assert!(services.iter().any(
            |service| service.display_name != service.name || !service.display_name.is_empty()
        ));
    }
}
