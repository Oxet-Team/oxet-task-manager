//! Running programs: finding them, and setting them to Realtime.

use std::collections::HashMap;
use std::mem::size_of;

use tm_core::Priority;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_NOT_FOUND, ERROR_PRIVILEGE_NOT_HELD, FILETIME, HANDLE,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetPriorityClass, GetProcessTimes, IsProcessCritical, OpenProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION, QueryFullProcessImageNameW,
    REALTIME_PRIORITY_CLASS, SetPriorityClass,
};
use windows::core::{BOOL, PWSTR};

use tm_service::{account, code};

use crate::rules::{Refused, checked_name};
use crate::store::Choices;

struct Process(HANDLE);

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: Opened by this module and closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

impl Process {
    fn open(pid: u32) -> Result<Self, u32> {
        let access = PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION;
        // SAFETY: No pointers are passed.
        unsafe { OpenProcess(access, false, pid) }
            .map(Self)
            .map_err(code)
    }

    fn start_time(&self) -> Result<u64, u32> {
        let mut times = [FILETIME::default(); 4];
        let [start, exit, kernel, user] = &mut times;
        // SAFETY: The handle may be queried and all four are writable.
        unsafe { GetProcessTimes(self.0, start, exit, kernel, user) }.map_err(code)?;
        Ok((u64::from(start.dwHighDateTime) << 32) | u64::from(start.dwLowDateTime))
    }

    fn file_name(&self) -> Result<String, u32> {
        let mut path = vec![0u16; 32_768];
        let mut length = path.len() as u32;
        // SAFETY: The buffer has the length given.
        unsafe {
            QueryFullProcessImageNameW(
                self.0,
                PROCESS_NAME_WIN32,
                PWSTR(path.as_mut_ptr()),
                &mut length,
            )
        }
        .map_err(code)?;
        let path = String::from_utf16_lossy(&path[..length as usize]);
        Ok(path.rsplit('\\').next().unwrap_or_default().to_string())
    }

    /// Set it to Realtime if it belongs to one of the accounts and Windows
    /// does not need it.
    fn set_realtime(&self, accounts: &[String]) -> Result<(), u32> {
        let mut critical = BOOL::default();
        // SAFETY: The handle may be queried and `critical` is writable.
        unsafe { IsProcessCritical(self.0, &mut critical) }.map_err(code)?;
        let needed = checked_name(&self.file_name()?) == Err(Refused::NeededByWindows);
        let account = account::of_process(self.0)?;
        if critical.as_bool() || needed || !accounts.contains(&account) {
            return Err(ERROR_ACCESS_DENIED.0);
        }
        // SAFETY: The handle may be changed and queried.
        unsafe {
            let before = GetPriorityClass(self.0);
            SetPriorityClass(self.0, REALTIME_PRIORITY_CLASS).map_err(code)?;
            // Without the right for it, Windows sets High and says nothing.
            if GetPriorityClass(self.0) != REALTIME_PRIORITY_CLASS.0 {
                let before = windows::Win32::System::Threading::PROCESS_CREATION_FLAGS(before);
                let _ = SetPriorityClass(self.0, before);
                return Err(ERROR_PRIVILEGE_NOT_HELD.0);
            }
        }
        Ok(())
    }
}

/// Realtime for one process of `account`, until it closes.
pub fn set_realtime_once(pid: u32, start_time_100ns: u64, account: &str) -> Result<(), u32> {
    let process = Process::open(pid)?;
    // Windows uses process IDs again.
    if process.start_time()? != start_time_100ns {
        return Err(ERROR_NOT_FOUND.0);
    }
    process.set_realtime(&[account.to_string()])
}

/// The ID and file name of everything that runs.
fn running() -> Vec<(u32, String)> {
    let mut all = Vec::new();
    // SAFETY: The snapshot is closed once, and the entry has its size set.
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return all;
        };
        let snapshot = Process(snapshot);
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(snapshot.0, &mut entry).is_ok();
        while more {
            let name = &entry.szExeFile;
            let end = name.iter().position(|c| *c == 0).unwrap_or(name.len());
            all.push((
                entry.th32ProcessID,
                String::from_utf16_lossy(&name[..end]).to_lowercase(),
            ));
            more = Process32NextW(snapshot.0, &mut entry).is_ok();
        }
    }
    all
}

/// Sets programs with a permanent Realtime to it, once each time they start.
/// Someone who lowers it afterwards is not overruled.
#[derive(Default)]
pub struct Watch {
    /// Start time by process ID, and whether it is Realtime because of us.
    seen: HashMap<u32, (u64, bool)>,
}

impl Watch {
    /// Look once. `before_first` runs before the first program is changed.
    pub fn look(
        &mut self,
        choices: &Choices,
        accounts: &[String],
        mut before_first: impl FnMut() -> Result<(), u32>,
    ) {
        let wanted = |name: &str| choices.get(name) == Some(&Priority::Realtime);
        let mut seen = HashMap::new();
        for (pid, name) in running() {
            if !wanted(&name) {
                // Not wanted anymore, but maybe still running as Realtime.
                if let Some(known) = self.seen.get(&pid).filter(|known| known.1) {
                    seen.insert(pid, *known);
                }
                continue;
            }
            let Ok(process) = Process::open(pid) else {
                continue;
            };
            let Ok(start) = process.start_time() else {
                continue;
            };
            let known = self.seen.get(&pid).filter(|known| known.0 == start);
            let entry = known.copied().unwrap_or_else(|| {
                let set = before_first().and_then(|()| process.set_realtime(accounts));
                (start, set.is_ok())
            });
            seen.insert(pid, entry);
        }
        self.seen = seen;
    }

    /// Whether a program runs as Realtime because of a permanent choice.
    pub fn any(&self) -> bool {
        self.seen.values().any(|(_, set)| *set)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_process_is_among_the_running_ones() {
        let own = Process::open(std::process::id()).unwrap();
        let name = own.file_name().unwrap().to_lowercase();
        assert!(running().contains(&(std::process::id(), name)));
    }

    #[test]
    fn realtime_is_refused_for_others_and_for_a_process_id_used_again() {
        let pid = std::process::id();
        let start = Process::open(pid).unwrap().start_time().unwrap();
        let own = account::own().unwrap();
        let other = "S-1-5-21-1-2-3-1001";
        assert_eq!(
            set_realtime_once(pid, start + 1, &own),
            Err(ERROR_NOT_FOUND.0)
        );
        assert_eq!(
            set_realtime_once(pid, start, other),
            Err(ERROR_ACCESS_DENIED.0)
        );
        // SAFETY: Asks about this process.
        let class =
            unsafe { GetPriorityClass(windows::Win32::System::Threading::GetCurrentProcess()) };
        assert_ne!(class, REALTIME_PRIORITY_CLASS.0);
    }

    #[test]
    fn a_program_is_tried_once_each_time_it_starts() {
        let own = Process::open(std::process::id()).unwrap();
        let name = own.file_name().unwrap().to_lowercase();
        let choices = Choices::from([(name, Priority::Realtime)]);
        let mut watch = Watch::default();
        let mut tries = 0;
        for _ in 0..3 {
            // Refusing here keeps the test itself from becoming Realtime.
            watch.look(&choices, &[], || {
                tries += 1;
                Err(1)
            });
        }
        assert_eq!(tries, 1);
        assert!(!watch.any());
        watch.look(&Choices::new(), &[], || Ok(()));
        assert!(watch.seen.is_empty());
    }
}
