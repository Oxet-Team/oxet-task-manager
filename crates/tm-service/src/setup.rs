//! Registers, starts and removes the service.

use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_DOES_NOT_EXIST, ERROR_SERVICE_NEVER_STARTED,
    ERROR_SERVICE_NOT_ACTIVE, ERROR_TIMEOUT, HLOCAL, LocalFree,
};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Services::{
    ChangeServiceConfig2W, ChangeServiceConfigW, CloseServiceHandle, ControlService,
    CreateServiceW, DeleteService, ENUM_SERVICE_TYPE, OpenSCManagerW, OpenServiceW,
    QueryServiceStatusEx, SC_HANDLE, SC_MANAGER_CONNECT, SC_MANAGER_CREATE_SERVICE,
    SC_STATUS_PROCESS_INFO, SERVICE_ALL_ACCESS, SERVICE_AUTO_START, SERVICE_CHANGE_CONFIG,
    SERVICE_CONFIG_DESCRIPTION, SERVICE_CONFIG_REQUIRED_PRIVILEGES_INFO, SERVICE_CONTROL_STOP,
    SERVICE_DEMAND_START, SERVICE_DESCRIPTIONW, SERVICE_ERROR, SERVICE_ERROR_NORMAL,
    SERVICE_NO_CHANGE, SERVICE_QUERY_STATUS, SERVICE_REQUIRED_PRIVILEGES_INFOW, SERVICE_RUNNING,
    SERVICE_START, SERVICE_STATUS, SERVICE_STATUS_PROCESS, SERVICE_STOPPED,
    SERVICE_WIN32_OWN_PROCESS, SetServiceObjectSecurity, StartServiceW,
};
use windows::Win32::UI::Shell::{FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
use windows::core::{PCWSTR, PWSTR};

use crate::{code, wide};

/// What makes one helper different from another.
pub struct Spec {
    /// The name Windows knows the service by.
    pub name: &'static str,
    pub exe: &'static str,
    /// Also the folder for it when Oxet itself is not in Program Files.
    pub display: &'static str,
    pub description: &'static str,
    /// All the service may do as SYSTEM. Each ends with a NUL.
    pub privileges: &'static str,
}

struct Service(SC_HANDLE);

impl Drop for Service {
    fn drop(&mut self) {
        // SAFETY: Opened by this module and closed once.
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

fn manager(access: u32) -> Result<Service, u32> {
    // SAFETY: Null names mean this PC and its active database.
    unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), access) }
        .map(Service)
        .map_err(code)
}

fn open(spec: &Spec, access: u32) -> Result<Service, u32> {
    let manager = manager(SC_MANAGER_CONNECT)?;
    let name = wide(spec.name);
    // SAFETY: The name is NUL-terminated and the manager handle is live.
    unsafe { OpenServiceW(manager.0, PCWSTR(name.as_ptr()), access) }
        .map(Service)
        .map_err(code)
}

fn status(service: &Service) -> Result<SERVICE_STATUS_PROCESS, u32> {
    let mut bytes = [0u8; size_of::<SERVICE_STATUS_PROCESS>()];
    let mut needed = 0u32;
    // SAFETY: The buffer has the size the information level asks for.
    unsafe {
        QueryServiceStatusEx(
            service.0,
            SC_STATUS_PROCESS_INFO,
            Some(&mut bytes),
            &mut needed,
        )
    }
    .map_err(code)?;
    // SAFETY: Windows filled the buffer with this plain structure.
    Ok(unsafe { std::ptr::read_unaligned(bytes.as_ptr().cast()) })
}

