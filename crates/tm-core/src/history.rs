//! Short, bounded per-process history for the preview pane and export.
//!
//! Nothing is recorded unless an active feature asks for it. When recording is
//! active, each live process keeps a ring of fixed-size 24-byte [`ProcessSample`]
//! records covering the configured window in minutes, and exited processes are
//! pruned on the next sample.
//!
//! # Measured memory cost (at 1s refresh, 24 bytes/sample)
//!
//! | Window | Samples/process | 300 processes (data) | 500 processes (data) |
//! |---|---|---|---|
//! | 1 min | 60 | ~0.41 MiB | ~0.69 MiB |
//! | 2 min | 120 | ~0.82 MiB | ~1.37 MiB |
//! | 5 min | 300 | ~2.06 MiB | ~3.43 MiB |
//! | 10 min | 600 | ~4.12 MiB | ~6.87 MiB |
//!
//! Including `VecDeque` growth slack and `HashMap` table overhead, an 8 MiB
//! hard ceiling (`MAX_HISTORY_BYTES`) keeps history well within Oxet's 50 MB
//! private working set budget even on very busy systems.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::mem::size_of;

use crate::model::{ProcessKey, ProcessSnapshot};
use crate::parts::DataNeeds;

/// Allowed choices for the process history window, in minutes.
pub const HISTORY_MINUTES_CHOICES: [u32; 4] = [1, 2, 5, 10];

/// Default process history window, in minutes.
pub const DEFAULT_HISTORY_MINUTES: u32 = 5;

/// Maximum samples per process (10 minutes at 1s refresh).
pub const MAX_SAMPLES_PER_PROCESS: usize = 600;

/// Hard heap memory cap for all per-process history combined (8 MiB).
pub const MAX_HISTORY_BYTES: usize = 8 * 1024 * 1024;

/// Sentinel stored in [`ProcessSample::ram_kib`] when RAM is unavailable.
const RAM_UNAVAILABLE: u32 = u32::MAX;

/// Approximate per-slot overhead in `HashMap<ProcessKey, VecDeque<ProcessSample>>`
/// (key + `VecDeque` header + 1 control byte).
const MAP_BUCKET_BYTES: usize = size_of::<ProcessKey>() + size_of::<VecDeque<ProcessSample>>() + 1;

/// One point in a process's short history.
///
/// Kept to exactly 24 bytes with no heap allocations so hundreds of processes
/// over several minutes stay within a few megabytes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProcessSample {
    /// Monotonic sample counter, used to align series across a process group.
    pub seq: u32,
    /// CPU usage in `0.0..=100.0`.
    pub cpu_percent: f32,
    /// Private working set in KiB (`u32::MAX` when unavailable; up to ~4 TiB).
    pub ram_kib: u32,
    /// Disk throughput in bytes per second.
    pub disk_bytes_per_sec: f32,
    /// Network throughput in megabits per second (`NaN` when unavailable).
    pub network_mbps: f32,
    /// GPU utilization in `0.0..=100.0` (`NaN` when unavailable).
    pub gpu_percent: f32,
}

const _: () = assert!(size_of::<ProcessSample>() == 24);

impl ProcessSample {
    /// Private working set in bytes, if it was readable for this sample.
    pub fn ram_bytes(&self) -> Option<u64> {
        (self.ram_kib != RAM_UNAVAILABLE).then(|| u64::from(self.ram_kib) * 1024)
    }

    /// Network throughput in Mbps, if network collection was active.
    pub fn network_mbps(&self) -> Option<f32> {
        self.network_mbps.is_finite().then_some(self.network_mbps)
    }

    /// GPU utilization percent, if GPU collection was active.
    pub fn gpu_percent(&self) -> Option<f32> {
        self.gpu_percent.is_finite().then_some(self.gpu_percent)
    }

