//! Converts cumulative Windows counters into per-interval rates.

use std::collections::HashMap;

use crate::model::{
    CpuTimes, ProcessKey, ProcessReading, ProcessSnapshot, Snapshot, SystemReading, SystemSnapshot,
};
use crate::parts::DataNeeds;

/// Stateful delta calculator for system and per-process CPU, disk, and network.
///
/// The first sample establishes a baseline, so CPU and disk rates are zero
/// until the second sample arrives.
#[derive(Debug, Clone, Default)]
pub struct RateTracker {
    previous_cpu_times: Option<CpuTimes>,
    previous_processes: HashMap<ProcessKey, PreviousProcess>,
    sequence: u64,
    had_network: bool,
}

#[derive(Debug, Clone, Copy, Default)]
struct PreviousProcess {
    cpu_time_100ns: u64,
    disk_bytes_total: u64,
    network_bytes_total: Option<u64>,
    power_trend_score: Option<f32>,
}

/// Time constant (seconds) for the 2-minute rolling power usage trend.
/// After 120 s (~2 tau), ~86% of the weight comes from the last 2 minutes.
const POWER_TREND_TAU_SECS: f64 = 60.0;

impl RateTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Turn a raw collection into display values.
    ///
    /// `elapsed_seconds` is the wall-clock time since the previous sample and
    /// is used for disk and network throughput. Pass `0.0` for the first sample.
    /// `collected` says which optional data the readings contain.
    pub fn ingest(
        &mut self,
        mut system: SystemReading,
        readings: Vec<ProcessReading>,
        elapsed_seconds: f64,
        collected: DataNeeds,
    ) -> Snapshot {
        if !collected.contains(DataNeeds::GPU) {
            // Counters that are still starting can report a false zero.
            system.gpu_percent = None;
            for gpu in &mut system.devices.gpus {
                gpu.utilization_percent = None;
                gpu.dedicated_memory_used_bytes = None;
                gpu.shared_memory_used_bytes = None;
            }
        }
        if !collected.contains(DataNeeds::POWER) {
            system.power_watts = None;
        }
        let system_power_watts = system
            .power_watts
            .filter(|watts| watts.is_finite() && *watts >= 0.0);
        self.sequence = self.sequence.wrapping_add(1);
        let elapsed_seconds = if elapsed_seconds.is_finite() && elapsed_seconds > 0.0 {
            elapsed_seconds
        } else {
            0.0
        };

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

        let mut next_processes = HashMap::with_capacity(readings.len());
        let mut processes = Vec::with_capacity(readings.len());

        for reading in readings {
            let previous = self.previous_processes.get(&reading.key);

            let cpu_percent = if total_delta == 0 {
                0.0
            } else {
                match previous {
                    Some(previous) => {
                        let process_delta = reading
                            .cpu_time_100ns
                            .saturating_sub(previous.cpu_time_100ns);
                        (process_delta as f64 / total_delta as f64 * 100.0).clamp(0.0, 100.0) as f32
                    }
                    // A process that was not present in the previous sample has
                    // no interval baseline yet.
                    None => 0.0,
                }
            };

            let disk_bytes_per_sec = match previous {
                Some(previous) if elapsed_seconds > 0.0 => {
                    reading
                        .disk_bytes_total
                        .saturating_sub(previous.disk_bytes_total) as f64
                        / elapsed_seconds
                }
                _ => 0.0,
            };

            let network_megabits_per_sec = match (reading.network_bytes_total, previous) {
                (Some(current), Some(previous)) if elapsed_seconds > 0.0 => {
                    previous.network_bytes_total.map(|previous_bytes| {
                        let delta = current.saturating_sub(previous_bytes);
                        delta as f64 * 8.0 / 1_000_000.0 / elapsed_seconds
                    })
                }
                _ => None,
            };

            let power_watts = system_power_watts.map(|pkg| pkg * (cpu_percent / 100.0));
            let power_score =
                estimate_power_score(cpu_percent, reading.gpu_percent, disk_bytes_per_sec);
            let next_trend = match previous {
                Some(previous) if elapsed_seconds > 0.0 => {
                    let trend = match previous.power_trend_score {
                        Some(prev_trend) => {
                            let alpha =
                                (1.0 - (-elapsed_seconds / POWER_TREND_TAU_SECS).exp()) as f32;
                            prev_trend + alpha * (power_score - prev_trend)
                        }
                        None => power_score,
                    };
                    Some(trend)
                }
                _ => None,
            };

            next_processes.insert(
                reading.key,
                PreviousProcess {
                    cpu_time_100ns: reading.cpu_time_100ns,
                    disk_bytes_total: reading.disk_bytes_total,
                    network_bytes_total: reading.network_bytes_total,
                    power_trend_score: next_trend,
                },
            );
            processes.push(ProcessSnapshot {
                key: reading.key,
                name: reading.name,
                description: reading.description,
                parent_pid: reading.parent_pid,
                session_id: reading.session_id,
                executable_path: reading.executable_path,
                is_windows_image: reading.is_windows_image,
                has_window: reading.has_window,
                app_id: reading.app_id,
                publisher: reading.publisher,
                efficiency_mode: reading.efficiency_mode,
                cpu_percent,
                working_set_bytes: reading.working_set_bytes,
                private_working_set_bytes: reading.private_working_set_bytes,
                private_bytes: reading.private_bytes,
                disk_bytes_per_sec,
                network_megabits_per_sec,
                gpu_percent: reading.gpu_percent,
                gpu_engine: reading.gpu_engine,
                power_watts,
                power_score,
                power_trend_score: next_trend.unwrap_or(0.0),
                isolation: reading.isolation,
                details: reading.details,
            });
        }

        self.previous_cpu_times = Some(system.cpu_times);
        self.previous_processes = next_processes;

        // A network rate needs two samples, so the first one has no value yet.
        let has_network = collected.contains(DataNeeds::PROCESS_NETWORK);
        let collected = if has_network && !(self.had_network && elapsed_seconds > 0.0) {
            collected.without(DataNeeds::PROCESS_NETWORK)
        } else {
            collected
        };
        self.had_network = has_network;

        let memory_used = system
            .physical_total_bytes
            .saturating_sub(system.physical_available_bytes);

        Snapshot {
            sequence: self.sequence,
            collected,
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
                disk_busy_percent: clamp_percent(system.disk_busy_percent),
                network_percent: clamp_percent(system.network_percent),
                gpu_percent: clamp_percent(system.gpu_percent),
                power_watts: system_power_watts,
                devices: system.devices,
                services: system.services,
                startup_apps: system.startup_apps,
                users: system.users,
                integration: system.integration,
            },
            processes,
        }
    }
}

