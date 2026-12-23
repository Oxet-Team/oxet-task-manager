//! Optional Windows integrations: per-process network access and replacing
//! Task Manager through Image File Execution Options.

use std::ffi::c_void;
use std::mem::size_of;
use std::path::{Path, PathBuf};

use tm_core::{ActionResult, IntegrationStatus, NetworkAccess, TaskManagerIntegration};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WIN32_ERROR};
use windows::Win32::NetworkManagement::NetManagement::{
    LOCALGROUP_MEMBERS_INFO_3, NetLocalGroupAddMembers,
};
use windows::Win32::Security::{
    CreateWellKnownSid, GetTokenInformation, LookupAccountSidW, PSID, TOKEN_ELEVATION, TOKEN_QUERY,
    TOKEN_USER, TokenElevation, TokenUser, WinBuiltinPerfLoggingUsersSid,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{PCWSTR, PWSTR};

const ERROR_SUCCESS: u32 = 0;
const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_MEMBER_IN_GROUP: u32 = 1320;
const TASKMGR_IFEO_KEY: &str =
    r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\taskmgr.exe";
const DEBUGGER_VALUE: &str = "Debugger";

/// Current status for the Settings integration rows.
pub fn integration_status() -> IntegrationStatus {
    let error = crate::network::last_error_code();
    IntegrationStatus {
        network_access: network_access_status(),
        network_error_code: (error != 0).then_some(error),
        task_manager: task_manager_status(),
    }
}

pub fn network_access_status() -> NetworkAccess {
    if crate::network::is_active() {
        return NetworkAccess::Active;
    }
    if process_is_elevated() {
        return NetworkAccess::Ready;
    }
    // The system network trace requires administrator access. Performance Log
    // Users membership does not activate it in Oxet, so signing out cannot help.
    NetworkAccess::NeedsSetup
}

fn process_is_elevated() -> bool {
    let mut token = HANDLE::default();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.is_err() {
        return false;
    }
    let mut elevation = TOKEN_ELEVATION::default();
    let mut returned = 0u32;
    let result = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elevation as *mut TOKEN_ELEVATION as *mut c_void),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned,
        )
    };
    let _ = unsafe { CloseHandle(token) };
    result.is_ok() && elevation.TokenIsElevated != 0
}

/// Add the current account to the local Performance Log Users group. This is
/// called by an elevated helper and takes effect after the next sign-in.
pub fn grant_network_access() -> ActionResult {
    grant_network_access_for(None)
}

/// Add a specific account (usually passed by the non-elevated UI) or the
/// current account to the local Performance Log Users group.
pub fn grant_network_access_for(account: Option<&str>) -> ActionResult {
    let account = match account.map(str::trim).filter(|value| !value.is_empty()) {
        Some(account) => account.to_string(),
        None => match current_user_account() {
            Some(account) => account,
            None => return ActionResult::error("Could not resolve the current Windows account."),
        },
    };
    let Some(group_name) = performance_log_users_group_name() else {
        return ActionResult::error("Could not resolve the Performance Log Users group.");
    };

    let mut account_wide: Vec<u16> = account.encode_utf16().chain(std::iter::once(0)).collect();
    let info = LOCALGROUP_MEMBERS_INFO_3 {
        lgrmi3_domainandname: PWSTR(account_wide.as_mut_ptr()),
    };
    // SAFETY: `group_name` and `account_wide` are NUL-terminated wide strings
    // that live for the duration of the call.
    let status = unsafe {
        NetLocalGroupAddMembers(
            PCWSTR::null(),
            PCWSTR(group_name.as_ptr()),
            3,
            &info as *const LOCALGROUP_MEMBERS_INFO_3 as *const u8,
            1,
        )
    };
    if status == ERROR_SUCCESS || status == ERROR_MEMBER_IN_GROUP {
        ActionResult::success(
            "Per-process network access granted. Sign out and sign back in once to activate it.",
        )
    } else if status == ERROR_ACCESS_DENIED {
        ActionResult::error("Administrator access is required to grant network access.")
    } else {
        ActionResult::error(format!(
            "Could not add {account} to Performance Log Users (error {status})."
        ))
    }
}

