//! Native process actions requested by the UI.

use std::ffi::c_void;
use std::mem::size_of;
use std::os::windows::process::CommandExt;
use std::process::Command;

use tm_core::{ActionResult, AppCommand, Priority, ProcessTarget, ServiceAction};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, GetProcessTimes, IsProcessCritical, OpenProcess, PROCESS_CREATION_FLAGS,
    PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
    PROCESS_POWER_THROTTLING_STATE, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION,
    PROCESS_TERMINATE, ProcessPowerThrottling, SetPriorityClass, SetProcessInformation,
    TerminateProcess,
};
use windows::core::BOOL;

use crate::collector::query_priority;
use crate::integration::process_is_elevated;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const ERROR_ACCESS_DENIED_WIN32: u32 = 5;

/// Execute a UI command on the native action-worker thread.
pub fn execute(command: AppCommand) -> ActionResult {
    match command {
        AppCommand::EndTask { targets } => end_task(&targets),
        AppCommand::SetEfficiencyMode { targets, enabled } => {
            set_efficiency_mode(&targets, enabled)
        }
        AppCommand::SetPriority { targets, priority } => set_priority(&targets, priority),
        AppCommand::KeepPriority { targets, priority } => {
            crate::priority_helper::keep(&targets, priority)
        }
        AppCommand::ForgetPriorities { names } => crate::priority_helper::forget(&names),
        AppCommand::ResumeRealtime => crate::priority_helper::resume(),
        AppCommand::SetUpPriorityHelper { then } => {
            let done = set_up_priority_helper();
            match then {
                Some(next) if done.ok => execute(*next),
                _ => done,
            }
        }
        AppCommand::RemovePriorityHelper => run_setup(
            tm_priority::setup::HELPER_EXE,
            "--uninstall",
            "The priority helper and its permanent priorities were removed.",
            "Could not remove the priority helper",
        ),
        AppCommand::OpenFileLocation { display_name, path } => {
            open_file_location(&display_name, &path)
        }
        AppCommand::RunNewTask { command } => run_new_task(&command),
        AppCommand::RunNewTaskElevated { command } => run_new_task_elevated(&command),
        AppCommand::ControlService {
            name,
            display_name,
            action,
        } => control_service(&name, &display_name, action),
        AppCommand::OpenServices => open_services(),
        AppCommand::SetStartupAppEnabled {
            target,
            display_name,
            enabled,
        } => crate::startup::set_startup_app_enabled(&target, &display_name, enabled),
        AppCommand::ControlUserSession {
            session_id,
            user_name,
            action,
        } => crate::users::control_user_session(session_id, &user_name, action),
        AppCommand::SetTaskManagerReplacement { enabled } => run_elevated_helper(
            if enabled {
                "--set-task-manager-replacement on"
            } else {
                "--set-task-manager-replacement off"
            },
            "Task Manager integration updated.",
        ),
        AppCommand::SetUpNetworkHelper => network_helper(true),
        AppCommand::RemoveNetworkHelper => network_helper(false),
        AppCommand::RelaunchElevated => relaunch_elevated(),
        AppCommand::RunOwn {
            name,
            prepared,
            target,
            admin,
            confirmed,
        } => crate::own_command::run(&name, &prepared, target.as_ref(), admin, confirmed),
    }
}

