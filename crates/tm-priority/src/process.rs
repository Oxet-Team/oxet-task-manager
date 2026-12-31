//! Running programs: finding them, and setting them to Realtime.

use std::collections::HashMap;
use std::mem::size_of;

use tm_core::Priority;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_NOT_FOUND, ERROR_PRIVILEGE_NOT_HELD, FILETIME, HANDLE,
};
use windows::Win32::System::ProcessStatus::K32EnumProcesses;
use windows::Win32::System::Threading::{
    GetPriorityClass, GetProcessTimes, IsProcessCritical, OpenProcess, PROCESS_ACCESS_RIGHTS,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION,
    QueryFullProcessImageNameW, REALTIME_PRIORITY_CLASS, SetPriorityClass,
};
use windows::core::{BOOL, PWSTR};

use tm_service::{account, code};

use crate::rules::{Refused, checked_name};
use crate::store::Choices;

/// What changing a process needs.
const CHANGE: PROCESS_ACCESS_RIGHTS =
    PROCESS_ACCESS_RIGHTS(PROCESS_SET_INFORMATION.0 | PROCESS_QUERY_LIMITED_INFORMATION.0);

struct Process(HANDLE);

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: Opened by this module and closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

impl Process {
    fn open(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> Result<Self, u32> {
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
    let process = Process::open(pid, CHANGE)?;
    // Windows uses process IDs again.
    if process.start_time()? != start_time_100ns {
        return Err(ERROR_NOT_FOUND.0);
    }
    process.set_realtime(&[account.to_string()])
}

/// The IDs of everything that runs.
fn running() -> Vec<u32> {
    let mut ids = vec![0u32; 1024];
    loop {
        let size = (ids.len() * size_of::<u32>()) as u32;
        let mut used = 0u32;
        // SAFETY: The buffer has the size given and `used` is writable.
        if !unsafe { K32EnumProcesses(ids.as_mut_ptr(), size, &mut used) }.as_bool() {
            return Vec::new();
        }
        // A full buffer may have left some out.
        if used < size {
            ids.truncate(used as usize / size_of::<u32>());
            return ids;
        }
        ids.resize(ids.len() * 2, 0);
    }
}

/// File names by process ID, in lower case. Asking Windows for all names each
/// second costs far more than asking for the IDs, so each is asked for once.
#[derive(Default)]
struct Names {
    known: HashMap<u32, Option<String>>,
    looks: u32,
}

impl Names {
    /// Windows can use an ID again between two looks, so all names are asked
    /// for again after this many.
    const LOOKS: u32 = 30;

    fn look(&mut self, ids: &[u32]) {
        if self.looks == 0 {
            self.known.clear();
            self.looks = Self::LOOKS;
        }
        self.looks -= 1;
        let mut before = std::mem::take(&mut self.known);
        for id in ids {
            let name = before.remove(id).unwrap_or_else(|| {
                let process = Process::open(*id, PROCESS_QUERY_LIMITED_INFORMATION).ok()?;
                Some(process.file_name().ok()?.to_lowercase())
            });
            self.known.insert(*id, name);
        }
    }

    fn all(&self) -> impl Iterator<Item = (u32, &str)> {
        self.known
            .iter()
            .filter_map(|(id, name)| Some((*id, name.as_deref()?)))
    }
}

/// Sets programs with a permanent Realtime to it, once each time they start.
/// Someone who lowers it afterwards is not overruled.
#[derive(Default)]
pub struct Watch {
    /// Start time by process ID, and whether it is Realtime because of us.
    seen: HashMap<u32, (u64, bool)>,
    names: Names,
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
        self.names.look(&running());
        for (pid, name) in self.names.all() {
            if !wanted(name) {
                // Not wanted anymore, but maybe still running as Realtime.
                if let Some(known) = self.seen.get(&pid).filter(|known| known.1) {
                    seen.insert(pid, *known);
                }
                continue;
            }
            let Ok(process) = Process::open(pid, CHANGE) else {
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
        let own = Process::open(std::process::id(), CHANGE).unwrap();
        let name = own.file_name().unwrap().to_lowercase();
        let mut names = Names::default();
        names.look(&running());
        let found = names.all().find(|(id, _)| *id == std::process::id());
        assert_eq!(found, Some((std::process::id(), name.as_str())));
    }

    #[test]
    fn a_name_is_asked_for_once_and_again_after_a_while() {
        let id = std::process::id();
        let mut names = Names::default();
        names.look(&[id]);
        names.known.insert(id, Some("old.exe".into()));
        for _ in 1..Names::LOOKS {
            names.look(&[id]);
            assert_eq!(names.all().next(), Some((id, "old.exe")));
        }
        names.look(&[id]);
        assert_ne!(names.all().next(), Some((id, "old.exe")));
        // What closed is forgotten at once.
        names.look(&[]);
        assert_eq!(names.all().count(), 0);
    }

    #[test]
    fn realtime_is_refused_for_others_and_for_a_process_id_used_again() {
        let pid = std::process::id();
        let start = Process::open(pid, CHANGE).unwrap().start_time().unwrap();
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
        let own = Process::open(std::process::id(), CHANGE).unwrap();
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
