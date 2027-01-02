//! The headings of the process table, by what the person groups by.

use std::collections::BTreeMap;

use crate::group::{ProcessCategory, ProcessGroup};
use crate::model::one_line;

const UNKNOWN_PUBLISHER: &str = "Unknown publisher";

/// What decides the headings in Processes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GroupBy {
    /// Apps, background processes and Windows processes.
    #[default]
    Type,
    /// First letter of the name. Shown as "Alphabet".
    Name,
    Publisher,
    /// A tree of which process started which, without headings.
    StartedBy,
    /// One list without headings.
    Nothing,
}

impl GroupBy {
    pub const ALL: [Self; 5] = [
        Self::Type,
        Self::Name,
        Self::Publisher,
        Self::StartedBy,
        Self::Nothing,
    ];

    /// Name used in layout files. A published name never changes.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Type => "type",
            Self::Name => "name",
            Self::Publisher => "publisher",
            Self::StartedBy => "started_by",
            Self::Nothing => "none",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Type => "Type",
            Self::Name => "Alphabet",
            Self::Publisher => "Publisher",
            Self::StartedBy => "Started by",
            Self::Nothing => "None",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|by| by.id() == id)
    }
}

/// A heading and what is under it.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    /// Stays the same between samples and restarts.
    pub id: String,
    /// `None` for a list without headings.
    pub title: Option<String>,
    pub groups: Vec<ProcessGroup>,
}

/// Put groups under headings. Their order within a heading stays as it is.
/// A tree has no headings, so it is one list here.
pub fn sections(groups: Vec<ProcessGroup>, by: GroupBy) -> Vec<Section> {
    match by {
        GroupBy::Type => by_type(groups),
        GroupBy::Name => by_letter(groups),
        GroupBy::Publisher => by_publisher(groups),
        GroupBy::StartedBy | GroupBy::Nothing if groups.is_empty() => Vec::new(),
        GroupBy::StartedBy | GroupBy::Nothing => vec![Section {
            id: String::new(),
            title: None,
            groups,
        }],
    }
}

fn by_type(groups: Vec<ProcessGroup>) -> Vec<Section> {
    let mut found: BTreeMap<ProcessCategory, Vec<ProcessGroup>> = BTreeMap::new();
    for group in groups {
        found.entry(group.category).or_default().push(group);
    }
    found
        .into_iter()
        .map(|(category, groups)| Section {
            id: format!("type:{}", category.id()),
            title: Some(category.title().to_string()),
            groups,
        })
        .collect()
}

/// Everything that does not start with a letter comes first, under "#".
fn by_letter(groups: Vec<ProcessGroup>) -> Vec<Section> {
    let mut found: BTreeMap<String, Vec<ProcessGroup>> = BTreeMap::new();
    for group in groups {
        let first = group.aggregate.display_name().trim_start().chars().next();
        let letter = match first {
            // Georgian has capitals, but most fonts do not.
            Some(first @ '\u{10D0}'..='\u{10FF}') => first.to_string(),
            Some(first) if first.is_alphabetic() => first.to_uppercase().collect(),
            _ => "#".to_string(),
        };
        found.entry(letter).or_default().push(group);
    }
    found
        .into_iter()
        .map(|(letter, groups)| Section {
            id: format!("name:{letter}"),
            title: Some(letter),
            groups,
        })
        .collect()
}

