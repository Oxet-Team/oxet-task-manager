//! Commands sent from the UI to the native action worker.

use crate::model::ProcessKey;

/// A process targeted by an action. The UI only knows snapshots; the native
/// worker revalidates the key before acting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessTarget {
    pub key: ProcessKey,
    pub name: String,
    pub efficiency_mode: bool,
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
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionResult {
    pub ok: bool,
    pub message: String,
}

impl ActionResult {
    pub fn success(message: impl Into<String>) -> Self {
        Self {
            ok: true,
            message: message.into(),
        }
    }

    pub fn error(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            message: message.into(),
        }
    }
}
