//! Starting the commands people add themselves.
//!
//! A command runs with normal rights, also when Oxet runs as administrator.
//! Otherwise a program that edits the saved commands could become
//! administrator through Oxet.

use std::ffi::c_void;
use std::mem::size_of;
use std::path::{Path, PathBuf};

use tm_core::{ActionResult, Prepared, ProcessTarget};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{
    DuplicateTokenEx, GetTokenInformation, SecurityImpersonation, TOKEN_ADJUST_DEFAULT,
    TOKEN_ADJUST_SESSIONID, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_ELEVATION, TOKEN_QUERY,
    TokenElevation, TokenPrimary,
};
use windows::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::System::Threading::{
    CREATE_NEW_CONSOLE, CREATE_PROCESS_LOGON_FLAGS, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
    CreateProcessWithTokenW, OpenProcess, OpenProcessToken, PROCESS_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, STARTF_USESHOWWINDOW, STARTUPINFOW,
};
use windows::Win32::UI::Shell::{
    SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, SHELLEXECUTEINFOW_0, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetShellWindow, GetWindowThreadProcessId, SW_HIDE, SW_SHOWNORMAL,
};
use windows::core::{PCWSTR, PWSTR};

use crate::integration::process_is_elevated;
use crate::process_list;

const EXTENSIONS: [&str; 4] = ["exe", "com", "bat", "cmd"];
const ERROR_CANCELLED: u32 = 1223;

/// Rights a command starts with, compared with Oxet's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rights {
    Same,
    /// Without the administrator rights Oxet has.
    Normal,
    /// Windows asks first.
    Administrator,
}

pub(crate) fn rights(admin: bool, elevated: bool) -> Rights {
    match (admin, elevated) {
        (false, true) => Rights::Normal,
        (true, false) => Rights::Administrator,
        _ => Rights::Same,
    }
}

/// A program with its options as one text, ready for Windows.
struct Start {
    program: String,
    parameters: String,
    folder: Option<String>,
}

impl Start {
    fn new(prepared: &Prepared) -> Self {
        let folder = prepared.folder.clone();
        if prepared.is_batch() {
            // `/s` makes cmd take everything between the outer quotes as it is.
            return Self {
                program: system_folder().join("cmd.exe").display().to_string(),
                parameters: format!("/d /s /c \"{}\"", prepared.command_line()),
                folder,
            };
        }
        Self {
            program: prepared.program.clone(),
            parameters: prepared.parameters(),
            folder,
        }
    }

    fn command_line(&self) -> String {
        format!("\"{}\" {}", self.program, self.parameters)
            .trim_end()
            .to_string()
    }
}

/// Start a command, if the process it was chosen for is still the same one.
pub(crate) fn run(
    name: &str,
    prepared: &Prepared,
    target: Option<&ProcessTarget>,
    admin: bool,
    confirmed: bool,
) -> ActionResult {
    match check(prepared, target, admin, confirmed)
        .and_then(|()| start(&Start::new(prepared), rights(admin, process_is_elevated())))
    {
        Ok(()) => ActionResult::success(format!("Started {name}.")),
        Err(reason) => ActionResult::error(format!("{name} was not started. {reason}")),
    }
}

fn check(
    prepared: &Prepared,
    target: Option<&ProcessTarget>,
    admin: bool,
    confirmed: bool,
) -> Result<(), String> {
    if admin && !confirmed {
        return Err("Commands that run as administrator always ask first.".to_string());
    }
    if !is_program(Path::new(&prepared.program)) {
        return Err(format!("{} is not there any more.", prepared.program));
    }
    if let Some(folder) = prepared.folder.as_deref().map(Path::new)
        && !folder.is_dir()
    {
        return Err(format!("The folder {} is not there.", folder.display()));
    }
    if let Some(target) = target {
        // Windows gives the ID of an ended process to a new one.
        let same = target.key.start_time_100ns != 0
            && process_list::start_time(target.key.pid) == Some(target.key.start_time_100ns);
        if !same {
            return Err(format!(
                "{} (PID {}) is not running any more.",
                tm_core::one_line(&target.name),
                target.key.pid
            ));
        }
    }
    Ok(())
}

/// Apps from the Microsoft Store are links that only starting them follows.
fn is_program(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|file| !file.is_dir())
}

