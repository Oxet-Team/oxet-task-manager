//! Classification and process-tree grouping for the Task Manager-style view.

use std::collections::HashMap;

use crate::model::{ProcessKey, ProcessSnapshot};
use crate::query::{ProcessSort, sort_processes};

/// Top-level sections shown in the process table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ProcessCategory {
    Apps,
    Background,
    Windows,
}

impl ProcessCategory {
    pub const ALL: [Self; 3] = [Self::Apps, Self::Background, Self::Windows];

    pub fn title(self) -> &'static str {
        match self {
            Self::Apps => "Apps",
            Self::Background => "Background processes",
            Self::Windows => "Windows processes",
        }
    }
}

/// A root process and the same-name descendants grouped underneath it.
#[derive(Debug, Clone, PartialEq)]
pub struct ProcessGroup {
    pub root: ProcessKey,
    pub category: ProcessCategory,
    /// All members; root first, remaining members sorted by the requested sort.
    pub members: Vec<ProcessSnapshot>,
    /// Summed resource values and root metadata for the parent row.
    pub aggregate: ProcessSnapshot,
}

/// Group same-name descendants under their highest same-name ancestor.
///
/// Grouping by name avoids attaching independently launched applications to
/// `explorer.exe` (their creation parent). Icons/metadata come from the root.
pub fn build_process_groups(processes: &[ProcessSnapshot], sort: ProcessSort) -> Vec<ProcessGroup> {
    let by_pid: HashMap<u32, &ProcessSnapshot> = processes
        .iter()
        .map(|process| (process.key.pid, process))
        .collect();

    let mut members_by_root: HashMap<ProcessKey, Vec<ProcessSnapshot>> = HashMap::new();
    for process in processes {
        let root = group_root(process, &by_pid);
        members_by_root
            .entry(root.key)
            .or_default()
            .push(process.clone());
    }

    let mut groups = Vec::with_capacity(members_by_root.len());
    for (root_key, mut members) in members_by_root {
        if !members.iter().any(|process| process.key == root_key) {
            continue;
        }

        members.sort_by(|a, b| {
            a.key
                .cmp(&b.key)
                // Root always sorts before its children.
                .then_with(|| a.key.start_time_100ns.cmp(&b.key.start_time_100ns))
        });
        let index_of_root = members
            .iter()
            .position(|process| process.key == root_key)
            .unwrap_or(0);
        let root_member = members.remove(index_of_root);

        sort_processes(&mut members, sort);
        let mut ordered_members = Vec::with_capacity(members.len() + 1);
        ordered_members.push(root_member.clone());
        ordered_members.extend(members);

        let category = category_for_group(&root_member, &ordered_members);
        let aggregate = aggregate_group(&root_member, &ordered_members);

        groups.push(ProcessGroup {
            root: root_key,
            category,
            members: ordered_members,
            aggregate,
        });
    }

    // Sort aggregates with the same comparator as individual rows, then group
    // by category. This keeps section order stable while letting users sort
    // groups by any metric column.
    let mut aggregates: Vec<ProcessSnapshot> =
        groups.iter().map(|group| group.aggregate.clone()).collect();
    sort_processes(&mut aggregates, sort);
    let mut by_root: HashMap<ProcessKey, ProcessGroup> = groups
        .into_iter()
        .map(|group| (group.root, group))
        .collect();
    let mut ordered = Vec::with_capacity(aggregates.len());
    for aggregate in aggregates {
        if let Some(group) = by_root.remove(&aggregate.key) {
            ordered.push(group);
        }
    }
    ordered.sort_by_key(|group| group.category);
    ordered
}

