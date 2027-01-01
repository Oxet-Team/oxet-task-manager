//! Sorting and filtering for process snapshots.

use std::cmp::Ordering;

use crate::model::{ProcessIsolation, ProcessSnapshot};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessSortColumn {
    Name,
    Status,
    Publisher,
    CpuPercent,
    Ram,
    Disk,
    Network,
    Gpu,
    GpuEngine,
    Power,
    PowerUsage,
    PowerUsageTrend,
    Isolation,
    ProcessName,
    Pid,
    CommandLine,
    RamFull,
    RamBoth,
}

impl ProcessSortColumn {
    /// Direction used when switching to this column.
    pub fn default_direction(self) -> SortDirection {
        match self {
            Self::Name
            | Self::Status
            | Self::Publisher
            | Self::GpuEngine
            | Self::Isolation
            | Self::ProcessName
            | Self::Pid
            | Self::CommandLine => SortDirection::Ascending,
            Self::CpuPercent
            | Self::Ram
            | Self::RamFull
            | Self::RamBoth
            | Self::Disk
            | Self::Network
            | Self::Gpu
            | Self::Power
            | Self::PowerUsage
            | Self::PowerUsageTrend => SortDirection::Descending,
        }
    }

    const ALL: [Self; 18] = [
        Self::Name,
        Self::Status,
        Self::Publisher,
        Self::CpuPercent,
        Self::Ram,
        Self::Disk,
        Self::Network,
        Self::Gpu,
        Self::GpuEngine,
        Self::Power,
        Self::PowerUsage,
        Self::PowerUsageTrend,
        Self::Isolation,
        Self::ProcessName,
        Self::Pid,
        Self::CommandLine,
        Self::RamFull,
        Self::RamBoth,
    ];

    /// Column part ID used in layouts.
    pub fn part_id(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Status => "status",
            Self::Publisher => "publisher",
            Self::CpuPercent => "cpu",
            Self::Ram => "ram",
            Self::Disk => "disk",
            Self::Network => "network",
            Self::Gpu => "gpu",
            Self::GpuEngine => "gpu_engine",
            Self::Power => "power",
            Self::PowerUsage => "power_usage",
            Self::PowerUsageTrend => "power_usage_trend",
            Self::Isolation => "isolation",
            Self::ProcessName => "process_name",
            Self::Pid => "pid",
            Self::CommandLine => "command_line",
            Self::RamFull => "ram_full",
            Self::RamBoth => "ram_both",
        }
    }

    pub fn from_part_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|column| column.part_id() == id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortDirection {
    Ascending,
    Descending,
}