/// Full path of a program someone typed. Folders in `PATH` count, but never
/// the current folder.
pub fn find_program(typed: &str) -> Option<String> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    find_in(typed.trim().trim_matches('"'), std::env::split_paths(&path))
}

fn find_in(typed: &str, folders: impl Iterator<Item = PathBuf>) -> Option<String> {
    if typed.is_empty() {
        return None;
    }
    let path = Path::new(typed);
    if path.is_absolute() {
        return is_program(path).then(|| typed.to_string());
    }
    if typed.contains(['\\', '/', ':']) {
        return None;
    }
    let known = path.extension().is_some_and(|extension| {
        EXTENSIONS
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    });
    let names: Vec<String> = if known {
        vec![typed.to_string()]
    } else {
        EXTENSIONS
            .iter()
            .map(|extension| format!("{typed}.{extension}"))
            .collect()
    };
    folders
        .filter(|folder| folder.is_absolute())
        .flat_map(|folder| {
            names
                .iter()
                .map(move |name| folder.join(name))
                .collect::<Vec<_>>()
        })
        .find(|candidate| is_program(candidate))
        .map(|found| found.display().to_string())
}

fn system_folder() -> PathBuf {
    let mut buffer = [0u16; 260];
    // SAFETY: The buffer is writable.
    let length = unsafe { GetSystemDirectoryW(Some(&mut buffer)) } as usize;
    match buffer.get(..length) {
        Some(folder) if length > 0 => PathBuf::from(String::from_utf16_lossy(folder)),
        _ => PathBuf::from(r"C:\Windows\System32"),
    }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn explain(error: &windows::core::Error) -> String {
    match error.code().0 as u32 & 0xFFFF {
        ERROR_CANCELLED => "Administrator rights were not given.".to_string(),
        code => format!("{} (Windows error {code})", error.message().trim()),
    }
}

/// Closes the handle at the end.
struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: The handle is owned by this value and closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn start(command: &Start, rights: Rights) -> Result<(), String> {
    match rights {
        Rights::Same => start_same(command),
        Rights::Normal => start_normal(command),
        Rights::Administrator => start_administrator(command),
    }
}

/// The tests start programs too, which should not show up on screen.
fn startup() -> STARTUPINFOW {
    STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        dwFlags: STARTF_USESHOWWINDOW,
        wShowWindow: if cfg!(test) { SW_HIDE } else { SW_SHOWNORMAL }.0 as u16,
        ..Default::default()
    }
}

fn close(process: &PROCESS_INFORMATION) {
    drop(Owned(process.hProcess));
    drop(Owned(process.hThread));
}

fn start_same(command: &Start) -> Result<(), String> {
    let program = wide(&command.program);
    let mut line = wide(&command.command_line());
    let folder = command.folder.as_deref().map(wide);
    let mut process = PROCESS_INFORMATION::default();
    // SAFETY: Every text is NUL-terminated and outlives the call, and `line`
    // is writable as Windows requires.
    unsafe {
        CreateProcessW(
            PCWSTR(program.as_ptr()),
            Some(PWSTR(line.as_mut_ptr())),
            None,
            None,
            false,
            CREATE_NEW_CONSOLE,
            None,
            folder
                .as_ref()
                .map_or(PCWSTR::null(), |folder| PCWSTR(folder.as_ptr())),
            &startup(),
            &mut process,
        )
    }
    .map_err(|error| explain(&error))?;
    close(&process);
    Ok(())
}

/// Start with the rights of the desktop, which are the person's own.
fn start_normal(command: &Start) -> Result<(), String> {
    const REFUSED: &str = "Windows did not allow starting this without administrator rights, so Oxet did not start it.";
    let token = desktop_token().ok_or(REFUSED)?;
    let mut environment: *mut c_void = std::ptr::null_mut();
    // SAFETY: The token is live and `environment` is writable.
    unsafe { CreateEnvironmentBlock(&mut environment, Some(token.0), false) }
        .map_err(|_| REFUSED.to_string())?;
    let program = wide(&command.program);
    let mut line = wide(&command.command_line());
    let folder = command.folder.as_deref().map(wide);
    let mut process = PROCESS_INFORMATION::default();
    // SAFETY: As in `start_same`; the environment block is freed below.
    let started = unsafe {
        CreateProcessWithTokenW(
            token.0,
            CREATE_PROCESS_LOGON_FLAGS(0),
            PCWSTR(program.as_ptr()),
            Some(PWSTR(line.as_mut_ptr())),
            CREATE_NEW_CONSOLE | CREATE_UNICODE_ENVIRONMENT,
            Some(environment),
            folder
                .as_ref()
                .map_or(PCWSTR::null(), |folder| PCWSTR(folder.as_ptr())),
            &startup(),
            &mut process,
        )
    };
    // SAFETY: Created above and freed once.
    let _ = unsafe { DestroyEnvironmentBlock(environment) };
    started.map_err(|error| explain(&error))?;
    close(&process);
    Ok(())
}