/// Find the row a process should be grouped under.
///
/// First collapse same-name ancestry (Firefox helper processes). Then, if the
/// resulting root was launched by a non-shell process that owns an app window
/// (for example Discord launching `DiscordSystemHelper.exe`), attach it to
/// that windowed app's group. Children of `explorer.exe` are deliberately not
/// attached, because Explorer is the creation parent for independently opened
/// applications.
fn group_root<'a>(
    process: &'a ProcessSnapshot,
    by_pid: &HashMap<u32, &'a ProcessSnapshot>,
) -> &'a ProcessSnapshot {
    let same_root = same_name_root(process, by_pid);
    let Some(parent) = by_pid.get(&same_root.parent_pid).copied() else {
        return same_root;
    };
    if parent.key == same_root.key
        || !parent.has_window
        || parent.name.eq_ignore_ascii_case("explorer.exe")
    {
        return same_root;
    }
    if parent.key.start_time_100ns > 0
        && same_root.key.start_time_100ns > 0
        && parent.key.start_time_100ns > same_root.key.start_time_100ns
    {
        return same_root;
    }

    let parent_root = same_name_root(parent, by_pid);
    if parent_root.key == same_root.key {
        same_root
    } else {
        parent_root
    }
}

fn same_name_root<'a>(
    process: &'a ProcessSnapshot,
    by_pid: &HashMap<u32, &'a ProcessSnapshot>,
) -> &'a ProcessSnapshot {
    let lowered_name = process.name.to_ascii_lowercase();
    let mut current = process;
    let mut hops = 0usize;

    while hops < 64 {
        hops += 1;
        if current.parent_pid == 0 || current.parent_pid == current.key.pid {
            break;
        }
        let Some(parent) = by_pid.get(&current.parent_pid).copied() else {
            break;
        };
        if parent.name.to_ascii_lowercase() != lowered_name {
            break;
        }
        // A PID cycle would indicate a reused PID; stop at the current node.
        if parent.key == process.key {
            break;
        }
        if parent.key.start_time_100ns > 0
            && current.key.start_time_100ns > 0
            && parent.key.start_time_100ns > current.key.start_time_100ns
        {
            break;
        }
        current = parent;
    }

    current
}

fn category_for_group(root: &ProcessSnapshot, members: &[ProcessSnapshot]) -> ProcessCategory {
    if members.iter().any(|member| member.has_window) {
        ProcessCategory::Apps
    } else if root.is_windows_image {
        ProcessCategory::Windows
    } else {
        ProcessCategory::Background
    }
}