fn clamp_percent(value: Option<f32>) -> Option<f32> {
    value.map(|value| {
        if value.is_finite() {
            value.clamp(0.0, 100.0)
        } else {
            0.0
        }
    })
}

/// Estimate an instantaneous power score from CPU, GPU, and disk activity.
fn estimate_power_score(
    cpu_percent: f32,
    gpu_percent: Option<f32>,
    disk_bytes_per_sec: f64,
) -> f32 {
    let cpu = if cpu_percent.is_finite() {
        cpu_percent.clamp(0.0, 100.0)
    } else {
        0.0
    };
    let gpu = gpu_percent
        .filter(|value| value.is_finite())
        .map_or(0.0, |value| value.clamp(0.0, 100.0));
    let disk_mb = if disk_bytes_per_sec.is_finite() {
        (disk_bytes_per_sec.max(0.0) / 1_000_000.0) as f32
    } else {
        0.0
    };
    cpu + 0.8 * gpu + (disk_mb * 0.25).min(15.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    fn ingest(
        tracker: &mut RateTracker,
        system: SystemReading,
        readings: Vec<ProcessReading>,
        elapsed_seconds: f64,
    ) -> Snapshot {
        tracker.ingest(system, readings, elapsed_seconds, DataNeeds::ALL)
    }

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
            disk_busy_percent: Some(12.5),
            network_percent: Some(3.0),
            gpu_percent: Some(7.0),
            power_watts: None,
            devices: Default::default(),
            services: Vec::new(),
            startup_apps: Vec::new(),
            users: Vec::new(),
            integration: Default::default(),
        }
    }

    fn process(key: ProcessKey, name: &str, cpu_time: u64, working_set: u64) -> ProcessReading {
        ProcessReading {
            key,
            name: name.to_string(),
            description: None,
            parent_pid: 0,
            session_id: 1,
            executable_path: None,
            is_windows_image: false,
            has_window: false,
            app_id: None,
            publisher: Some("Example Corp".to_string()),
            efficiency_mode: false,
            cpu_time_100ns: cpu_time,
            working_set_bytes: Some(working_set),
            private_working_set_bytes: Some(working_set / 2),
            private_bytes: working_set / 2,
            disk_bytes_total: 0,
            network_bytes_total: None,
            gpu_percent: None,
            gpu_engine: None,
            isolation: None,
            details: Default::default(),
        }
    }

    #[test]
    fn first_sample_is_a_zero_cpu_baseline() {
        let mut tracker = RateTracker::new();
        let snapshot = ingest(
            &mut tracker,
            system(500, 700, 500, 16 * GIB, 12 * GIB),
            vec![process(key(10, 1), "alpha.exe", 5_000, 100)],
            0.0,
        );

        assert_eq!(snapshot.sequence, 1);
        assert_eq!(snapshot.system.cpu_percent, 0.0);
        assert_eq!(snapshot.processes[0].cpu_percent, 0.0);
        assert_eq!(snapshot.processes[0].disk_bytes_per_sec, 0.0);
        assert_eq!(snapshot.processes[0].network_megabits_per_sec, None);
        assert_eq!(snapshot.system.physical_used_bytes, 4 * GIB);
        assert_eq!(snapshot.system.process_count, 42);
        assert_eq!(snapshot.system.disk_busy_percent, Some(12.5));
        assert_eq!(snapshot.system.network_percent, Some(3.0));
        assert_eq!(snapshot.system.gpu_percent, Some(7.0));
    }

    #[test]
    fn system_cpu_uses_busy_delta_over_total_delta() {
        let mut tracker = RateTracker::new();
        ingest(
            &mut tracker,
            system(500, 700, 500, 16 * GIB, 8 * GIB),
            Vec::new(),
            0.0,
        );
        // First total = 700 + 500 = 1,200. Second total = 1,300 + 900 = 2,200,
        // so total delta = 1,000. Idle delta = 750, so busy = 250 => 25%.
        let snapshot = ingest(
            &mut tracker,
            system(1_250, 1_300, 900, 16 * GIB, 8 * GIB),
            Vec::new(),
            1.0,
        );

        assert!((snapshot.system.cpu_percent - 25.0).abs() < 1e-4);
        assert_eq!(snapshot.sequence, 2);
    }

    #[test]
    fn process_cpu_is_normalized_across_all_logical_processors() {
        let mut tracker = RateTracker::new();
        let alpha = key(10, 1);
        let beta = key(20, 2);

        ingest(
            &mut tracker,
            system(0, 0, 0, GIB, GIB),
            vec![
                process(alpha, "alpha.exe", 1_000, 100),
                process(beta, "beta.exe", 500, 100),
            ],
            0.0,
        );
        // Total capacity delta is 4,000 ticks. Alpha used 900 (22.5%), beta
        // used 200 (5%). A third process appears for the first time => 0%.
        let snapshot = ingest(
            &mut tracker,
            system(0, 2_000, 2_000, GIB, GIB),
            vec![
                process(alpha, "alpha.exe", 1_900, 100),
                process(beta, "beta.exe", 700, 100),
                process(key(30, 3), "gamma.exe", 50_000, 100),
            ],
            1.0,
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

        ingest(
            &mut tracker,
            system(0, 0, 0, GIB, GIB),
            vec![process(old, "old.exe", 1_000, 100)],
            0.0,
        );
        let snapshot = ingest(
            &mut tracker,
            system(0, 1_000, 0, GIB, GIB),
            vec![process(new, "new.exe", 500_000, 100)],
            1.0,
        );

        assert_eq!(snapshot.processes[0].cpu_percent, 0.0);
    }

    #[test]
    fn counter_reset_or_frozen_totals_never_produce_nan_or_negative_cpu() {
        let mut tracker = RateTracker::new();
        ingest(
            &mut tracker,
            system(500, 500, 500, GIB, GIB),
            Vec::new(),
            0.0,
        );

        let reset = ingest(
            &mut tracker,
            system(100, 100, 100, GIB, GIB),
            Vec::new(),
            1.0,
        );
        assert_eq!(reset.system.cpu_percent, 0.0);

        let frozen = ingest(
            &mut tracker,
            system(100, 100, 100, GIB, GIB),
            Vec::new(),
            1.0,
        );
        assert_eq!(frozen.system.cpu_percent, 0.0);
    }

    #[test]
    fn missing_available_memory_is_clamped() {
        let mut tracker = RateTracker::new();
        let snapshot = ingest(
            &mut tracker,
            system(0, 0, 0, 8 * GIB, 9 * GIB),
            Vec::new(),
            0.0,
        );

        assert_eq!(snapshot.system.physical_used_bytes, 0);
        assert_eq!(snapshot.system.memory_used_percent(), 0.0);
    }

    #[test]
    fn disk_and_network_rates_use_elapsed_wall_time() {
        let mut tracker = RateTracker::new();
        let alpha = key(10, 1);

        let mut first = process(alpha, "alpha.exe", 1_000, 100);
        first.disk_bytes_total = 4_000;
        first.network_bytes_total = Some(10_000);
        first.gpu_percent = Some(6.5);
        first.publisher = Some("Acme".to_string());
        first.efficiency_mode = true;
        ingest(&mut tracker, system(0, 0, 0, GIB, GIB), vec![first], 0.0);

        let mut second = process(alpha, "alpha.exe", 1_000, 100);
        second.disk_bytes_total = 2_004_000;
        second.network_bytes_total = Some(310_000);
        second.gpu_percent = Some(4.0);
        second.publisher = Some("Acme".to_string());
        second.efficiency_mode = true;
        let snapshot = ingest(&mut tracker, system(0, 0, 0, GIB, GIB), vec![second], 2.0);

        let process = &snapshot.processes[0];
        assert!((process.disk_bytes_per_sec - 1_000_000.0).abs() < 1e-6);
        // 300,000 bytes over 2 seconds = 150,000 B/s = 1.2 Mbit/s.
        assert!((process.network_megabits_per_sec.unwrap() - 1.2).abs() < 1e-9);
        assert_eq!(process.gpu_percent, Some(4.0));
        assert_eq!(process.publisher.as_deref(), Some("Acme"));
        assert!(process.efficiency_mode);
    }

    #[test]
    fn new_process_has_unknown_network_until_baseline_exists() {
        let mut tracker = RateTracker::new();
        let alpha = key(10, 1);

        let mut first = process(alpha, "alpha.exe", 1_000, 100);
        first.network_bytes_total = Some(5_000);
        ingest(&mut tracker, system(0, 0, 0, GIB, GIB), vec![first], 0.0);

        let mut second = process(alpha, "alpha.exe", 1_000, 100);
        second.network_bytes_total = Some(15_000);
        let snapshot = ingest(
            &mut tracker,
            system(0, 1_000, 0, GIB, GIB),
            vec![second],
            1.0,
        );

        assert!((snapshot.processes[0].network_megabits_per_sec.unwrap() - 0.08).abs() < 1e-9);
    }

    #[test]
    fn system_metrics_are_clamped_to_valid_range() {
        let mut tracker = RateTracker::new();
        let mut reading = system(0, 0, 0, GIB, GIB);
        reading.disk_busy_percent = Some(180.0);
        reading.network_percent = Some(-4.0);
        reading.gpu_percent = Some(f32::NAN);
        let snapshot = ingest(&mut tracker, reading, Vec::new(), 0.0);

        assert_eq!(snapshot.system.disk_busy_percent, Some(100.0));
        assert_eq!(snapshot.system.network_percent, Some(0.0));
        assert_eq!(snapshot.system.gpu_percent, Some(0.0));
    }

    #[test]
    fn network_is_not_reported_as_collected_until_a_rate_exists() {
        let mut tracker = RateTracker::new();
        let reading = || system(0, 0, 0, GIB, GIB);
        let without_network = DataNeeds::ALL.without(DataNeeds::PROCESS_NETWORK);

        let off = tracker.ingest(reading(), Vec::new(), 0.0, DataNeeds::NONE);
        assert_eq!(off.collected, DataNeeds::NONE);
        let starting = tracker.ingest(reading(), Vec::new(), 1.0, DataNeeds::ALL);
        assert_eq!(starting.collected, without_network);
        let running = tracker.ingest(reading(), Vec::new(), 1.0, DataNeeds::ALL);
        assert_eq!(running.collected, DataNeeds::ALL);
    }

    #[test]
    fn gpu_use_is_unknown_until_it_is_collected() {
        let mut tracker = RateTracker::new();
        let reading = || {
            let mut reading = system(0, 0, 0, GIB, GIB);
            reading.gpu_percent = Some(0.0);
            reading.devices.gpus = vec![crate::model::GpuDeviceSnapshot {
                utilization_percent: Some(0.0),
                ..Default::default()
            }];
            reading
        };
        let waiting = tracker.ingest(reading(), Vec::new(), 0.0, DataNeeds::NONE);
        assert_eq!(waiting.system.gpu_percent, None);
        assert_eq!(waiting.system.devices.gpus[0].utilization_percent, None);
        let ready = tracker.ingest(reading(), Vec::new(), 1.0, DataNeeds::GPU);
        assert_eq!(ready.system.gpu_percent, Some(0.0));
    }

    #[test]
    fn power_watts_apportions_measured_package_power_and_clears_when_uncollected() {
        let mut tracker = RateTracker::new();
        let alpha = key(10, 1);

        let mut s1 = system(0, 0, 0, GIB, GIB);
        s1.power_watts = Some(40.0);
        tracker.ingest(
            s1,
            vec![process(alpha, "alpha.exe", 1_000, 100)],
            0.0,
            DataNeeds::POWER,
        );

        // Alpha uses 25% of total CPU while package draws 40 W => ~10.0 W.
        let mut s2 = system(0, 2_000, 2_000, GIB, GIB);
        s2.power_watts = Some(40.0);
        let ready = tracker.ingest(
            s2,
            vec![process(alpha, "alpha.exe", 2_000, 100)],
            1.0,
            DataNeeds::POWER,
        );
        assert_eq!(ready.system.power_watts, Some(40.0));
        assert!((ready.processes[0].power_watts.unwrap() - 10.0).abs() < 1e-4);

        // Without DataNeeds::POWER, system and process watts stay None.
        let mut s3 = system(0, 4_000, 4_000, GIB, GIB);
        s3.power_watts = Some(40.0);
        let off = tracker.ingest(
            s3,
            vec![process(alpha, "alpha.exe", 3_000, 100)],
            1.0,
            DataNeeds::NONE,
        );
        assert_eq!(off.system.power_watts, None);
        assert_eq!(off.processes[0].power_watts, None);
    }

    #[test]
    fn power_usage_and_trend_reflect_instant_and_sustained_load() {
        use crate::model::PowerUsage;

        let mut tracker = RateTracker::new();
        let alpha = key(10, 1);

        // Baseline tick.
        ingest(
            &mut tracker,
            system(0, 0, 0, GIB, GIB),
            vec![process(alpha, "alpha.exe", 0, 100)],
            0.0,
        );

        // First real interval: 50% CPU => Very high, seeds trend.
        let first = ingest(
            &mut tracker,
            system(0, 1_000, 1_000, GIB, GIB),
            vec![process(alpha, "alpha.exe", 1_000, 100)],
            1.0,
        );
        assert_eq!(first.processes[0].power_usage(), PowerUsage::VeryHigh);
        assert_eq!(first.processes[0].power_usage_trend(), PowerUsage::VeryHigh);

        // Suddenly idle for 1 second: instant drops to Very low, trend stays high!
        let brief_idle = ingest(
            &mut tracker,
            system(0, 2_000, 2_000, GIB, GIB),
            vec![process(alpha, "alpha.exe", 1_000, 100)],
            1.0,
        );
        assert_eq!(brief_idle.processes[0].power_usage(), PowerUsage::VeryLow);
        assert_eq!(
            brief_idle.processes[0].power_usage_trend(),
            PowerUsage::VeryHigh
        );

        // Stay idle for 180 seconds: trend decays down to Low/VeryLow.
        let long_idle = ingest(
            &mut tracker,
            system(0, 3_000, 3_000, GIB, GIB),
            vec![process(alpha, "alpha.exe", 1_000, 100)],
            180.0,
        );
        assert!(long_idle.processes[0].power_usage_trend() <= PowerUsage::Low);
    }
}