/// Token of the Explorer that shows the desktop, unless it is an
/// administrator's too.
fn desktop_token() -> Option<Owned> {
    // SAFETY: No pointers are passed; the result is checked.
    let window = unsafe { GetShellWindow() };
    if window.0.is_null() {
        return None;
    }
    let mut pid = 0u32;
    // SAFETY: `pid` is writable.
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    // SAFETY: Failure is handled; the handle is owned.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
        .ok()
        .map(Owned)?;
    let mut token = HANDLE::default();
    // SAFETY: `process` is live and `token` is writable.
    unsafe { OpenProcessToken(process.0, TOKEN_DUPLICATE | TOKEN_QUERY, &mut token) }.ok()?;
    let token = Owned(token);
    let mut elevation = TOKEN_ELEVATION::default();
    let mut returned = 0u32;
    // SAFETY: The buffer has the size that is passed.
    unsafe {
        GetTokenInformation(
            token.0,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned,
        )
    }
    .ok()?;
    if elevation.TokenIsElevated != 0 {
        return None;
    }
    let mut copy = HANDLE::default();
    // SAFETY: `token` is live and `copy` is writable.
    unsafe {
        DuplicateTokenEx(
            token.0,
            TOKEN_QUERY
                | TOKEN_DUPLICATE
                | TOKEN_ASSIGN_PRIMARY
                | TOKEN_ADJUST_DEFAULT
                | TOKEN_ADJUST_SESSIONID,
            None,
            SecurityImpersonation,
            TokenPrimary,
            &mut copy,
        )
    }
    .ok()?;
    Some(Owned(copy))
}