impl SortDirection {
    pub fn reversed(self) -> Self {
        match self {
            Self::Ascending => Self::Descending,
            Self::Descending => Self::Ascending,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessSort {
    pub column: ProcessSortColumn,
    pub direction: SortDirection,
}

impl Default for ProcessSort {
    fn default() -> Self {
        Self {
            column: ProcessSortColumn::CpuPercent,
            direction: SortDirection::Descending,
        }
    }
}

impl ProcessSort {
    /// Clicking the active column flips it; another column starts in its
    /// natural direction.
    pub fn toggled(self, column: ProcessSortColumn) -> Self {
        if self.column == column {
            Self {
                column,
                direction: self.direction.reversed(),
            }
        } else {
            Self {
                column,
                direction: column.default_direction(),
            }
        }
    }
}

/// Sort in place. Ties are resolved by name, PID, then creation time so the
/// table order stays stable between samples.
pub fn sort_processes(processes: &mut [ProcessSnapshot], sort: ProcessSort) {
    processes.sort_by(|a, b| {
        let primary = match sort.column {
            ProcessSortColumn::Name => compare_names(&a.display_name(), &b.display_name()),
            ProcessSortColumn::ProcessName => compare_names(&a.name, &b.name),
            ProcessSortColumn::Pid => a.key.pid.cmp(&b.key.pid),
            ProcessSortColumn::CommandLine => compare_optional_names(
                a.details.command_line.as_deref().unwrap_or(""),
                b.details.command_line.as_deref().unwrap_or(""),
            ),
            ProcessSortColumn::Status => a.efficiency_mode.cmp(&b.efficiency_mode),
            ProcessSortColumn::Publisher => compare_optional_names(
                a.publisher.as_deref().unwrap_or(""),
                b.publisher.as_deref().unwrap_or(""),
            ),
            ProcessSortColumn::CpuPercent => a.cpu_percent.total_cmp(&b.cpu_percent),
            ProcessSortColumn::Ram | ProcessSortColumn::RamBoth => a
                .private_working_set_bytes
                .cmp(&b.private_working_set_bytes),
            ProcessSortColumn::RamFull => a.working_set_bytes.cmp(&b.working_set_bytes),
            ProcessSortColumn::Disk => a.disk_bytes_per_sec.total_cmp(&b.disk_bytes_per_sec),
            ProcessSortColumn::Network => {
                compare_optional_rates(a.network_megabits_per_sec, b.network_megabits_per_sec)
            }
            ProcessSortColumn::Gpu => compare_optional_f32(a.gpu_percent, b.gpu_percent),
            ProcessSortColumn::GpuEngine => compare_optional_names(
                a.gpu_engine.as_deref().unwrap_or(""),
                b.gpu_engine.as_deref().unwrap_or(""),
            ),
            ProcessSortColumn::Power => compare_optional_f32(a.power_watts, b.power_watts),
            ProcessSortColumn::PowerUsage => a.power_usage().cmp(&b.power_usage()),
            ProcessSortColumn::PowerUsageTrend => a.power_usage_trend().cmp(&b.power_usage_trend()),
            ProcessSortColumn::Isolation => compare_optional_isolation(a.isolation, b.isolation),
        };
        let ordered = match sort.direction {
            SortDirection::Ascending => primary,
            SortDirection::Descending => primary.reverse(),
        };

        ordered
            .then_with(|| compare_names(&a.name, &b.name))
            .then_with(|| a.key.pid.cmp(&b.key.pid))
            .then_with(|| a.key.start_time_100ns.cmp(&b.key.start_time_100ns))
    });
}

/// Returns owned rows matching a case-insensitive software name, process name,
/// publisher, or PID substring. An empty query matches everything.
pub fn filter_processes(processes: &[ProcessSnapshot], query: &str) -> Vec<ProcessSnapshot> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return processes.to_vec();
    }

    processes
        .iter()
        .filter(|process| {
            let publisher_matches = process
                .publisher
                .as_deref()
                .is_some_and(|publisher| publisher.to_lowercase().contains(&query));
            process.name.to_lowercase().contains(&query)
                || process.display_name().to_lowercase().contains(&query)
                || publisher_matches
                || process.key.pid.to_string().contains(&query)
        })
        .cloned()
        .collect()
}

fn compare_names(a: &str, b: &str) -> Ordering {
    a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase())
}

fn compare_optional_names(a: &str, b: &str) -> Ordering {
    match (a.is_empty(), b.is_empty()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => compare_names(a, b),
    }
}

fn compare_optional_rates(a: Option<f64>, b: Option<f64>) -> Ordering {
    a.unwrap_or(-1.0).total_cmp(&b.unwrap_or(-1.0))
}

fn compare_optional_f32(a: Option<f32>, b: Option<f32>) -> Ordering {
    a.unwrap_or(-1.0).total_cmp(&b.unwrap_or(-1.0))
}

