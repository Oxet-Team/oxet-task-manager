//! What the service agrees to change.

use tm_core::Priority;

/// The longest file name Windows allows.
const MAX_NAME: usize = 255;

/// Windows needs these to start, sign in, show anything or stay safe, and a
/// wrong priority for one of them can make the PC unusable. Oxet's own helpers
/// are here too.
const NEEDED_BY_WINDOWS: [&str; 26] = [
    "audiodg.exe",
    "conhost.exe",
    "consent.exe",
    "csrss.exe",
    "dwm.exe",
    "fontdrvhost.exe",
    "logonui.exe",
    "lsaiso.exe",
    "lsass.exe",
    "mpdefendercoreservice.exe",
    "msmpeng.exe",
    "mssense.exe",
    "nissrv.exe",
    "ntoskrnl.exe",
    "oxet-network-helper.exe",
    "oxet-priority-helper.exe",
    "securityhealthservice.exe",
    "services.exe",
    "sihost.exe",
    "smss.exe",
    "svchost.exe",
    "userinit.exe",
    "werfault.exe",
    "wininit.exe",
    "winlogon.exe",
    "wudfhost.exe",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// Not the plain name of a program file.
    NotAName,
    NeededByWindows,
}

/// The name as it is saved, or why it is refused. It becomes part of a
/// registry path, so nothing that could lead elsewhere gets through.
pub fn checked_name(name: &str) -> Result<String, Refused> {
    let plain = name.encode_utf16().count() <= MAX_NAME
        && !name
            .chars()
            .any(|c| c.is_control() || r#"\/:*?"<>|"#.contains(c));
    let lower = name.to_lowercase();
    let is_program = lower.strip_suffix(".exe").is_some_and(|stem| {
        !stem.is_empty() && stem.trim() == stem && !stem.chars().all(|c| c == '.')
    });
    if !plain || !is_program {
        return Err(Refused::NotAName);
    }
    if NEEDED_BY_WINDOWS.contains(&lower.as_str()) {
        return Err(Refused::NeededByWindows);
    }
    Ok(lower)
}

/// The number Windows uses in `CpuPriorityClass`. None for Realtime, which it
/// is reported to ignore there, so the service sets that itself.
pub const fn saved_class(priority: Priority) -> Option<u32> {
    match priority {
        Priority::Low => Some(1),
        Priority::Normal => Some(2),
        Priority::High => Some(3),
        Priority::BelowNormal => Some(5),
        Priority::AboveNormal => Some(6),
        Priority::Realtime => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_name_is_saved_in_one_spelling() {
        assert_eq!(checked_name("Game.EXE").as_deref(), Ok("game.exe"));
        assert_eq!(
            checked_name("my game 2.exe").as_deref(),
            Ok("my game 2.exe")
        );
        assert_eq!(
            checked_name("spiel-größe.exe").as_deref(),
            Ok("spiel-größe.exe")
        );
    }

    #[test]
    fn nothing_that_leads_elsewhere_is_a_name() {
        let long = format!("{}.exe", "a".repeat(MAX_NAME));
        for name in [
            "",
            ".exe",
            "...exe",
            "game",
            "game.dll",
            r"C:\game.exe",
            r"game.exe\PerfOptions",
            r"..\taskmgr.exe",
            "a/b.exe",
            "game.exe ",
            " game.exe",
            "ga\0me.exe",
            "ga\nme.exe",
            "ga*e.exe",
            &long,
        ] {
            assert_eq!(checked_name(name), Err(Refused::NotAName), "{name:?}");
        }
    }

    #[test]
    fn what_windows_needs_is_refused_in_any_spelling() {
        for name in ["csrss.exe", "CSRSS.exe", "svchost.exe", "WinLogon.EXE"] {
            assert_eq!(checked_name(name), Err(Refused::NeededByWindows));
        }
        for name in NEEDED_BY_WINDOWS {
            assert_eq!(name, name.to_lowercase());
        }
    }

    #[test]
    fn only_realtime_is_left_to_the_service() {
        let left: Vec<_> = Priority::ALL
            .into_iter()
            .filter(|priority| saved_class(*priority).is_none())
            .collect();
        assert_eq!(left, [Priority::Realtime]);
        let mut classes: Vec<_> = Priority::ALL.into_iter().filter_map(saved_class).collect();
        classes.sort_unstable();
        assert_eq!(classes, [1, 2, 3, 5, 6]);
    }
}
