//! What Oxet and the service say to each other. Every request has a fixed
//! start and at most one short name, and anything unexpected is refused.

use tm_core::Priority;

/// Also the version: a different one means the two don't match.
pub const MAGIC: [u8; 4] = *b"OXP1";
pub const REQUEST_LEN: usize = 20;
/// A file name of 255 characters, each up to three bytes.
pub const MAX_NAME_BYTES: usize = 765;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Set {
        name: String,
        priority: Priority,
    },
    Remove {
        name: String,
    },
    /// Go on with permanent Realtime choices after a pause.
    Resume,
    /// Realtime for one running process, until it closes.
    Realtime {
        pid: u32,
        start_time_100ns: u64,
    },
}

/// The start of a request. The name follows with `name_len` bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Head {
    kind: u8,
    priority: u8,
    pub name_len: usize,
    pid: u32,
    start_time_100ns: u64,
}

fn number_of(priority: Priority) -> u8 {
    priority as u8 + 1
}

fn priority_of(number: u8) -> Option<Priority> {
    Priority::ALL
        .into_iter()
        .find(|priority| number_of(*priority) == number)
}

impl Request {
    pub fn encode(&self) -> Vec<u8> {
        let (kind, priority, name, pid, start) = match self {
            Self::Resume => (1, 0, "", 0, 0),
            Self::Set { name, priority } => (2, number_of(*priority), name.as_str(), 0, 0),
            Self::Remove { name } => (3, 0, name.as_str(), 0, 0),
            Self::Realtime {
                pid,
                start_time_100ns,
            } => (4, 0, "", *pid, *start_time_100ns),
        };
        let mut bytes = Vec::with_capacity(REQUEST_LEN + name.len());
        bytes.extend_from_slice(&MAGIC);
        bytes.extend_from_slice(&[kind, priority]);
        // A longer name is refused on the other side.
        bytes.extend_from_slice(&u16::try_from(name.len()).unwrap_or(u16::MAX).to_le_bytes());
        bytes.extend_from_slice(&pid.to_le_bytes());
        bytes.extend_from_slice(&start.to_le_bytes());
        bytes.extend_from_slice(name.as_bytes());
        bytes
    }
}

/// `None` when it is not a request this version understands.
pub fn decode_head(bytes: &[u8; REQUEST_LEN]) -> Option<Head> {
    let head = Head {
        kind: bytes[4],
        priority: bytes[5],
        name_len: usize::from(u16::from_le_bytes([bytes[6], bytes[7]])),
        pid: u32::from_le_bytes(bytes[8..12].try_into().ok()?),
        start_time_100ns: u64::from_le_bytes(bytes[12..20].try_into().ok()?),
    };
    (bytes[..4] == MAGIC && head.name_len <= MAX_NAME_BYTES).then_some(head)
}

/// The whole request. Fields that a kind does not use must be empty.
pub fn decode_request(head: Head, name: &[u8]) -> Option<Request> {
    if name.len() != head.name_len {
        return None;
    }
    let name = std::str::from_utf8(name).ok()?.to_string();
    let no_process = head.pid == 0 && head.start_time_100ns == 0;
    match head.kind {
        1 if head.priority == 0 && name.is_empty() && no_process => Some(Request::Resume),
        2 if !name.is_empty() && no_process => Some(Request::Set {
            name,
            priority: priority_of(head.priority)?,
        }),
        3 if head.priority == 0 && !name.is_empty() && no_process => Some(Request::Remove { name }),
        4 if head.priority == 0
            && name.is_empty()
            && head.pid != 0
            && head.start_time_100ns != 0 =>
        {
            Some(Request::Realtime {
                pid: head.pid,
                start_time_100ns: head.start_time_100ns,
            })
        }
        _ => None,
    }
}

pub const ANSWER_LEN: usize = 8;

/// The Windows error, or 0 when it is done.
pub fn encode_answer(error: u32) -> [u8; ANSWER_LEN] {
    let mut bytes = [0u8; ANSWER_LEN];
    bytes[..4].copy_from_slice(&MAGIC);
    bytes[4..].copy_from_slice(&error.to_le_bytes());
    bytes
}

/// `None` when it is not an answer this version understands.
pub fn decode_answer(bytes: &[u8; ANSWER_LEN]) -> Option<u32> {
    let error = u32::from_le_bytes(bytes[4..].try_into().ok()?);
    (bytes[..4] == MAGIC).then_some(error)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(bytes: &[u8]) -> Option<Request> {
        let head = decode_head(bytes[..REQUEST_LEN].try_into().unwrap())?;
        decode_request(head, &bytes[REQUEST_LEN..])
    }

    fn set(name: &str) -> Request {
        Request::Set {
            name: name.into(),
            priority: Priority::High,
        }
    }

    #[test]
    fn every_request_survives_the_trip() {
        let name = String::from("größe.exe");
        let mut all = vec![
            Request::Resume,
            Request::Remove { name: name.clone() },
            Request::Realtime {
                pid: 1234,
                start_time_100ns: u64::MAX,
            },
        ];
        all.extend(Priority::ALL.map(|priority| Request::Set {
            name: name.clone(),
            priority,
        }));
        for request in all {
            assert_eq!(decode(&request.encode()), Some(request));
        }
    }

    #[test]
    fn another_version_or_an_unknown_request_is_refused() {
        let good = set("game.exe").encode();
        // Version, kind, priority, a process where none belongs.
        for (index, value) in [(3, b'9'), (4, 0), (4, 5), (5, 0), (5, 7), (8, 1), (12, 1)] {
            let mut bad = good.clone();
            bad[index] = value;
            assert_eq!(decode(&bad), None, "byte {index} = {value}");
        }
    }

    #[test]
    fn an_answer_survives_the_trip() {
        assert_eq!(decode_answer(&encode_answer(183)), Some(183));
        let mut other = encode_answer(0);
        other[3] = b'9';
        assert_eq!(decode_answer(&other), None);
    }

    #[test]
    fn a_name_must_fit_and_be_text() {
        assert!(decode(&set(&"a".repeat(MAX_NAME_BYTES)).encode()).is_some());
        assert_eq!(decode(&set(&"a".repeat(MAX_NAME_BYTES + 1)).encode()), None);
        assert_eq!(decode(&set(&"a".repeat(70_000)).encode()), None);
        let mut short = set("game.exe").encode();
        short.pop();
        assert_eq!(decode(&short), None);
        let mut broken = set("game.exe").encode();
        broken[REQUEST_LEN] = 0xFF;
        assert_eq!(decode(&broken), None);
        assert_eq!(decode(&set("").encode()), None);
    }

    #[test]
    fn realtime_needs_a_process_that_can_be_checked() {
        for (pid, start_time_100ns) in [(0, 5), (5, 0)] {
            let request = Request::Realtime {
                pid,
                start_time_100ns,
            };
            assert_eq!(decode(&request.encode()), None);
        }
    }
}
