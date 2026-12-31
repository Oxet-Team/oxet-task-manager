//! How much processor time Windows gives a process compared to others.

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

#[cfg(test)]
mod tests {
    use super::*;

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