fn control_service(name: &str, display_name: &str, action: ServiceAction) -> ActionResult {
    use std::time::{Duration, Instant};
    use windows::Win32::System::Services::{
        CloseServiceHandle, OpenSCManagerW, OpenServiceW, SC_MANAGER_CONNECT, SERVICE_QUERY_STATUS,
        SERVICE_START, SERVICE_STOP, SERVICE_STOPPED,
    };
    use windows::core::PCWSTR;

    let label = if display_name.is_empty() {
        name
    } else {
        display_name
    };
    let wide_name = wide_string(name);
    let Ok(scm) = (unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) })
    else {
        return ActionResult::error(
            "Administrator access is required to control services. Run Oxet Task Manager as administrator.",
        );
    };
    let access = match action {
        ServiceAction::Start => SERVICE_START | SERVICE_QUERY_STATUS,
        ServiceAction::Stop => SERVICE_STOP | SERVICE_QUERY_STATUS,
        ServiceAction::Restart => SERVICE_START | SERVICE_STOP | SERVICE_QUERY_STATUS,
    };
    let service = unsafe { OpenServiceW(scm, PCWSTR(wide_name.as_ptr()), access) };
    let service = match service {
        Ok(service) => service,
        Err(error) => {
            unsafe {
                let _ = CloseServiceHandle(scm);
            }
            return if is_access_denied(&error) {
                ActionResult::error(format!(
                    "Access denied for {label}. Run Oxet Task Manager as administrator to control services."
                ))
            } else {
                ActionResult::error(format!("Could not open {label}: {}", action_error(&error)))
            };
        }
    };

    let result = match action {
        ServiceAction::Start => start_service(service, label),
        ServiceAction::Stop => stop_service(service, label),
        ServiceAction::Restart => {
            if service_status(service) == SERVICE_STOPPED.0 {
                start_service(service, label)
            } else {
                match stop_service(service, label) {
                    Ok(()) => {
                        let deadline = Instant::now() + Duration::from_secs(15);
                        loop {
                            let state = service_status(service);
                            if state == SERVICE_STOPPED.0 {
                                break;
                            }
                            if Instant::now() >= deadline {
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(150));
                        }
                        if service_status(service) == SERVICE_STOPPED.0 {
                            start_service(service, label)
                        } else {
                            Err(format!("{label} did not stop within 15 seconds."))
                        }
                    }
                    Err(error) => Err(error),
                }
            }
        }
    };

    unsafe {
        let _ = CloseServiceHandle(service);
        let _ = CloseServiceHandle(scm);
    }
    match result {
        Ok(()) => ActionResult::success(match action {
            ServiceAction::Start => format!("Starting {label}."),
            ServiceAction::Stop => format!("Stopping {label}."),
            ServiceAction::Restart => format!("Restarting {label}."),
        }),
        Err(message) => ActionResult::error(message),
    }
}

fn service_status(service: windows::Win32::System::Services::SC_HANDLE) -> u32 {
    use windows::Win32::System::Services::{
        QueryServiceStatusEx, SC_STATUS_PROCESS_INFO, SERVICE_STATUS_PROCESS,
    };
    let mut status = SERVICE_STATUS_PROCESS::default();
    let mut needed = 0u32;
    // SAFETY: `status` is writable and sized for SERVICE_STATUS_PROCESS.
    let ok = unsafe {
        QueryServiceStatusEx(
            service,
            SC_STATUS_PROCESS_INFO,
            Some(std::slice::from_raw_parts_mut(
                &mut status as *mut SERVICE_STATUS_PROCESS as *mut u8,
                size_of::<SERVICE_STATUS_PROCESS>(),
            )),
            &mut needed,
        )
    };
    if ok.is_ok() {
        status.dwCurrentState.0
    } else {
        0
    }
}

fn start_service(
    service: windows::Win32::System::Services::SC_HANDLE,
    label: &str,
) -> Result<(), String> {
    use windows::Win32::System::Services::StartServiceW;
    // SAFETY: The service handle has SERVICE_START access.
    unsafe { StartServiceW(service, None) }.map_err(|error| {
        if is_access_denied(&error) {
            format!("Access denied starting {label}. Administrator access is required.")
        } else {
            format!("Could not start {label}: {}", action_error(&error))
        }
    })
}

