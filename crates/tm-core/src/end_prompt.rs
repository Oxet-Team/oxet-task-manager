//! Wording for end-task confirmations.
//!
//! Programs choose their own software name, so prompts always include the real
//! process name and PID.

use crate::command::ProcessTarget;
use crate::model::one_line;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndPrompt {
    pub heading: String,
    /// Every process that will end, main process first. Empty for one process.
    pub items: Vec<String>,
}

pub fn end_task_prompt(
    display_name: &str,
    main: &ProcessTarget,
    targets: &[ProcessTarget],
    tree: bool,
) -> EndPrompt {
    let describe =
        |target: &ProcessTarget| format!("{} (PID {})", one_line(&target.name), target.key.pid);
    let mut heading = if display_name == one_line(&main.name) {
        describe(main)
    } else {
        format!("{display_name}: {}", describe(main))
    };

    let others: Vec<&ProcessTarget> = targets
        .iter()
        .filter(|target| target.key != main.key)
        .collect();
    if others.is_empty() {
        return EndPrompt {
            heading,
            items: Vec::new(),
        };
    }

    let noun = if others.len() == 1 {
        "process"
    } else {
        "processes"
    };
    heading.push_str(&format!(" and {} more {noun}", others.len()));
    if tree {
        heading.push_str(", including everything it started");
    }
    EndPrompt {
        heading,
        items: std::iter::once(main).chain(others).map(describe).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ProcessKey;

    fn target(pid: u32, name: &str) -> ProcessTarget {
        ProcessTarget {
            key: ProcessKey {
                pid,
                start_time_100ns: 7,
            },
            name: name.to_string(),
            efficiency_mode: false,
        }
    }

    #[test]
    fn a_single_process_shows_its_real_name_and_pid() {
        let main = target(5016, "explorer.exe");
        let prompt = end_task_prompt(
            "Windows Explorer",
            &main,
            std::slice::from_ref(&main),
            false,
        );
        assert_eq!(prompt.heading, "Windows Explorer: explorer.exe (PID 5016)");
        assert!(prompt.items.is_empty());
        // A tree with nothing under it reads the same.
        let tree = end_task_prompt("Windows Explorer", &main, std::slice::from_ref(&main), true);
        assert_eq!(tree, prompt);
    }

    #[test]
    fn the_name_is_not_repeated_when_there_is_no_software_name() {
        let main = target(12, "tool.exe");
        let prompt = end_task_prompt("tool.exe", &main, std::slice::from_ref(&main), false);
        assert_eq!(prompt.heading, "tool.exe (PID 12)");
    }

    #[test]
    fn groups_and_trees_list_everything_with_the_main_process_first() {
        let main = target(4412, "browser.exe");
        let targets = [target(9, "helper.exe"), main.clone()];
        let group = end_task_prompt("Web Browser", &main, &targets, false);
        assert_eq!(
            group.heading,
            "Web Browser: browser.exe (PID 4412) and 1 more process"
        );
        assert_eq!(
            group.items,
            ["browser.exe (PID 4412)", "helper.exe (PID 9)"]
        );

        let targets = [main.clone(), target(9, "helper.exe"), target(10, "cmd.exe")];
        let tree = end_task_prompt("Web Browser", &main, &targets, true);
        assert_eq!(
            tree.heading,
            "Web Browser: browser.exe (PID 4412) and 2 more processes, including everything it started"
        );
        assert_eq!(tree.items.len(), 3);
    }

    #[test]
    fn a_process_name_cannot_reorder_the_prompt() {
        let main = target(12, "gpj.\u{202E}exe");
        let prompt = end_task_prompt("Photo", &main, std::slice::from_ref(&main), false);
        assert_eq!(prompt.heading, "Photo: gpj.exe (PID 12)");
    }
}
