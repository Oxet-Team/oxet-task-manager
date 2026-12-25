//! The pipe between Oxet and the service.
//!
//! The service trusts nothing it receives: a client can only ask for the
//! totals. Oxet trusts the answer only from the service's own process, and
//! never waits for it longer than a second.

use std::mem::size_of;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED,
    ERROR_REVISION_MISMATCH, GENERIC_READ, GetLastError, HANDLE, HLOCAL, LocalFree, WAIT_OBJECT_0,
};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_FLAGS_AND_ATTRIBUTES,
    FILE_SHARE_NONE, FILE_WRITE_DATA, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile,
    SECURITY_ANONYMOUS, SECURITY_SQOS_PRESENT, WriteFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeServerProcessId,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::core::PCWSTR;

use crate::Totals;
use crate::protocol::{ENTRY_LEN, HEADER_LEN, MAGIC, decode_entries, decode_header, encode};

pub const PIPE_NAME: &str = r"\\.\pipe\OxetNetworkHelper";
/// SYSTEM owns the pipe. People signed in at this PC can read and write it,
/// but 0x12019b leaves out creating another instance of it.
const PIPE_SDDL: &str = "D:P(A;;GA;;;SY)(A;;0x12019b;;;IU)";
/// Oxet needs one connection; the rest is for other signed-in users.
const MAX_CLIENTS: u32 = 8;
const PATIENCE: Duration = Duration::from_secs(1);

/// A Windows handle that closes itself.
struct Owned(HANDLE);

// SAFETY: Pipe and event handles may be used from any thread.
unsafe impl Send for Owned {}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: The handle was opened by this module and is closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

pub(crate) fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn code(error: windows::core::Error) -> u32 {
    error.code().0 as u32 & 0xFFFF
}

/// Answers clients until the process ends.
pub struct Server {
    clients: Arc<AtomicU32>,
}

impl Server {
    /// Open the pipe and answer on background threads. Fails when something
    /// else already uses the name.
    pub fn start(
        name: &str,
        sddl: Option<&str>,
        answer: impl Fn() -> Result<Totals, u32> + Send + Sync + 'static,
    ) -> Result<Self, u32> {
        let clients = Arc::new(AtomicU32::new(0));
        let name = wide(name);
        let sddl = sddl.map(str::to_string);
        let answer = Arc::new(answer);
        let mut next = create_instance(&name, sddl.as_deref(), true)?;
        let connected = clients.clone();
        thread::Builder::new()
            .name("net-accept".into())
            .spawn(move || {
                loop {
                    let ready = wait_for_client(&next);
                    // Open the next one first, so the name is never free.
                    let following = loop {
                        match create_instance(&name, sddl.as_deref(), false) {
                            Ok(pipe) => break pipe,
                            Err(_) => thread::sleep(Duration::from_millis(250)),
                        }
                    };
                    let pipe = std::mem::replace(&mut next, following);
                    if !ready {
                        continue;
                    }
                    connected.fetch_add(1, Ordering::AcqRel);
                    let (answer, done) = (answer.clone(), connected.clone());
                    let served =
                        thread::Builder::new()
                            .name("net-client".into())
                            .spawn(move || {
                                serve(&pipe, &*answer);
                                done.fetch_sub(1, Ordering::AcqRel);
                            });
                    if served.is_err() {
                        connected.fetch_sub(1, Ordering::AcqRel);
                    }
                }
            })
            .map_err(|_| 1u32)?;
        Ok(Self { clients })
    }

    pub fn start_service_pipe(
        answer: impl Fn() -> Result<Totals, u32> + Send + Sync + 'static,
    ) -> Result<Self, u32> {
        Self::start(PIPE_NAME, Some(PIPE_SDDL), answer)
    }

    pub fn clients(&self) -> u32 {
        self.clients.load(Ordering::Acquire)
    }
}

fn create_instance(name: &[u16], sddl: Option<&str>, first: bool) -> Result<Owned, u32> {
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    if let Some(sddl) = sddl {
        let sddl = wide(sddl);
        // SAFETY: `sddl` is NUL-terminated and `descriptor` is writable.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(sddl.as_ptr()),
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )
        }
        .map_err(code)?;
    }
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: false.into(),
    };
    let mut open_mode = PIPE_ACCESS_DUPLEX;
    if first {
        open_mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
    }
    // SAFETY: The name is NUL-terminated and the attributes outlive the call.
    let pipe = unsafe {
        CreateNamedPipeW(
            PCWSTR(name.as_ptr()),
            open_mode,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            MAX_CLIENTS,
            16 * 1024,
            64,
            0,
            Some(&attributes),
        )
    };
    // SAFETY: Reads this thread's last error, set by the call above.
    let error = unsafe { GetLastError() };
    if !descriptor.0.is_null() {
        // SAFETY: Allocated by the conversion above and freed once.
        unsafe { LocalFree(Some(HLOCAL(descriptor.0))) };
    }
    if pipe.is_invalid() {
        Err(error.0)
    } else {
        Ok(Owned(pipe))
    }
}