pub fn task_manager_status() -> TaskManagerIntegration {
    let Some(expected) = expected_task_manager_command() else {
        return TaskManagerIntegration::Off;
    };
    match read_debugger_value() {
        None => TaskManagerIntegration::Off,
        Some(value) if value == expected => TaskManagerIntegration::Active,
        Some(value) if is_our_task_manager_command(&value) => TaskManagerIntegration::Stale,
        Some(value) => TaskManagerIntegration::Conflict(value),
    }
}

/// Enable or disable the IFEO redirect that makes `taskmgr.exe` start Oxet.
/// This is called by an elevated helper. Foreign debugger values are never
/// overwritten or removed.
pub fn set_task_manager_replacement(enabled: bool) -> ActionResult {
    let Some(expected) = expected_task_manager_command() else {
        return ActionResult::error("Could not resolve the Oxet executable path.");
    };
    let existing = read_debugger_value();

    if enabled {
        if let Some(value) = &existing
            && value != &expected
            && !is_our_task_manager_command(value)
        {
            return ActionResult::error(format!(
                "Task Manager already has another debugger configured: {value}. It was left unchanged."
            ));
        }
        let mut key = HKEY::default();
        let wide_key = wide_string(TASKMGR_IFEO_KEY);
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_LOCAL_MACHINE,
                PCWSTR(wide_key.as_ptr()),
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE | KEY_QUERY_VALUE,
                None,
                &mut key,
                None,
            )
        };
        if status.0 != ERROR_SUCCESS {
            return registry_error("open the Task Manager registration", status);
        }
        let wide_value = wide_string(&expected);
        let bytes = unsafe {
            std::slice::from_raw_parts(wide_value.as_ptr() as *const u8, wide_value.len() * 2)
        };
        let wide_name = wide_string(DEBUGGER_VALUE);
        let status =
            unsafe { RegSetValueExW(key, PCWSTR(wide_name.as_ptr()), None, REG_SZ, Some(bytes)) };
        unsafe {
            let _ = RegCloseKey(key);
        }
        if status.0 != ERROR_SUCCESS {
            return registry_error("update the Task Manager registration", status);
        }
        ActionResult::success(
            "Windows Task Manager now opens Oxet Task Manager. Turn this off to restore it.",
        )
    } else {
        let Some(value) = existing else {
            return ActionResult::success("Windows Task Manager is already restored.");
        };
        if !is_our_task_manager_command(&value) {
            return ActionResult::error(format!(
                "Task Manager now points to another debugger: {value}. It was left unchanged."
            ));
        }
        delete_task_manager_debugger()
    }
}

fn delete_task_manager_debugger() -> ActionResult {
    let wide_key = wide_string(TASKMGR_IFEO_KEY);
    let mut key = HKEY::default();
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(wide_key.as_ptr()),
            None,
            KEY_SET_VALUE,
            &mut key,
        )
    };
    if status.0 != ERROR_SUCCESS {
        return registry_error("open the Task Manager registration", status);
    }
    let wide_name = wide_string(DEBUGGER_VALUE);
    let status = unsafe { RegDeleteValueW(key, PCWSTR(wide_name.as_ptr())) };
    unsafe {
        let _ = RegCloseKey(key);
    }
    if status.0 != ERROR_SUCCESS {
        return registry_error("restore Windows Task Manager", status);
    }
    ActionResult::success("Windows Task Manager restored.")
}

/// Remove the Task Manager redirect during uninstall only when it still points
/// at this exact installed executable. Foreign debuggers and redirects to
/// another Oxet copy are left untouched.
pub fn remove_task_manager_replacement_for_current_exe() -> ActionResult {
    let Ok(exe) = std::env::current_exe() else {
        return ActionResult::error("Could not resolve the Oxet executable path.");
    };
    let expected = task_manager_command_for(&exe);
    match read_debugger_value() {
        None => ActionResult::success("Windows Task Manager is already restored."),
        Some(value) if is_task_manager_command_for(&value, &expected) => {
            delete_task_manager_debugger()
        }
        Some(_) => ActionResult::success(
            "Windows Task Manager points elsewhere; its configuration was left unchanged.",
        ),
    }
}