/// Whether the service is registered and this user may start it.
pub fn is_installed(spec: &Spec) -> bool {
    open(spec, SERVICE_QUERY_STATUS | SERVICE_START).is_ok()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceState {
    /// Running, as this process ID.
    Running(u32),
    /// Starting or stopping.
    Changing,
    /// Not running. The Windows error is 0 unless it failed last time.
    Stopped(u32),
}

/// What the service is doing, or the error that says it is not set up.
pub fn state(spec: &Spec) -> Result<ServiceState, u32> {
    let now = status(&open(spec, SERVICE_QUERY_STATUS | SERVICE_START)?)?;
    Ok(match now.dwCurrentState {
        SERVICE_RUNNING if now.dwProcessId != 0 => ServiceState::Running(now.dwProcessId),
        SERVICE_STOPPED => ServiceState::Stopped(match now.dwWin32ExitCode {
            code if code == ERROR_SERVICE_NEVER_STARTED.0 => 0,
            code => code,
        }),
        _ => ServiceState::Changing,
    })
}

/// Ask Windows to start the service. It is ready a moment later.
pub fn start(spec: &Spec) -> Result<(), u32> {
    let service = open(spec, SERVICE_QUERY_STATUS | SERVICE_START)?;
    // SAFETY: The handle has start access; there are no arguments.
    match unsafe { StartServiceW(service.0, None) }.map_err(code) {
        Err(error) if error != ERROR_SERVICE_ALREADY_RUNNING.0 => Err(error),
        _ => Ok(()),
    }
}

/// Register this program as the service, or update it. Needs administrator
/// rights. Safe to repeat. `sddl` says who may use it.
pub fn install(spec: &Spec, sddl: &str) -> Result<(), u32> {
    let current = std::env::current_exe().map_err(io_code)?;
    let program_files = program_files()?;
    stop(spec)?;
    let exe = if let Some(exe) = protected_path(&current, &program_files) {
        exe
    } else {
        let folder = program_files.join(spec.display);
        std::fs::create_dir_all(&folder).map_err(io_code)?;
        let target = folder.join(spec.exe);
        std::fs::copy(&current, &target).map_err(io_code)?;
        target
    };
    let command = wide(&format!("\"{}\" --service", exe.display()));
    let (name, display) = (wide(spec.name), wide(spec.display));
    let account = wide("LocalSystem");
    let service = match open(spec, SERVICE_ALL_ACCESS) {
        Ok(service) => {
            // SAFETY: Every string is NUL-terminated and outlives the call.
            unsafe {
                ChangeServiceConfigW(
                    service.0,
                    SERVICE_WIN32_OWN_PROCESS,
                    SERVICE_DEMAND_START,
                    SERVICE_ERROR_NORMAL,
                    PCWSTR(command.as_ptr()),
                    PCWSTR::null(),
                    None,
                    PCWSTR::null(),
                    PCWSTR(account.as_ptr()),
                    PCWSTR::null(),
                    PCWSTR(display.as_ptr()),
                )
            }
            .map_err(code)?;
            service
        }
        Err(error) if error == ERROR_SERVICE_DOES_NOT_EXIST.0 => {
            let manager = manager(SC_MANAGER_CONNECT | SC_MANAGER_CREATE_SERVICE)?;
            // SAFETY: Every string is NUL-terminated and outlives the call.
            unsafe {
                CreateServiceW(
                    manager.0,
                    PCWSTR(name.as_ptr()),
                    PCWSTR(display.as_ptr()),
                    SERVICE_ALL_ACCESS,
                    SERVICE_WIN32_OWN_PROCESS,
                    SERVICE_DEMAND_START,
                    SERVICE_ERROR_NORMAL,
                    PCWSTR(command.as_ptr()),
                    PCWSTR::null(),
                    None,
                    PCWSTR::null(),
                    PCWSTR(account.as_ptr()),
                    PCWSTR::null(),
                )
            }
            .map(Service)
            .map_err(code)?
        }
        Err(error) => return Err(error),
    };
    // A half set up service must not stay behind with too many rights.
    configure(spec, sddl, &service).inspect_err(|_| {
        // SAFETY: The handle has full access.
        let _ = unsafe { DeleteService(service.0) };
    })
}

fn configure(spec: &Spec, sddl: &str, service: &Service) -> Result<(), u32> {
    let mut privileges: Vec<u16> = spec.privileges.encode_utf16().chain(Some(0)).collect();
    let required = SERVICE_REQUIRED_PRIVILEGES_INFOW {
        pmszRequiredPrivileges: PWSTR(privileges.as_mut_ptr()),
    };
    let mut text = wide(spec.description);
    let description = SERVICE_DESCRIPTIONW {
        lpDescription: PWSTR(text.as_mut_ptr()),
    };
    // SAFETY: Each structure matches its information level, and the strings
    // they point to outlive the calls.
    unsafe {
        ChangeServiceConfig2W(
            service.0,
            SERVICE_CONFIG_REQUIRED_PRIVILEGES_INFO,
            Some((&raw const required).cast()),
        )
        .map_err(code)?;
        ChangeServiceConfig2W(
            service.0,
            SERVICE_CONFIG_DESCRIPTION,
            Some((&raw const description).cast()),
        )
        .map_err(code)?;
    }
    let sddl = wide(sddl);
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: `sddl` is NUL-terminated; the descriptor is freed once below.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(sddl.as_ptr()),
            SDDL_REVISION_1,
            &mut descriptor,
            None,
        )
        .map_err(code)?;
        let result = SetServiceObjectSecurity(service.0, DACL_SECURITY_INFORMATION, descriptor);
        LocalFree(Some(HLOCAL(descriptor.0)));
        result.map_err(code)
    }
}

