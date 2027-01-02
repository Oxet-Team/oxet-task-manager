//! Which processes were really started by which.
//!
//! Windows reuses process IDs, so a parent ID alone can point at an unrelated
//! program that took over the number.

use std::collections::{HashMap, HashSet};

use crate::model::{ProcessKey, ProcessSnapshot};
use crate::query::{ProcessSort, sort_processes};

/// The idle process and the kernel. All of Windows runs below them.
const KERNEL_PIDS: [u32; 2] = [0, 4];

/// Whether `parent` really started `child`. Unknown start times count as no,
/// because ending an unrelated program is worse than leaving one out. So does
/// the kernel as a parent, because ending its tree would end Windows.
pub fn is_child_of(child: &ProcessSnapshot, parent: &ProcessSnapshot) -> bool {
    !KERNEL_PIDS.contains(&parent.key.pid) && was_started_by(child, parent)
}

/// The process that started this one, if it is still running. The kernel
/// counts here, because looking at it harms nothing.
pub fn parent_of<'a>(
    processes: &'a [ProcessSnapshot],
    child: &ProcessSnapshot,
) -> Option<&'a ProcessSnapshot> {
    processes
        .iter()
        .find(|process| was_started_by(child, process))
}

fn was_started_by(child: &ProcessSnapshot, parent: &ProcessSnapshot) -> bool {
    let (child_started, parent_started) = (child.key.start_time_100ns, parent.key.start_time_100ns);
    child.parent_pid == parent.key.pid
        && child.key.pid != parent.key.pid
        && child_started != 0
        && parent_started != 0
        && parent_started <= child_started
}

/// The given processes and everything they started. The roots come first, in
/// the given order; the rest follow in the order of `processes`.
pub fn process_tree<'a>(
    processes: &'a [ProcessSnapshot],
    roots: &[ProcessKey],
) -> Vec<&'a ProcessSnapshot> {
    let mut tree: Vec<&ProcessSnapshot> = roots
        .iter()
        .filter_map(|root| processes.iter().find(|process| process.key == *root))
        .collect();
    let mut included: HashSet<ProcessKey> = tree.iter().map(|process| process.key).collect();
    let mut by_pid: HashMap<u32, &ProcessSnapshot> = tree
        .iter()
        .map(|process| (process.key.pid, *process))
        .collect();
    loop {
        let before = included.len();
        for process in processes {
            let started_by_member = by_pid
                .get(&process.parent_pid)
                .is_some_and(|parent| is_child_of(process, parent));
            if started_by_member && included.insert(process.key) {
                by_pid.insert(process.key.pid, process);
            }
        }
        if included.len() == before {
            break;
        }
    }
    let known: HashSet<ProcessKey> = tree.iter().map(|process| process.key).collect();
    tree.extend(
        processes
            .iter()
            .filter(|process| included.contains(&process.key) && !known.contains(&process.key)),
    );
    tree
}

/// One line of the process table as a tree.
#[derive(Debug, Clone, PartialEq)]
pub struct TreeRow {
    pub process: ProcessSnapshot,
    /// 0 for a process whose parent is not running or not known.
    pub depth: usize,
    pub parent: Option<ProcessKey>,
    pub has_children: bool,
    pub open: bool,
}

