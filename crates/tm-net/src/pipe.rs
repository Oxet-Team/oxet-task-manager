//! The pipe between Oxet and the service.
//!
//! The service trusts nothing it receives: a client can only ask for the
//! totals. Oxet trusts the answer only from the service's own process, and
//! never waits for it longer than a second.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_PIPE_CONNECTED, ERROR_REVISION_MISMATCH,
};
use windows::Win32::Storage::FileSystem::{ReadFile, WriteFile};
use windows::Win32::System::Pipes::{ConnectNamedPipe, DisconnectNamedPipe};

use crate::Totals;
use crate::pipe_io::{Instance, Owned, Pipe, Until, code, create_instance, wide};
use crate::protocol::{ENTRY_LEN, HEADER_LEN, MAGIC, decode_entries, decode_header, encode};

pub const PIPE_NAME: &str = r"\\.\pipe\OxetNetworkHelper";
/// SYSTEM owns the pipe. People signed in at this PC can read and write it,
/// but 0x12019b leaves out creating another instance of it.
const PIPE_SDDL: &str = "D:P(A;;GA;;;SY)(A;;0x12019b;;;IU)";
/// Oxet needs one connection; the rest is for other signed-in users.
const MAX_CLIENTS: u32 = 8;
const PATIENCE: Duration = Duration::from_secs(1);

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
        let mut next = instance(&name, sddl.as_deref(), true)?;
        let connected = clients.clone();
        thread::Builder::new()
            .name("net-accept".into())
            .spawn(move || {
                loop {
                    let ready = wait_for_client(&next);
                    // Open the next one first, so the name is never free.
                    let following = loop {
                        match instance(&name, sddl.as_deref(), false) {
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

/// The service answers on threads of its own, so plain blocking reads do.
fn instance(name: &[u16], sddl: Option<&str>, first: bool) -> Result<Owned, u32> {
    create_instance(&Instance {
        name,
        sddl,
        first,
        overlapped: false,
        most: MAX_CLIENTS,
    })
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
    pipe: Pipe,
}

impl Client {
    /// Connect to the pipe if `server_pid` is the process behind it.
    pub fn connect(name: &str, server_pid: u32) -> Result<Self, u32> {
        let pipe = Pipe::open(name)?;
        if pipe.server_pid()? != server_pid {
            return Err(ERROR_ACCESS_DENIED.0);
        }
        Ok(Self { pipe })
    }

    /// Ask for the totals. After an error the connection is not usable.
    pub fn totals(&self) -> Result<Totals, u32> {
        let until = Until::within(PATIENCE);
        self.pipe.write(&MAGIC, until)?;
        let mut header = [0u8; HEADER_LEN];
        self.pipe.read(&mut header, until)?;
        let header = decode_header(&header).ok_or(ERROR_REVISION_MISMATCH.0)?;
        let mut entries = vec![0u8; header.entries * ENTRY_LEN];
        self.pipe.read(&mut entries, until)?;
        match header.error {
            0 => Ok(decode_entries(&entries)),
            error => Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    use std::time::Instant;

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
