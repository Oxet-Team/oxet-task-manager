//! Getting a file from the internet with what Windows has built in. It uses
//! the proxy and the certificates of Windows.

use std::ffi::c_void;
use std::io::Write;

use windows::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_DISABLE_AUTHENTICATION, WINHTTP_DISABLE_COOKIES,
    WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_OPTION_DISABLE_FEATURE,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect,
    WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts,
};
use windows::core::{Error, PCWSTR, w};

use crate::Problem;

/// Says only that it is Oxet, not which version and nothing about the PC.
const AGENT: PCWSTR = w!("Oxet-Task-Manager");

struct Handle(*mut c_void);

impl Handle {
    fn new(handle: *mut c_void) -> Result<Self, Problem> {
        if handle.is_null() {
            Err(offline(Error::from_thread()))
        } else {
            Ok(Self(handle))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: Opened by this module and closed once.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn offline(error: Error) -> Problem {
    Problem::Offline(error.code().0 as u32 & 0xffff)
}

#[derive(Debug, PartialEq)]
struct Address<'a> {
    secure: bool,
    host: &'a str,
    port: u16,
    path: &'a str,
}

/// Only for the addresses Oxet puts together itself. Without `https`, only
/// this PC is allowed, which the tests need.
fn split(url: &str) -> Option<Address<'_>> {
    let (secure, rest) = match url.strip_prefix("https://") {
        Some(rest) => (true, rest),
        None => (false, url.strip_prefix("http://")?),
    };
    let start = rest.find('/')?;
    let (place, path) = rest.split_at(start);
    let (host, port) = match place.split_once(':') {
        Some((host, port)) => (host, port.parse().ok()?),
        None => (place, if secure { 443 } else { 80 }),
    };
    ((secure || host == "127.0.0.1") && !host.is_empty()).then_some(Address {
        secure,
        host,
        port,
        path,
    })
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

/// Write the file at this address to `to`. More than `limit` bytes are an
/// error, so a wrong answer cannot fill the disk.
pub(crate) fn get(url: &str, limit: u64, to: &mut impl Write) -> Result<(), Problem> {
    let address = split(url).ok_or(Problem::Answer)?;
    let (host, path) = (wide(address.host), wide(address.path));
    // SAFETY: Every string is NUL-terminated and outlives its call. The
    // handles are checked, and closed in the reverse order they are opened.
    unsafe {
        let session = Handle::new(WinHttpOpen(
            AGENT,
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?;
        WinHttpSetTimeouts(session.0, 15_000, 15_000, 30_000, 30_000).map_err(offline)?;
        let server = Handle::new(WinHttpConnect(
            session.0,
            PCWSTR(host.as_ptr()),
            address.port,
            0,
        ))?;
        let flags = if address.secure {
            WINHTTP_FLAG_SECURE
        } else {
            WINHTTP_OPEN_REQUEST_FLAGS(0)
        };
        let request = Handle::new(WinHttpOpenRequest(
            server.0,
            w!("GET"),
            PCWSTR(path.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        ))?;
        // Nothing that could tell people apart is kept or sent.
        let off = WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION;
        WinHttpSetOption(
            Some(request.0),
            WINHTTP_OPTION_DISABLE_FEATURE,
            Some(&off.to_ne_bytes()),
        )
        .map_err(offline)?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(offline)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(offline)?;
        let (mut status, mut size) = (0u32, size_of::<u32>() as u32);
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut status).cast()),
            &mut size,
            std::ptr::null_mut(),
        )
        .map_err(offline)?;
        if status != 200 {
            return Err(Problem::Status(status));
        }
        let mut buffer = vec![0u8; 64 * 1024];
        let mut total = 0;
        loop {
            let mut count = 0;
            WinHttpReadData(
                request.0,
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
                &mut count,
            )
            .map_err(offline)?;
            if count == 0 {
                return Ok(());
            }
            total += u64::from(count);
            if total > limit {
                return Err(Problem::Answer);
            }
            to.write_all(&buffer[..count as usize])?;
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    /// A small web server on this PC. Unknown paths get a 404.
    pub(crate) struct Server {
        pub address: String,
        pub files: Arc<Mutex<HashMap<String, Vec<u8>>>>,
        /// The first line and the headers of each request.
        pub asked: Arc<Mutex<Vec<String>>>,
    }

    impl Server {
        pub(crate) fn new() -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let server = Self {
                address: format!("http://{}", listener.local_addr().unwrap()),
                files: Arc::default(),
                asked: Arc::default(),
            };
            let (files, asked) = (server.files.clone(), server.asked.clone());
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let mut stream = stream.unwrap();
                    let text: Vec<String> = BufReader::new(&stream)
                        .lines()
                        .map_while(Result::ok)
                        .take_while(|line| !line.is_empty())
                        .collect();
                    let path = text[0].split(' ').nth(1).unwrap().to_string();
                    asked.lock().unwrap().push(text.join("\n"));
                    let file = files.lock().unwrap().get(&path).cloned();
                    let (status, body) = match file {
                        Some(body) => ("200 OK", body),
                        None => ("404 Not Found", Vec::new()),
                    };
                    let head = format!(
                        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(&body);
                }
            });
            server
        }

        pub(crate) fn put(&self, path: &str, body: impl Into<Vec<u8>>) {
            self.files.lock().unwrap().insert(path.into(), body.into());
        }
    }

    #[test]
    fn a_file_arrives_whole() {
        let server = Server::new();
        let body: Vec<u8> = (0..300_000u32).map(|index| index as u8).collect();
        server.put("/a/b?c=d", body.clone());
        let mut got = Vec::new();
        get(&format!("{}/a/b?c=d", server.address), 300_000, &mut got).unwrap();
        assert_eq!(got, body);
    }

    #[test]
    fn a_request_says_nothing_about_the_pc() {
        let server = Server::new();
        server.put("/x", "x");
        get(&format!("{}/x", server.address), 10, &mut Vec::new()).unwrap();
        let asked = server.asked.lock().unwrap().join("\n");
        let mut names: Vec<String> = asked
            .lines()
            .skip(1)
            .map(|line| line.split(':').next().unwrap().to_lowercase())
            .collect();
        names.sort();
        assert_eq!(names, ["connection", "host", "user-agent"]);
        assert!(asked.contains("User-Agent: Oxet-Task-Manager\n") || asked.ends_with("Manager"));
        assert!(!asked.contains(env!("CARGO_PKG_VERSION")));
    }

    #[test]
    fn errors_say_what_happened() {
        let server = Server::new();
        server.put("/big", vec![0; 11]);
        let get = |url: String| get(&url, 10, &mut Vec::new());
        let missing = get(format!("{}/missing", server.address));
        assert_eq!(missing, Err(Problem::Status(404)));
        let big = get(format!("{}/big", server.address));
        assert_eq!(big, Err(Problem::Answer));
        // Nothing listens on this port anymore.
        let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr();
        let closed = get(format!("http://{}/", closed.unwrap()));
        assert!(matches!(closed, Err(Problem::Offline(_))), "{closed:?}");
    }

    #[test]
    fn other_computers_need_a_secure_connection() {
        let github = split("https://api.github.com/repos/a?b=1").unwrap();
        assert!(github.secure);
        assert_eq!((github.host, github.port), ("api.github.com", 443));
        assert_eq!(github.path, "/repos/a?b=1");
        assert_eq!(split("http://127.0.0.1:81/x").unwrap().port, 81);
        for url in [
            "http://github.com/x",
            "http://127.0.0.1.example.com/x",
            "https:///x",
            "https://github.com",
            "ftp://github.com/x",
            "https://github.com:x/",
        ] {
            assert_eq!(split(url), None, "{url}");
        }
    }
}