/// Every process below the one that started it, siblings in the chosen order.
/// What is below a closed one is left out. With `only`, the result has just
/// those processes and the ones above them, all open.
pub fn tree_rows(
    processes: &[ProcessSnapshot],
    sort: ProcessSort,
    closed: &HashSet<ProcessKey>,
    only: Option<&HashSet<ProcessKey>>,
) -> Vec<TreeRow> {
    let mut sorted = processes.to_vec();
    sort_processes(&mut sorted, sort);
    let by_pid: HashMap<u32, usize> = sorted
        .iter()
        .enumerate()
        .map(|(index, process)| (process.key.pid, index))
        .collect();
    let parents: Vec<Option<usize>> = sorted
        .iter()
        .map(|process| {
            let parent = *by_pid.get(&process.parent_pid)?;
            is_child_of(process, &sorted[parent]).then_some(parent)
        })
        .collect();
    let mut children = vec![Vec::new(); sorted.len()];
    for (index, parent) in parents.iter().enumerate() {
        if let Some(parent) = parent {
            children[*parent].push(index);
        }
    }
    let mut wanted = vec![only.is_none(); sorted.len()];
    if let Some(only) = only {
        for (index, process) in sorted.iter().enumerate() {
            let mut above = only.contains(&process.key).then_some(index);
            while let Some(index) = above.filter(|index| !wanted[*index]) {
                wanted[index] = true;
                above = parents[index];
            }
        }
    }

    let mut rows = Vec::new();
    let mut seen = vec![false; sorted.len()];
    let without_parent = (0..sorted.len()).filter(|index| parents[*index].is_none());
    // Processes that claim to have started each other have no first one, so
    // whatever was not reached starts a tree of its own.
    for root in without_parent.chain(0..sorted.len()) {
        let mut next = vec![(root, 0, false)];
        while let Some((index, depth, hidden)) = next.pop() {
            if !wanted[index] || std::mem::replace(&mut seen[index], true) {
                continue;
            }
            let process = &sorted[index];
            let below: Vec<usize> = children[index]
                .iter()
                .copied()
                .filter(|child| wanted[*child] && !seen[*child])
                .collect();
            let has_children = !below.is_empty();
            let open = has_children && (only.is_some() || !closed.contains(&process.key));
            if !hidden {
                let parent = (depth > 0).then(|| parents[index]).flatten();
                rows.push(TreeRow {
                    process: process.clone(),
                    depth,
                    parent: parent.map(|parent| sorted[parent].key),
                    has_children,
                    open,
                });
            }
            let hidden = hidden || !open;
            next.extend(
                below
                    .into_iter()
                    .rev()
                    .map(|child| (child, depth + 1, hidden)),
            );
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(pid: u32, started: u64, parent_pid: u32) -> ProcessSnapshot {
        ProcessSnapshot {
            key: key(pid, started),
            name: format!("{pid}.exe"),
            description: None,
            publisher: None,
            efficiency_mode: false,
            cpu_percent: 0.0,
            working_set_bytes: None,
            private_working_set_bytes: None,
            private_bytes: 0,
            disk_bytes_per_sec: 0.0,
            network_megabits_per_sec: None,
            gpu_percent: None,
            gpu_engine: None,
            power_watts: None,
            power_score: 0.0,
            power_trend_score: 0.0,
            isolation: None,
            details: Default::default(),
            parent_pid,
            session_id: 1,
            executable_path: None,
            is_windows_image: false,
            has_window: false,
            app_id: None,
        }
    }

    fn key(pid: u32, start_time_100ns: u64) -> ProcessKey {
        ProcessKey {
            pid,
            start_time_100ns,
        }
    }

    fn tree_pids(processes: &[ProcessSnapshot], roots: &[ProcessKey]) -> Vec<u32> {
        process_tree(processes, roots)
            .iter()
            .map(|process| process.key.pid)
            .collect()
    }

    #[test]
    fn a_reused_parent_pid_is_not_a_parent() {
        // 20 was started by an earlier process 10, before today's 10 existed.
        let processes = [
            process(10, 500, 1),
            process(20, 100, 10),
            process(30, 600, 10),
        ];
        assert!(!is_child_of(&processes[1], &processes[0]));
        assert!(is_child_of(&processes[2], &processes[0]));
        assert_eq!(tree_pids(&processes, &[key(10, 500)]), [10, 30]);
    }

    #[test]
    fn unknown_start_times_are_left_out_of_a_tree() {
        let known_parent = [process(10, 500, 1), process(20, 0, 10)];
        assert_eq!(tree_pids(&known_parent, &[key(10, 500)]), [10]);
        let unknown_parent = [process(10, 0, 1), process(20, 600, 10)];
        assert_eq!(tree_pids(&unknown_parent, &[key(10, 0)]), [10]);
    }

    #[test]
    fn a_parent_has_to_be_running_and_older() {
        let processes = [
            process(4, 1, 0),
            process(10, 500, 4),
            process(20, 600, 10),
            process(30, 400, 10),
            process(40, 700, 99),
        ];
        let parent =
            |index: usize| parent_of(&processes, &processes[index]).map(|process| process.key.pid);
        assert_eq!(parent(2), Some(10));
        // Started before today's 10, so an earlier 10 started it.
        assert_eq!(parent(3), None);
        // Its parent has ended.
        assert_eq!(parent(4), None);
        // The kernel can be looked at, and nothing started it.
        assert_eq!(parent(1), Some(4));
        assert_eq!(parent(0), None);
    }

    #[test]
    fn a_tree_includes_grandchildren_once_whatever_the_order() {
        let processes = [
            process(30, 700, 20),
            process(20, 600, 10),
            process(10, 500, 1),
            process(40, 800, 1),
        ];
        assert_eq!(tree_pids(&processes, &[key(10, 500)]), [10, 30, 20]);
        // A group passes several roots, one of them a child of another.
        assert_eq!(
            tree_pids(&processes, &[key(10, 500), key(20, 600)]),
            [10, 20, 30]
        );
    }

    #[test]
    fn the_kernel_has_no_tree() {
        // Windows itself runs below it, so ending its tree would end Windows.
        let processes = [
            process(0, 1, 0),
            process(4, 1, 0),
            process(600, 5, 4),
            process(700, 6, 600),
        ];
        assert_eq!(tree_pids(&processes, &[key(0, 1)]), [0]);
        assert_eq!(tree_pids(&processes, &[key(4, 1)]), [4]);
        assert_eq!(tree_pids(&processes, &[key(600, 5)]), [600, 700]);
    }

    #[test]
    fn a_pid_cycle_ends() {
        let processes = [process(10, 500, 20), process(20, 500, 10)];
        assert_eq!(tree_pids(&processes, &[key(10, 500)]), [10, 20]);
        let own_parent = [process(10, 500, 10)];
        assert_eq!(tree_pids(&own_parent, &[key(10, 500)]), [10]);
    }

    #[test]
    fn a_root_that_exited_starts_no_tree() {
        let processes = [process(20, 600, 10)];
        assert_eq!(tree_pids(&processes, &[key(10, 500)]), [] as [u32; 0]);
    }

    /// Rows as "depth:pid", with + for closed ones.
    fn shape(
        processes: &[ProcessSnapshot],
        closed: &[ProcessKey],
        only: Option<&[ProcessKey]>,
    ) -> Vec<String> {
        let closed = closed.iter().copied().collect();
        let only: Option<HashSet<ProcessKey>> = only.map(|keys| keys.iter().copied().collect());
        tree_rows(processes, ProcessSort::default(), &closed, only.as_ref())
            .iter()
            .map(|row| {
                let mark = if row.has_children && !row.open {
                    "+"
                } else {
                    ""
                };
                format!("{}:{}{mark}", row.depth, row.process.key.pid)
            })
            .collect()
    }

    /// 10 started 20 and 40, 20 started 30. 50 stands alone.
    fn family() -> [ProcessSnapshot; 5] {
        let mut busy = process(40, 800, 10);
        busy.cpu_percent = 5.0;
        [
            process(30, 700, 20),
            process(20, 600, 10),
            process(10, 500, 1),
            busy,
            process(50, 100, 1),
        ]
    }

    #[test]
    fn the_table_shows_each_process_below_its_parent() {
        assert_eq!(
            shape(&family(), &[], None),
            ["0:10", "1:40", "1:20", "2:30", "0:50"]
        );
        let rows = tree_rows(&family(), ProcessSort::default(), &HashSet::new(), None);
        assert_eq!(rows[3].parent, Some(key(20, 600)));
        assert_eq!(rows[0].parent, None);
        assert!(rows[0].has_children && rows[0].open);
        assert!(!rows[1].has_children && !rows[1].open);
    }

    #[test]
    fn a_closed_row_hides_everything_below_it() {
        assert_eq!(shape(&family(), &[key(10, 500)], None), ["0:10+", "0:50"]);
        assert_eq!(
            shape(&family(), &[key(20, 600)], None),
            ["0:10", "1:40", "1:20+", "0:50"]
        );
    }

    #[test]
    fn a_search_keeps_the_way_to_what_it_finds() {
        let found = [key(30, 700)];
        assert_eq!(
            shape(&family(), &[key(10, 500)], Some(&found)),
            ["0:10", "1:20", "2:30"]
        );
        assert_eq!(shape(&family(), &[], Some(&[])), [] as [&str; 0]);
    }

    #[test]
    fn no_process_is_ever_missing_from_the_table() {
        // A reused PID, an unknown start time, the kernel, and two that claim
        // to have started each other.
        let processes = [
            process(10, 500, 1),
            process(20, 100, 10),
            process(30, 0, 10),
            process(4, 1, 0),
            process(600, 5, 4),
            process(70, 900, 80),
            process(80, 900, 70),
            process(90, 950, 80),
        ];
        let mut pids: Vec<u32> =
            tree_rows(&processes, ProcessSort::default(), &HashSet::new(), None)
                .iter()
                .map(|row| row.process.key.pid)
                .collect();
        pids.sort_unstable();
        assert_eq!(pids, [4, 10, 20, 30, 70, 80, 90, 600]);
        for key in [key(70, 900), key(80, 900), key(90, 950)] {
            let found = shape(&processes, &[], Some(&[key]));
            assert!(
                found
                    .iter()
                    .any(|row| row.ends_with(&format!(":{}", key.pid)))
            );
        }
    }
}
