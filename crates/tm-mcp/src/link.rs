//! The private line between the open Oxet and the program an AI tool starts.
//!
//! Only the same Windows user can open the pipe, and never from another
//! computer. The pipe belongs to that user, which the connecting side checks
//! before it says anything, so nobody else can pose as Oxet.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use flume::{RecvTimeoutError, Sender};
use serde_json::{Value, json};
use tm_net::pipe_io::{Event, Pipe, Until};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_PIPE_BUSY, ERROR_TIMEOUT, HANDLE, HLOCAL, LocalFree,
};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, GetSecurityInfo, SE_KERNEL_OBJECT,
};
use windows::Win32::Security::{
    GetTokenInformation, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, TOKEN_QUERY,
    TOKEN_USER, TokenUser,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::PWSTR;

/// Largest message in either direction.
pub const MAX_MESSAGE: usize = 1024 * 1024;
/// Goes up when the messages change, because an update can leave an older
/// program running on one side.
const VERSION: u64 = 1;
const MAX_CLIENTS: u32 = 8;
const PATIENCE: Duration = Duration::from_secs(5);
/// Longest wait for a pipe while another tool is connecting.
const BUSY: Duration = Duration::from_millis(500);

/// A request for the open Oxet, answered through `reply`.
pub struct Incoming {
    /// The same for everything one connected tool asks.
    pub session: u64,
    /// What the tool calls itself. Only good for showing.
    pub from: String,
    pub body: Value,
    pub reply: Sender<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkError {
    /// Oxet is not open, or AI tools are off.
    Closed,
    /// The other side is a different version of Oxet.
    Version,
    /// No answer in time.
    Silent,
    TooLarge,
    /// The connection broke after the request was sent, so it may have been
    /// carried out.
    Broken,
}

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Closed => "Oxet is not open, or AI tools are off. Ask the person to open Oxet and turn on Settings > AI tools > Let AI tools customize Oxet.",
            Self::Version => "Oxet was updated. Ask the person to restart this tool, so both sides are the same version.",
            Self::Silent => "Oxet did not answer in time. Read the layouts to see whether something changed.",
            Self::TooLarge => "That request is too large. Split it into smaller ones.",
            Self::Broken => "The connection to Oxet ended. Read the layouts to see whether something changed.",
        })
    }
}

impl std::error::Error for LinkError {}

/// This user's ID, such as `S-1-5-21-…`.
fn user_sid() -> Option<String> {
    let mut token = HANDLE::default();
    // SAFETY: The pseudo handle is always valid and `token` is writable.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.ok()?;
    // Large enough for the longest SID, and aligned for the structure.
    let mut buffer = [0u64; 32];
    let mut needed = 0u32;
    // SAFETY: The buffer has the size that is passed. The token is closed once.
    let read = unsafe {
        let read = GetTokenInformation(
            token,
            TokenUser,
            Some(buffer.as_mut_ptr().cast()),
            size_of_val(&buffer) as u32,
            &mut needed,
        );
        let _ = CloseHandle(token);
        read
    };
    read.ok()?;
    // SAFETY: Windows filled the buffer with a TOKEN_USER, whose SID lies in
    // the same buffer.
    let user = unsafe { &*buffer.as_ptr().cast::<TOKEN_USER>() };
    sid_text(user.User.Sid)
}

fn sid_text(sid: PSID) -> Option<String> {
    let mut text = PWSTR::null();
    // SAFETY: `sid` is valid and `text` is writable. Windows allocates the
    // text, which is freed once.
    unsafe {
        ConvertSidToStringSidW(sid, &mut text).ok()?;
        let owned = text.to_string().ok();
        LocalFree(Some(HLOCAL(text.0.cast())));
        owned
    }
}

