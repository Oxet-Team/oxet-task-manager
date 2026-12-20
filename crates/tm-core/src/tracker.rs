//! Converts cumulative Windows counters into per-interval percentages.

use std::collections::HashMap;

use crate::model::{
    CpuTimes, ProcessKey, ProcessReading, ProcessSnapshot, Snapshot, SystemReading, SystemSnapshot,
};

/// Stateful delta calculator for system and per-process CPU usage.
///
/// The first sample establishes a baseline, so all CPU percentages are zero
/// until the second sample arrives.
#[derive(Debug, Clone, Default)]
pub struct RateTracker {
    previous_cpu_times: Option<CpuTimes>,
    previous_process_cpu: HashMap<ProcessKey, u64>,
    sequence: u64,
}

impl RateTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn ingest(&mut self, system: SystemReading, readings: Vec<ProcessReading>) -> Snapshot {
        self.sequence = self.sequence.wrapping_add(1);

        let (system_cpu_percent, total_delta) = match self.previous_cpu_times {
            Some(previous) => {
                let total_delta = system
                    .cpu_times
                    .total_100ns()
                    .saturating_sub(previous.total_100ns());
                let idle_delta = system
                    .cpu_times
                    .idle_100ns
                    .saturating_sub(previous.idle_100ns)
                    .min(total_delta);
                let busy_delta = total_delta.saturating_sub(idle_delta);
                let percent = if total_delta == 0 {
                    0.0
                } else {
                    (busy_delta as f64 / total_delta as f64 * 100.0) as f32
                };
                (percent.clamp(0.0, 100.0), total_delta)
            }
            None => (0.0, 0),
        };

        let mut next_process_cpu = HashMap::with_capacity(readings.len());
        let mut processes = Vec::with_capacity(readings.len());

        for reading in readings {
            let cpu_percent = if total_delta == 0 {
                0.0
            } else {
                match self.previous_process_cpu.get(&reading.key) {
                    Some(previous_cpu) => {
                        let process_delta = reading.cpu_time_100ns.saturating_sub(*previous_cpu);
                        (process_delta as f64 / total_delta as f64 * 100.0).clamp(0.0, 100.0) as f32
                    }
                    // A process that was not present in the previous sample has
                    // no interval baseline yet.
                    None => 0.0,
                }
            };

            next_process_cpu.insert(reading.key, reading.cpu_time_100ns);
            processes.push(ProcessSnapshot {
                key: reading.key,
                name: reading.name,
                cpu_percent,
                working_set_bytes: reading.working_set_bytes,
                private_bytes: reading.private_bytes,
            });
        }

        self.previous_cpu_times = Some(system.cpu_times);
        self.previous_process_cpu = next_process_cpu;

        let memory_used = system
            .physical_total_bytes
            .saturating_sub(system.physical_available_bytes);

