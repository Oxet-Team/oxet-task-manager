//! The pipe between Oxet and the service.
//!
//! Oxet trusts an answer only from the service's own process, and never waits
//! for it longer than a second.

use std::mem::size_of;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, GENERIC_READ,
    GetLastError, HANDLE, HLOCAL, LocalFree, WAIT_OBJECT_0,
};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{
    PSECURITY_DESCRIPTOR, RevertToSelf, SECURITY_ATTRIBUTES, TOKEN_QUERY,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_FLAGS_AND_ATTRIBUTES,
    FILE_SHARE_NONE, FILE_WRITE_DATA, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile,
    SECURITY_ANONYMOUS, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT, WriteFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeServerProcessId,
    ImpersonateNamedPipeClient, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
    PIPE_WAIT,
};
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentThread, OpenThreadToken, WaitForSingleObject,
};
use windows::core::PCWSTR;

use crate::{account, code, wide};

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

/// Answers clients until the process ends.
pub struct Server {
    clients: Arc<AtomicU32>,
}

impl Server {
    /// Open the pipe and run `serve` for each client on a background thread.
    /// `sddl` says who may connect. Fails when something else already uses the
    /// name.
    pub fn start(
        name: &str,
        sddl: Option<&str>,
        serve: impl Fn(&Connection) + Send + Sync + 'static,
    ) -> Result<Self, u32> {
        let clients = Arc::new(AtomicU32::new(0));
        let name = wide(name);
        let sddl = sddl.map(str::to_string);
        let serve = Arc::new(serve);
        let mut next = create_instance(&name, sddl.as_deref(), true)?;
        let connected = clients.clone();
        thread::Builder::new()
            .name("pipe-accept".into())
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
                    let (serve, done) = (serve.clone(), connected.clone());
                    let served =
                        thread::Builder::new()
                            .name("pipe-client".into())
                            .spawn(move || {
                                let connection = Connection(pipe);
                                serve(&connection);
                                connection.close();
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

/// The service's side of a connection.
pub struct Connection(Owned);

impl Connection {
    /// Fill the whole buffer. False when the client is gone.
    pub fn read(&self, buffer: &mut [u8]) -> bool {
        let mut filled = 0;
        while filled < buffer.len() {
            let mut read = 0u32;
            // SAFETY: The buffer and counter are valid for the call.
            let result =
                unsafe { ReadFile(self.0.0, Some(&mut buffer[filled..]), Some(&mut read), None) };
            if result.is_err() || read == 0 {
                return false;
            }
            filled += read as usize;
        }
        true
    }

    /// Send everything. False when the client is gone.
    pub fn write(&self, mut bytes: &[u8]) -> bool {
        while !bytes.is_empty() {
            let mut written = 0u32;
            // SAFETY: The buffer and counter are valid for the call.
            let result = unsafe { WriteFile(self.0.0, Some(bytes), Some(&mut written), None) };
            if result.is_err() || written == 0 {
                return false;
            }
            bytes = &bytes[written as usize..];
        }
        true
    }

    /// The account of the client, after it has sent something. It is asked
    /// from the connection, because a process ID can be used again.
    pub fn account(&self) -> Result<String, u32> {
        // SAFETY: The pipe is live. This thread takes on the identity of the
        // client only to read it, and gives it back before anything else.
        unsafe {
            ImpersonateNamedPipeClient(self.0.0).map_err(code)?;
            let mut token = HANDLE::default();
            let opened = OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, true, &mut token);
            if RevertToSelf().is_err() {
                // Going on as someone else would be wrong in every way.
                std::process::abort();
            }
            opened.map_err(code)?;
            let token = Owned(token);
            account::of_token(token.0)
        }
    }

    fn close(&self) {
        // SAFETY: The pipe is a live server handle.
        let _ = unsafe { DisconnectNamedPipe(self.0.0) };
    }
}

/// What the service may learn about the one who asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Identity {
    Hidden,
    /// Who it is, but not act as them.
    Known,
}

/// Oxet's side of the pipe.
pub struct Client {
    pipe: Owned,
    event: Owned,
}

impl Client {
    /// Connect to the pipe if `server_pid` is the process behind it.
    pub fn connect(name: &str, server_pid: u32, identity: Identity) -> Result<Self, u32> {
        let name = wide(name);
        let level = match identity {
            Identity::Hidden => SECURITY_ANONYMOUS,
            Identity::Known => SECURITY_IDENTIFICATION,
        };
        // SAFETY: The name is NUL-terminated. The flags keep the server from
        // acting as this user.
        let pipe = unsafe {
            CreateFileW(
                PCWSTR(name.as_ptr()),
                GENERIC_READ.0 | FILE_WRITE_DATA.0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED | FILE_FLAGS_AND_ATTRIBUTES(SECURITY_SQOS_PRESENT.0 | level.0),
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

    /// When to give up on an answer to a question asked now. After an error
    /// the connection is not usable.
    pub fn deadline() -> Instant {
        Instant::now() + PATIENCE
    }

    pub fn send(&self, bytes: &[u8], deadline: Instant) -> Result<(), u32> {
        self.transfer(&mut bytes.to_vec(), true, deadline)
    }

    pub fn receive(&self, buffer: &mut [u8], deadline: Instant) -> Result<(), u32> {
        self.transfer(buffer, false, deadline)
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

    /// The service sees who asks only if the client allows it.
    #[test]
    fn the_account_of_a_client_is_known_only_if_it_says_so() {
        for identity in [Identity::Known, Identity::Hidden] {
            let name = format!(r"\\.\pipe\OxetTest-{}-{identity:?}", std::process::id());
            let _server = Server::start(&name, None, |connection| {
                let mut byte = [0u8];
                while connection.read(&mut byte) {
                    let known = connection.account() == account::own();
                    connection.write(&[u8::from(known)]);
                }
            })
            .unwrap();
            let client = Client::connect(&name, std::process::id(), identity).unwrap();
            let (mut answer, deadline) = ([9u8], Client::deadline());
            client.send(&[1], deadline).unwrap();
            client.receive(&mut answer, deadline).unwrap();
            assert_eq!(answer[0] == 1, identity == Identity::Known);
        }
    }
}
