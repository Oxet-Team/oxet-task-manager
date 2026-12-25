//! Service lifecycle: count and answer while someone is connected, stop soon
//! after nobody is.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use tm_net::etw::EtwCounter;
use tm_net::pipe::Server;
use tm_net::setup::SERVICE_NAME;
use windows::Win32::Foundation::{ERROR_CALL_NOT_IMPLEMENTED, NO_ERROR};
use windows::Win32::System::Services::{
    RegisterServiceCtrlHandlerExW, SERVICE_ACCEPT_SHUTDOWN, SERVICE_ACCEPT_STOP,
    SERVICE_CONTROL_INTERROGATE, SERVICE_CONTROL_SHUTDOWN, SERVICE_CONTROL_STOP, SERVICE_RUNNING,
    SERVICE_START_PENDING, SERVICE_STATUS, SERVICE_STATUS_CURRENT_STATE, SERVICE_STATUS_HANDLE,
    SERVICE_STOP_PENDING, SERVICE_STOPPED, SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS,
    SetServiceStatus, StartServiceCtrlDispatcherW,
};
use windows::core::{PCWSTR, PWSTR};

const SESSION_NAME: &str = "OxetNetworkHelper";
/// Time without a connection before the service stops.
const LINGER: Duration = Duration::from_secs(10);
const TICK: Duration = Duration::from_millis(250);

static STOP: AtomicBool = AtomicBool::new(false);
static RESULT: OnceLock<u32> = OnceLock::new();

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Run as a service. Fails when Windows did not start this as one.
pub fn run() -> Result<(), u32> {
    let mut name = wide(SERVICE_NAME);
    let table = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: PWSTR(name.as_mut_ptr()),
            lpServiceProc: Some(service_main),
        },
        SERVICE_TABLE_ENTRYW::default(),
    ];
    // SAFETY: The table ends with an empty entry and outlives the call, which
    // returns once the service has stopped.
    unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) }
        .map_err(|error| error.code().0 as u32 & 0xFFFF)?;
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
    let name = wide(SERVICE_NAME);
    // SAFETY: The name is NUL-terminated and the handler is a plain function.
    let Ok(handle) =
        (unsafe { RegisterServiceCtrlHandlerExW(PCWSTR(name.as_ptr()), Some(handler), None) })
    else {
        return;
    };
    report(handle, SERVICE_START_PENDING, 0);
    let code = serve(handle).err().unwrap_or(0);
    let _ = RESULT.set(code);
    report(handle, SERVICE_STOPPED, code);
}

fn report(handle: SERVICE_STATUS_HANDLE, state: SERVICE_STATUS_CURRENT_STATE, code: u32) {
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
    let _ = unsafe { SetServiceStatus(handle, &status) };
}

fn serve(handle: SERVICE_STATUS_HANDLE) -> Result<(), u32> {
    let counter = Arc::new(EtwCounter::start(SESSION_NAME)?);
    wait_until_counting(&counter)?;
    let source = Arc::downgrade(&counter);
    // Pipe threads end with the process, so they must not keep the trace.
    let server = Server::start_service_pipe(move || match source.upgrade() {
        Some(counter) => counter.totals(),
        None => Err(1),
    })?;
    report(handle, SERVICE_RUNNING, 0);
    let mut last_seen = Instant::now();
    let mut result = Ok(());
    while !STOP.load(Ordering::Acquire) {
        if !counter.is_counting() {
            // Start over with a new trace the next time Oxet asks.
            result = counter.totals().map(|_| ());
            break;
        }
        if server.clients() > 0 {
            last_seen = Instant::now();
        } else if last_seen.elapsed() >= LINGER {
            break;
        }
        std::thread::sleep(TICK);
    }
    report(handle, SERVICE_STOP_PENDING, 0);
    // The trace outlives a process that does not stop it, so let an answer
    // that is being made right now finish first.
    while Arc::strong_count(&counter) > 1 {
        std::thread::sleep(Duration::from_millis(10));
    }
    drop(counter);
    result
}

/// Windows reports a trace that cannot be read only after it has started.
fn wait_until_counting(counter: &EtwCounter) -> Result<(), u32> {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match counter.totals() {
            Ok(_) => return Ok(()),
            Err(0) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(code) => return Err(code.max(1)),
        }
    }
}