        Snapshot {
            sequence: self.sequence,
            system: SystemSnapshot {
                cpu_percent: system_cpu_percent,
                physical_total_bytes: system.physical_total_bytes,
                physical_used_bytes: memory_used,
                commit_used_bytes: system.commit_total_bytes,
                commit_limit_bytes: system.commit_limit_bytes,
                process_count: system.process_count,
                thread_count: system.thread_count,
                handle_count: system.handle_count,
                logical_processor_count: system.logical_processor_count,
            },
            processes,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    fn key(pid: u32, start: u64) -> ProcessKey {
        ProcessKey {
            pid,
            start_time_100ns: start,
        }
    }

    fn system(
        idle: u64,
        kernel: u64,
        user: u64,
        physical_total: u64,
        physical_available: u64,
    ) -> SystemReading {
        SystemReading {
            cpu_times: CpuTimes {
                idle_100ns: idle,
                kernel_100ns: kernel,
                user_100ns: user,
            },
            physical_total_bytes: physical_total,
            physical_available_bytes: physical_available,
            commit_total_bytes: 2 * GIB,
            commit_limit_bytes: 8 * GIB,
            process_count: 42,
            thread_count: 510,
            handle_count: 9_000,
            logical_processor_count: 8,
        }
    }

    fn process(key: ProcessKey, name: &str, cpu_time: u64, working_set: u64) -> ProcessReading {
        ProcessReading {
            key,
            name: name.to_string(),
            cpu_time_100ns: cpu_time,
            working_set_bytes: working_set,
            private_bytes: working_set / 2,
        }
    }

    #[test]
    fn first_sample_is_a_zero_cpu_baseline() {
        let mut tracker = RateTracker::new();
        let snapshot = tracker.ingest(
            system(500, 700, 500, 16 * GIB, 12 * GIB),
            vec![process(key(10, 1), "alpha.exe", 5_000, 100)],
        );

        assert_eq!(snapshot.sequence, 1);
        assert_eq!(snapshot.system.cpu_percent, 0.0);
        assert_eq!(snapshot.processes[0].cpu_percent, 0.0);
        assert_eq!(snapshot.system.physical_used_bytes, 4 * GIB);
        assert_eq!(snapshot.system.process_count, 42);
    }

    #[test]
    fn system_cpu_uses_busy_delta_over_total_delta() {
        let mut tracker = RateTracker::new();
        tracker.ingest(system(500, 700, 500, 16 * GIB, 8 * GIB), Vec::new());
        // First total = 700 + 500 = 1,200. Second total = 1,300 + 900 = 2,200,
        // so total delta = 1,000. Idle delta = 750, so busy = 250 => 25%.
        let snapshot = tracker.ingest(system(1_250, 1_300, 900, 16 * GIB, 8 * GIB), Vec::new());

        assert!((snapshot.system.cpu_percent - 25.0).abs() < 1e-4);
        assert_eq!(snapshot.sequence, 2);
    }

    #[test]
    fn process_cpu_is_normalized_across_all_logical_processors() {
        let mut tracker = RateTracker::new();
        let alpha = key(10, 1);
        let beta = key(20, 2);

        tracker.ingest(
            system(0, 0, 0, GIB, GIB),
            vec![
                process(alpha, "alpha.exe", 1_000, 100),
                process(beta, "beta.exe", 500, 100),
            ],
        );
        // Total capacity delta is 4,000 ticks. Alpha used 900 (22.5%), beta
        // used 200 (5%). A third process appears for the first time => 0%.
        let snapshot = tracker.ingest(
            system(0, 2_000, 2_000, GIB, GIB),
            vec![
                process(alpha, "alpha.exe", 1_900, 100),
                process(beta, "beta.exe", 700, 100),
                process(key(30, 3), "gamma.exe", 50_000, 100),
            ],
        );

        assert!((snapshot.processes[0].cpu_percent - 22.5).abs() < 1e-4);
        assert!((snapshot.processes[1].cpu_percent - 5.0).abs() < 1e-4);
        assert_eq!(snapshot.processes[2].cpu_percent, 0.0);
    }

    #[test]
    fn new_process_reusing_a_pid_gets_a_fresh_baseline() {
        let mut tracker = RateTracker::new();
        let old = key(10, 1);
        let new = key(10, 2);

        tracker.ingest(
            system(0, 0, 0, GIB, GIB),
            vec![process(old, "old.exe", 1_000, 100)],
        );
        let snapshot = tracker.ingest(
            system(0, 1_000, 0, GIB, GIB),
            vec![process(new, "new.exe", 500_000, 100)],
        );

        assert_eq!(snapshot.processes[0].cpu_percent, 0.0);
    }

    #[test]
    fn counter_reset_or_frozen_totals_never_produce_nan_or_negative_cpu() {
        let mut tracker = RateTracker::new();
        tracker.ingest(system(500, 500, 500, GIB, GIB), Vec::new());

        let reset = tracker.ingest(system(100, 100, 100, GIB, GIB), Vec::new());
        assert_eq!(reset.system.cpu_percent, 0.0);

        let frozen = tracker.ingest(system(100, 100, 100, GIB, GIB), Vec::new());
        assert_eq!(frozen.system.cpu_percent, 0.0);
    }

    #[test]
    fn missing_available_memory_is_clamped() {
        let mut tracker = RateTracker::new();
        let snapshot = tracker.ingest(system(0, 0, 0, 8 * GIB, 9 * GIB), Vec::new());

        assert_eq!(snapshot.system.physical_used_bytes, 0);
        assert_eq!(snapshot.system.memory_used_percent(), 0.0);
    }
}
