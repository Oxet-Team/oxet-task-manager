//! How much processor time Windows gives a process compared to others.

use std::collections::BTreeMap;

/// Lowest first, so that sorting goes from low to high.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    Low,
    BelowNormal,
    Normal,
    AboveNormal,
    High,
    Realtime,
}

impl Priority {
    /// As in a menu, with the highest at the top.
    pub const ALL: [Self; 6] = [
        Self::Realtime,
        Self::High,
        Self::AboveNormal,
        Self::Normal,
        Self::BelowNormal,
        Self::Low,
    ];

    /// The same names as in Windows Task Manager.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Realtime => "Realtime",
            Self::High => "High",
            Self::AboveNormal => "Above normal",
            Self::Normal => "Normal",
            Self::BelowNormal => "Below normal",
            Self::Low => "Low",
        }
    }

    /// The priority class in Windows.
    pub const fn class(self) -> u32 {
        match self {
            Self::Realtime => 0x0100,
            Self::High => 0x0080,
            Self::AboveNormal => 0x8000,
            Self::Normal => 0x0020,
            Self::BelowNormal => 0x4000,
            Self::Low => 0x0040,
        }
    }

    pub fn from_class(class: u32) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|priority| priority.class() == class)
    }
}

/// Priorities that programs get at every start.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PermanentPriorities {
    /// The helper that keeps them is set up.
    pub ready: bool,
    /// By the name of the program file, in lower case.
    pub choices: BTreeMap<String, Priority>,
    /// The PC was cut off while a program ran as Realtime because of a choice,
    /// so these choices wait until someone turns them on again.
    pub paused: bool,
}

impl PermanentPriorities {
    pub fn of(&self, name: &str) -> Option<Priority> {
        self.choices.get(&name.to_lowercase()).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_priority_is_found_in_any_spelling() {
        let kept = PermanentPriorities {
            choices: BTreeMap::from([("game.exe".into(), Priority::High)]),
            ..Default::default()
        };
        assert_eq!(kept.of("Game.EXE"), Some(Priority::High));
        assert_eq!(kept.of("other.exe"), None);
    }

    #[test]
    fn every_class_leads_back_to_its_priority() {
        for priority in Priority::ALL {
            assert_eq!(Priority::from_class(priority.class()), Some(priority));
        }
        // What Windows answers when it cannot tell.
        assert_eq!(Priority::from_class(0), None);
    }

    #[test]
    fn they_sort_by_strength_and_not_by_name() {
        let mut sorted = Priority::ALL;
        sorted.sort();
        sorted.reverse();
        assert_eq!(sorted, Priority::ALL);
    }
}
