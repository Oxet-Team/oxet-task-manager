//! Named pipes between programs on this PC: making them, and reading and
//! writing with a deadline.

use std::mem::size_of;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_OPERATION_ABORTED,
    ERROR_PIPE_CONNECTED, ERROR_TIMEOUT, GENERIC_READ, GetLastError, HANDLE, HLOCAL, LocalFree,
    WAIT_EVENT, WAIT_OBJECT_0,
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
use windows::Win32::System::Threading::{
    CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};
use windows::core::PCWSTR;

/// A Windows handle that closes itself.
pub struct Owned(pub(crate) HANDLE);

// SAFETY: Pipe and event handles may be used from any thread.
unsafe impl Send for Owned {}
// SAFETY: Windows does the locking for these handles.
unsafe impl Sync for Owned {}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: The handle was opened by this module and is closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

pub(crate) fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

pub(crate) fn code(error: windows::core::Error) -> u32 {
    error.code().0 as u32 & 0xFFFF
}

/// Something one thread sets and others wait for.
pub struct Event(Owned);

impl Event {
    /// It stays set until it is dropped.
    pub fn new() -> Result<Self, u32> {
        // SAFETY: No pointers are passed; the event is manual-reset.
        unsafe { CreateEventW(None, true, false, None) }
            .map(|event| Self(Owned(event)))
            .map_err(code)
    }

    pub fn set(&self) {
        // SAFETY: The event is live.
        let _ = unsafe { SetEvent(self.0.0) };
    }

    pub fn is_set(&self) -> bool {
        // SAFETY: The event is live, and nothing is waited for.
        unsafe { WaitForSingleObject(self.0.0, 0) == WAIT_OBJECT_0 }
    }
}

/// How a new pipe is made.
pub(crate) struct Instance<'a> {
    pub name: &'a [u16],
    /// Who may use it. `None` for what Windows gives this user.
    pub sddl: Option<&'a str>,
    /// Fail when something else already uses the name.
    pub first: bool,
    pub overlapped: bool,
    pub most: u32,
}

