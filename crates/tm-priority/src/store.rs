//! The choices in the registry: Oxet's own list, and the setting Windows reads
//! when a program starts.

use std::collections::BTreeMap;

use tm_core::Priority;
use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, ERROR_NOT_ENOUGH_QUOTA, WIN32_ERROR,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, REG_DWORD, REG_OPTION_NON_VOLATILE,
    REG_SAM_FLAGS, REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegDeleteKeyW, RegDeleteTreeW,
    RegDeleteValueW, RegEnumValueW, RegFlushKey, RegOpenKeyExW, RegQueryInfoKeyW, RegQueryValueExW,
    RegSetValueExW,
};
use windows::core::{PCWSTR, PWSTR};

use crate::rules::{checked_name, saved_class};

const START_OPTIONS: &str =
    r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options";
const OWN: &str = r"SOFTWARE\Oxet\Priority Helper";
/// The one value Oxet writes there. Others can start a different program.
const START_PRIORITY: &str = "CpuPriorityClass";
/// Set while a program runs as Realtime because of a permanent choice.
const REALTIME_RUNS: &str = "RealtimeRuns";
const PAUSED: &str = "RealtimePaused";
/// More than anyone picks by hand.
const MAX_CHOICES: usize = 256;

pub type Choices = BTreeMap<String, Priority>;

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn check(result: WIN32_ERROR) -> Result<(), u32> {
    if result.0 == 0 { Ok(()) } else { Err(result.0) }
}

/// Not being there is fine when it has to go anyway.
fn gone(result: Result<(), u32>) -> Result<(), u32> {
    result.or_else(|error| {
        if error == ERROR_FILE_NOT_FOUND.0 {
            Ok(())
        } else {
            Err(error)
        }
    })
}

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: Opened by this module and closed once.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

impl Key {
    fn open(root: HKEY, path: &str, access: REG_SAM_FLAGS) -> Result<Self, u32> {
        let mut key = HKEY::default();
        // SAFETY: The path is NUL-terminated and `key` is writable.
        check(unsafe { RegOpenKeyExW(root, PCWSTR(wide(path).as_ptr()), None, access, &mut key) })?;
        Ok(Self(key))
    }

    fn create(root: HKEY, path: &str) -> Result<Self, u32> {
        let mut key = HKEY::default();
        // SAFETY: The path is NUL-terminated and `key` is writable.
        check(unsafe {
            RegCreateKeyExW(
                root,
                PCWSTR(wide(path).as_ptr()),
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_READ | KEY_WRITE,
                None,
                &mut key,
                None,
            )
        })?;
        Ok(Self(key))
    }

