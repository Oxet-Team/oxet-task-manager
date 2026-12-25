//! Which processes were really started by which.
//!
//! Windows reuses process IDs, so a parent ID alone can point at an unrelated
//! program that took over the number.

use std::collections::{HashMap, HashSet};

use crate::model::{ProcessKey, ProcessSnapshot};

/// The idle process and the kernel. All of Windows runs below them.
const KERNEL_PIDS: [u32; 2] = [0, 4];

/// Whether `parent` really started `child`. Unknown start times count as no,
/// because ending an unrelated program is worse than leaving one out. So does
/// the kernel as a parent, because ending its tree would end Windows.
pub fn is_child_of(child: &ProcessSnapshot, parent: &ProcessSnapshot) -> bool {
    let (child_started, parent_started) = (child.key.start_time_100ns, parent.key.start_time_100ns);
    child.parent_pid == parent.key.pid
        && child.key.pid != parent.key.pid
        && !KERNEL_PIDS.contains(&parent.key.pid)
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
            details: Default::default(),
            parent_pid,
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
}
