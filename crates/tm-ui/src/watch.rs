//! Waits for changes in a folder. Windows wakes the thread, so nothing is
//! looked at while nothing happens.

use std::path::Path;

#[cfg(windows)]
pub(crate) use on_windows::Watcher;

#[cfg(windows)]
mod on_windows {
    use super::Path;
    use std::os::windows::ffi::OsStrExt;
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};

    use flume::Sender;
    use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows::Win32::Storage::FileSystem::{
        FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
        FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification,
    };
    use windows::Win32::System::Threading::{
        CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects,
    };
    use windows::core::PCWSTR;

    /// Programs write a file in several steps. It is quiet for this long
    /// before anyone looks.
    const QUIET: Duration = Duration::from_millis(250);
    /// Someone is told by then, even if the changes never stop.
    const LONGEST: Duration = Duration::from_secs(2);

    /// A handle another thread may use. Both sides only wait on it or set it.
    #[derive(Clone, Copy)]
    struct Shared(HANDLE);
    // SAFETY: Windows allows events and change notifications in any thread.
    unsafe impl Send for Shared {}

    /// Sends a message after each round of changes, until it is dropped.
    pub(crate) struct Watcher {
        stop: Shared,
        thread: Option<JoinHandle<()>>,
    }

    impl Watcher {
        /// Watch a folder and everything in it. The error is the one from
        /// Windows.
        pub(crate) fn start(folder: &Path, changes: Sender<()>) -> Result<Self, u32> {
            let code = |error: windows::core::Error| error.code().0 as u32 & 0xFFFF;
            let path: Vec<u16> = folder.as_os_str().encode_wide().chain(Some(0)).collect();
            // SAFETY: `path` is NUL-terminated and outlives the call.
            let change = unsafe {
                FindFirstChangeNotificationW(
                    PCWSTR(path.as_ptr()),
                    true,
                    FILE_NOTIFY_CHANGE_FILE_NAME
                        | FILE_NOTIFY_CHANGE_LAST_WRITE
                        | FILE_NOTIFY_CHANGE_SIZE,
                )
            }
            .map(Shared)
            .map_err(code)?;
            // SAFETY: No pointers are passed.
            let stop = match unsafe { CreateEventW(None, true, false, PCWSTR::null()) } {
                Ok(stop) => Shared(stop),
                Err(error) => {
                    // SAFETY: Made above and closed once.
                    let _ = unsafe { FindCloseChangeNotification(change.0) };
                    return Err(code(error));
                }
            };
            let thread = std::thread::Builder::new()
                .name("tm-files".into())
                .spawn(move || {
                    // Take the whole values, not only the handles in them.
                    let (change, stop) = (change, stop);
                    wait(change, stop, &changes);
                    // SAFETY: Only this thread uses it, and closes it once.
                    let _ = unsafe { FindCloseChangeNotification(change.0) };
                });
            match thread {
                Ok(thread) => Ok(Self {
                    stop,
                    thread: Some(thread),
                }),
                Err(error) => {
                    // SAFETY: Made above, and no thread uses them.
                    unsafe {
                        let _ = FindCloseChangeNotification(change.0);
                        let _ = CloseHandle(stop.0);
                    }
                    Err(error.raw_os_error().unwrap_or_default() as u32)
                }
            }
        }
    }

    impl Drop for Watcher {
        fn drop(&mut self) {
            // SAFETY: The event is live until it is closed below, after the
            // thread has ended.
            let _ = unsafe { SetEvent(self.stop.0) };
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
            // SAFETY: Nothing uses it any more.
            let _ = unsafe { CloseHandle(self.stop.0) };
        }
    }

    fn wait(change: Shared, stop: Shared, changes: &Sender<()>) {
        let handles = [stop.0, change.0];
        let next = |time: u32| {
            // SAFETY: Both handles are live while this thread runs.
            unsafe { WaitForMultipleObjects(&handles, false, time) }
        };
        let mut since: Option<Instant> = None;
        loop {
            let time = since.map_or(INFINITE, |_| QUIET.as_millis() as u32);
            let result = next(time);
            if result.0 == WAIT_OBJECT_0.0 + 1 {
                since.get_or_insert_with(Instant::now);
                // SAFETY: The handle is live.
                if unsafe { FindNextChangeNotification(change.0) }.is_err() {
                    return;
                }
            } else if result != WAIT_TIMEOUT {
                return; // Asked to stop, or the folder is gone.
            }
            let done = result == WAIT_TIMEOUT || since.is_some_and(|at| at.elapsed() > LONGEST);
            if done && since.take().is_some() && changes.send(()).is_err() {
                return;
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::command_store::tests::Folder;

        #[test]
        fn a_round_of_changes_is_one_message() {
            let folder = Folder::new("watch");
            let below = folder.0.join("layouts");
            std::fs::create_dir_all(&below).unwrap();
            let (sender, changes) = flume::unbounded();
            let watcher = Watcher::start(&folder.0, sender).unwrap();
            let wait = Duration::from_secs(5);
            assert!(changes.recv_timeout(QUIET * 2).is_err(), "nothing happened");
            for part in ["{", "{ \"a\"", "{ \"a\": 1 }"] {
                std::fs::write(below.join("a.json"), part).unwrap();
                std::thread::sleep(QUIET / 5);
            }
            changes.recv_timeout(wait).unwrap();
            assert!(changes.recv_timeout(QUIET * 2).is_err(), "only one");
            std::fs::remove_file(below.join("a.json")).unwrap();
            changes.recv_timeout(wait).unwrap();
            // It ends at once, and says nothing afterwards.
            let before = Instant::now();
            drop(watcher);
            assert!(before.elapsed() < Duration::from_secs(1));
            std::fs::write(folder.0.join("b.json"), "").unwrap();
            assert!(changes.recv_timeout(QUIET * 2).is_err());
        }

        #[test]
        fn a_missing_folder_is_an_error() {
            let (sender, _changes) = flume::unbounded();
            assert!(Watcher::start(Path::new(r"C:\no\such folder"), sender).is_err());
        }
    }
}
