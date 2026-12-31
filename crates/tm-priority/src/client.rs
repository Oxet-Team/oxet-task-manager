//! Oxet's side: what is saved, and asking the service to change it.

use std::thread;
use std::time::{Duration, Instant};

use tm_service::pipe::{Client, Identity};
use windows::Win32::Foundation::{ERROR_REVISION_MISMATCH, ERROR_SERVICE_REQUEST_TIMEOUT};

use crate::protocol::{ANSWER_LEN, Request, decode_answer};
use crate::setup::{self, PIPE_NAME, ServiceState};
use crate::store::{Choices, Store};

/// Starting the service usually takes a fraction of a second.
const PATIENCE: Duration = Duration::from_secs(8);

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Saved {
    /// The helper is there for this account.
    pub ready: bool,
    pub choices: Choices,
    /// The PC was cut off while a permanent Realtime was active.
    pub paused: bool,
}

/// Read without the service, so looking never starts it.
pub fn saved() -> Saved {
    let store = Store::system();
    Saved {
        ready: setup::is_installed(),
        choices: store.choices(),
        paused: store.paused(),
    }
}

/// The process ID of the service, started if it was not running.
fn running_service() -> Result<u32, u32> {
    let deadline = Instant::now() + PATIENCE;
    let mut started = false;
    loop {
        match setup::state()? {
            ServiceState::Running(pid) => return Ok(pid),
            ServiceState::Stopped(error) if started && error != 0 => return Err(error),
            ServiceState::Stopped(_) => {
                setup::start()?;
                started = true;
            }
            ServiceState::Changing => {}
        }
        if Instant::now() > deadline {
            return Err(ERROR_SERVICE_REQUEST_TIMEOUT.0);
        }
        thread::sleep(Duration::from_millis(50));
    }
}

/// Ask the service to do something, and wait until it did.
pub fn ask(request: &Request) -> Result<(), u32> {
    let client = Client::connect(PIPE_NAME, running_service()?, Identity::Known)?;
    ask_through(&client, request)
}

pub(crate) fn ask_through(client: &Client, request: &Request) -> Result<(), u32> {
    let deadline = Client::deadline();
    client.send(&request.encode(), deadline)?;
    let mut answer = [0u8; ANSWER_LEN];
    client.receive(&mut answer, deadline)?;
    match decode_answer(&answer) {
        Some(0) => Ok(()),
        Some(error) => Err(error),
        None => Err(ERROR_REVISION_MISMATCH.0),
    }
}