/// Publishers as the files name them, which is not proof of who made them.
fn by_publisher(groups: Vec<ProcessGroup>) -> Vec<Section> {
    let mut found: BTreeMap<String, (String, Vec<ProcessGroup>)> = BTreeMap::new();
    let mut unknown = Vec::new();
    for group in groups {
        let name = one_line(group.aggregate.publisher.as_deref().unwrap_or_default());
        let name = name.trim();
        if name.is_empty() {
            unknown.push(group);
            continue;
        }
        let (title, groups) = found
            .entry(name.to_lowercase())
            .or_insert_with(|| (name.to_string(), Vec::new()));
        // Of several spellings always the same one, whoever is busiest.
        if name < title.as_str() {
            *title = name.to_string();
        }
        groups.push(group);
    }
    let mut sections: Vec<Section> = found
        .into_iter()
        .map(|(key, (title, groups))| Section {
            id: format!("publisher:{key}"),
            title: Some(title),
            groups,
        })
        .collect();
    if !unknown.is_empty() {
        sections.push(Section {
            id: "publisher:".to_string(),
            title: Some(UNKNOWN_PUBLISHER.to_string()),
            groups: unknown,
        });
    }
    sections
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::group::build_process_groups;
    use crate::model::{ProcessKey, ProcessSnapshot};
    use crate::query::ProcessSort;

    fn process(pid: u32, name: &str, publisher: Option<&str>, cpu: f32) -> ProcessSnapshot {
        ProcessSnapshot {
            key: ProcessKey {
                pid,
                start_time_100ns: u64::from(pid),
            },
            name: name.to_string(),
            description: None,
            publisher: publisher.map(str::to_string),
            efficiency_mode: false,
            cpu_percent: cpu,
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
            parent_pid: 0,
            session_id: 1,
            executable_path: None,
            is_windows_image: false,
            has_window: false,
            app_id: None,
        }
    }

    /// Titles with the PIDs under them, busiest first.
    fn shape(processes: &[ProcessSnapshot], by: GroupBy) -> Vec<(String, Vec<u32>)> {
        sections(build_process_groups(processes, ProcessSort::default()), by)
            .into_iter()
            .map(|section| {
                let pids = section.groups.iter().map(|group| group.root.pid).collect();
                (section.title.unwrap_or_default(), pids)
            })
            .collect()
    }

    fn named(title: &str, pids: &[u32]) -> (String, Vec<u32>) {
        (title.to_string(), pids.to_vec())
    }

    #[test]
    fn grouping_by_letter_is_called_alphabet_and_keeps_its_file_name() {
        assert_eq!(GroupBy::Name.label(), "Alphabet");
        assert_eq!(GroupBy::Name.id(), "name");
        assert_eq!(GroupBy::from_id("name"), Some(GroupBy::Name));
    }

    #[test]
    fn ids_round_trip() {
        for by in GroupBy::ALL {
            assert_eq!(GroupBy::from_id(by.id()), Some(by));
        }
        assert_eq!(GroupBy::from_id("future"), None);
    }

    #[test]
    fn type_keeps_the_usual_order_whatever_is_busiest() {
        let mut windows = process(1, "svchost.exe", None, 90.0);
        windows.is_windows_image = true;
        let mut app = process(2, "app.exe", None, 1.0);
        app.has_window = true;
        let list = [
            windows,
            app,
            process(3, "a.exe", None, 5.0),
            process(4, "b.exe", None, 50.0),
        ];
        assert_eq!(
            shape(&list, GroupBy::Type),
            [
                named("Apps", &[2]),
                named("Background processes", &[4, 3]),
                named("Windows processes", &[1]),
            ]
        );
    }

    #[test]
    fn a_heading_with_nothing_under_it_is_left_out() {
        assert_eq!(
            shape(&[process(3, "a.exe", None, 5.0)], GroupBy::Type),
            [named("Background processes", &[3])]
        );
        for by in GroupBy::ALL {
            assert_eq!(shape(&[], by), []);
        }
    }

    #[test]
    fn name_groups_by_letter_with_everything_else_first() {
        let mut shown = process(5, "zzz.exe", None, 0.0);
        shown.description = Some("Browser".to_string());
        let list = [
            process(1, "beta.exe", None, 1.0),
            process(2, "Bravo.exe", None, 9.0),
            process(3, "alpha.exe", None, 0.0),
            process(4, "7zip.exe", None, 0.0),
            shown,
            process(6, "_tool.exe", None, 0.0),
            process(7, "éditeur.exe", None, 0.0),
            process(8, "ოქსეტი.exe", None, 0.0),
        ];
        assert_eq!(
            shape(&list, GroupBy::Name),
            [
                named("#", &[4, 6]),
                named("A", &[3]),
                named("B", &[2, 1, 5]),
                named("É", &[7]),
                named("ო", &[8]),
            ]
        );
    }

    #[test]
    fn publishers_are_in_order_with_unknown_ones_last() {
        let list = [
            process(1, "a.exe", None, 90.0),
            process(2, "b.exe", Some("Valve"), 1.0),
            process(3, "c.exe", Some("Google LLC"), 0.0),
            process(4, "d.exe", Some("  "), 5.0),
            process(5, "e.exe", Some("valve "), 8.0),
        ];
        assert_eq!(
            shape(&list, GroupBy::Publisher),
            [
                named("Google LLC", &[3]),
                named("Valve", &[5, 2]),
                named("Unknown publisher", &[1, 4]),
            ]
        );
    }

    #[test]
    fn a_publisher_keeps_one_heading_while_the_order_changes() {
        let list = |first: f32, second: f32| {
            let processes = [
                process(1, "a.exe", Some("Valve"), first),
                process(2, "b.exe", Some("VALVE"), second),
            ];
            let found = sections(
                build_process_groups(&processes, ProcessSort::default()),
                GroupBy::Publisher,
            );
            assert_eq!(found.len(), 1);
            (found[0].id.clone(), found[0].title.clone())
        };
        assert_eq!(list(1.0, 2.0), list(2.0, 1.0));
    }

    #[test]
    fn a_program_cannot_pass_itself_off_as_unknown() {
        let list = [
            process(1, "a.exe", None, 0.0),
            process(2, "b.exe", Some("Unknown publisher"), 0.0),
        ];
        let ids: Vec<String> = sections(
            build_process_groups(&list, ProcessSort::default()),
            GroupBy::Publisher,
        )
        .into_iter()
        .map(|section| section.id)
        .collect();
        assert_eq!(ids.len(), 2);
        assert_ne!(ids[0], ids[1]);
    }

    #[test]
    fn a_publisher_is_one_line() {
        let list = [process(1, "a.exe", Some("Two\r\nLines\u{202E}"), 0.0)];
        assert_eq!(shape(&list, GroupBy::Publisher), [named("Two Lines", &[1])]);
    }

    #[test]
    fn none_is_one_list_by_the_chosen_column() {
        let mut app = process(2, "app.exe", None, 1.0);
        app.has_window = true;
        let list = [app, process(3, "a.exe", None, 5.0)];
        let found = sections(
            build_process_groups(&list, ProcessSort::default()),
            GroupBy::Nothing,
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].title, None);
        assert_eq!(shape(&list, GroupBy::Nothing), [named("", &[3, 2])]);
    }
}