    /// The number, `None` if there is no such value. A value of another kind
    /// is an error, because it is not ours to change.
    fn number(&self, name: &str) -> Result<Option<u32>, u32> {
        let mut bytes = [0u8; 4];
        let mut length = 4u32;
        let mut kind = REG_VALUE_TYPE::default();
        // SAFETY: The buffer has the length given and all pointers are live.
        let result = unsafe {
            RegQueryValueExW(
                self.0,
                PCWSTR(wide(name).as_ptr()),
                None,
                Some(&mut kind),
                Some(bytes.as_mut_ptr()),
                Some(&mut length),
            )
        };
        match check(result) {
            Ok(()) if kind == REG_DWORD && length == 4 => Ok(Some(u32::from_le_bytes(bytes))),
            Ok(()) => Err(ERROR_ALREADY_EXISTS.0),
            Err(error) if error == ERROR_FILE_NOT_FOUND.0 => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn set(&self, name: &str, number: u32) -> Result<(), u32> {
        let bytes = number.to_le_bytes();
        // SAFETY: The name is NUL-terminated and the key is open for writing.
        check(unsafe {
            RegSetValueExW(
                self.0,
                PCWSTR(wide(name).as_ptr()),
                None,
                REG_DWORD,
                Some(&bytes),
            )
        })
    }

    fn clear(&self, name: &str) -> Result<(), u32> {
        // SAFETY: The name is NUL-terminated and the key is open for writing.
        gone(check(unsafe {
            RegDeleteValueW(self.0, PCWSTR(wide(name).as_ptr()))
        }))
    }

    fn names(&self) -> Vec<String> {
        let mut names = Vec::new();
        // The longest name of a value, and its end.
        let mut buffer = vec![0u16; 16_384];
        for index in 0.. {
            let mut length = buffer.len() as u32;
            // SAFETY: The buffer has the length given.
            let result = unsafe {
                RegEnumValueW(
                    self.0,
                    index,
                    Some(PWSTR(buffer.as_mut_ptr())),
                    &mut length,
                    None,
                    None,
                    None,
                    None,
                )
            };
            if check(result).is_err() {
                break;
            }
            names.push(String::from_utf16_lossy(&buffer[..length as usize]));
        }
        names
    }

    fn is_empty(&self) -> bool {
        let (mut keys, mut values) = (1u32, 1u32);
        // SAFETY: Both counters are writable; the rest is not asked for.
        let result = unsafe {
            RegQueryInfoKeyW(
                self.0,
                None,
                None,
                None,
                Some(&mut keys),
                None,
                None,
                Some(&mut values),
                None,
                None,
                None,
                None,
            )
        };
        check(result).is_ok() && keys == 0 && values == 0
    }
}

pub struct Store {
    root: HKEY,
    start_options: String,
    own: String,
}

// SAFETY: The root is one of the fixed keys Windows has for every thread.
unsafe impl Send for Store {}
// SAFETY: As above.
unsafe impl Sync for Store {}

impl Store {
    /// The real one. Everyone can read it, only administrators can change it.
    pub fn system() -> Self {
        Self {
            root: HKEY_LOCAL_MACHINE,
            start_options: START_OPTIONS.into(),
            own: OWN.into(),
        }
    }

    fn own_key(&self, name: &str) -> String {
        format!(r"{}\{name}", self.own)
    }

    fn read(&self, path: &str) -> Option<Key> {
        Key::open(self.root, path, KEY_READ).ok()
    }

    fn flag(&self, name: &str) -> bool {
        self.read(&self.own)
            .is_some_and(|key| matches!(key.number(name), Ok(Some(1))))
    }

    fn set_flag(&self, name: &str, on: bool) -> Result<(), u32> {
        if !on {
            return match Key::open(self.root, &self.own, KEY_WRITE) {
                Ok(key) => key.clear(name),
                Err(error) => gone(Err(error)),
            };
        }
        let key = Key::create(self.root, &self.own)?;
        key.set(name, 1)?;
        // It has to be on the disk before the PC can freeze.
        // SAFETY: The key is open.
        check(unsafe { RegFlushKey(key.0) })
    }

    pub fn accounts(&self) -> Vec<String> {
        self.read(&self.own_key("Accounts"))
            .map(|key| key.names())
            .unwrap_or_default()
            .into_iter()
            .filter(|account| tm_service::account::is_person(account))
            .collect()
    }

    pub fn add_account(&self, account: &str) -> Result<(), u32> {
        Key::create(self.root, &self.own_key("Accounts"))?.set(account, 1)
    }

    pub fn choices(&self) -> Choices {
        let Some(key) = self.read(&self.own_key("Choices")) else {
            return Choices::new();
        };
        key.names()
            .into_iter()
            .filter_map(|name| {
                let class = key.number(&name).ok()??;
                Some((checked_name(&name).ok()?, Priority::from_class(class)?))
            })
            .collect()
    }

    /// Whether something has to be there when a program starts.
    pub fn waits_for_programs(&self) -> bool {
        !self.paused() && self.choices().values().any(|p| *p == Priority::Realtime)
    }

    fn start_path(&self, name: &str) -> String {
        format!(r"{}\{name}", self.start_options)
    }

    fn start_class(&self, name: &str) -> Result<Option<u32>, u32> {
        let path = format!(r"{}\PerfOptions", self.start_path(name));
        match Key::open(self.root, &path, KEY_READ) {
            Ok(key) => key.number(START_PRIORITY),
            Err(error) => gone(Err(error)).map(|()| None),
        }
    }

    /// Take our value away, and the keys around it if nothing else is there.
    fn clear_start_class(&self, name: &str) -> Result<(), u32> {
        let program = self.start_path(name);
        let options = format!(r"{program}\PerfOptions");
        match Key::open(self.root, &options, KEY_READ | KEY_WRITE) {
            Ok(key) => key.clear(START_PRIORITY)?,
            Err(error) => gone(Err(error))?,
        }
        for path in [options, program] {
            let empty = self.read(&path).is_some_and(|key| key.is_empty());
            if !empty {
                break;
            }
            // SAFETY: The path is NUL-terminated. Windows refuses to delete a
            // key that has keys inside.
            gone(check(unsafe {
                RegDeleteKeyW(self.root, PCWSTR(wide(&path).as_ptr()))
            }))?;
        }
        Ok(())
    }

    /// Keep a priority. `name` has gone through `checked_name`.
    pub fn set(&self, name: &str, priority: Priority) -> Result<(), u32> {
        let choices = self.choices();
        let before = choices.get(name).copied();
        let there = self.start_class(name)?;
        if there.is_some() && there != before.and_then(saved_class) {
            return Err(ERROR_ALREADY_EXISTS.0);
        }
        if before.is_none() && choices.len() >= MAX_CHOICES {
            return Err(ERROR_NOT_ENOUGH_QUOTA.0);
        }
        // Windows' part first goes away, so what is there always matches a
        // choice in the list, also if something fails on the way.
        self.clear_start_class(name)?;
        let list = Key::create(self.root, &self.own_key("Choices"))?;
        list.set(name, priority.class())?;
        if let Some(class) = saved_class(priority) {
            let path = format!(r"{}\PerfOptions", self.start_path(name));
            let saved =
                Key::create(self.root, &path).and_then(|key| key.set(START_PRIORITY, class));
            if let Err(error) = saved {
                let _ = self.clear_start_class(name);
                let _ = list.clear(name);
                return Err(error);
            }
        }
        Ok(())
    }

    /// Forget a choice. A value someone else changed since then stays.
    pub fn remove(&self, name: &str) -> Result<(), u32> {
        let Some(priority) = self.choices().get(name).copied() else {
            return Ok(());
        };
        let ours = saved_class(priority);
        if ours.is_some() && matches!(self.start_class(name), Ok(there) if there == ours) {
            self.clear_start_class(name)?;
        }
        Key::open(self.root, &self.own_key("Choices"), KEY_WRITE)?.clear(name)
    }

    pub fn remove_everything(&self) -> Result<(), u32> {
        for name in self.choices().keys() {
            self.remove(name)?;
        }
        // SAFETY: The path is NUL-terminated and belongs to Oxet alone.
        gone(check(unsafe {
            RegDeleteTreeW(self.root, PCWSTR(wide(&self.own).as_ptr()))
        }))?;
        if let Some((parent, _)) = self.own.rsplit_once('\\')
            && self.read(parent).is_some_and(|key| key.is_empty())
        {
            // SAFETY: As above; the key is empty.
            let _ = unsafe { RegDeleteKeyW(self.root, PCWSTR(wide(parent).as_ptr())) };
        }
        Ok(())
    }

    /// Whether the permanent Realtime choices wait for the person's word.
    pub fn paused(&self) -> bool {
        self.flag(PAUSED)
    }

    pub fn resume(&self) -> Result<(), u32> {
        self.set_flag(PAUSED, false)
    }

    pub fn note_realtime(&self, runs: bool) -> Result<(), u32> {
        self.set_flag(REALTIME_RUNS, runs)
    }

    /// Call when the service starts. If the last time ended while a program
    /// ran as Realtime, the PC may have frozen, so do not do it again.
    pub fn pause_after_a_cut(&self) -> Result<(), u32> {
        if self.flag(REALTIME_RUNS) {
            self.set_flag(PAUSED, true)?;
            self.note_realtime(false)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Registry::HKEY_CURRENT_USER;

    /// A place of its own in the part of the registry a user can change.
    struct Place(Store, String);

    impl Place {
        fn new(test: &str) -> Self {
            let base = format!(r"Software\OxetTest-{}-{test}", std::process::id());
            let store = Store {
                root: HKEY_CURRENT_USER,
                start_options: format!(r"{base}\Start"),
                own: format!(r"{base}\Oxet\Helper"),
            };
            Self(store, base)
        }

        fn has(&self, path: &str) -> bool {
            self.0.read(&format!(r"{}\{path}", self.1)).is_some()
        }

        fn write(&self, path: &str, name: &str, number: u32) {
            let path = format!(r"{}\{path}", self.1);
            let key = Key::create(HKEY_CURRENT_USER, &path).unwrap();
            key.set(name, number).unwrap();
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            // SAFETY: Only the place this test made.
            let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(wide(&self.1).as_ptr())) };
        }
    }

    #[test]
    fn a_choice_is_saved_for_windows_and_leaves_nothing_behind() {
        let place = Place::new("trip");
        let store = &place.0;
        store.set("game.exe", Priority::High).unwrap();
        assert_eq!(store.start_class("game.exe"), Ok(Some(3)));
        store.set("game.exe", Priority::Low).unwrap();
        assert_eq!(store.start_class("game.exe"), Ok(Some(1)));
        assert_eq!(
            store.choices(),
            Choices::from([("game.exe".into(), Priority::Low)])
        );
        assert!(!store.waits_for_programs());
        store.remove("game.exe").unwrap();
        assert!(store.choices().is_empty());
        assert!(!place.has(r"Start\game.exe"));
        // Again is fine.
        store.remove("game.exe").unwrap();
    }

    #[test]
    fn realtime_is_only_in_the_own_list() {
        let place = Place::new("realtime");
        let store = &place.0;
        store.set("game.exe", Priority::High).unwrap();
        store.set("game.exe", Priority::Realtime).unwrap();
        assert_eq!(store.start_class("game.exe"), Ok(None));
        assert!(!place.has(r"Start\game.exe"));
        assert!(store.waits_for_programs());
        store.set("game.exe", Priority::High).unwrap();
        assert_eq!(store.start_class("game.exe"), Ok(Some(3)));
        assert!(!store.waits_for_programs());
    }

    #[test]
    fn what_others_set_stays() {
        let place = Place::new("others");
        let store = &place.0;
        place.write(r"Start\theirs.exe\PerfOptions", START_PRIORITY, 5);
        let taken = Err(ERROR_ALREADY_EXISTS.0);
        for priority in [Priority::High, Priority::Realtime, Priority::BelowNormal] {
            assert_eq!(store.set("theirs.exe", priority), taken);
        }
        assert!(store.choices().is_empty());

        // Changed by someone after Oxet set it.
        store.set("ours.exe", Priority::High).unwrap();
        place.write(r"Start\ours.exe\PerfOptions", START_PRIORITY, 6);
        assert_eq!(store.set("ours.exe", Priority::Low), taken);
        store.remove("ours.exe").unwrap();
        assert_eq!(store.start_class("ours.exe"), Ok(Some(6)));

        // Another value beside it.
        place.write(r"Start\both.exe", "Other", 1);
        store.set("both.exe", Priority::High).unwrap();
        store.remove("both.exe").unwrap();
        assert!(place.has(r"Start\both.exe"));
        assert!(!place.has(r"Start\both.exe\PerfOptions"));
        assert_eq!(store.start_class("theirs.exe"), Ok(Some(5)));
    }

    #[test]
    fn removing_the_helper_takes_only_its_own_choices() {
        let place = Place::new("everything");
        let store = &place.0;
        place.write(r"Start\theirs.exe\PerfOptions", START_PRIORITY, 5);
        store.add_account("S-1-5-21-1-2-3-1001").unwrap();
        store.add_account("not an account").unwrap();
        assert_eq!(store.accounts(), ["S-1-5-21-1-2-3-1001"]);
        store.set("a.exe", Priority::High).unwrap();
        store.set("b.exe", Priority::Realtime).unwrap();
        store.remove_everything().unwrap();
        assert!(!place.has("Oxet"));
        assert!(!place.has(r"Start\a.exe"));
        assert_eq!(store.start_class("theirs.exe"), Ok(Some(5)));
        store.remove_everything().unwrap();
    }

    #[test]
    fn a_cut_while_realtime_ran_pauses_it() {
        let place = Place::new("cut");
        let store = &place.0;
        store.set("game.exe", Priority::Realtime).unwrap();
        // Ended properly.
        store.note_realtime(true).unwrap();
        store.note_realtime(false).unwrap();
        store.pause_after_a_cut().unwrap();
        assert!(!store.paused());
        // Cut off.
        store.note_realtime(true).unwrap();
        store.pause_after_a_cut().unwrap();
        assert!(store.paused());
        assert!(!store.waits_for_programs());
        assert_eq!(store.choices().len(), 1);
        // Stays paused at the next start, until someone says so.
        store.pause_after_a_cut().unwrap();
        assert!(store.paused());
        store.resume().unwrap();
        assert!(store.waits_for_programs());
    }

    #[test]
    fn the_list_cannot_grow_without_end() {
        let place = Place::new("many");
        let store = &place.0;
        for index in 0..MAX_CHOICES as u32 {
            place.write(r"Oxet\Helper\Choices", &format!("p{index}.exe"), 0x80);
        }
        let full = Err(ERROR_NOT_ENOUGH_QUOTA.0);
        assert_eq!(store.set("one-more.exe", Priority::Realtime), full);
        assert_eq!(store.set("p1.exe", Priority::Realtime), Ok(()));
    }
}