fn compare_optional_isolation(
    a: Option<ProcessIsolation>,
    b: Option<ProcessIsolation>,
) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) => a.cmp(&b),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ProcessKey;

    fn process(pid: u32, name: &str, cpu: f32, memory: u64) -> ProcessSnapshot {
        ProcessSnapshot {
            key: ProcessKey {
                pid,
                start_time_100ns: pid as u64,
            },
            name: name.to_string(),
            description: None,
            parent_pid: 0,
            session_id: 1,
            executable_path: None,
            is_windows_image: false,
            has_window: false,
            app_id: None,
            publisher: Some(format!("Publisher {pid}")),
            efficiency_mode: false,
            cpu_percent: cpu,
            working_set_bytes: Some(memory),
            private_working_set_bytes: Some(memory),
            private_bytes: memory / 2,
            disk_bytes_per_sec: 0.0,
            network_megabits_per_sec: None,
            gpu_percent: None,
            gpu_engine: None,
            power_watts: None,
            power_score: 0.0,
            power_trend_score: 0.0,
            isolation: None,
            details: Default::default(),
        }
    }

    fn sample() -> Vec<ProcessSnapshot> {
        vec![
            process(30, "explorer.exe", 0.0, 300),
            process(10, "Alpha.exe", 12.5, 100),
            process(20, "beta.exe", 25.0, 500),
            process(40, "alpha.exe", 5.0, 500),
        ]
    }

    #[test]
    fn default_sort_is_cpu_descending() {
        let mut processes = sample();
        sort_processes(&mut processes, ProcessSort::default());

        let names: Vec<&str> = processes.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(
            names,
            ["beta.exe", "Alpha.exe", "alpha.exe", "explorer.exe"]
        );
    }

    #[test]
    fn name_sort_is_case_insensitive_with_stable_ties() {
        let mut processes = sample();
        sort_processes(
            &mut processes,
            ProcessSort {
                column: ProcessSortColumn::Name,
                direction: SortDirection::Ascending,
            },
        );

        let pids: Vec<u32> = processes.iter().map(|p| p.key.pid).collect();
        assert_eq!(pids, [10, 40, 20, 30]);
    }

    #[test]
    fn toggling_same_column_reverses_direction() {
        let sort = ProcessSort::default();
        let flipped = sort.toggled(ProcessSortColumn::CpuPercent);
        assert_eq!(flipped.direction, SortDirection::Ascending);

        let switched = flipped.toggled(ProcessSortColumn::Name);
        assert_eq!(switched.column, ProcessSortColumn::Name);
        assert_eq!(switched.direction, SortDirection::Ascending);
    }

    #[test]
    fn memory_and_other_metric_columns_sort_correctly() {
        let mut processes = sample();
        sort_processes(
            &mut processes,
            ProcessSort {
                column: ProcessSortColumn::Ram,
                direction: SortDirection::Descending,
            },
        );
        assert_eq!(processes[0].working_set_bytes, Some(500));
        assert_eq!(processes[3].working_set_bytes, Some(100));

        processes[0].gpu_percent = Some(4.0);
        processes[1].gpu_percent = Some(12.0);
        processes[2].disk_bytes_per_sec = 500_000.0;
        processes[3].network_megabits_per_sec = Some(1.5);
        sort_processes(
            &mut processes,
            ProcessSort {
                column: ProcessSortColumn::Gpu,
                direction: SortDirection::Descending,
            },
        );
        assert_eq!(processes[0].name, "beta.exe");
        assert_eq!(processes[1].gpu_percent, Some(4.0));
        assert_eq!(processes[2].gpu_percent, None);
    }

    #[test]
    fn status_puts_efficiency_mode_processes_first_when_descending() {
        let mut processes = sample();
        processes[3].efficiency_mode = true;
        sort_processes(
            &mut processes,
            ProcessSort {
                column: ProcessSortColumn::Status,
                direction: SortDirection::Descending,
            },
        );
        assert!(processes[0].efficiency_mode);
        assert_eq!(processes[1].name, "Alpha.exe");
    }

    #[test]
    fn filter_matches_name_publisher_and_pid_case_insensitively() {
        let processes = sample();

        let by_name = filter_processes(&processes, "ALPHA");
        assert_eq!(by_name.len(), 2);

        let by_publisher = filter_processes(&processes, "publisher 20");
        assert_eq!(by_publisher.len(), 1);
        assert_eq!(by_publisher[0].key.pid, 20);

        let by_pid = filter_processes(&processes, "20");
        assert!(by_pid.iter().any(|process| process.key.pid == 20));

        assert_eq!(filter_processes(&processes, "   ").len(), processes.len());
    }

    #[test]
    fn search_finds_software_and_process_names() {
        let mut processes = sample();
        processes[0].name = "wb.exe".to_string();
        processes[0].description = Some("Web Browser".to_string());
        assert_eq!(filter_processes(&processes, "web br").len(), 1);
        assert_eq!(filter_processes(&processes, "wb.exe").len(), 1);
    }

    #[test]
    fn missing_ram_sorts_below_zero() {
        let mut processes = sample();
        processes.truncate(3);
        processes[0].working_set_bytes = None;
        processes[1].working_set_bytes = Some(0);
        processes[2].working_set_bytes = Some(5);
        sort_processes(
            &mut processes,
            ProcessSort {
                column: ProcessSortColumn::RamFull,
                direction: SortDirection::Descending,
            },
        );
        let values: Vec<Option<u64>> = processes.iter().map(|p| p.working_set_bytes).collect();
        assert_eq!(values, [Some(5), Some(0), None]);
    }

    #[test]
    fn name_sorts_by_what_is_shown() {
        let mut processes = sample();
        processes[0].description = Some("Aardvark".to_string());
        let sort = ProcessSort {
            column: ProcessSortColumn::Name,
            direction: SortDirection::Ascending,
        };
        sort_processes(&mut processes, sort);
        assert_eq!(processes[0].name, "explorer.exe");
    }

    #[test]
    fn sort_columns_round_trip_through_part_ids() {
        for part in crate::parts::catalog() {
            if part.area == crate::parts::Area::Columns {
                let column = ProcessSortColumn::from_part_id(part.id).expect(part.id);
                assert_eq!(column.part_id(), part.id);
            }
        }
        assert_eq!(ProcessSortColumn::from_part_id("unknown"), None);
    }

    #[test]
    fn power_columns_sort_highest_first_and_missing_watts_last() {
        let mut processes = sample();
        processes.truncate(3);
        processes[0].power_watts = None;
        processes[1].power_watts = Some(0.0);
        processes[2].power_watts = Some(6.5);
        sort_processes(
            &mut processes,
            ProcessSort {
                column: ProcessSortColumn::Power,
                direction: SortDirection::Descending,
            },
        );
        let watts: Vec<Option<f32>> = processes.iter().map(|p| p.power_watts).collect();
        assert_eq!(watts, [Some(6.5), Some(0.0), None]);

        processes[0].power_score = 4.0; // Low
        processes[1].power_score = 40.0; // VeryHigh
        processes[2].power_score = 12.0; // Moderate
        sort_processes(
            &mut processes,
            ProcessSort {
                column: ProcessSortColumn::PowerUsage,
                direction: SortDirection::Descending,
            },
        );
        let labels: Vec<&str> = processes.iter().map(|p| p.power_usage().label()).collect();
        assert_eq!(labels, ["Very high", "Moderate", "Low"]);

        processes[0].power_trend_score = 1.0; // VeryLow
        processes[1].power_trend_score = 25.0; // High
        processes[2].power_trend_score = 5.0; // Low
        sort_processes(
            &mut processes,
            ProcessSort {
                column: ProcessSortColumn::PowerUsageTrend,
                direction: SortDirection::Descending,
            },
        );
        let trend_labels: Vec<&str> = processes
            .iter()
            .map(|p| p.power_usage_trend().label())
            .collect();
        assert_eq!(trend_labels, ["High", "Low", "Very low"]);
    }

    #[test]
    fn isolation_sorts_most_isolated_first_and_missing_last() {
        let mut processes = sample();
        processes[0].isolation = None;
        processes[1].isolation = Some(ProcessIsolation::Medium);
        processes[2].isolation = Some(ProcessIsolation::AppContainer);
        processes[3].isolation = Some(ProcessIsolation::Untrusted);
        sort_processes(
            &mut processes,
            ProcessSort {
                column: ProcessSortColumn::Isolation,
                direction: SortDirection::Ascending,
            },
        );
        let levels: Vec<Option<ProcessIsolation>> = processes.iter().map(|p| p.isolation).collect();
        assert_eq!(
            levels,
            [
                Some(ProcessIsolation::AppContainer),
                Some(ProcessIsolation::Untrusted),
                Some(ProcessIsolation::Medium),
                None,
            ]
        );
    }
}
