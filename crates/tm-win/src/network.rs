//! Per-process network bytes for the collector. They come from the Oxet
//! network service, or from a trace of our own when Oxet runs as administrator
//! and the service is not set up.

use std::time::{Duration, Instant};

use tm_core::NetworkAccess;
use tm_net::etw::EtwCounter;
use tm_net::pipe::{Client, PIPE_NAME};
use tm_net::setup::{self, ServiceState};
use tm_net::{Totals, WindowCounter};
use windows::Win32::Foundation::{ERROR_REVISION_MISMATCH, ERROR_SERVICE_DOES_NOT_EXIST};

use crate::integration::process_is_elevated;

const SESSION_NAME: &str = "OxetTaskManagerNet";
/// Wait after a failure, so a broken service is not started every second.
const PAUSE: Duration = Duration::from_secs(10);
const SETUP_PAUSE: Duration = Duration::from_secs(1);

enum Source {
    Service(Client),
    Own(EtwCounter),
}

impl Source {
    fn totals(&self) -> Result<Totals, u32> {
        match self {
            Self::Service(client) => client.totals(),
            Self::Own(counter) => counter.totals(),
        }
    }
}

/// Exists while network data is wanted. Connects by itself, and again after
/// the service went away.
#[derive(Default)]
pub struct NetworkMonitor {
    source: Option<Source>,
    counter: WindowCounter,
    error: Option<u32>,
    /// The service was asked to start and has not run since.
    starting: bool,
    next_try: Option<Instant>,
}

impl NetworkMonitor {
    /// Bytes per process ID since the last call, or `None` without data.
    pub fn take_window(&mut self) -> Option<Totals> {
        if self.source.is_none() && self.next_try.is_none_or(|next| Instant::now() >= next) {
            match connect(&mut self.starting) {
                Ok(source) => {
                    self.source = source;
                    self.counter = WindowCounter::default();
                }
                Err(error) => self.fail(error),
            }
        }
        match self.source.as_ref()?.totals() {
            Ok(totals) => {
                self.error = None;
                Some(self.counter.window(totals))
            }
            // A trace that is still starting.
            Err(0) => None,
            Err(error) => {
                self.source = None;
                self.fail(error);
                None
            }
        }
    }

    fn fail(&mut self, error: u32) {
        // Someone may be setting it up right now.
        let pause = if needs_setup(error) {
            SETUP_PAUSE
        } else {
            PAUSE
        };
        self.error = Some(error);
        self.next_try = Some(Instant::now() + pause);
        self.starting = false;
    }

    /// State for the interface. `setup` says whether it could be on.
    pub fn access(&self, setup: NetworkAccess) -> NetworkAccess {
        access(self.source.is_some(), self.error, setup)
    }

    /// Error to show. Not being set up is not an error.
    pub fn error(&self) -> Option<u32> {
        self.error.filter(|error| !needs_setup(*error))
    }
}

fn needs_setup(error: u32) -> bool {
    error == ERROR_SERVICE_DOES_NOT_EXIST.0 || error == ERROR_REVISION_MISMATCH.0
}

fn access(connected: bool, error: Option<u32>, setup: NetworkAccess) -> NetworkAccess {
    match error {
        // A service from another version of Oxet has to be set up again.
        Some(error) if error == ERROR_REVISION_MISMATCH.0 => NetworkAccess::NeedsSetup,
        None if connected => NetworkAccess::Active,
        _ => setup,
    }
}

/// The source, or nothing yet while the service starts.
fn connect(starting: &mut bool) -> Result<Option<Source>, u32> {
    match setup::state() {
        Ok(ServiceState::Running(pid)) => {
            *starting = false;
            Client::connect(PIPE_NAME, pid).map(|client| Some(Source::Service(client)))
        }
        Ok(ServiceState::Changing) => Ok(None),
        Ok(ServiceState::Stopped(error)) if *starting && error != 0 => Err(error),
        Ok(ServiceState::Stopped(_)) => {
            setup::start()?;
            *starting = true;
            Ok(None)
        }
        Err(error) if error == ERROR_SERVICE_DOES_NOT_EXIST.0 && process_is_elevated() => {
            EtwCounter::start(SESSION_NAME).map(|counter| Some(Source::Own(counter)))
        }
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_state_shown_matches_what_happened() {
        let ready = NetworkAccess::Ready;
        let missing = Some(ERROR_SERVICE_DOES_NOT_EXIST.0);
        assert_eq!(access(true, None, ready), NetworkAccess::Active);
        assert_eq!(access(false, None, ready), ready);
        assert_eq!(access(false, Some(5), ready), ready);
        let setup = NetworkAccess::NeedsSetup;
        assert_eq!(access(false, missing, setup), setup);
        // An old service asks to be set up again although it is there.
        let old = Some(ERROR_REVISION_MISMATCH.0);
        assert_eq!(access(false, old, ready), setup);
    }

    #[test]
    fn a_missing_service_is_not_shown_as_an_error() {
        let mut monitor = NetworkMonitor::default();
        monitor.fail(ERROR_SERVICE_DOES_NOT_EXIST.0);
        assert_eq!(monitor.error(), None);
        monitor.fail(5);
        assert_eq!(monitor.error(), Some(5));
    }
}