fn wait_for_client(pipe: &Owned) -> bool {
    // SAFETY: `pipe` is a live server handle opened for blocking use.
    match unsafe { ConnectNamedPipe(pipe.0, None) } {
        Ok(()) => true,
        Err(error) => code(error) == ERROR_PIPE_CONNECTED.0,
    }
}

/// Answer every request on a connection until it closes or says anything
/// other than the one request there is.
fn serve(pipe: &Owned, answer: &(impl Fn() -> Result<Totals, u32> + ?Sized)) {
    let mut request = [0u8; MAGIC.len()];
    while read_blocking(pipe, &mut request) && request == MAGIC {
        let bytes = match answer() {
            Ok(totals) => encode(0, &totals),
            Err(error) => encode(error.max(1), &Totals::new()),
        };
        if !write_blocking(pipe, &bytes) {
            break;
        }
    }
    // SAFETY: `pipe` is a live server handle.
    let _ = unsafe { DisconnectNamedPipe(pipe.0) };
}

fn read_blocking(pipe: &Owned, buffer: &mut [u8]) -> bool {
    let mut filled = 0;
    while filled < buffer.len() {
        let mut read = 0u32;
        // SAFETY: The buffer and counter are valid for the call.
        let result =
            unsafe { ReadFile(pipe.0, Some(&mut buffer[filled..]), Some(&mut read), None) };
        if result.is_err() || read == 0 {
            return false;
        }
        filled += read as usize;
    }
    true
}

fn write_blocking(pipe: &Owned, mut bytes: &[u8]) -> bool {
    while !bytes.is_empty() {
        let mut written = 0u32;
        // SAFETY: The buffer and counter are valid for the call.
        let result = unsafe { WriteFile(pipe.0, Some(bytes), Some(&mut written), None) };
        if result.is_err() || written == 0 {
            return false;
        }
        bytes = &bytes[written as usize..];
    }
    true
}

/// Oxet's side of the pipe.
pub struct Client {
    pipe: Owned,
    event: Owned,
}

impl Client {
    /// Connect to the pipe if `server_pid` is the process behind it.
    pub fn connect(name: &str, server_pid: u32) -> Result<Self, u32> {
        let name = wide(name);
        // SAFETY: The name is NUL-terminated. The flags keep the server from
        // acting as this user.
        let pipe = unsafe {
            CreateFileW(
                PCWSTR(name.as_ptr()),
                GENERIC_READ.0 | FILE_WRITE_DATA.0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED
                    | FILE_FLAGS_AND_ATTRIBUTES(SECURITY_SQOS_PRESENT.0 | SECURITY_ANONYMOUS.0),
                None,
            )
        }
        .map(Owned)
        .map_err(code)?;
        let mut owner = 0u32;
        // SAFETY: `pipe` is a live pipe handle and `owner` is writable.
        unsafe { GetNamedPipeServerProcessId(pipe.0, &mut owner) }.map_err(code)?;
        if owner != server_pid {
            return Err(ERROR_ACCESS_DENIED.0);
        }
        // SAFETY: No pointers are passed; the event is manual-reset.
        let event = unsafe { CreateEventW(None, true, false, None) }
            .map(Owned)
            .map_err(code)?;
        Ok(Self { pipe, event })
    }

    /// Ask for the totals. After an error the connection is not usable.
    pub fn totals(&self) -> Result<Totals, u32> {
        let deadline = Instant::now() + PATIENCE;
        let mut request = MAGIC;
        self.transfer(&mut request, true, deadline)?;
        let mut header = [0u8; HEADER_LEN];
        self.transfer(&mut header, false, deadline)?;
        let header = decode_header(&header).ok_or(ERROR_REVISION_MISMATCH.0)?;
        let mut entries = vec![0u8; header.entries * ENTRY_LEN];
        self.transfer(&mut entries, false, deadline)?;
        match header.error {
            0 => Ok(decode_entries(&entries)),
            error => Err(error),
        }
    }

