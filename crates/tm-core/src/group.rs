//! Classification and process-tree grouping for the Task Manager-style view.

use std::collections::HashMap;

use crate::model::{ProcessIsolation, ProcessKey, ProcessSnapshot};
use crate::query::{ProcessSort, sort_processes};
use crate::tree::is_child_of;

/// Top-level sections shown in the process table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ProcessCategory {
    Apps,
    Background,
    Windows,
}

impl ProcessCategory {
    pub fn title(self) -> &'static str {
        match self {
            Self::Apps => "Apps",
            Self::Background => "Background processes",
            Self::Windows => "Windows processes",
        }
    }

    /// Name used to remember a closed heading.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Apps => "apps",
            Self::Background => "background",
            Self::Windows => "windows",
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

/// Group processes the way Task Manager does at the app level:
///
/// 1. Packaged apps (those with an AppUserModelID) group all processes sharing
///    that AUMID, even when executable names differ. A windowed member is
///    preferred as the group's root row.
/// 2. Classic Win32 apps group only same-executable-name descendants. A
///    different-name helper launched by an app (for example
///    `DiscordSystemHelper.exe` launched by `Discord.exe`) is NOT absorbed into
///    the app group; it remains a separate Background/Windows process.
pub fn build_process_groups(processes: &[ProcessSnapshot], sort: ProcessSort) -> Vec<ProcessGroup> {
    let by_pid: HashMap<u32, &ProcessSnapshot> = processes
        .iter()
        .map(|process| (process.key.pid, process))
        .collect();

    // Pick one representative per AUMID, preferring a process with an app window.
    let mut app_roots: HashMap<&str, &ProcessSnapshot> = HashMap::new();
    for process in processes {
        let Some(app_id) = process.app_id.as_deref() else {
            continue;
        };
        app_roots
            .entry(app_id)
            .and_modify(|representative| {
                let replace = (process.has_window && !representative.has_window)
                    || (process.has_window == representative.has_window
                        && process.key < representative.key);
                if replace {
                    *representative = process;
                }
            })
            .or_insert(process);
    }

    let mut members_by_root: HashMap<ProcessKey, Vec<ProcessSnapshot>> = HashMap::new();
    for process in processes {
        let root_key = match process.app_id.as_deref() {
            Some(app_id) => app_roots[app_id].key,
            None => same_name_root(process, &by_pid).key,
        };
        members_by_root
            .entry(root_key)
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

    // Sort aggregates with the same comparator as individual rows. Headings
    // come later, in `sections`.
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
    ordered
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
        if !is_child_of(current, parent) {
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
    aggregate.working_set_bytes = None;
    aggregate.private_working_set_bytes = None;
    aggregate.private_bytes = 0;
    aggregate.disk_bytes_per_sec = 0.0;

    let mut network_total = 0.0_f64;
    let mut has_network = false;
    let mut gpu_total = 0.0_f32;
    let mut has_gpu = false;
    let mut busiest_engine: Option<(f32, &str)> = None;
    let mut power_watts_total = 0.0_f32;
    let mut has_power_watts = false;
    let mut power_score_total = 0.0_f32;
    let mut power_trend_total = 0.0_f32;

    for member in members {
        aggregate.cpu_percent += member.cpu_percent;
        aggregate.working_set_bytes =
            add_known(aggregate.working_set_bytes, member.working_set_bytes);
        aggregate.private_working_set_bytes = add_known(
            aggregate.private_working_set_bytes,
            member.private_working_set_bytes,
        );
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
        if let Some(engine) = member.gpu_engine.as_deref() {
            let busy = member.gpu_percent.unwrap_or(0.0);
            if busiest_engine.is_none_or(|(best, _)| busy > best) {
                busiest_engine = Some((busy, engine));
            }
        }
        if let Some(watts) = member.power_watts {
            has_power_watts = true;
            power_watts_total += watts;
        }
        power_score_total += member.power_score;
        power_trend_total += member.power_trend_score;
    }

    aggregate.cpu_percent = aggregate.cpu_percent.clamp(0.0, 100.0);
    aggregate.network_megabits_per_sec = has_network.then_some(network_total);
    aggregate.gpu_percent = has_gpu.then_some(gpu_total.clamp(0.0, 100.0));
    aggregate.gpu_engine = busiest_engine.map(|(_, engine)| engine.to_string());
    aggregate.power_watts = has_power_watts.then_some(power_watts_total);
    aggregate.power_score = power_score_total;
    aggregate.power_trend_score = power_trend_total;
    aggregate.isolation = if root.isolation == Some(ProcessIsolation::Medium)
        && members
            .iter()
            .any(|member| member.isolation.is_some_and(ProcessIsolation::is_sandboxed))
    {
        Some(ProcessIsolation::PartiallySandboxed)
    } else {
        root.isolation
    };
    aggregate.has_window = members.iter().any(|member| member.has_window);
    // A group row's Efficiency Mode indicator reflects whether any member is
    // currently throttled, which matches what toggling off will affect.
    aggregate.efficiency_mode = members.iter().any(|member| member.efficiency_mode);
    aggregate
}

/// Sum that stays unknown only while every value is unknown.
fn add_known(total: Option<u64>, value: Option<u64>) -> Option<u64> {
    match (total, value) {
        (Some(total), Some(value)) => Some(total.saturating_add(value)),
        (known, None) | (None, known) => known,
    }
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
            description: None,
            publisher: Some("Example".to_string()),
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

    fn sort_by_cpu() -> ProcessSort {
        ProcessSort {
            column: ProcessSortColumn::CpuPercent,
            direction: SortDirection::Descending,
        }
    }

    #[test]
    fn helpers_with_an_unknown_start_time_stay_separate() {
        let mut parent = process(200, 0, "browser.exe");
        let mut child = process(201, 200, "browser.exe");
        child.key.start_time_100ns = 0;
        let groups = build_process_groups(&[parent.clone(), child.clone()], sort_by_cpu());
        assert_eq!(groups.len(), 2);

        child.key.start_time_100ns = 201;
        parent.key.start_time_100ns = 0;
        let groups = build_process_groups(&[parent, child], sort_by_cpu());
        assert_eq!(groups.len(), 2);
    }

    #[test]
    fn different_name_helpers_stay_separate_background_processes() {
        let mut explorer = process(100, 0, "explorer.exe");
        explorer.has_window = true;
        let mut firefox_root = process(200, 100, "firefox.exe");
        firefox_root.has_window = true;
        firefox_root.cpu_percent = 4.0;
        let mut firefox_child = process(201, 200, "firefox.exe");
        firefox_child.cpu_percent = 2.0;
        firefox_child.working_set_bytes = Some(500);
        firefox_child.gpu_percent = Some(3.0);
        firefox_child.gpu_engine = Some("GPU 0 - 3D".to_string());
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
        assert_eq!(firefox.members.len(), 2);
        assert_eq!(firefox.members[0].key.pid, 200);
        assert!(firefox.members.iter().any(|member| member.key.pid == 201));
        assert!(!firefox.members.iter().any(|member| member.key.pid == 202));
        assert_eq!(firefox.category, ProcessCategory::Apps);
        assert!((firefox.aggregate.cpu_percent - 6.0).abs() < 1e-4);
        assert_eq!(firefox.aggregate.working_set_bytes, Some(500));
        assert_eq!(firefox.aggregate.gpu_percent, Some(3.0));
        assert_eq!(firefox.aggregate.gpu_engine.as_deref(), Some("GPU 0 - 3D"));

        // DiscordSystemHelper/Discord_clips-style helper launched by an app but
        // with a different executable name must stay a Background process.
        let helper = groups
            .iter()
            .find(|group| group.root.pid == 202)
            .expect("helper group");
        assert_eq!(helper.members.len(), 1);
        assert_eq!(helper.category, ProcessCategory::Background);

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
    fn packaged_app_helpers_with_same_aumid_join_the_app_group() {
        let mut terminal = process(400, 0, "WindowsTerminal.exe");
        terminal.has_window = true;
        terminal.app_id = Some("Microsoft.WindowsTerminal_8wekyb3d8bbwe!App".to_string());
        let mut helper = process(401, 400, "OpenConsole.exe");
        helper.app_id = Some("Microsoft.WindowsTerminal_8wekyb3d8bbwe!App".to_string());
        helper.is_windows_image = true;
        let mut other = process(500, 0, "Discord.exe");
        other.has_window = true;
        other.app_id = Some("com.squirrel.Discord.Discord".to_string());

        let groups = build_process_groups(&[terminal, helper, other], sort_by_cpu());
        let terminal = groups
            .iter()
            .find(|group| group.root.pid == 400)
            .expect("terminal group");
        assert_eq!(terminal.members.len(), 2);
        assert_eq!(terminal.category, ProcessCategory::Apps);
        assert!(terminal.members.iter().any(|member| member.key.pid == 401));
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
        let mut categories: Vec<ProcessCategory> = groups.iter().map(|g| g.category).collect();
        categories.sort_unstable();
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

    #[test]
    fn group_ram_ignores_unavailable_members() {
        let mut a = process(1, 0, "a.exe");
        a.private_working_set_bytes = Some(100);
        let b = process(2, 1, "a.exe");
        let groups = build_process_groups(&[a, b.clone()], sort_by_cpu());
        assert_eq!(groups[0].aggregate.private_working_set_bytes, Some(100));

        let c = process(3, 2, "a.exe");
        let groups = build_process_groups(&[b, c], sort_by_cpu());
        assert_eq!(groups[0].aggregate.private_working_set_bytes, None);
    }

    #[test]
    fn a_false_description_does_not_change_grouping() {
        let mut fake = process(1, 0, "fake.exe");
        fake.description = Some("Windows Explorer".to_string());
        let mut real = process(2, 1, "explorer.exe");
        real.description = Some("Windows Explorer".to_string());
        real.is_windows_image = true;
        let groups = build_process_groups(&[fake, real], sort_by_cpu());
        assert_eq!(groups.len(), 2);
        let category = |pid: u32| {
            let group = groups.iter().find(|group| group.root.pid == pid);
            group.unwrap().category
        };
        assert_eq!(category(1), ProcessCategory::Background);
        assert_eq!(category(2), ProcessCategory::Windows);
    }

    #[test]
    fn group_sums_power_watts_usage_and_trend() {
        use crate::model::PowerUsage;

        let mut root = process(10, 0, "browser.exe");
        root.power_watts = Some(1.5);
        root.power_score = 5.0; // Low
        root.power_trend_score = 10.0; // Moderate
        let mut child = process(11, 10, "browser.exe");
        child.power_watts = Some(2.5);
        child.power_score = 15.0; // Moderate; combined 20.0 => High
        child.power_trend_score = 26.0; // High; combined 36.0 => VeryHigh

        let groups = build_process_groups(&[root, child], sort_by_cpu());
        assert_eq!(groups.len(), 1);
        assert!((groups[0].aggregate.power_watts.unwrap() - 4.0).abs() < 1e-4);
        assert_eq!(groups[0].aggregate.power_usage(), PowerUsage::High);
        assert_eq!(
            groups[0].aggregate.power_usage_trend(),
            PowerUsage::VeryHigh
        );
    }

    #[test]
    fn group_marks_medium_app_with_sandboxed_children_as_partially_sandboxed() {
        let mut root = process(10, 0, "firefox.exe");
        root.isolation = Some(ProcessIsolation::Medium);
        let mut child = process(11, 10, "firefox.exe");
        child.isolation = Some(ProcessIsolation::Untrusted);

        let groups = build_process_groups(&[root, child], sort_by_cpu());
        assert_eq!(
            groups[0].aggregate.isolation,
            Some(ProcessIsolation::PartiallySandboxed)
        );

        // AppContainer root keeps AppContainer even with sandboxed children.
        let mut ac_root = process(20, 0, "app.exe");
        ac_root.isolation = Some(ProcessIsolation::AppContainer);
        let mut ac_child = process(21, 20, "app.exe");
        ac_child.isolation = Some(ProcessIsolation::AppContainer);
        let groups = build_process_groups(&[ac_root, ac_child], sort_by_cpu());
        assert_eq!(
            groups[0].aggregate.isolation,
            Some(ProcessIsolation::AppContainer)
        );
    }
}
