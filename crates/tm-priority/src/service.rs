//! What the service does: answer the accounts that turned it on, and wait for
//! programs with a permanent Realtime. It stops when neither is needed.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use tm_priority::process::{Watch, set_realtime_once};
use tm_priority::protocol::{REQUEST_LEN, Request, decode_head, decode_request, encode_answer};
use tm_priority::rules::{Refused, checked_name};
use tm_priority::setup::{PIPE_NAME, pipe_sddl, start_with_windows};
use tm_priority::store::Store;
use tm_service::pipe::{Connection, Server};
use tm_service::run::Status;
use windows::Win32::Foundation::{ERROR_ACCESS_DISABLED_BY_POLICY, ERROR_INVALID_NAME};

/// Time without a connection before the service stops.
const LINGER: Duration = Duration::from_secs(10);
const TICK: Duration = Duration::from_millis(250);
/// How often to look for programs that started.
const LOOK: Duration = Duration::from_secs(1);

/// Run as a service. Fails when Windows did not start this as one.
pub fn run() -> Result<(), u32> {
    tm_service::run::run("OxetPriorityHelper", serve)
}

fn name(name: &str) -> Result<String, u32> {
    checked_name(name).map_err(|refused| match refused {
        Refused::NotAName => ERROR_INVALID_NAME.0,
        Refused::NeededByWindows => ERROR_ACCESS_DISABLED_BY_POLICY.0,
    })
}

fn carry_out(request: Request, client: &Connection, store: &Mutex<Store>) -> Result<(), u32> {
    if let Request::Realtime {
        pid,
        start_time_100ns,
    } = request
    {
        return set_realtime_once(pid, start_time_100ns, &client.account()?);
    }
    let store = store.lock().unwrap_or_else(PoisonError::into_inner);
    match request {
        Request::Set {
            name: program,
            priority,
        } => store.set(&name(&program)?, priority)?,
        Request::Remove { name: program } => store.remove(&name(&program)?)?,
        Request::Resume => store.resume()?,
        Request::Realtime { .. } => {}
    }
    start_with_windows(store.waits_for_programs())
}

/// Answer until the client leaves or says something that makes no sense.
fn talk(client: &Connection, store: &Mutex<Store>) {
    let mut head = [0u8; REQUEST_LEN];
    while client.read(&mut head) {
        let Some(head) = decode_head(&head) else {
            break;
        };
        let mut name = vec![0u8; head.name_len];
        if !client.read(&mut name) {
            break;
        }
        let Some(request) = decode_request(head, &name) else {
            break;
        };
        let error = carry_out(request, client, store).err().unwrap_or(0);
        if !client.write(&encode_answer(error)) {
            break;
        }
    }
}

fn serve(status: &Status) -> Result<(), u32> {
    let store = Store::system();
    store.pause_after_a_cut()?;
    let accounts = store.accounts();
    let sddl = pipe_sddl(&accounts);
    let store = Arc::new(Mutex::new(store));
    let shared = store.clone();
    let server = Server::start(PIPE_NAME, Some(&sddl), move |client| {
        talk(client, &shared);
    })?;
    status.running();

    let lock = || store.lock().unwrap_or_else(PoisonError::into_inner);
    let mut watch = Watch::default();
    let mut noted = false;
    let mut last_needed = Instant::now();
    let mut next_look = Instant::now();
    while !status.should_stop() {
        if Instant::now() >= next_look {
            next_look = Instant::now() + LOOK;
            let store = lock();
            if store.waits_for_programs() || watch.any() {
                last_needed = Instant::now();
                watch.look(&store.choices(), &accounts, || {
                    if !noted {
                        store.note_realtime(true)?;
                        noted = true;
                    }
                    Ok(())
                });
            }
            if noted && !watch.any() {
                store.note_realtime(false)?;
                noted = false;
            }
        }
        if server.clients() > 0 {
            last_needed = Instant::now();
        } else if last_needed.elapsed() >= LINGER {
            break;
        }
        std::thread::sleep(TICK);
    }
    status.stopping();
    // Ended properly, so nothing is paused at the next start.
    let store = lock();
    if noted {
        store.note_realtime(false)?;
    }
    Ok(())
}
