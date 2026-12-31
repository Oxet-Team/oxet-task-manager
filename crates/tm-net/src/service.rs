//! Service lifecycle: count and answer while someone is connected, stop soon
//! after nobody is.

use std::sync::Arc;
use std::time::{Duration, Instant};

use tm_net::etw::EtwCounter;
use tm_net::pipe::Server;
use tm_net::setup::SERVICE_NAME;
use tm_service::run::Status;

const SESSION_NAME: &str = "OxetNetworkHelper";
/// Time without a connection before the service stops.
const LINGER: Duration = Duration::from_secs(10);
const TICK: Duration = Duration::from_millis(250);

/// Run as a service. Fails when Windows did not start this as one.
pub fn run() -> Result<(), u32> {
    tm_service::run::run(SERVICE_NAME, serve)
}

fn serve(status: &Status) -> Result<(), u32> {
    let counter = Arc::new(EtwCounter::start(SESSION_NAME)?);
    wait_until_counting(&counter)?;
    let source = Arc::downgrade(&counter);
    // Pipe threads end with the process, so they must not keep the trace.
    let server = Server::start_service_pipe(move || match source.upgrade() {
        Some(counter) => counter.totals(),
        None => Err(1),
    })?;
    status.running();
    let mut last_seen = Instant::now();
    let mut result = Ok(());
    while !status.should_stop() {
        if !counter.is_counting() {
            // Start over with a new trace the next time Oxet asks.
            result = counter.totals().map(|_| ());
            break;
        }
        if server.clients() > 0 {
            last_seen = Instant::now();
        } else if last_seen.elapsed() >= LINGER {
            break;
        }
        std::thread::sleep(TICK);
    }
    status.stopping();
    // The trace outlives a process that does not stop it, so let an answer
    // that is being made right now finish first.
    while Arc::strong_count(&counter) > 1 {
        std::thread::sleep(Duration::from_millis(10));
    }
    drop(counter);
    result
}

/// Windows reports a trace that cannot be read only after it has started.
fn wait_until_counting(counter: &EtwCounter) -> Result<(), u32> {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match counter.totals() {
            Ok(_) => return Ok(()),
            Err(0) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(code) => return Err(code.max(1)),
        }
    }
}