fn expected_task_manager_command() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(task_manager_command_for(&exe))
}

fn task_manager_command_for(exe: &Path) -> String {
    format!("\"{}\" --replace-task-manager", exe.display())
}

fn is_task_manager_command_for(value: &str, expected: &str) -> bool {
    value.eq_ignore_ascii_case(expected)
}

fn is_our_task_manager_command(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    lower.contains("oxet-task-manager.exe") && lower.contains("--replace-task-manager")
}

fn read_debugger_value() -> Option<String> {
    let wide_key = wide_string(TASKMGR_IFEO_KEY);
    let mut key = HKEY::default();
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(wide_key.as_ptr()),
            None,
            KEY_QUERY_VALUE,
            &mut key,
        )
    };
    if status.0 != ERROR_SUCCESS {
        return None;
    }

    let wide_name = wide_string(DEBUGGER_VALUE);
    let mut value_type = Default::default();
    let mut bytes_needed = 0u32;
    let first = unsafe {
        RegQueryValueExW(
            key,
            PCWSTR(wide_name.as_ptr()),
            None,
            Some(&mut value_type),
            None,
            Some(&mut bytes_needed),
        )
    };
    if first.0 != ERROR_SUCCESS || bytes_needed == 0 {
        unsafe {
            let _ = RegCloseKey(key);
        }
        return None;
    }
    let mut buffer = vec![0u8; bytes_needed as usize];
    let status = unsafe {
        RegQueryValueExW(
            key,
            PCWSTR(wide_name.as_ptr()),
            None,
            Some(&mut value_type),
            Some(buffer.as_mut_ptr()),
            Some(&mut bytes_needed),
        )
    };
    unsafe {
        let _ = RegCloseKey(key);
    }
    if status.0 != ERROR_SUCCESS {
        return None;
    }
    let units = (bytes_needed as usize / 2).min(buffer.len() / 2);
    let mut wide = Vec::with_capacity(units);
    for index in 0..units {
        let lo = buffer[index * 2] as u16;
        let hi = buffer[index * 2 + 1] as u16;
        wide.push(lo | (hi << 8));
    }
    let value = String::from_utf16_lossy(&wide)
        .trim_end_matches('\0')
        .to_string();
    (!value.is_empty()).then_some(value)
}

fn registry_error(action: &str, status: WIN32_ERROR) -> ActionResult {
    if status.0 == ERROR_ACCESS_DENIED {
        ActionResult::error(format!("Administrator access is required to {action}."))
    } else {
        ActionResult::error(format!("Could not {action} (Windows error {}).", status.0))
    }
}

fn performance_log_users_group_name() -> Option<Vec<u16>> {
    let sid = well_known_performance_log_users_sid()?;
    let (name, _) = lookup_sid(PSID(sid.0.as_ptr() as *mut c_void))?;
    Some(wide_string(&name))
}

fn well_known_performance_log_users_sid() -> Option<SidBuffer> {
    let mut buffer = SidBuffer([0u8; 68]);
    let mut size = buffer.0.len() as u32;
    // SAFETY: `buffer` has room for any well-known SID.
    unsafe {
        CreateWellKnownSid(
            WinBuiltinPerfLoggingUsersSid,
            None,
            Some(PSID(buffer.0.as_mut_ptr() as *mut c_void)),
            &mut size,
        )
    }
    .ok()?;
    Some(buffer)
}

struct SidBuffer([u8; 68]);

struct CurrentUserSid {
    sid: PSID,
    token_buffer: Vec<u8>,
    _token: HANDLE,
}