/// Owner of a pipe. For something an administrator made, Windows would name
/// the group instead of the person, which is why Oxet sets it.
fn owner_sid(pipe: &Pipe) -> Option<String> {
    let mut owner = PSID::default();
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: The handle is live and the pointers are writable. `owner` points
    // into the descriptor, which is freed after its last use.
    unsafe {
        let result = GetSecurityInfo(
            pipe.raw(),
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            Some(&mut owner),
            None,
            None,
            None,
            Some(&mut descriptor),
        );
        if result.is_err() {
            return None;
        }
        let text = sid_text(owner);
        LocalFree(Some(HLOCAL(descriptor.0)));
        text
    }
}

/// `room` keeps the pipes of tests apart from the real one, which has none.
fn pipe_name(sid: &str, room: &str) -> String {
    let mut session = 0u32;
    // SAFETY: `session` is writable.
    let _ = unsafe { ProcessIdToSessionId(std::process::id(), &mut session) };
    let program = if cfg!(debug_assertions) {
        "OxetTaskManagerDeveloper"
    } else {
        "OxetTaskManager"
    };
    let room = if room.is_empty() {
        String::new()
    } else {
        format!("-{room}")
    };
    format!(r"\\.\pipe\{program}-{sid}-{session}{room}")
}

/// SYSTEM and this user may use the pipe, and programs with reduced rights,
/// such as web pages in a browser, may not write to it.
fn pipe_sddl(sid: &str) -> String {
    format!("O:{sid}D:P(A;;GA;;;SY)(A;;GA;;;{sid})S:(ML;;NW;;;ME)")
}

fn send(pipe: &Pipe, message: &Value, until: Until) -> Result<(), LinkError> {
    let bytes = message.to_string().into_bytes();
    if bytes.len() > MAX_MESSAGE {
        return Err(LinkError::TooLarge);
    }
    let mut framed = (bytes.len() as u32).to_le_bytes().to_vec();
    framed.extend(bytes);
    pipe.write(&framed, until).map_err(|_| LinkError::Broken)
}

/// Read a message. `start` limits the wait for it to begin.
fn receive(pipe: &Pipe, start: Until) -> Result<Value, LinkError> {
    let mut length = [0u8; 4];
    let ended = |error: u32| {
        if error == ERROR_TIMEOUT.0 {
            LinkError::Silent
        } else {
            LinkError::Broken
        }
    };
    pipe.read(&mut length, start).map_err(ended)?;
    let length = u32::from_le_bytes(length) as usize;
    if length > MAX_MESSAGE {
        return Err(LinkError::TooLarge);
    }
    let rest = Until {
        deadline: Some(Instant::now() + PATIENCE),
        stop: start.stop,
    };
    let mut bytes = vec![0u8; length];
    pipe.read(&mut bytes, rest).map_err(ended)?;
    serde_json::from_slice(&bytes).map_err(|_| LinkError::Broken)
}

/// Oxet's side. It exists while the switch is on.
pub struct Listener {
    stop: Arc<Event>,
    accepting: Option<JoinHandle<()>>,
}

impl Listener {
    /// Listen for tools of this Windows user.
    pub fn start_in(room: &str, requests: Sender<Incoming>) -> Result<Self, u32> {
        let sid = user_sid().ok_or(ERROR_ACCESS_DENIED.0)?;
        Self::start_as(pipe_name(&sid, room), pipe_sddl(&sid), requests)
    }

