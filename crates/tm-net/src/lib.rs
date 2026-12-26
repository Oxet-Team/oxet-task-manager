//! Per-process network byte counts.
//!
//! Windows only lets administrators read them, so a small service does it and
//! Oxet asks the service. See `docs/adr/0004-network-helper.md`.

#[cfg(windows)]
pub mod etw;
#[cfg(windows)]
pub mod pipe;
#[cfg(windows)]
pub mod pipe_io;
pub mod protocol;
#[cfg(windows)]
pub mod setup;

use std::collections::HashMap;

/// Bytes sent and received by each process ID.
pub type Totals = HashMap<u32, u64>;

/// Turns running totals into the bytes since the previous reading.
#[derive(Default)]
pub struct WindowCounter {
    last: Option<Totals>,
}

impl WindowCounter {
    /// Bytes since the last call. The first reading is only a starting point,
    /// because its bytes belong to no known interval.
    pub fn window(&mut self, totals: Totals) -> Totals {
        let window = self.last.as_ref().map_or_else(Totals::new, |last| {
            totals
                .iter()
                .filter_map(|(pid, total)| {
                    let before = last.get(pid).copied().unwrap_or(0);
                    let new = total.saturating_sub(before);
                    (new > 0).then_some((*pid, new))
                })
                .collect()
        });
        self.last = Some(totals);
        window
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_holds_only_new_bytes() {
        let mut counter = WindowCounter::default();
        assert!(counter.window(Totals::from([(4, 900)])).is_empty());
        let window = counter.window(Totals::from([(4, 1000), (8, 50)]));
        assert_eq!(window, Totals::from([(4, 100), (8, 50)]));
        // Nothing new, and a total that started over, count as nothing.
        let window = counter.window(Totals::from([(4, 1000), (8, 10)]));
        assert!(window.is_empty());
    }
}