pub(crate) fn create_instance(instance: &Instance) -> Result<Owned, u32> {
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    if let Some(sddl) = instance.sddl {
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
    if instance.first {
        open_mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
    }
    if instance.overlapped {
        open_mode |= FILE_FLAG_OVERLAPPED;
    }
    // SAFETY: The name is NUL-terminated and the attributes outlive the call.
    let pipe = unsafe {
        CreateNamedPipeW(
            PCWSTR(instance.name.as_ptr()),
            open_mode,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            instance.most,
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

/// When to give up on reading or writing. That fails with `ERROR_TIMEOUT`.
#[derive(Clone, Copy, Default)]
pub struct Until<'a> {
    pub deadline: Option<Instant>,
    pub stop: Option<&'a Event>,
}

impl Until<'_> {
    pub fn within(time: Duration) -> Self {
        Self {
            deadline: Some(Instant::now() + time),
            stop: None,
        }
    }

    fn wait(&self, done: HANDLE) -> bool {
        let time = self.deadline.map_or(INFINITE, |deadline| {
            deadline
                .saturating_duration_since(Instant::now())
                .as_millis() as u32
                // Rounded up, so that the deadline has passed afterwards.
                + 1
        });
        let mut handles = vec![done];
        handles.extend(self.stop.map(|stop| stop.0.0));
        // SAFETY: Every handle is live for the call.
        let result: WAIT_EVENT = unsafe { WaitForMultipleObjects(&handles, false, time) };
        result == WAIT_OBJECT_0
    }
}

/// One end of a pipe whose reads and writes can be given up on. Only one of
/// them can be going on at a time.
pub struct Pipe {
    pipe: Owned,
    event: Event,
}

impl Pipe {
    /// Connect to a pipe. The flags keep the other side from acting as this
    /// user.
    pub fn open(name: &str) -> Result<Self, u32> {
        let name = wide(name);
        // SAFETY: The name is NUL-terminated.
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
        Ok(Self {
            pipe,
            event: Event::new()?,
        })
    }

    /// Make a pipe others can connect to. Fails for the first one when
    /// something else already uses the name.
    pub fn listen(name: &str, sddl: &str, first: bool, most: u32) -> Result<Self, u32> {
        Ok(Self {
            pipe: create_instance(&Instance {
                name: &wide(name),
                sddl: Some(sddl),
                first,
                overlapped: true,
                most,
            })?,
            event: Event::new()?,
        })
    }

    /// Process that made the pipe.
    pub fn server_pid(&self) -> Result<u32, u32> {
        let mut owner = 0u32;
        // SAFETY: The pipe is live and `owner` is writable.
        unsafe { GetNamedPipeServerProcessId(self.pipe.0, &mut owner) }.map_err(code)?;
        Ok(owner)
    }

    pub fn raw(&self) -> HANDLE {
        self.pipe.0
    }

    pub fn wait_for_client(&self, until: Until) -> Result<(), u32> {
        let mut overlapped = self.overlapped();
        let state: *mut OVERLAPPED = &mut overlapped;
        // SAFETY: `overlapped` stays alive until the operation has finished,
        // which `finish` waits for.
        match unsafe { ConnectNamedPipe(self.pipe.0, Some(state)) }.map_err(code) {
            Ok(()) => Ok(()),
            Err(error) if error == ERROR_PIPE_CONNECTED.0 => Ok(()),
            Err(error) if error == ERROR_IO_PENDING.0 => self.finish(state, until).map(|_| ()),
            Err(error) => Err(error),
        }
    }

    /// Like [`Self::disconnect`], once the other side has read everything or
    /// gone away. Disconnecting throws away what was not read yet.
    pub fn disconnect_after_reading(&self, stop: &Event) {
        let until = Until {
            deadline: Some(Instant::now() + Duration::from_secs(1)),
            stop: Some(stop),
        };
        // The other side says nothing more, so this ends when it closes.
        let _ = self.read(&mut [0u8; 1], until);
        self.disconnect();
    }

    /// End the connection from the side that made the pipe.
    pub fn disconnect(&self) {
        // SAFETY: The pipe is live.
        let _ = unsafe { DisconnectNamedPipe(self.pipe.0) };
    }

    /// Fill the whole buffer.
    pub fn read(&self, buffer: &mut [u8], until: Until) -> Result<(), u32> {
        let mut done = 0;
        while done < buffer.len() {
            let mut overlapped = self.overlapped();
            let state: *mut OVERLAPPED = &mut overlapped;
            // SAFETY: The buffer and `overlapped` stay alive until the
            // operation has finished, which `moved` waits for.
            let started =
                unsafe { ReadFile(self.pipe.0, Some(&mut buffer[done..]), None, Some(state)) };
            done += self.moved(started, state, until)?;
        }
        Ok(())
    }

    /// Write the whole buffer.
    pub fn write(&self, buffer: &[u8], until: Until) -> Result<(), u32> {
        let mut done = 0;
        while done < buffer.len() {
            let mut overlapped = self.overlapped();
            let state: *mut OVERLAPPED = &mut overlapped;
            // SAFETY: As in `read`.
            let started =
                unsafe { WriteFile(self.pipe.0, Some(&buffer[done..]), None, Some(state)) };
            done += self.moved(started, state, until)?;
        }
        Ok(())
    }

    fn overlapped(&self) -> OVERLAPPED {
        OVERLAPPED {
            hEvent: self.event.0.0,
            ..Default::default()
        }
    }

    fn moved(
        &self,
        started: windows::core::Result<()>,
        state: *mut OVERLAPPED,
        until: Until,
    ) -> Result<usize, u32> {
        if let Err(error) = started.map_err(code)
            && error != ERROR_IO_PENDING.0
        {
            return Err(error);
        }
        match self.finish(state, until)? {
            0 => Err(ERROR_BROKEN_PIPE.0),
            moved => Ok(moved),
        }
    }

    /// Wait for an operation, or cancel it. Windows no longer uses `state` or
    /// its buffer afterwards.
    fn finish(&self, state: *mut OVERLAPPED, until: Until) -> Result<usize, u32> {
        let finished = until.wait(self.event.0.0);
        if !finished {
            // SAFETY: `state` belongs to an operation on this pipe.
            let _ = unsafe { CancelIoEx(self.pipe.0, Some(state)) };
        }
        let mut moved = 0u32;
        // SAFETY: Waits until the operation has ended either way.
        let result = unsafe { GetOverlappedResult(self.pipe.0, state, &mut moved, true) };
        if !finished {
            return Err(ERROR_TIMEOUT.0);
        }
        match result.map_err(code) {
            Ok(()) => Ok(moved as usize),
            Err(error) if error == ERROR_OPERATION_ABORTED.0 => Err(ERROR_TIMEOUT.0),
            Err(error) => Err(error),
        }
    }
}