    fn start_as(name: String, sddl: String, requests: Sender<Incoming>) -> Result<Self, u32> {
        static SESSION: AtomicU64 = AtomicU64::new(1);
        let stop = Arc::new(Event::new()?);
        let mut next = Pipe::listen(&name, &sddl, true, MAX_CLIENTS)?;
        let stopped = stop.clone();
        let accepting = thread::Builder::new()
            .name("ai-accept".into())
            .spawn(move || {
                let mut serving: Vec<JoinHandle<()>> = Vec::new();
                while !stopped.is_set() {
                    let until = Until {
                        deadline: None,
                        stop: Some(&stopped),
                    };
                    let connected = next.wait_for_client(until).is_ok();
                    if stopped.is_set() {
                        break;
                    }
                    serving.retain(|client| !client.is_finished());
                    // Open the next one first, so the name is never free.
                    let following = loop {
                        match Pipe::listen(&name, &sddl, false, MAX_CLIENTS) {
                            Ok(pipe) => break Some(pipe),
                            Err(_) if stopped.is_set() => break None,
                            Err(_) => thread::sleep(Duration::from_millis(50)),
                        }
                    };
                    let Some(following) = following else {
                        break;
                    };
                    let pipe = std::mem::replace(&mut next, following);
                    if !connected {
                        continue;
                    }
                    let session = SESSION.fetch_add(1, Ordering::Relaxed);
                    let (requests, stopped) = (requests.clone(), stopped.clone());
                    let client = thread::Builder::new()
                        .name("ai-client".into())
                        .spawn(move || serve(&pipe, session, &requests, &stopped));
                    serving.extend(client);
                }
                for client in serving {
                    let _ = client.join();
                }
            })
            .map_err(|_| 1u32)?;
        Ok(Self {
            stop,
            accepting: Some(accepting),
        })
    }
}

impl Drop for Listener {
    /// Nobody is connected any more when this returns.
    fn drop(&mut self) {
        self.stop.set();
        if let Some(accepting) = self.accepting.take() {
            let _ = accepting.join();
        }
    }
}

fn serve(pipe: &Pipe, session: u64, requests: &Sender<Incoming>, stop: &Event) {
    let idle = Until {
        deadline: None,
        stop: Some(stop),
    };
    let soon = || Until {
        deadline: Some(Instant::now() + PATIENCE),
        stop: Some(stop),
    };
    let from = match receive(pipe, soon()) {
        Ok(hello) if hello["oxet"].as_u64() == Some(VERSION) => {
            hello["from"].as_str().unwrap_or_default().to_string()
        }
        Ok(_) => {
            let _ = send(pipe, &json!({ "oxet": VERSION }), soon());
            pipe.disconnect_after_reading(stop);
            return;
        }
        Err(_) => return pipe.disconnect(),
    };
    if send(pipe, &json!({ "oxet": VERSION, "ready": true }), soon()).is_ok() {
        while let Ok(body) = receive(pipe, idle) {
            let Some(answer) = ask_oxet(session, &from, body, requests, stop) else {
                break;
            };
            if send(pipe, &answer, soon()).is_err() {
                break;
            }
        }
    }
    pipe.disconnect();
}