/// Stop and remove the service, and its own folder if it has one.
pub fn uninstall(spec: &Spec) -> Result<(), u32> {
    stop(spec)?;
    match open(spec, SERVICE_ALL_ACCESS) {
        // SAFETY: The handle has full access.
        Ok(service) => unsafe { DeleteService(service.0) }.map_err(code)?,
        Err(error) if error == ERROR_SERVICE_DOES_NOT_EXIST.0 => {}
        Err(error) => return Err(error),
    }
    let folder = program_files()?.join(spec.display);
    let _ = std::fs::remove_file(folder.join(spec.exe));
    let _ = std::fs::remove_dir(folder);
    Ok(())
}

/// Stop the service and wait until its file can be replaced.
pub fn stop(spec: &Spec) -> Result<(), u32> {
    let service = match open(spec, SERVICE_ALL_ACCESS) {
        Ok(service) => service,
        Err(error) if error == ERROR_SERVICE_DOES_NOT_EXIST.0 => return Ok(()),
        Err(error) => return Err(error),
    };
    let mut last = SERVICE_STATUS::default();
    // SAFETY: The handle has full access and `last` is writable.
    match unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &mut last) }.map_err(code) {
        Err(error) if error != ERROR_SERVICE_NOT_ACTIVE.0 => return Err(error),
        _ => {}
    }
    let deadline = Instant::now() + Duration::from_secs(15);
    while status(&service)?.dwCurrentState != SERVICE_STOPPED {
        if Instant::now() > deadline {
            return Err(ERROR_TIMEOUT.0);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    // The process ends right after it reports that it stopped.
    std::thread::sleep(Duration::from_millis(300));
    Ok(())
}

/// Whether Windows starts the service by itself or Oxet asks for it.
pub fn start_with_windows(spec: &Spec, on: bool) -> Result<(), u32> {
    let service = open(spec, SERVICE_CHANGE_CONFIG)?;
    let start = if on {
        SERVICE_AUTO_START
    } else {
        SERVICE_DEMAND_START
    };
    // SAFETY: The handle may change the service; nulls keep everything else.
    unsafe {
        ChangeServiceConfigW(
            service.0,
            ENUM_SERVICE_TYPE(SERVICE_NO_CHANGE),
            start,
            SERVICE_ERROR(SERVICE_NO_CHANGE),
            PCWSTR::null(),
            PCWSTR::null(),
            None,
            PCWSTR::null(),
            PCWSTR::null(),
            PCWSTR::null(),
            PCWSTR::null(),
        )
    }
    .map_err(code)
}

fn io_code(error: std::io::Error) -> u32 {
    error.raw_os_error().map_or(1, |code| code as u32)
}

fn program_files() -> Result<PathBuf, u32> {
    // SAFETY: Returns a NUL-terminated string that is freed once below.
    unsafe {
        let path =
            SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None).map_err(code)?;
        let text = path.to_string();
        CoTaskMemFree(Some(path.0.cast()));
        text.map(PathBuf::from).map_err(|_| 1)
    }
}

/// Where a file really is, if that is inside a folder. The service must be
/// registered with this path: the one it was started with may go through a
/// link that a normal user can point somewhere else later.
fn protected_path(file: &Path, folder: &Path) -> Option<PathBuf> {
    let (real, folder) = (file.canonicalize().ok()?, folder.canonicalize().ok()?);
    if !real.starts_with(folder) {
        return None;
    }
    // Windows starts services from the plain form of the path.
    let plain = real.to_str()?.strip_prefix(r"\\?\")?;
    Some(PathBuf::from(plain))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELPER_EXE: &str = "helper.exe";

    #[test]
    fn only_files_really_in_the_folder_count_as_protected() {
        let root = std::env::temp_dir().join(format!("oxet-setup-{}", std::process::id()));
        let (safe, open) = (root.join("Program Files"), root.join("Program Files 2"));
        for folder in [&safe, &open] {
            std::fs::create_dir_all(folder.join("Oxet")).unwrap();
            std::fs::write(folder.join("Oxet").join(HELPER_EXE), "x").unwrap();
        }
        let is_inside = |file: &Path| protected_path(file, &safe).is_some();
        assert!(is_inside(&safe.join("Oxet").join(HELPER_EXE)));
        assert!(!is_inside(&open.join("Oxet").join(HELPER_EXE)));
        let sneaky = safe.join("..").join("Program Files 2").join("Oxet");
        assert!(!is_inside(&sneaky.join(HELPER_EXE)));
        assert!(!is_inside(&safe.join("missing.exe")));

        // Started through a link in a folder the user owns: the link must not
        // end up in the registration.
        let link = root.join("link");
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .args([&link, &safe])
            .output()
            .unwrap();
        assert!(made.status.success());
        let registered = protected_path(&link.join("Oxet").join(HELPER_EXE), &safe).unwrap();
        assert!(!registered.starts_with(&link), "{registered:?}");
        assert!(!registered.to_string_lossy().starts_with(r"\\?\"));
        assert!(registered.is_file());
        std::fs::remove_dir(&link).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }
}