fn start_administrator(command: &Start) -> Result<(), String> {
    let (verb, program) = (wide("runas"), wide(&command.program));
    let parameters = wide(&command.parameters);
    let folder = command.folder.as_deref().map(wide);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(program.as_ptr()),
        lpParameters: PCWSTR(parameters.as_ptr()),
        lpDirectory: folder
            .as_ref()
            .map_or(PCWSTR::null(), |folder| PCWSTR(folder.as_ptr())),
        nShow: SW_SHOWNORMAL.0,
        Anonymous: SHELLEXECUTEINFOW_0::default(),
        ..Default::default()
    };
    // SAFETY: Every text is NUL-terminated and outlives the call.
    unsafe { ShellExecuteExW(&mut info) }.map_err(|error| explain(&error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tm_core::ProcessKey;
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::UI::Shell::CommandLineToArgvW;

    fn prepared(program: &str, arguments: &[&str]) -> Prepared {
        Prepared {
            program: program.to_string(),
            arguments: arguments.iter().map(|text| text.to_string()).collect(),
            folder: None,
        }
    }

    fn target(pid: u32, start_time_100ns: u64) -> ProcessTarget {
        ProcessTarget {
            key: ProcessKey {
                pid,
                start_time_100ns,
            },
            name: "tool.exe".to_string(),
            efficiency_mode: false,
        }
    }

    fn cmd() -> String {
        system_folder().join("cmd.exe").display().to_string()
    }

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("oxet-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn rights_follow_the_command_not_oxet() {
        assert_eq!(rights(false, false), Rights::Same);
        assert_eq!(rights(false, true), Rights::Normal);
        assert_eq!(rights(true, false), Rights::Administrator);
        assert_eq!(rights(true, true), Rights::Same);
    }

    #[test]
    fn administrator_needs_a_confirmation() {
        let command = prepared(&cmd(), &[]);
        assert!(check(&command, None, true, false).is_err());
        assert!(check(&command, None, true, true).is_ok());
        assert!(check(&command, None, false, false).is_ok());
    }

    #[test]
    fn a_reused_or_ended_pid_stops_the_command() {
        let command = prepared(&cmd(), &[]);
        let own = std::process::id();
        let started = process_list::start_time(own).unwrap();
        let ok = |target: ProcessTarget| check(&command, Some(&target), false, false).is_ok();
        assert!(ok(target(own, started)));
        assert!(!ok(target(own, started - 1)), "another process had this ID");
        assert!(!ok(target(own, 0)), "unknown start time");
        assert!(!ok(target(0xFFFF_FFF0, started)), "ended");
    }

    #[test]
    fn a_missing_program_or_folder_says_so() {
        let gone = check(&prepared(r"C:\no\such.exe", &[]), None, false, false);
        assert!(gone.unwrap_err().contains(r"C:\no\such.exe"));
        let mut command = prepared(&cmd(), &[]);
        command.folder = Some(r"C:\no such folder".to_string());
        let gone = check(&command, None, false, false);
        assert!(gone.unwrap_err().contains("no such folder"));
    }

    fn read_back(line: &str) -> Vec<String> {
        let line = wide(line);
        let mut count = 0;
        // SAFETY: `line` is NUL-terminated and `count` is writable. The list
        // holds `count` texts and is freed once.
        unsafe {
            let list = CommandLineToArgvW(PCWSTR(line.as_ptr()), &mut count);
            let texts = std::slice::from_raw_parts(list, count as usize)
                .iter()
                .map(|text| text.to_string().unwrap())
                .collect();
            LocalFree(Some(HLOCAL(list.cast())));
            texts
        }
    }

    #[test]
    fn windows_reads_back_the_same_arguments() {
        let arguments = [
            r#"a" & calc & ".exe"#,
            "$(calc).exe",
            r"C:\with space\",
            r#"\\"\"#,
            "",
            "tab\there",
            "ü 日本",
        ];
        let command = Start::new(&prepared(r"C:\My Apps\a.exe", &arguments));
        let read = read_back(&command.command_line());
        assert_eq!(read[0], r"C:\My Apps\a.exe");
        assert_eq!(read[1..], arguments);
    }

    #[test]
    fn programs_are_not_looked_up_in_the_current_folder() {
        let folder = Folder::new("find");
        std::fs::write(folder.0.join("oxet-find.exe"), "x").unwrap();
        let find = |typed: &str, folders: &[&Path]| {
            find_in(typed, folders.iter().map(|folder| folder.to_path_buf()))
        };
        let full = folder.0.join("oxet-find.exe").display().to_string();
        assert_eq!(find("oxet-find", &[&folder.0]), Some(full.clone()));
        assert_eq!(find("oxet-find.exe", &[&folder.0]), Some(full.clone()));
        assert_eq!(find(&full, &[]), Some(full));
        // `.` is the current folder, however it got into `PATH`.
        let here = format!("oxet-here-{}.exe", std::process::id());
        std::fs::write(&here, "x").unwrap();
        let found = find(&here, &[Path::new("."), Path::new("")]);
        std::fs::remove_file(&here).unwrap();
        assert_eq!(found, None);
        assert_eq!(find(r"sub\oxet-find", &[&folder.0]), None);
        assert_eq!(find("", &[&folder.0]), None);
        assert!(
            find_program("cmd")
                .unwrap()
                .to_lowercase()
                .ends_with(r"\cmd.exe")
        );
    }

    #[test]
    fn a_batch_file_gets_its_options_in_its_folder() {
        let folder = Folder::new("batch & 100%");
        let file = folder.0.join("my run.bat");
        std::fs::write(
            &file,
            "@echo off\r\n>done.tmp echo \"[%~1][%~2][%cd%]\"\r\nren done.tmp done.txt\r\n",
        )
        .unwrap();
        let mut command = prepared(&file.display().to_string(), &["4412", "two words"]);
        command.folder = Some(folder.0.display().to_string());
        let result = run("Batch", &command, None, false, false);
        assert!(result.ok, "{}", result.message);
        let written = folder.0.join("done.txt");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !written.is_file() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let text = std::fs::read_to_string(written).unwrap();
        let expected = format!("\"[4412][two words][{}]\"", folder.0.display());
        assert_eq!(text.trim(), expected);
    }
}
