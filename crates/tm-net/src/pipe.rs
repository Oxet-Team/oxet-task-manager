//! The pipe between Oxet and the network service.
//!
//! The service trusts nothing it receives: a client can only ask for the
//! totals.

use tm_service::pipe::{Connection, Identity};
use windows::Win32::Foundation::ERROR_REVISION_MISMATCH;

use crate::Totals;
use crate::protocol::{ENTRY_LEN, HEADER_LEN, MAGIC, decode_entries, decode_header, encode};

pub const PIPE_NAME: &str = r"\\.\pipe\OxetNetworkHelper";
/// SYSTEM owns the pipe. People signed in at this PC can read and write it,
/// but 0x12019b leaves out creating another instance of it.
const PIPE_SDDL: &str = "D:P(A;;GA;;;SY)(A;;0x12019b;;;IU)";

/// Answers clients until the process ends.
pub struct Server(tm_service::pipe::Server);

impl Server {
    pub fn start(
        name: &str,
        sddl: Option<&str>,
        answer: impl Fn() -> Result<Totals, u32> + Send + Sync + 'static,
    ) -> Result<Self, u32> {
        tm_service::pipe::Server::start(name, sddl, move |client| serve(client, &answer)).map(Self)
    }

    pub fn start_service_pipe(
        answer: impl Fn() -> Result<Totals, u32> + Send + Sync + 'static,
    ) -> Result<Self, u32> {
        Self::start(PIPE_NAME, Some(PIPE_SDDL), answer)
    }

    pub fn clients(&self) -> u32 {
        self.0.clients()
    }
}

/// Answer every request on a connection until it closes or says anything
/// other than the one request there is.
fn serve(client: &Connection, answer: &impl Fn() -> Result<Totals, u32>) {
    let mut request = [0u8; MAGIC.len()];
    while client.read(&mut request) && request == MAGIC {
        let bytes = match answer() {
            Ok(totals) => encode(0, &totals),
            Err(error) => encode(error.max(1), &Totals::new()),
        };
        if !client.write(&bytes) {
            break;
        }
    }
}

/// Oxet's side of the pipe.
pub struct Client(tm_service::pipe::Client);

impl Client {
    /// Connect to the pipe if `server_pid` is the process behind it.
    pub fn connect(name: &str, server_pid: u32) -> Result<Self, u32> {
        tm_service::pipe::Client::connect(name, server_pid, Identity::Hidden).map(Self)
    }

    /// Ask for the totals. After an error the connection is not usable.
    pub fn totals(&self) -> Result<Totals, u32> {
        let deadline = tm_service::pipe::Client::deadline();
        self.0.send(&MAGIC, deadline)?;
        let mut header = [0u8; HEADER_LEN];
        self.0.receive(&mut header, deadline)?;
        let header = decode_header(&header).ok_or(ERROR_REVISION_MISMATCH.0)?;
        let mut entries = vec![0u8; header.entries * ENTRY_LEN];
        self.0.receive(&mut entries, deadline)?;
        match header.error {
            0 => Ok(decode_entries(&entries)),
            error => Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::thread;
    use std::time::{Duration, Instant};

    use windows::Win32::Foundation::ERROR_ACCESS_DENIED;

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
