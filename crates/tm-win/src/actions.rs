//! Native process actions requested by the UI.

use std::ffi::c_void;
use std::mem::size_of;
use std::os::windows::process::CommandExt;
use std::process::Command;

use tm_core::{ActionResult, AppCommand, ProcessTarget};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, GetProcessTimes, IsProcessCritical, OpenProcess,
    PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
    PROCESS_POWER_THROTTLING_STATE, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION,
    PROCESS_TERMINATE, ProcessPowerThrottling, SetProcessInformation, TerminateProcess,
};
use windows::core::BOOL;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const ERROR_ACCESS_DENIED_WIN32: u32 = 5;

/// Execute a UI command on the native action-worker thread.
pub fn execute(command: AppCommand) -> ActionResult {
    match command {
        AppCommand::EndTask { targets } => end_task(&targets),
        AppCommand::SetEfficiencyMode { targets, enabled } => {
            set_efficiency_mode(&targets, enabled)
        }
        AppCommand::OpenFileLocation { display_name, path } => {
            open_file_location(&display_name, &path)
        }
        AppCommand::RunNewTask { command } => run_new_task(&command),
        AppCommand::RunNewTaskElevated { command } => run_new_task_elevated(&command),
    }
}

fn end_task(targets: &[ProcessTarget]) -> ActionResult {
    if targets.is_empty() {
        return ActionResult::error("No process is selected.");
    }

    let total = targets.len();
    let mut succeeded = 0usize;
    let mut first_error: Option<String> = None;

    for target in targets {
        match terminate_target(target) {
            Ok(()) => succeeded += 1,
            Err(error) => {
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
    }

    if let Some(error) = first_error {
        if succeeded == 0 {
            ActionResult::error(error)
        } else {
            ActionResult::error(format!("Ended {succeeded} of {total} processes. {error}"))
        }
    } else if total == 1 {
        ActionResult::success(format!("Ended {}.", targets[0].name))
    } else {
        ActionResult::success(format!("Ended {total} processes."))
    }
}

fn terminate_target(target: &ProcessTarget) -> Result<(), String> {
    if target.key.pid <= 4 {
        return Err("Windows system processes cannot be ended.".to_string());
    }
    // SAFETY: `GetCurrentProcessId` has no preconditions.
    if target.key.pid == unsafe { GetCurrentProcessId() } {
        return Err("Oxet Task Manager cannot end itself.".to_string());
    }

    let handle = open_for_action(
        target,
        PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
        "end",
    )?;
    validate_identity(handle.0, target)?;

    let mut critical = BOOL(0);
    // SAFETY: `handle` has query access and `critical` is writable.
    let _ = unsafe { IsProcessCritical(handle.0, &mut critical as *mut BOOL) };
    if critical.as_bool() {
        return Err(format!(
            "{} is marked critical by Windows and cannot be ended.",
            target.name
        ));
    }

    // SAFETY: The handle has PROCESS_TERMINATE access and is still open.
    unsafe { TerminateProcess(handle.0, 1) }
        .map_err(|error| format!("Could not end {}: {}", target.name, action_error(&error)))
}

fn set_efficiency_mode(targets: &[ProcessTarget], enabled: bool) -> ActionResult {
    if targets.is_empty() {
        return ActionResult::error("No process is selected.");
    }

    let total = targets.len();
    let mut succeeded = 0usize;
    let mut first_error: Option<String> = None;

    for target in targets {
        match set_target_efficiency(target, enabled) {
            Ok(()) => succeeded += 1,
            Err(error) => {
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
    }

    let state = if enabled { "enabled" } else { "disabled" };
    if let Some(error) = first_error {
        if succeeded == 0 {
            ActionResult::error(error)
        } else {
            ActionResult::error(format!(
                "Efficiency mode {state} for {succeeded} of {total} processes. {error}"
            ))
        }
    } else if total == 1 {
        ActionResult::success(format!("Efficiency mode {state} for {}.", targets[0].name))
    } else {
        ActionResult::success(format!("Efficiency mode {state} for {total} processes."))
    }
}

fn set_target_efficiency(target: &ProcessTarget, enabled: bool) -> Result<(), String> {
    if target.key.pid <= 4 {
        return Err(format!(
            "Efficiency mode cannot be changed for {}.",
            target.name
        ));
    }
    // SAFETY: `GetCurrentProcessId` has no preconditions.
    if target.key.pid == unsafe { GetCurrentProcessId() } {
        return Err("Oxet Task Manager will not throttle itself.".to_string());
    }

    let handle = open_for_action(
        target,
        PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION,
        "change Efficiency mode for",
    )?;
    validate_identity(handle.0, target)?;

    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: if enabled {
            PROCESS_POWER_THROTTLING_EXECUTION_SPEED
        } else {
            0
        },
    };

    // SAFETY: `state` is a valid PROCESS_POWER_THROTTLING_STATE and the handle
    // has PROCESS_SET_INFORMATION access.
    unsafe {
        SetProcessInformation(
            handle.0,
            ProcessPowerThrottling,
            &state as *const PROCESS_POWER_THROTTLING_STATE as *const c_void,
            size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        )
    }
    .map_err(|error| {
        format!(
            "Could not change Efficiency mode for {}: {}",
            target.name,
            action_error(&error)
        )
    })
}

fn open_file_location(display_name: &str, path: &str) -> ActionResult {
    if path.trim().is_empty() {
        return ActionResult::error(format!("No file location is available for {display_name}."));
    }

    match Command::new("explorer.exe")
        .arg(format!("/select,{path}"))
        .spawn()
    {
        Ok(_) => ActionResult::success(format!("Opened the file location for {display_name}.")),
        Err(error) => ActionResult::error(format!("Could not open File Explorer: {error}")),
    }
}

fn run_new_task(command: &str) -> ActionResult {
    let command = command.trim();
    if command.is_empty() {
        return ActionResult::error(
            "Type a program, folder, document, or Internet resource to run.",
        );
    }

    // `start` is a cmd.exe builtin that resolves executables through App Paths
    // and can open documents/folders/URLs. CREATE_NO_WINDOW avoids a console
    // flash; the launched program determines its own window.
    match Command::new("cmd.exe")
        .args(["/C", "start", "", command])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
    {
        Ok(_) => ActionResult::success(format!("Started: {command}")),
        Err(error) => ActionResult::error(format!("Could not start \"{command}\": {error}")),
    }
}

fn run_new_task_elevated(command: &str) -> ActionResult {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    use windows::core::PCWSTR;

    let command = command.trim();
    if command.is_empty() {
        return ActionResult::error(
            "Type a program, folder, document, or Internet resource to run.",
        );
    }

    let operation = wide_string("runas");
    let file = wide_string("cmd.exe");
    let parameters = wide_string(&format!("/C start \"\" {command}"));
    // SAFETY: All pointers are NUL-terminated wide strings that live until the
    // call returns. SW_HIDE hides the elevated cmd.exe console window; the
    // launched program owns its own window.
    let result = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(operation.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR(parameters.as_ptr()),
            PCWSTR::null(),
            SW_HIDE,
        )
    };
    let code = result.0 as isize;
    if code > 32 {
        ActionResult::success(format!("Started (elevated): {command}"))
    } else if code == 5 {
        ActionResult::error("Elevation was cancelled or denied.")
    } else {
        ActionResult::error(format!(
            "Could not start \"{command}\" elevated (error {code})."
        ))
    }
}

fn wide_string(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn open_for_action(
    target: &ProcessTarget,
    access: windows::Win32::System::Threading::PROCESS_ACCESS_RIGHTS,
    verb: &str,
) -> Result<OwnedHandle, String> {
    // SAFETY: `OpenProcess` is called with explicit access rights; failure is
    // mapped to a user-facing error below.
    unsafe { OpenProcess(access, false, target.key.pid) }
        .map(OwnedHandle::new)
        .map_err(|error| {
            if is_access_denied(&error) {
                format!(
                    "Access denied to {verb} {} (PID {}). Elevated or protected processes require administrator rights.",
                    target.name, target.key.pid
                )
            } else {
                format!(
                    "{} (PID {}) is no longer available: {}",
                    target.name,
                    target.key.pid,
                    action_error(&error)
                )
            }
        })
}

fn validate_identity(handle: HANDLE, target: &ProcessTarget) -> Result<(), String> {
    let mut creation = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();

    // SAFETY: The handle has query access and all FILETIME pointers are valid
    // writable stack values.
    unsafe {
        GetProcessTimes(
            handle,
            &mut creation as *mut FILETIME,
            &mut exit as *mut FILETIME,
            &mut kernel as *mut FILETIME,
            &mut user as *mut FILETIME,
        )
    }
    .map_err(|error| {
        format!(
            "Could not verify {} (PID {}): {}",
            target.name,
            target.key.pid,
            action_error(&error)
        )
    })?;

    let actual_creation = ((creation.dwHighDateTime as u64) << 32) | creation.dwLowDateTime as u64;
    if target.key.start_time_100ns != 0 && actual_creation != target.key.start_time_100ns {
        return Err(format!(
            "{} (PID {}) has exited or changed; refresh and try again.",
            target.name, target.key.pid
        ));
    }
    Ok(())
}

fn action_error(error: &windows::core::Error) -> String {
    if is_access_denied(error) {
        "Access denied. Try running Oxet Task Manager as administrator.".to_string()
    } else {
        error.message()
    }
}

fn is_access_denied(error: &windows::core::Error) -> bool {
    (error.code().0 as u32 & 0xFFFF) == ERROR_ACCESS_DENIED_WIN32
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
