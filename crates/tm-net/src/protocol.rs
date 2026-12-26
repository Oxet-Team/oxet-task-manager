//! What Oxet and the service say to each other. The request is fixed, so a
//! client cannot make the service do anything but answer with its totals.

use crate::Totals;

/// Also the version: a different one means the two don't match.
pub const MAGIC: [u8; 4] = *b"OXN1";
pub const HEADER_LEN: usize = 12;
pub const ENTRY_LEN: usize = 12;
/// Far more processes than Windows runs, and a limit on what is read.
pub const MAX_ENTRIES: usize = 65_536;

/// Start of an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    /// Windows error that keeps the service from counting, or 0.
    pub error: u32,
    pub entries: usize,
}

pub fn encode(error: u32, totals: &Totals) -> Vec<u8> {
    let entries = totals.len().min(MAX_ENTRIES);
    let mut bytes = Vec::with_capacity(HEADER_LEN + entries * ENTRY_LEN);
    bytes.extend_from_slice(&MAGIC);
    bytes.extend_from_slice(&error.to_le_bytes());
    bytes.extend_from_slice(&(entries as u32).to_le_bytes());
    for (pid, total) in totals.iter().take(entries) {
        bytes.extend_from_slice(&pid.to_le_bytes());
        bytes.extend_from_slice(&total.to_le_bytes());
    }
    bytes
}

/// `None` when it is not an answer this version understands.
pub fn decode_header(bytes: &[u8; HEADER_LEN]) -> Option<Header> {
    let (magic, rest) = bytes.split_at(4);
    let (error, entries) = rest.split_at(4);
    let entries = u32::from_le_bytes(entries.try_into().ok()?) as usize;
    if magic != MAGIC || entries > MAX_ENTRIES {
        return None;
    }
    Some(Header {
        error: u32::from_le_bytes(error.try_into().ok()?),
        entries,
    })
}

pub fn decode_entries(bytes: &[u8]) -> Totals {
    let (entries, _) = bytes.as_chunks::<ENTRY_LEN>();
    entries
        .iter()
        .filter_map(|entry| {
            let (pid, total) = entry.split_at(4);
            Some((
                u32::from_le_bytes(pid.try_into().ok()?),
                u64::from_le_bytes(total.try_into().ok()?),
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(bytes: &[u8]) -> Option<Header> {
        decode_header(bytes[..HEADER_LEN].try_into().unwrap())
    }

    #[test]
    fn an_answer_survives_the_trip() {
        let totals = Totals::from([(4, 1), (1234, u64::MAX), (u32::MAX, 77)]);
        let bytes = encode(5, &totals);
        let expected = Header {
            error: 5,
            entries: 3,
        };
        assert_eq!(header(&bytes), Some(expected));
        assert_eq!(bytes.len(), HEADER_LEN + 3 * ENTRY_LEN);
        assert_eq!(decode_entries(&bytes[HEADER_LEN..]), totals);
    }

    #[test]
    fn another_version_or_an_impossible_size_is_refused() {
        let good = encode(0, &Totals::new());
        assert_eq!(header(&good).map(|header| header.entries), Some(0));
        let mut other = good.clone();
        other[3] = b'9';
        assert_eq!(header(&other), None);
        let mut huge = good;
        huge[8..12].copy_from_slice(&(MAX_ENTRIES as u32 + 1).to_le_bytes());
        assert_eq!(header(&huge), None);
    }

    #[test]
    fn an_answer_never_exceeds_the_limit() {
        let totals: Totals = (0..MAX_ENTRIES as u32 + 10).map(|pid| (pid, 1)).collect();
        assert_eq!(
            header(&encode(0, &totals)).map(|header| header.entries),
            Some(MAX_ENTRIES)
        );
    }
}