fn current_user_sid() -> Option<CurrentUserSid> {
    let mut token = HANDLE::default();
    // SAFETY: token is a valid out pointer; the returned handle is closed by
    // CurrentUserSid::drop.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.ok()?;
    let mut needed = 0u32;
    let _ = unsafe { GetTokenInformation(token, TokenUser, None, 0, &mut needed) };
    if needed == 0 {
        unsafe {
            let _ = CloseHandle(token);
        }
        return None;
    }
    let mut buffer = vec![0u8; needed as usize];
    // SAFETY: buffer is large enough for TOKEN_USER and its SID.
    unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            Some(buffer.as_mut_ptr() as *mut c_void),
            needed,
            &mut needed,
        )
    }
    .ok()?;
    if buffer.len() < size_of::<TOKEN_USER>() {
        unsafe {
            let _ = CloseHandle(token);
        }
        return None;
    }
    // SAFETY: GetTokenInformation initialized TOKEN_USER at the start.
    let token_user = unsafe { std::ptr::read_unaligned(buffer.as_ptr() as *const TOKEN_USER) };
    Some(CurrentUserSid {
        sid: token_user.User.Sid,
        token_buffer: buffer,
        _token: token,
    })
}

impl Drop for CurrentUserSid {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self._token);
        }
    }
}

/// Account name of the process owner, used when the UI launches an elevated
/// helper under a different administrator account.
pub fn current_user_account_name() -> Option<String> {
    current_user_account()
}

fn current_user_account() -> Option<String> {
    let user = current_user_sid()?;
    let (name, domain) = lookup_sid(user.sid)?;
    let _keep_alive = &user.token_buffer;
    if domain.is_empty() {
        Some(name)
    } else {
        Some(format!("{domain}\\{name}"))
    }
}

fn lookup_sid(sid: PSID) -> Option<(String, String)> {
    let mut name_len = 0u32;
    let mut domain_len = 0u32;
    let mut use_type = Default::default();
    let _ = unsafe {
        LookupAccountSidW(
            PCWSTR::null(),
            sid,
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
    // SAFETY: Buffers match the lengths returned by the first call.
    unsafe {
        LookupAccountSidW(
            PCWSTR::null(),
            sid,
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
    (!name.is_empty()).then_some((name, domain))
}

fn data_dir() -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(local).join("Oxet").join("Task Manager"))
}

fn marker_path() -> Option<PathBuf> {
    data_dir().map(|dir| dir.join("network-access-granted"))
}

/// Path used by elevated helper processes to return a user-facing result.
pub fn integration_result_path() -> Option<PathBuf> {
    data_dir().map(|dir| dir.join("integration-result.txt"))
}

pub fn clear_integration_result() {
    if let Some(path) = integration_result_path() {
        let _ = std::fs::remove_file(path);
    }
}

pub fn write_integration_result(result: &ActionResult) {
    if let Some(path) = integration_result_path() {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let message = result.message.replace(['\r', '\n'], " ");
        let _ = std::fs::write(path, format!("{}\n{}", u8::from(result.ok), message));
    }
}

pub fn read_integration_result() -> Option<ActionResult> {
    let path = integration_result_path()?;
    let text = std::fs::read_to_string(path).ok()?;
    let mut lines = text.splitn(2, '\n');
    let ok = lines.next()?.trim() == "1";
    let message = lines.next().unwrap_or_default().trim().to_string();
    Some(ActionResult {
        ok,
        message,
        relaunching: false,
    })
}

/// Record that an elevated helper granted access. This runs in the original
/// user's process so the marker lands in that user's profile.
pub fn mark_network_access_granted() {
    if let Some(path) = marker_path() {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, b"1");
    }
}

fn wide_string(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::{is_task_manager_command_for, task_manager_command_for};
    use std::path::Path;

    #[test]
    fn uninstall_cleanup_only_matches_same_install_path() {
        let installed = task_manager_command_for(Path::new(
            r"C:\Program Files\Oxet Task Manager\oxet-task-manager.exe",
        ));
        assert!(is_task_manager_command_for(&installed, &installed));
        assert!(is_task_manager_command_for(
            &installed.to_ascii_uppercase(),
            &installed
        ));

        let portable = task_manager_command_for(Path::new(r"C:\Tools\Oxet\oxet-task-manager.exe"));
        assert!(!is_task_manager_command_for(&portable, &installed));

        let foreign = r#""C:\Tools\Other.exe" --replace-task-manager"#;
        assert!(!is_task_manager_command_for(foreign, &installed));
    }
}