    fn from_snapshot(process: &ProcessSnapshot, collected: DataNeeds, seq: u32) -> Self {
        let ram_kib = process
            .private_working_set_bytes
            .map_or(RAM_UNAVAILABLE, |bytes| {
                (bytes / 1024).min(u64::from(RAM_UNAVAILABLE - 1)) as u32
            });
        let network_mbps = if collected.contains(DataNeeds::PROCESS_NETWORK) {
            process
                .network_megabits_per_sec
                .filter(|v| v.is_finite() && *v >= 0.0)
                .map_or(f32::NAN, |v| v as f32)
        } else {
            f32::NAN
        };
        let gpu_percent = if collected.contains(DataNeeds::GPU) {
            process
                .gpu_percent
                .filter(|v| v.is_finite() && *v >= 0.0)
                .unwrap_or(f32::NAN)
        } else {
            f32::NAN
        };
        Self {
            seq,
            cpu_percent: if process.cpu_percent.is_finite() {
                process.cpu_percent.clamp(0.0, 100.0)
            } else {
                0.0
            },
            ram_kib,
            disk_bytes_per_sec: if process.disk_bytes_per_sec.is_finite()
                && process.disk_bytes_per_sec >= 0.0
            {
                process.disk_bytes_per_sec as f32
            } else {
                0.0
            },
            network_mbps,
            gpu_percent,
        }
    }
}

/// Clamp a configured window to one of [`HISTORY_MINUTES_CHOICES`].
pub fn sanitize_history_minutes(minutes: u32) -> u32 {
    if HISTORY_MINUTES_CHOICES.contains(&minutes) {
        minutes
    } else {
        DEFAULT_HISTORY_MINUTES
    }
}

/// Maximum number of samples kept per process for a given window and refresh interval.
pub fn history_capacity(minutes: u32, refresh_ms: u64) -> usize {
    let minutes = u64::from(sanitize_history_minutes(minutes));
    let interval = refresh_ms.max(1000);
    let samples = (minutes * 60_000) / interval;
    (samples as usize).clamp(1, MAX_SAMPLES_PER_PROCESS)
}

/// Bounded ring-buffer store of recent per-process resource samples.
#[derive(Debug, Clone)]
pub struct ProcessHistory {
    entries: HashMap<ProcessKey, VecDeque<ProcessSample>>,
    /// Shared `(seq, local_seconds_of_day)` timeline across all live processes.
    timestamps: VecDeque<(u32, u32)>,
    capacity: usize,
    max_bytes: usize,
    seq: u32,
}

impl Default for ProcessHistory {
    fn default() -> Self {
        Self::new()
    }
}

impl ProcessHistory {
    pub fn new() -> Self {
        Self::with_max_bytes(MAX_HISTORY_BYTES)
    }

    pub fn with_max_bytes(max_bytes: usize) -> Self {
        Self {
            entries: HashMap::new(),
            timestamps: VecDeque::new(),
            capacity: history_capacity(DEFAULT_HISTORY_MINUTES, 1000),
            max_bytes,
            seq: 0,
        }
    }