/// `None` when Oxet stopped listening. This must not wait for the interface
/// then, because the interface is waiting for this thread to end.
fn ask_oxet(
    session: u64,
    from: &str,
    body: Value,
    requests: &Sender<Incoming>,
    stop: &Event,
) -> Option<Value> {
    let (reply, answer) = flume::bounded(1);
    requests
        .send(Incoming {
            session,
            from: from.to_string(),
            body,
            reply,
        })
        .ok()?;
    loop {
        match answer.recv_timeout(Duration::from_millis(20)) {
            Ok(answer) => return Some(answer),
            Err(RecvTimeoutError::Disconnected) => return None,
            Err(RecvTimeoutError::Timeout) if stop.is_set() => return None,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

/// The tool's side. It connects when something is asked, and again after Oxet
/// was closed and opened.
#[derive(Default)]
pub struct Link {
    pipe: Option<Pipe>,
    room: String,
}

impl Link {
    pub fn in_room(room: &str) -> Self {
        Self {
            pipe: None,
            room: room.to_string(),
        }
    }

    pub fn ask(&mut self, from: &str, body: &Value) -> Result<Value, LinkError> {
        let sid = user_sid().ok_or(LinkError::Closed)?;
        self.ask_at(&pipe_name(&sid, &self.room), &sid, from, body)
    }

    fn ask_at(
        &mut self,
        name: &str,
        sid: &str,
        from: &str,
        body: &Value,
    ) -> Result<Value, LinkError> {
        // A connection from before Oxet was restarted breaks when it is used.
        // Nothing has been carried out then, so a new one may try again.
        if let Some(pipe) = &self.pipe {
            match send(pipe, body, Until::within(PATIENCE)) {
                Ok(()) => return self.answer(),
                Err(LinkError::TooLarge) => return Err(LinkError::TooLarge),
                Err(_) => self.pipe = None,
            }
        }
        let pipe = connect(name, sid, from)?;
        send(&pipe, body, Until::within(PATIENCE))?;
        self.pipe = Some(pipe);
        self.answer()
    }

    fn answer(&mut self) -> Result<Value, LinkError> {
        let Some(pipe) = &self.pipe else {
            return Err(LinkError::Closed);
        };
        let answer = receive(pipe, Until::within(PATIENCE));
        if answer.is_err() {
            // A late answer must not be taken for the next one.
            self.pipe = None;
        }
        answer
    }
}

fn connect(name: &str, sid: &str, from: &str) -> Result<Pipe, LinkError> {
    let deadline = Instant::now() + BUSY;
    let pipe = loop {
        match Pipe::open(name) {
            Ok(pipe) => break pipe,
            Err(error) if error == ERROR_PIPE_BUSY.0 && Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(20));
            }
            Err(error) => {
                log::debug!("no connection to Oxet (Windows error {error})");
                return Err(LinkError::Closed);
            }
        }
    };
    if owner_sid(&pipe).as_deref() != Some(sid) {
        // Someone else made this pipe.
        return Err(LinkError::Closed);
    }
    let hello = json!({ "oxet": VERSION, "from": from });
    send(&pipe, &hello, Until::within(PATIENCE)).map_err(|_| LinkError::Closed)?;
    let welcome = receive(&pipe, Until::within(PATIENCE)).map_err(|error| match error {
        LinkError::Silent => LinkError::Silent,
        _ => LinkError::Closed,
    })?;
    if welcome["ready"].as_bool() != Some(true) {
        return Err(LinkError::Version);
    }
    Ok(pipe)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flume::Receiver;

    fn name(test: &str) -> String {
        format!(r"\\.\pipe\OxetLinkTest-{}-{test}", std::process::id())
    }

    fn listen(name: &str) -> (Listener, Receiver<Incoming>) {
        let (sender, receiver) = flume::unbounded();
        let sid = user_sid().unwrap();
        let listener = Listener::start_as(name.to_string(), pipe_sddl(&sid), sender).unwrap();
        (listener, receiver)
    }

    /// Answers like Oxet does, until the listener is gone.
    fn echo(requests: Receiver<Incoming>) {
        thread::spawn(move || {
            for request in requests {
                let answer = json!({
                    "session": request.session,
                    "from": request.from,
                    "body": request.body,
                });
                let _ = request.reply.send(answer);
            }
        });
    }

    fn ask(link: &mut Link, name: &str, body: Value) -> Result<Value, LinkError> {
        link.ask_at(name, &user_sid().unwrap(), "A tool", &body)
    }

    #[test]
    fn a_request_gets_its_answer() {
        let name = name("answer");
        let (_listener, requests) = listen(&name);
        echo(requests);
        let (mut one, mut two) = (Link::default(), Link::default());
        let first = ask(&mut one, &name, json!({ "n": 1 })).unwrap();
        assert_eq!(first["body"], json!({ "n": 1 }));
        assert_eq!(first["from"], "A tool");
        let again = ask(&mut one, &name, json!("ü 日本")).unwrap();
        assert_eq!(again["body"], "ü 日本");
        assert_eq!(again["session"], first["session"]);
        let other = ask(&mut two, &name, json!(null)).unwrap();
        assert_ne!(other["session"], first["session"]);
    }

    #[test]
    fn nothing_can_connect_after_the_listener_stops() {
        let name = name("stopped");
        let (listener, requests) = listen(&name);
        echo(requests);
        let mut open = Link::default();
        ask(&mut open, &name, json!(1)).unwrap();
        // An open connection ends too, and this does not wait for the tool.
        let start = Instant::now();
        drop(listener);
        assert!(start.elapsed() < Duration::from_secs(1));
        assert_eq!(ask(&mut open, &name, json!(2)), Err(LinkError::Closed));
        assert_eq!(
            ask(&mut Link::default(), &name, json!(3)),
            Err(LinkError::Closed)
        );
        // Turned on again, the same tool works without a restart.
        let (_listener, requests) = listen(&name);
        echo(requests);
        assert!(ask(&mut open, &name, json!(4)).is_ok());
    }

    #[test]
    fn stopping_does_not_wait_for_an_answer_from_the_interface() {
        let name = name("unanswered");
        let (listener, requests) = listen(&name);
        let asked = name.clone();
        let tool = thread::spawn(move || ask(&mut Link::default(), &asked, json!(1)));
        // The interface got the request and turns the switch off instead.
        let request = requests.recv_timeout(Duration::from_secs(5)).unwrap();
        let start = Instant::now();
        drop(listener);
        assert!(start.elapsed() < Duration::from_secs(1));
        drop(request);
        assert_eq!(tool.join().unwrap(), Err(LinkError::Broken));
    }

    #[test]
    fn a_pipe_owned_by_someone_else_is_not_used() {
        let name = name("owner");
        let (_listener, requests) = listen(&name);
        let mut link = Link::default();
        let other = "S-1-5-21-1-2-3-1001";
        let refused = link.ask_at(&name, other, "A tool", &json!(1));
        assert_eq!(refused, Err(LinkError::Closed));
        assert!(requests.try_recv().is_err(), "nothing was said");
    }

    #[test]
    fn the_pipe_belongs_to_this_user_only() {
        let sid = user_sid().unwrap();
        assert!(sid.starts_with("S-1-5-"));
        assert!(pipe_name(&sid, "").contains(&sid));
        let name = name("rights");
        let (_listener, _requests) = listen(&name);
        let pipe = Pipe::open(&name).unwrap();
        assert_eq!(owner_sid(&pipe), Some(sid));
        // The name is taken, so nobody can stand in for Oxet.
        let sddl = pipe_sddl(&user_sid().unwrap());
        assert!(Pipe::listen(&name, &sddl, true, MAX_CLIENTS).is_err());
    }

    #[test]
    fn a_message_over_1_mb_is_refused() {
        let name = name("large");
        let (_listener, requests) = listen(&name);
        echo(requests);
        let mut link = Link::default();
        let fits = json!("x".repeat(MAX_MESSAGE - 200));
        assert!(ask(&mut link, &name, fits.clone()).is_ok());
        let large = json!("x".repeat(MAX_MESSAGE));
        assert_eq!(ask(&mut link, &name, large), Err(LinkError::TooLarge));
        assert!(ask(&mut link, &name, json!(1)).is_ok(), "still connected");
        // One that lies about its length is cut off.
        let pipe = connect(&name, &user_sid().unwrap(), "A tool").unwrap();
        let until = Until::within(PATIENCE);
        pipe.write(&u32::MAX.to_le_bytes(), until).unwrap();
        assert_eq!(receive(&pipe, until), Err(LinkError::Broken));
    }

    #[test]
    fn a_silent_oxet_is_not_waited_for() {
        let name = name("silent");
        let (_listener, _requests) = listen(&name);
        let start = Instant::now();
        let silent = ask(&mut Link::default(), &name, json!(1));
        assert_eq!(silent, Err(LinkError::Silent));
        assert!(start.elapsed() < PATIENCE + Duration::from_secs(2));
    }

    #[test]
    fn another_version_says_to_restart_the_tool() {
        let name = name("version");
        let (_listener, _requests) = listen(&name);
        let pipe = Pipe::open(&name).unwrap();
        let until = Until::within(PATIENCE);
        send(&pipe, &json!({ "oxet": VERSION + 1 }), until).unwrap();
        let answer = receive(&pipe, until).unwrap();
        assert_eq!(answer["ready"], Value::Null);
        assert!(LinkError::Version.to_string().contains("restart"));
    }
}