fn aggregate_group(root: &ProcessSnapshot, members: &[ProcessSnapshot]) -> ProcessSnapshot {
    let mut aggregate = root.clone();
    aggregate.parent_pid = 0;
    aggregate.cpu_percent = 0.0;
    aggregate.working_set_bytes = 0;
    aggregate.private_bytes = 0;
    aggregate.disk_bytes_per_sec = 0.0;

    let mut network_total = 0.0_f64;
    let mut has_network = false;
    let mut gpu_total = 0.0_f32;
    let mut has_gpu = false;

    for member in members {
        aggregate.cpu_percent += member.cpu_percent;
        aggregate.working_set_bytes = aggregate
            .working_set_bytes
            .saturating_add(member.working_set_bytes);
        aggregate.private_bytes = aggregate.private_bytes.saturating_add(member.private_bytes);
        aggregate.disk_bytes_per_sec += member.disk_bytes_per_sec;
        if let Some(network) = member.network_megabits_per_sec {
            has_network = true;
            network_total += network;
        }
        if let Some(gpu) = member.gpu_percent {
            has_gpu = true;
            gpu_total += gpu;
        }
    }

    aggregate.cpu_percent = aggregate.cpu_percent.clamp(0.0, 100.0);
    aggregate.network_megabits_per_sec = has_network.then_some(network_total);
    aggregate.gpu_percent = has_gpu.then_some(gpu_total.clamp(0.0, 100.0));
    aggregate.has_window = members.iter().any(|member| member.has_window);
    // A group row's Efficiency Mode indicator reflects whether any member is
    // currently throttled, which matches what toggling off will affect.
    aggregate.efficiency_mode = members.iter().any(|member| member.efficiency_mode);
    aggregate
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::{ProcessSort, ProcessSortColumn, SortDirection};

    fn process(pid: u32, parent_pid: u32, name: &str) -> ProcessSnapshot {
        ProcessSnapshot {
            key: ProcessKey {
                pid,
                start_time_100ns: pid as u64,
            },
            name: name.to_string(),
            publisher: Some("Example".to_string()),
            efficiency_mode: false,
            cpu_percent: 0.0,
            working_set_bytes: 0,
            private_bytes: 0,
            disk_bytes_per_sec: 0.0,
            network_megabits_per_sec: None,
            gpu_percent: None,
            parent_pid,
            executable_path: None,
            is_windows_image: false,
            has_window: false,
        }
    }

    fn sort_by_cpu() -> ProcessSort {
        ProcessSort {
            column: ProcessSortColumn::CpuPercent,
            direction: SortDirection::Descending,
        }
    }

    #[test]
    fn same_name_children_join_the_root_but_other_apps_do_not() {
        let mut explorer = process(100, 0, "explorer.exe");
        explorer.has_window = true;
        let mut firefox_root = process(200, 100, "firefox.exe");
        firefox_root.has_window = true;
        firefox_root.cpu_percent = 4.0;
        let mut firefox_child = process(201, 200, "firefox.exe");
        firefox_child.cpu_percent = 2.0;
        firefox_child.working_set_bytes = 500;
        firefox_child.gpu_percent = Some(3.0);
        let mut helper_child = process(202, 200, "plugin-container.exe");
        helper_child.cpu_percent = 1.0;
        // Independently launched from Explorer: must stay its own group.
        let mut notepad = process(300, 100, "notepad.exe");
        notepad.cpu_percent = 10.0;

        let groups = build_process_groups(
            &[explorer, firefox_root, firefox_child, helper_child, notepad],
            sort_by_cpu(),
        );

        let firefox = groups
            .iter()
            .find(|group| group.root.pid == 200)
            .expect("firefox group");
        assert_eq!(firefox.members.len(), 3);
        assert_eq!(firefox.members[0].key.pid, 200);
        assert!(firefox.members.iter().any(|member| member.key.pid == 201));
        assert!(firefox.members.iter().any(|member| member.key.pid == 202));
        assert_eq!(firefox.category, ProcessCategory::Apps);
        assert!((firefox.aggregate.cpu_percent - 7.0).abs() < 1e-4);
        assert_eq!(firefox.aggregate.working_set_bytes, 500);
        assert_eq!(firefox.aggregate.gpu_percent, Some(3.0));

        // explorer.exe must not absorb Firefox or other independently launched
        // applications just because it was their creation parent.
        let explorer_group = groups
            .iter()
            .find(|group| group.root.pid == 100)
            .expect("explorer group");
        assert_eq!(explorer_group.members.len(), 1);

        let notepad = groups
            .iter()
            .find(|group| group.root.pid == 300)
            .expect("notepad group");
        assert_eq!(notepad.members.len(), 1);
        assert_eq!(notepad.category, ProcessCategory::Background);
    }

    #[test]
    fn categories_cover_apps_background_and_windows() {
        let mut app = process(10, 0, "app.exe");
        app.has_window = true;
        let mut background = process(20, 0, "sync.exe");
        background.has_window = false;
        let mut windows = process(30, 0, "svchost.exe");
        windows.is_windows_image = true;
        windows.has_window = false;

        let groups = build_process_groups(&[app, background, windows], sort_by_cpu());
        let categories: Vec<ProcessCategory> = groups.iter().map(|g| g.category).collect();
        assert_eq!(
            categories,
            [
                ProcessCategory::Apps,
                ProcessCategory::Background,
                ProcessCategory::Windows
            ]
        );
    }

    #[test]
    fn windows_process_with_a_window_is_an_app() {
        let mut control_panel = process(30, 0, "SystemSettings.exe");
        control_panel.is_windows_image = true;
        control_panel.has_window = true;
        let groups = build_process_groups(&[control_panel], sort_by_cpu());
        assert_eq!(groups[0].category, ProcessCategory::Apps);
    }

    #[test]
    fn groups_sort_by_aggregate_metric_within_section() {
        let mut a = process(1, 0, "a.exe");
        a.has_window = true;
        a.efficiency_mode = true;
        let mut a_child = process(2, 1, "a.exe");
        a_child.cpu_percent = 1.0;
        a.cpu_percent = 1.0;
        let mut b = process(3, 0, "b.exe");
        b.has_window = true;
        b.cpu_percent = 5.0;

        let groups = build_process_groups(&[a, a_child, b], sort_by_cpu());
        assert_eq!(groups[0].root.pid, 3);
        assert_eq!(groups[1].root.pid, 1);
        assert!(groups[1].aggregate.efficiency_mode);
    }
}