    /// Release all recorded samples and backing buffers so idle cost is zero.
    pub fn clear(&mut self) {
        if !self.entries.is_empty() || self.entries.capacity() > 0 {
            self.entries.clear();
            self.entries.shrink_to_fit();
        }
        if !self.timestamps.is_empty() || self.timestamps.capacity() > 0 {
            self.timestamps.clear();
            self.timestamps.shrink_to_fit();
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn process_count(&self) -> usize {
        self.entries.len()
    }

    pub fn sample_count(&self) -> usize {
        self.entries.values().map(VecDeque::len).sum()
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Accounted heap bytes currently held by this history store.
    pub fn memory_bytes(&self) -> usize {
        let map_bytes = self.entries.capacity() * MAP_BUCKET_BYTES;
        let ring_bytes: usize = self
            .entries
            .values()
            .map(|ring| ring.capacity() * size_of::<ProcessSample>())
            .sum();
        let time_bytes = self.timestamps.capacity() * size_of::<(u32, u32)>();
        map_bytes + ring_bytes + time_bytes
    }

    /// Update the retention window and trim existing rings if the cap shrank.
    pub fn configure(&mut self, minutes: u32, refresh_ms: u64) {
        let next = history_capacity(minutes, refresh_ms);
        if next == self.capacity {
            return;
        }
        self.capacity = next;
        for ring in self.entries.values_mut() {
            while ring.len() > next {
                ring.pop_front();
            }
            if ring.capacity() > next * 2 {
                ring.shrink_to_fit();
            }
        }
        while self.timestamps.len() > next {
            self.timestamps.pop_front();
        }
        if self.timestamps.capacity() > next * 2 {
            self.timestamps.shrink_to_fit();
        }
    }

    /// Record one snapshot for all live processes, pruning exited ones and
    /// enforcing the memory budget.
    pub fn record(
        &mut self,
        processes: &[ProcessSnapshot],
        collected: DataNeeds,
        minutes: u32,
        refresh_ms: u64,
    ) {
        self.record_at(processes, collected, minutes, refresh_ms, 0);
    }

    /// Record one snapshot stamped with the local clock time (seconds since midnight).
    pub fn record_at(
        &mut self,
        processes: &[ProcessSnapshot],
        collected: DataNeeds,
        minutes: u32,
        refresh_ms: u64,
        clock_secs: u32,
    ) {
        self.configure(minutes, refresh_ms);
        if processes.is_empty() {
            self.clear();
            return;
        }
        self.seq = self.seq.wrapping_add(1);
        let seq = self.seq;

        let cap = self.capacity;
        if self.timestamps.len() >= cap {
            self.timestamps.pop_front();
        }
        self.timestamps.push_back((seq, clock_secs % 86_400));

        let live: HashSet<ProcessKey> = processes.iter().map(|p| p.key).collect();
        self.entries.retain(|key, _| live.contains(key));

        for process in processes {
            let sample = ProcessSample::from_snapshot(process, collected, seq);
            let ring = self.entries.entry(process.key).or_default();
            if ring.len() >= cap {
                ring.pop_front();
            }
            ring.push_back(sample);
        }

        self.enforce_budget();
    }

    /// Local clock time (seconds since midnight) recorded for a sample sequence.
    pub fn timestamp_for(&self, seq: u32) -> Option<u32> {
        self.timestamps
            .iter()
            .rev()
            .find_map(|&(s, secs)| (s == seq).then_some(secs))
    }

    /// Samples recorded for a single process, oldest first.
    pub fn series(&self, key: ProcessKey) -> Option<&VecDeque<ProcessSample>> {
        self.entries.get(&key)
    }

    /// Combined samples across one or more processes (such as an app group),
    /// aligned by sample sequence and ordered oldest first.
    pub fn combined_series(&self, keys: &[ProcessKey]) -> Vec<ProcessSample> {
        if keys.is_empty() {
            return Vec::new();
        }
        if keys.len() == 1 {
            return self
                .entries
                .get(&keys[0])
                .map(|ring| ring.iter().copied().collect())
                .unwrap_or_default();
        }

        #[derive(Default)]
        struct Accum {
            cpu: f32,
            ram_kib: u64,
            has_ram: bool,
            disk: f32,
            network: f32,
            has_network: bool,
            gpu: f32,
            has_gpu: bool,
        }

        // Order sequences relative to the current sequence so wrap-around stays monotonic.
        let now = self.seq;
        let mut by_age: BTreeMap<u32, (u32, Accum)> = BTreeMap::new();
        for key in keys {
            let Some(ring) = self.entries.get(key) else {
                continue;
            };
            for sample in ring {
                // Larger age = older sample; invert so BTreeMap iterates oldest -> newest.
                let age = now.wrapping_sub(sample.seq);
                let sort_key = u32::MAX - age;
                let entry = by_age
                    .entry(sort_key)
                    .or_insert_with(|| (sample.seq, Accum::default()));
                let acc = &mut entry.1;
                acc.cpu += sample.cpu_percent;
                if sample.ram_kib != RAM_UNAVAILABLE {
                    acc.ram_kib += u64::from(sample.ram_kib);
                    acc.has_ram = true;
                }
                acc.disk += sample.disk_bytes_per_sec;
                if sample.network_mbps.is_finite() {
                    acc.network += sample.network_mbps;
                    acc.has_network = true;
                }
                if sample.gpu_percent.is_finite() {
                    acc.gpu += sample.gpu_percent;
                    acc.has_gpu = true;
                }
            }
        }

        by_age
            .into_values()
            .map(|(seq, acc)| ProcessSample {
                seq,
                cpu_percent: acc.cpu.clamp(0.0, 100.0),
                ram_kib: if acc.has_ram {
                    acc.ram_kib.min(u64::from(RAM_UNAVAILABLE - 1)) as u32
                } else {
                    RAM_UNAVAILABLE
                },
                disk_bytes_per_sec: acc.disk,
                network_mbps: if acc.has_network {
                    acc.network
                } else {
                    f32::NAN
                },
                gpu_percent: if acc.has_gpu {
                    acc.gpu.clamp(0.0, 100.0)
                } else {
                    f32::NAN
                },
            })
            .collect()
    }

    fn enforce_budget(&mut self) {
        if self.memory_bytes() <= self.max_bytes {
            return;
        }
        // Trim oldest samples from the longest rings until within budget.
        let mut target = self.capacity;
        while self.memory_bytes() > self.max_bytes && target > 1 {
            target = (target / 2).max(1);
            for ring in self.entries.values_mut() {
                while ring.len() > target {
                    ring.pop_front();
                }
                ring.shrink_to_fit();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ProcessDetails;

    fn snapshot(
        pid: u32,
        cpu: f32,
        ram_mib: u64,
        disk: f64,
        net: Option<f64>,
        gpu: Option<f32>,
    ) -> ProcessSnapshot {
        ProcessSnapshot {
            key: ProcessKey {
                pid,
                start_time_100ns: u64::from(pid),
            },
            name: format!("proc-{pid}.exe"),
            description: None,
            parent_pid: 0,
            session_id: 1,
            executable_path: None,
            is_windows_image: false,
            has_window: false,
            app_id: None,
            publisher: None,
            efficiency_mode: false,
            cpu_percent: cpu,
            working_set_bytes: Some(ram_mib * 1024 * 1024),
            private_working_set_bytes: Some(ram_mib * 1024 * 1024),
            private_bytes: ram_mib * 1024 * 1024,
            disk_bytes_per_sec: disk,
            network_megabits_per_sec: net,
            gpu_percent: gpu,
            gpu_engine: None,
            power_watts: None,
            power_score: 0.0,
            power_trend_score: 0.0,
            isolation: None,
            details: ProcessDetails::default(),
        }
    }

    #[test]
    fn sample_size_and_idle_memory_are_minimal() {
        assert_eq!(size_of::<ProcessSample>(), 24);
        let mut history = ProcessHistory::new();
        assert!(history.is_empty());
        assert_eq!(history.memory_bytes(), 0);

        let procs = [snapshot(1, 5.0, 100, 1024.0, Some(1.5), Some(10.0))];
        history.record_at(&procs, DataNeeds::ALL, 5, 1000, 34_938);
        assert!(history.memory_bytes() > 0);
        assert_eq!(history.timestamp_for(1), Some(34_938));

        history.clear();
        assert!(history.is_empty());
        assert_eq!(history.memory_bytes(), 0);
        assert_eq!(history.timestamp_for(1), None);
    }

    #[test]
    fn ring_respects_minutes_refresh_and_prunes_exited_processes() {
        let mut history = ProcessHistory::new();
        assert_eq!(history_capacity(1, 1000), 60);
        assert_eq!(history_capacity(2, 2000), 60);
        assert_eq!(history_capacity(5, 1000), 300);
        assert_eq!(history_capacity(10, 5000), 120);
        assert_eq!(sanitize_history_minutes(99), DEFAULT_HISTORY_MINUTES);

        let p1 = snapshot(1, 10.0, 50, 0.0, None, None);
        let p2 = snapshot(2, 20.0, 80, 0.0, None, None);

        // 70 samples with a 1-minute window at 1s keeps the latest 60.
        for _ in 0..70 {
            history.record(&[p1.clone(), p2.clone()], DataNeeds::NONE, 1, 1000);
        }
        assert_eq!(history.series(p1.key).unwrap().len(), 60);
        assert_eq!(history.series(p1.key).unwrap().front().unwrap().seq, 11);
        assert_eq!(history.series(p1.key).unwrap().back().unwrap().seq, 70);

        // Switching refresh interval from 1s to 5s trims the ring to 12 samples.
        history.configure(1, 5000);
        assert_eq!(history.series(p1.key).unwrap().len(), 12);

        // When p2 exits, it is pruned immediately.
        history.record(std::slice::from_ref(&p1), DataNeeds::NONE, 1, 5000);
        assert!(history.series(p2.key).is_none());
        assert_eq!(history.process_count(), 1);
    }

    #[test]
    fn combined_series_sums_group_members_aligned_by_sequence() {
        let mut history = ProcessHistory::new();
        let a = snapshot(10, 12.5, 100, 500.0, Some(2.0), Some(15.0));
        let b = snapshot(11, 7.5, 50, 250.0, None, Some(5.0));

        // First tick has only `a`, second tick has both `a` and `b`.
        history.record(std::slice::from_ref(&a), DataNeeds::ALL, 5, 1000);
        history.record(&[a.clone(), b.clone()], DataNeeds::ALL, 5, 1000);

        let series = history.combined_series(&[a.key, b.key]);
        assert_eq!(series.len(), 2);

        assert_eq!(series[0].seq, 1);
        assert_eq!(series[0].cpu_percent, 12.5);
        assert_eq!(series[0].ram_bytes(), Some(100 * 1024 * 1024));
        assert_eq!(series[0].disk_bytes_per_sec, 500.0);
        assert_eq!(series[0].network_mbps(), Some(2.0));
        assert_eq!(series[0].gpu_percent(), Some(15.0));

        assert_eq!(series[1].seq, 2);
        assert_eq!(series[1].cpu_percent, 20.0);
        assert_eq!(series[1].ram_bytes(), Some(150 * 1024 * 1024));
        assert_eq!(series[1].disk_bytes_per_sec, 750.0);
        assert_eq!(series[1].network_mbps(), Some(2.0));
        assert_eq!(series[1].gpu_percent(), Some(20.0));
    }

    #[test]
    fn unavailable_optional_metrics_stay_absent() {
        let mut history = ProcessHistory::new();
        let p = snapshot(5, 3.0, 20, 0.0, Some(1.0), Some(5.0));
        history.record(std::slice::from_ref(&p), DataNeeds::NONE, 5, 1000);
        let sample = history.series(p.key).unwrap()[0];
        assert_eq!(sample.network_mbps(), None);
        assert_eq!(sample.gpu_percent(), None);
    }

    #[test]
    fn measured_memory_stays_within_budget_at_scale() {
        // 300 processes over a full 5-minute window (300 samples at 1 Hz).
        let procs: Vec<ProcessSnapshot> = (1..=300)
            .map(|pid| snapshot(pid, 0.2, 40, 1024.0, Some(0.1), Some(0.5)))
            .collect();
        let mut history = ProcessHistory::new();
        for _ in 0..300 {
            history.record(&procs, DataNeeds::ALL, 5, 1000);
        }
        assert_eq!(history.process_count(), 300);
        assert_eq!(history.sample_count(), 300 * 300);
        // Raw data is ~2.06 MiB; with VecDeque growth slack, must stay well under 5 MiB.
        assert!(
            history.memory_bytes() < 5 * 1024 * 1024,
            "300x300 history used {} bytes",
            history.memory_bytes()
        );

        // Tight budget test: a 256 KiB cap trims old samples rather than exceeding the limit.
        let mut capped = ProcessHistory::with_max_bytes(256 * 1024);
        for _ in 0..60 {
            capped.record(&procs, DataNeeds::ALL, 5, 1000);
        }
        assert!(
            capped.memory_bytes() <= 256 * 1024,
            "capped history used {} bytes",
            capped.memory_bytes()
        );
    }
}
