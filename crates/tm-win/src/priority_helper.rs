//! Permanent priorities, and Realtime without administrator rights: both go
//! through the priority helper.

use tm_core::{ActionResult, PermanentPriorities, Priority, ProcessTarget, one_line};
use tm_priority::client;
use tm_priority::protocol::Request;
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_ACCESS_DISABLED_BY_POLICY, ERROR_ALREADY_EXISTS, ERROR_INVALID_NAME,
    ERROR_NOT_ENOUGH_QUOTA, ERROR_NOT_FOUND, ERROR_REVISION_MISMATCH, ERROR_SERVICE_DOES_NOT_EXIST,
};

/// What is saved, for the menu and Settings.
pub(crate) fn status() -> PermanentPriorities {
    let saved = client::saved();
    PermanentPriorities {
        ready: saved.ready,
        choices: saved.choices,
        paused: saved.paused,
    }
}

/// What went wrong, in words.
fn reason(error: u32, name: &str) -> String {
    let name = one_line(name);
    if error == ERROR_ACCESS_DISABLED_BY_POLICY.0 {
        format!("Windows needs {name}, so Oxet does not keep a priority for it.")
    } else if error == ERROR_ALREADY_EXISTS.0 {
        format!("Something else already set a permanent priority for {name}. Oxet left it alone.")
    } else if error == ERROR_INVALID_NAME.0 {
        format!("{name} is not the name of a program file, so its priority cannot be kept.")
    } else if error == ERROR_NOT_ENOUGH_QUOTA.0 {
        "There are too many permanent priorities. Remove some in Settings first.".into()
    } else if error == ERROR_ACCESS_DENIED.0 {
        format!(
            "The priority helper may not change {name}. It belongs to Windows or another account."
        )
    } else if error == ERROR_NOT_FOUND.0 {
        format!("{name} has exited or changed; refresh and try again.")
    } else if error == ERROR_REVISION_MISMATCH.0 || error == ERROR_SERVICE_DOES_NOT_EXIST.0 {
        "The priority helper is missing or from another version. Remove it in Settings and turn it on again.".into()
    } else {
        format!("The priority helper did not do it for {name} (Windows error {error}).")
    }
}

/// Realtime for one process, until it closes.
pub(crate) fn realtime(target: &ProcessTarget) -> Result<(), String> {
    client::ask(&Request::Realtime {
        pid: target.key.pid,
        start_time_100ns: target.key.start_time_100ns,
    })
    .map_err(|error| reason(error, &target.name))
}

/// The program files of the processes, each once.
fn names(targets: &[ProcessTarget]) -> Vec<&str> {
    let mut names: Vec<&str> = Vec::new();
    for target in targets {
        if !names
            .iter()
            .any(|name| name.eq_ignore_ascii_case(&target.name))
        {
            names.push(&target.name);
        }
    }
    names
}

/// Keep a priority for each start. The running processes get it as well.
pub(crate) fn keep(targets: &[ProcessTarget], priority: Priority) -> ActionResult {
    let names = names(targets);
    let Some(first) = names.first() else {
        return ActionResult::error("No process is selected.");
    };
    for name in &names {
        let request = Request::Set {
            name: (*name).to_string(),
            priority,
        };
        if let Err(error) = client::ask(&request) {
            return ActionResult::error(reason(error, name));
        }
    }
    let label = priority.label();
    let who = match names.len() {
        1 => one_line(first).to_string(),
        count => format!("{count} programs"),
    };
    let now = crate::actions::set_priority(targets, priority);
    if now.ok {
        ActionResult::success(format!("{who}: {label} now and at every start."))
    } else {
        // Saved all the same, so say both.
        ActionResult::error(format!(
            "{who}: {label} from the next start on. {}",
            now.message
        ))
    }
}

pub(crate) fn forget(names: &[String]) -> ActionResult {
    for name in names {
        if let Err(error) = client::ask(&Request::Remove { name: name.clone() }) {
            return ActionResult::error(reason(error, name));
        }
    }
    match names {
        [only] => ActionResult::success(format!(
            "{} starts with its own priority again.",
            one_line(only)
        )),
        many => ActionResult::success(format!(
            "{} programs start with their own priority again.",
            many.len()
        )),
    }
}

pub(crate) fn resume() -> ActionResult {
    match client::ask(&Request::Resume) {
        Ok(()) => ActionResult::success("Permanent Realtime is on again."),
        Err(error) => ActionResult::error(reason(error, "Realtime")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tm_core::ProcessKey;

    #[test]
    fn a_program_with_many_processes_is_kept_once() {
        let target = |pid, name: &str| ProcessTarget {
            key: ProcessKey {
                pid,
                start_time_100ns: 1,
            },
            name: name.into(),
            efficiency_mode: false,
        };
        let all = [
            target(1, "Game.exe"),
            target(2, "game.exe"),
            target(3, "b.exe"),
        ];
        assert_eq!(names(&all), ["Game.exe", "b.exe"]);
    }
}
