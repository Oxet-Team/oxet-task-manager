//! Sorting and filtering for process snapshots.

use std::cmp::Ordering;

use crate::model::ProcessSnapshot;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessSortColumn {
    Name,
    Pid,
    CpuPercent,
    WorkingSet,
    PrivateBytes,
}

impl ProcessSortColumn {
    /// Direction used when switching to this column.
    pub fn default_direction(self) -> SortDirection {
        match self {
            Self::Name | Self::Pid => SortDirection::Ascending,
            Self::CpuPercent | Self::WorkingSet | Self::PrivateBytes => SortDirection::Descending,
        }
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
            ProcessSortColumn::Name => compare_names(&a.name, &b.name),
            ProcessSortColumn::Pid => a.key.pid.cmp(&b.key.pid),
            ProcessSortColumn::CpuPercent => a.cpu_percent.total_cmp(&b.cpu_percent),
            ProcessSortColumn::WorkingSet => a.working_set_bytes.cmp(&b.working_set_bytes),
            ProcessSortColumn::PrivateBytes => a.private_bytes.cmp(&b.private_bytes),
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

/// Returns owned rows matching a case-insensitive name substring or a PID
/// substring. An empty query matches everything.
pub fn filter_processes(processes: &[ProcessSnapshot], query: &str) -> Vec<ProcessSnapshot> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return processes.to_vec();
    }

    processes
        .iter()
        .filter(|process| {
            process.name.to_lowercase().contains(&query)
                || process.key.pid.to_string().contains(&query)
        })
        .cloned()
        .collect()
}

fn compare_names(a: &str, b: &str) -> Ordering {
    a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ProcessKey;

    fn process(pid: u32, name: &str, cpu: f32, working_set: u64) -> ProcessSnapshot {
        ProcessSnapshot {
            key: ProcessKey {
                pid,
                start_time_100ns: pid as u64,
            },
            name: name.to_string(),
            cpu_percent: cpu,
            working_set_bytes: working_set,
            private_bytes: working_set / 2,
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
    fn pid_and_memory_columns_sort_correctly() {
        let mut processes = sample();
        sort_processes(
            &mut processes,
            ProcessSort {
                column: ProcessSortColumn::Pid,
                direction: SortDirection::Descending,
            },
        );
        assert_eq!(
            processes.iter().map(|p| p.key.pid).collect::<Vec<_>>(),
            [40, 30, 20, 10]
        );

        sort_processes(
            &mut processes,
            ProcessSort {
                column: ProcessSortColumn::WorkingSet,
                direction: SortDirection::Ascending,
            },
        );
        assert_eq!(processes[0].working_set_bytes, 100);
        assert_eq!(processes[3].working_set_bytes, 500);
    }

    #[test]
    fn filter_matches_name_and_pid_case_insensitively() {
        let processes = sample();

        let by_name = filter_processes(&processes, "ALPHA");
        assert_eq!(by_name.len(), 2);

        let by_pid = filter_processes(&processes, "20");
        assert_eq!(by_pid.len(), 1);
        assert_eq!(by_pid[0].key.pid, 20);

        assert_eq!(filter_processes(&processes, "   ").len(), processes.len());
    }
}
