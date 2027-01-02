//! Commands sent from the UI to the native action worker.

use crate::model::{ProcessKey, StartupTarget};
use crate::own_command::Prepared;
use crate::priority::Priority;

/// A process targeted by an action. The UI only knows snapshots; the native
/// worker revalidates the key before acting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessTarget {
    pub key: ProcessKey,
    pub name: String,
    pub efficiency_mode: bool,
}

/// Service control operations supported by the Services view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceAction {
    Start,
    Stop,
    Restart,
}

/// Session actions supported by the Users view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserSessionAction {
    Disconnect,
    SignOut,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppCommand {
    EndTask {
        targets: Vec<ProcessTarget>,
    },
    SetEfficiencyMode {
        targets: Vec<ProcessTarget>,
        enabled: bool,
    },
    SetPriority {
        targets: Vec<ProcessTarget>,
        priority: Priority,
    },
    /// Set a priority now and at every start. Needs the priority helper.
    KeepPriority {
        targets: Vec<ProcessTarget>,
        priority: Priority,
    },
    /// Stop keeping the priority of these program files.
    ForgetPriorities {
        names: Vec<String>,
    },
    /// Go on with permanent Realtime after the PC was cut off.
    ResumeRealtime,
    /// Set up the helper that keeps priorities, then do what it is needed for.
    /// Windows asks for an administrator once.
    SetUpPriorityHelper {
        then: Option<Box<AppCommand>>,
    },
    RemovePriorityHelper,
    OpenFileLocation {
        display_name: String,
        path: String,
    },
    RunNewTask {
        command: String,
    },
    RunNewTaskElevated {
        command: String,
    },
    ControlService {
        name: String,
        display_name: String,
        action: ServiceAction,
    },
    OpenServices,
    SetStartupAppEnabled {
        target: StartupTarget,
        display_name: String,
        enabled: bool,
    },
    ControlUserSession {
        session_id: u32,
        user_name: String,
        action: UserSessionAction,
    },
    SetTaskManagerReplacement {
        enabled: bool,
    },
    /// Set up the service that counts network bytes per process. Windows asks
    /// for an administrator once.
    SetUpNetworkHelper,
    RemoveNetworkHelper,
    RelaunchElevated,
    /// One of the person's own commands.
    RunOwn {
        name: String,
        prepared: Prepared,
        /// The process its options were filled in from.
        target: Option<ProcessTarget>,
        admin: bool,
        /// The person saw the full command and agreed to this run.
        confirmed: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionResult {
    pub ok: bool,
    pub message: String,
    pub relaunching: bool,
}

impl ActionResult {
    pub fn success(message: impl Into<String>) -> Self {
        Self {
            ok: true,
            message: message.into(),
            relaunching: false,
        }
    }

    pub fn error(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            message: message.into(),
            relaunching: false,
        }
    }

    pub fn relaunching(message: impl Into<String>) -> Self {
        Self {
            ok: true,
            message: message.into(),
            relaunching: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ActionResult;

    #[test]
    fn only_relaunch_results_request_window_handoff() {
        assert!(!ActionResult::success("ok").relaunching);
        assert!(!ActionResult::error("failed").relaunching);
        let relaunch = ActionResult::relaunching("restarting");
        assert!(relaunch.ok);
        assert!(relaunch.relaunching);
    }
}