fn stop_service(
    service: windows::Win32::System::Services::SC_HANDLE,
    label: &str,
) -> Result<(), String> {
    use windows::Win32::System::Services::{ControlService, SERVICE_CONTROL_STOP, SERVICE_STATUS};
    let mut status = SERVICE_STATUS::default();
    // SAFETY: The service handle has SERVICE_STOP access and `status` is valid.
    unsafe { ControlService(service, SERVICE_CONTROL_STOP, &mut status) }.map_err(|error| {
        if is_access_denied(&error) {
            format!("Access denied stopping {label}. Administrator access is required.")
        } else {
            format!("Could not stop {label}: {}", action_error(&error))
        }
    })
}

fn relaunch_elevated() -> ActionResult {
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::WAIT_TIMEOUT;
    use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
    use windows::Win32::UI::Shell::{
        SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    use windows::core::PCWSTR;

    let Ok(exe) = std::env::current_exe() else {
        return ActionResult::error("Could not locate the Oxet executable.");
    };
    crate::clear_integration_result();
    let exe_wide = wide_string(&exe.to_string_lossy());
    let params_wide = wide_string(&format!("--relaunch-elevated {}", std::process::id()));
    let verb_wide = wide_string("runas");
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: PCWSTR(verb_wide.as_ptr()),
        lpFile: PCWSTR(exe_wide.as_ptr()),
        lpParameters: PCWSTR(params_wide.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: SHELLEXECUTEINFOW is initialized with valid NUL-terminated
    // strings for the duration of the call.
    if let Err(error) = unsafe { ShellExecuteExW(&mut info as *mut SHELLEXECUTEINFOW) } {
        let code = error.code().0 as u32 & 0xFFFF;
        return if code == 1223 || is_access_denied(&error) {
            ActionResult::error("Elevation was cancelled or denied.")
        } else {
            ActionResult::error(format!("Could not start elevated Oxet (error {code})."))
        };
    }
    if info.hProcess.0.is_null() {
        return ActionResult::error("Elevated Oxet did not return a process handle.");
    }
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        if let Some(result) = crate::read_integration_result() {
            if !result.ok && result.message.is_empty() {
                std::thread::sleep(Duration::from_millis(25));
                continue;
            }
            crate::clear_integration_result();
            let _ = unsafe { CloseHandle(info.hProcess) };
            return if result.ok {
                ActionResult::relaunching("Restarting Oxet as administrator...")
            } else {
                result
            };
        }
        let wait = unsafe { WaitForSingleObject(info.hProcess, 0) };
        if wait != WAIT_TIMEOUT {
            let mut exit_code = 1u32;
            let _ = unsafe { GetExitCodeProcess(info.hProcess, &mut exit_code) };
            let result = crate::read_integration_result();
            let _ = unsafe { CloseHandle(info.hProcess) };
            crate::clear_integration_result();
            return match result {
                Some(result) => result,
                None if exit_code == 0 => {
                    ActionResult::error("Elevated Oxet exited before relaunching.")
                }
                None => ActionResult::error(format!(
                    "Elevated Oxet failed to start (exit code {exit_code})."
                )),
            };
        }
        if Instant::now() >= deadline {
            let _ = unsafe { CloseHandle(info.hProcess) };
            return ActionResult::error(
                "Elevated Oxet did not respond. Close Oxet and start it as administrator.",
            );
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// Wait for the original UI process to exit before the elevated helper takes
/// over the single-instance lock and opens the window.
pub fn wait_for_process_exit(pid: u32, timeout_ms: u32) -> bool {
    use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };

    let Ok(handle) = (unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }) else {
        return true;
    };
    let wait = unsafe { WaitForSingleObject(handle, timeout_ms) };
    let _ = unsafe { CloseHandle(handle) };
    wait == WAIT_OBJECT_0
}

fn open_services() -> ActionResult {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::PCWSTR;
    let file = wide_string("services.msc");
    let operation = wide_string("open");
    // SAFETY: Wide strings are NUL-terminated for the duration of the call.
    let result = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(operation.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if result.0 as isize > 32 {
        ActionResult::success("Opened Services.")
    } else {
        ActionResult::error("Could not open Services.")
    }
}

/// Set up or remove the network service, with one administrator prompt.
fn network_helper(install: bool) -> ActionResult {
    let (argument, done, failed) = if install {
        (
            "--install",
            "Network use per app is on. You won't be asked again.",
            "Could not set up the network helper",
        )
    } else {
        (
            "--uninstall",
            "The network helper was removed.",
            "Could not remove the network helper",
        )
    };
    run_setup(tm_net::setup::HELPER_EXE, argument, done, failed)
}

/// Set up the service that keeps priorities, for this account.
fn set_up_priority_helper() -> ActionResult {
    match tm_service::account::own() {
        Ok(account) => run_setup(
            tm_priority::setup::HELPER_EXE,
            &format!("--install {account}"),
            "The priority helper is on. You won't be asked again.",
            "Could not set up the priority helper",
        ),
        Err(error) => ActionResult::error(format!(
            "Could not tell which account this is (Windows error {error})."
        )),
    }
}

/// Run a helper beside Oxet as administrator and say how it went.
fn run_setup(helper: &str, argument: &str, done: &str, failed: &str) -> ActionResult {
    let path = std::env::current_exe()
        .ok()
        .map(|exe| exe.with_file_name(helper))
        .filter(|path| path.is_file());
    let Some(path) = path else {
        return ActionResult::error(format!(
            "{helper} is missing from Oxet's folder. Install Oxet again to get it back."
        ));
    };
    match run_as_administrator(&path, argument) {
        Ok(0) => ActionResult::success(done),
        Ok(code) => ActionResult::error(format!("{failed} (Windows error {code}).")),
        Err(result) => result,
    }
}

fn run_elevated_helper(arguments: &str, success_message: &str) -> ActionResult {
    let Ok(exe) = std::env::current_exe() else {
        return ActionResult::error("Could not locate the Oxet executable.");
    };
    crate::clear_integration_result();
    let exit_code = match run_as_administrator(&exe, arguments) {
        Ok(exit_code) => exit_code,
        Err(result) => return result,
    };
    let result = crate::read_integration_result();
    crate::clear_integration_result();
    match result {
        Some(result) => result,
        None if exit_code == 0 => ActionResult::success(success_message),
        None => ActionResult::error(format!("Elevated helper failed (exit code {exit_code}).")),
    }
}

/// Run a program as administrator, wait for it, and return its exit code.
fn run_as_administrator(exe: &std::path::Path, arguments: &str) -> Result<u32, ActionResult> {
    use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
    use windows::Win32::UI::Shell::{
        SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    use windows::core::PCWSTR;

    let exe_wide = wide_string(&exe.to_string_lossy());
    let params_wide = wide_string(arguments);
    let verb_wide = wide_string("runas");
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: PCWSTR(verb_wide.as_ptr()),
        lpFile: PCWSTR(exe_wide.as_ptr()),
        lpParameters: PCWSTR(params_wide.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: SHELLEXECUTEINFOW is initialized with valid NUL-terminated
    // strings for the duration of the call.
    if let Err(error) = unsafe { ShellExecuteExW(&mut info as *mut SHELLEXECUTEINFOW) } {
        let code = error.code().0 as u32 & 0xFFFF;
        return Err(if code == 1223 || is_access_denied(&error) {
            ActionResult::error("Elevation was cancelled or denied.")
        } else {
            ActionResult::error(format!("Could not start elevated helper (error {code})."))
        });
    }
    if info.hProcess.0.is_null() {
        return Err(ActionResult::error(
            "Elevated helper did not return a process handle.",
        ));
    }
    // SAFETY: hProcess is owned until closed below.
    let wait = unsafe { WaitForSingleObject(info.hProcess, INFINITE) };
    let mut exit_code = 1u32;
    let _ = unsafe { GetExitCodeProcess(info.hProcess, &mut exit_code) };
    let _ = unsafe { CloseHandle(info.hProcess) };
    if wait.0 != 0 {
        return Err(ActionResult::error(
            "Timed out waiting for the elevated helper.",
        ));
    }
    Ok(exit_code)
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
    } else {
        ActionResult::success(ended_message(targets))
    }
}

/// The first target is the main process.
fn ended_message(targets: &[ProcessTarget]) -> String {
    let main = tm_core::one_line(&targets[0].name);
    match targets.len() - 1 {
        0 => format!("Ended {main}."),
        1 => format!("Ended {main} and 1 more process."),
        others => format!("Ended {main} and {others} more processes."),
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

pub(crate) fn set_priority(targets: &[ProcessTarget], priority: Priority) -> ActionResult {
    let Some(first) = targets.first() else {
        return ActionResult::error("No process is selected.");
    };
    let failed: Vec<String> = targets
        .iter()
        .filter_map(|target| set_target_priority(target, priority).err())
        .collect();
    let (total, label) = (targets.len(), priority.label());
    let changed = total - failed.len();
    match failed.into_iter().next() {
        Some(error) if changed == 0 => ActionResult::error(error),
        Some(error) => ActionResult::error(format!(
            "Priority set to {label} for {changed} of {total} processes. {error}"
        )),
        None if total == 1 => ActionResult::success(format!(
            "Priority of {} set to {label}.",
            tm_core::one_line(&first.name)
        )),
        None => ActionResult::success(format!("Priority set to {label} for {total} processes.")),
    }
}

fn set_target_priority(target: &ProcessTarget, priority: Priority) -> Result<(), String> {
    let name = tm_core::one_line(&target.name);
    if target.key.pid <= 4 {
        return Err(format!("The priority of {name} cannot be changed."));
    }
    let handle = open_for_action(
        target,
        PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION,
        "change the priority of",
    )?;
    validate_identity(handle.0, target)?;
    // The helper may use Realtime, a normal app may not.
    if priority == Priority::Realtime
        && !process_is_elevated()
        && tm_priority::setup::is_installed()
    {
        return crate::priority_helper::realtime(target);
    }

    let before = query_priority(handle.0);
    let set = |priority: Priority| {
        // SAFETY: The handle is open and has PROCESS_SET_INFORMATION access.
        unsafe { SetPriorityClass(handle.0, PROCESS_CREATION_FLAGS(priority.class())) }
    };
    set(priority).map_err(|error| {
        format!(
            "Could not change the priority of {name}: {}",
            action_error(&error)
        )
    })?;
    // Without the right for Realtime, Windows sets High and reports success.
    if priority == Priority::Realtime && query_priority(handle.0) != Some(priority) {
        if let Some(before) = before {
            let _ = set(before);
        }
        return Err(format!(
            "Windows allows Realtime only for administrators, so {name} keeps its priority."
        ));
    }
    Ok(())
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

/// Windows reuses process IDs, so the start time must match as well.
fn validate_identity(handle: HANDLE, target: &ProcessTarget) -> Result<(), String> {
    if target.key.start_time_100ns == 0 {
        let hint = if process_is_elevated() {
            ""
        } else {
            " Try running Oxet Task Manager as administrator."
        };
        return Err(format!(
            "Windows did not say when {} (PID {}) started, so Oxet cannot be sure it is still the same process.{hint}",
            target.name, target.key.pid
        ));
    }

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
    if actual_creation != target.key.start_time_100ns {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Stdio;
    use tm_core::ProcessKey;

    fn target(pid: u32, start_time_100ns: u64, name: &str) -> ProcessTarget {
        ProcessTarget {
            key: ProcessKey {
                pid,
                start_time_100ns,
            },
            name: name.to_string(),
            efficiency_mode: false,
        }
    }

    #[test]
    fn ended_messages_use_the_process_name() {
        let browser = target(10, 1, "browser.exe");
        let other = target(11, 1, "helper.exe");
        assert_eq!(
            ended_message(&[target(5, 1, "explorer.exe")]),
            "Ended explorer.exe."
        );
        assert_eq!(
            ended_message(&[browser.clone(), other.clone()]),
            "Ended browser.exe and 1 more process."
        );
        assert_eq!(
            ended_message(&[browser, other.clone(), other]),
            "Ended browser.exe and 2 more processes."
        );
    }

    #[test]
    fn a_process_without_a_known_start_time_is_not_ended() {
        // `pause` waits for input that never arrives on the open pipe.
        let mut child = Command::new("cmd.exe")
            .args(["/c", "pause"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .expect("cmd.exe should start");
        let result = execute(AppCommand::EndTask {
            targets: vec![target(child.id(), 0, "cmd.exe")],
        });
        // An ended process needs a moment before it reports as exited.
        std::thread::sleep(std::time::Duration::from_millis(200));
        let still_running = child.try_wait().unwrap().is_none();
        let _ = child.kill();
        child.wait().unwrap();

        assert!(!result.ok, "{}", result.message);
        assert!(result.message.contains("start"), "{}", result.message);
        assert!(still_running);
    }

    /// A process that waits until it is ended, and when it started.
    fn waiting_process() -> (std::process::Child, OwnedHandle, u64) {
        // `pause` waits for input that never arrives on the open pipe.
        let child = Command::new("cmd.exe")
            .args(["/c", "pause"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .expect("cmd.exe should start");
        // SAFETY: Query access to our own child; the handle is closed on drop.
        let handle = OwnedHandle::new(
            unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, child.id()) }.unwrap(),
        );
        let (mut creation, mut exit, mut kernel, mut user) = Default::default();
        // SAFETY: All pointers refer to live stack values.
        unsafe { GetProcessTimes(handle.0, &mut creation, &mut exit, &mut kernel, &mut user) }
            .unwrap();
        let started =
            (u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime);
        (child, handle, started)
    }

    #[test]
    fn the_priority_of_the_right_process_changes() {
        let (mut child, handle, started) = waiting_process();
        let set = |started, priority| {
            let result = execute(AppCommand::SetPriority {
                targets: vec![target(child.id(), started, "cmd.exe")],
                priority,
            });
            (result, query_priority(handle.0))
        };
        let below = set(started, Priority::BelowNormal);
        // A process that had this ID before is not this one.
        let reused = set(started - 1, Priority::High);
        let realtime = set(started, Priority::Realtime);
        child.kill().unwrap();
        child.wait().unwrap();

        assert!(below.0.ok, "{}", below.0.message);
        assert_eq!(below.0.message, "Priority of cmd.exe set to Below normal.");
        assert_eq!(below.1, Some(Priority::BelowNormal));
        assert!(!reused.0.ok);
        assert_eq!(reused.1, Some(Priority::BelowNormal));
        // Only administrators may use Realtime. Nobody gets High instead.
        let kept = if realtime.0.ok {
            Priority::Realtime
        } else {
            Priority::BelowNormal
        };
        assert_eq!(realtime.1, Some(kept), "{}", realtime.0.message);
    }

    #[test]
    fn the_kernel_keeps_its_priority() {
        let result = execute(AppCommand::SetPriority {
            targets: vec![target(4, 1, "System")],
            priority: Priority::Low,
        });
        assert!(!result.ok);
        assert_eq!(result.message, "The priority of System cannot be changed.");
    }

    #[test]
    fn a_reused_pid_is_not_ended() {
        let (mut child, _handle, started) = waiting_process();

        let result = execute(AppCommand::EndTask {
            targets: vec![target(child.id(), started - 1, "cmd.exe")],
        });
        let still_running = child.try_wait().unwrap().is_none();
        child.kill().unwrap();
        child.wait().unwrap();

        assert!(!result.ok, "{}", result.message);
        assert!(still_running);
    }
}