    /// Send or fill the whole buffer, giving up at the deadline.
    fn transfer(&self, buffer: &mut [u8], send: bool, deadline: Instant) -> Result<(), u32> {
        let mut done = 0;
        while done < buffer.len() {
            let mut overlapped = OVERLAPPED {
                hEvent: self.event.0,
                ..Default::default()
            };
            let state: *mut OVERLAPPED = &mut overlapped;
            let rest = &mut buffer[done..];
            // SAFETY: `rest` and `overlapped` stay alive until the operation
            // has finished or been cancelled, both of which are waited for.
            let started = unsafe {
                if send {
                    WriteFile(self.pipe.0, Some(rest), None, Some(state))
                } else {
                    ReadFile(self.pipe.0, Some(rest), None, Some(state))
                }
            };
            let mut timed_out = false;
            if let Err(error) = started {
                let error = code(error);
                if error != ERROR_IO_PENDING.0 {
                    return Err(error);
                }
                let left = deadline.saturating_duration_since(Instant::now());
                // SAFETY: The event is live; the operation is cancelled when
                // the wait ends without it.
                unsafe {
                    if WaitForSingleObject(self.event.0, left.as_millis() as u32) != WAIT_OBJECT_0 {
                        timed_out = true;
                        let _ = CancelIoEx(self.pipe.0, Some(state));
                    }
                }
            }
            let mut moved = 0u32;
            // SAFETY: Waits until Windows no longer uses `rest` or `state`.
            unsafe { GetOverlappedResult(self.pipe.0, state, &mut moved, true) }.map_err(code)?;
            if timed_out || moved == 0 {
                return Err(windows::Win32::Foundation::ERROR_TIMEOUT.0);
            }
            done += moved as usize;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    fn name(test: &str) -> String {
        format!(r"\\.\pipe\OxetTest-{}-{test}", std::process::id())
    }

    #[test]
    fn a_client_gets_the_totals_every_time_it_asks() {
        let name = name("totals");
        let count = AtomicU32::new(0);
        let server = Server::start(&name, None, move || {
            let bytes = u64::from(count.fetch_add(1, Ordering::Relaxed)) + 1;
            Ok(Totals::from([(4, bytes)]))
        })
        .unwrap();
        let client = Client::connect(&name, std::process::id()).unwrap();
        assert_eq!(client.totals(), Ok(Totals::from([(4, 1)])));
        assert_eq!(client.totals(), Ok(Totals::from([(4, 2)])));
        assert_eq!(server.clients(), 1);
        drop(client);
        let deadline = Instant::now() + Duration::from_secs(5);
        while server.clients() > 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(server.clients(), 0);
        // A new one can connect after that.
        let again = Client::connect(&name, std::process::id()).unwrap();
        assert_eq!(again.totals(), Ok(Totals::from([(4, 3)])));
    }

    #[test]
    fn large_answers_and_errors_arrive() {
        let name = name("large");
        let fail = Arc::new(AtomicBool::new(false));
        let failing = fail.clone();
        let totals: Totals = (0..20_000).map(|pid| (pid, u64::from(pid) * 3)).collect();
        let expected = totals.clone();
        let _server = Server::start(&name, None, move || {
            if failing.load(Ordering::Relaxed) {
                Err(1450)
            } else {
                Ok(totals.clone())
            }
        })
        .unwrap();
        let client = Client::connect(&name, std::process::id()).unwrap();
        assert_eq!(client.totals(), Ok(expected));
        fail.store(true, Ordering::Relaxed);
        assert_eq!(client.totals(), Err(1450));
    }

    #[test]
    fn a_pipe_of_another_process_is_not_trusted() {
        let name = name("owner");
        let _server = Server::start(&name, None, || Ok(Totals::new())).unwrap();
        let other = std::process::id().wrapping_add(4);
        assert_eq!(
            Client::connect(&name, other).err(),
            Some(ERROR_ACCESS_DENIED.0)
        );
    }

    #[test]
    fn a_name_in_use_is_noticed() {
        let name = name("taken");
        let _server = Server::start(&name, None, || Ok(Totals::new())).unwrap();
        assert!(Server::start(&name, None, || Ok(Totals::new())).is_err());
    }

    #[test]
    fn a_silent_server_is_not_waited_for() {
        let name = name("silent");
        let _server = Server::start(&name, None, || {
            thread::sleep(Duration::from_secs(4));
            Ok(Totals::new())
        })
        .unwrap();
        let client = Client::connect(&name, std::process::id()).unwrap();
        let start = Instant::now();
        assert!(client.totals().is_err());
        assert!(start.elapsed() < Duration::from_secs(3));
    }
}
