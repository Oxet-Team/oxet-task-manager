//! The life of a service, from the start by Windows to its end.

use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::{ERROR_CALL_NOT_IMPLEMENTED, NO_ERROR};
use windows::Win32::System::Services::{
    RegisterServiceCtrlHandlerExW, SERVICE_ACCEPT_SHUTDOWN, SERVICE_ACCEPT_STOP,
    SERVICE_CONTROL_INTERROGATE, SERVICE_CONTROL_SHUTDOWN, SERVICE_CONTROL_STOP, SERVICE_RUNNING,
    SERVICE_START_PENDING, SERVICE_STATUS, SERVICE_STATUS_CURRENT_STATE, SERVICE_STATUS_HANDLE,
    SERVICE_STOP_PENDING, SERVICE_STOPPED, SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS,
    SetServiceStatus, StartServiceCtrlDispatcherW,
};
use windows::core::{PCWSTR, PWSTR};

use crate::{code, wide};

type Body = fn(&Status) -> Result<(), u32>;

static STOP: AtomicBool = AtomicBool::new(false);
static SERVICE: OnceLock<(&'static str, Body)> = OnceLock::new();
static RESULT: OnceLock<u32> = OnceLock::new();

/// Tells Windows how far the service is.
pub struct Status(SERVICE_STATUS_HANDLE);

impl Status {
    pub fn running(&self) {
        self.report(SERVICE_RUNNING, 0);
    }

    pub fn stopping(&self) {
        self.report(SERVICE_STOP_PENDING, 0);
    }

    /// Whether Windows or an administrator wants the service to end.
    pub fn should_stop(&self) -> bool {
        STOP.load(Ordering::Acquire)
    }

    fn report(&self, state: SERVICE_STATUS_CURRENT_STATE, code: u32) {
        let pending = state == SERVICE_START_PENDING || state == SERVICE_STOP_PENDING;
        let status = SERVICE_STATUS {
            dwServiceType: SERVICE_WIN32_OWN_PROCESS,
            dwCurrentState: state,
            dwControlsAccepted: if state == SERVICE_RUNNING {
                SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN
            } else {
                0
            },
            dwWin32ExitCode: code,
            dwServiceSpecificExitCode: 0,
            dwCheckPoint: 0,
            dwWaitHint: if pending { 5_000 } else { 0 },
        };
        // SAFETY: The handle belongs to this service and the status is complete.
        let _ = unsafe { SetServiceStatus(self.0, &status) };
    }
}

/// Run `body` as the service `name`. Fails when Windows did not start this
/// program as a service.
pub fn run(name: &'static str, body: Body) -> Result<(), u32> {
    let _ = SERVICE.set((name, body));
    let mut name = wide(name);
    let table = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: PWSTR(name.as_mut_ptr()),
            lpServiceProc: Some(service_main),
        },
        SERVICE_TABLE_ENTRYW::default(),
    ];
    // SAFETY: The table ends with an empty entry and outlives the call, which
    // returns once the service has stopped.
    unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) }.map_err(code)?;
    match RESULT.get().copied().unwrap_or(0) {
        0 => Ok(()),
        code => Err(code),
    }
}

unsafe extern "system" fn handler(
    control: u32,
    _event: u32,
    _data: *mut c_void,
    _context: *mut c_void,
) -> u32 {
    match control {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            STOP.store(true, Ordering::Release);
            NO_ERROR.0
        }
        SERVICE_CONTROL_INTERROGATE => NO_ERROR.0,
        _ => ERROR_CALL_NOT_IMPLEMENTED.0,
    }
}

unsafe extern "system" fn service_main(_count: u32, _arguments: *mut PWSTR) {
    let Some((name, body)) = SERVICE.get() else {
        return;
    };
    let name = wide(name);
    // SAFETY: The name is NUL-terminated and the handler is a plain function.
    let Ok(handle) =
        (unsafe { RegisterServiceCtrlHandlerExW(PCWSTR(name.as_ptr()), Some(handler), None) })
    else {
        return;
    };
    let status = Status(handle);
    status.report(SERVICE_START_PENDING, 0);
    let code = body(&status).err().unwrap_or(0);
    let _ = RESULT.set(code);
    status.report(SERVICE_STOPPED, code);
}
