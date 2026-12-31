//! Registers and removes the priority service.

use tm_service::account::is_person;
use tm_service::setup::{self, Spec};
use windows::Win32::Foundation::ERROR_INVALID_PARAMETER;

pub use tm_service::setup::ServiceState;

use crate::store::Store;

pub const HELPER_EXE: &str = "oxet-priority-helper.exe";
pub const PIPE_NAME: &str = r"\\.\pipe\OxetPriorityHelper";
pub(crate) const SPEC: Spec = Spec {
    name: "OxetPriorityHelper",
    exe: HELPER_EXE,
    display: "Oxet Priority Helper",
    description: "Keeps the priorities chosen in Oxet Task Manager. Runs all the time only while a program is set to Realtime permanently.",
    privileges: "SeIncreaseBasePriorityPrivilege\0SeChangeNotifyPrivilege\0",
};

/// SYSTEM and administrators manage the service. The accounts that turned it
/// on can see and start it, not stop or change it.
fn service_sddl(accounts: &[String]) -> String {
    let mut sddl =
        String::from("D:(A;;CCDCLCSWRPWPDTLOCRRC;;;SY)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)");
    for account in accounts {
        sddl += &format!("(A;;CCLCRPRC;;;{account})");
    }
    sddl
}

/// Only those accounts can connect. 0x12019b leaves out creating another
/// instance of the pipe.
pub fn pipe_sddl(accounts: &[String]) -> String {
    let mut sddl = String::from("D:P(A;;GA;;;SY)");
    for account in accounts {
        sddl += &format!("(A;;0x12019b;;;{account})");
    }
    sddl
}

/// Whether the service is there and this account may use it.
pub fn is_installed() -> bool {
    setup::is_installed(&SPEC)
}

pub fn state() -> Result<ServiceState, u32> {
    setup::state(&SPEC)
}

pub fn start() -> Result<(), u32> {
    setup::start(&SPEC)
}

/// The service has to wait for programs only for a permanent Realtime.
pub fn start_with_windows(on: bool) -> Result<(), u32> {
    setup::start_with_windows(&SPEC, on)
}

/// Set up the service for one more account. Needs administrator rights.
pub fn install(account: &str) -> Result<(), u32> {
    if !is_person(account) {
        return Err(ERROR_INVALID_PARAMETER.0);
    }
    let store = Store::system();
    let mut accounts = store.accounts();
    if !accounts.iter().any(|known| known == account) {
        accounts.push(account.to_string());
    }
    setup::install(&SPEC, &service_sddl(&accounts))?;
    store.add_account(account)?;
    start_if_needed()
}

/// Use this program from now on if the service was set up before. Oxet's
/// installer calls it, so an update keeps the choices without asking.
pub fn after_update() -> Result<(), u32> {
    if !is_installed() {
        return Ok(());
    }
    setup::install(&SPEC, &service_sddl(&Store::system().accounts()))?;
    start_if_needed()
}

/// Windows starts it only at the next start of the PC, so do it now if there
/// is something to wait for.
fn start_if_needed() -> Result<(), u32> {
    let waits = Store::system().waits_for_programs();
    start_with_windows(waits)?;
    if waits { start() } else { Ok(()) }
}

/// Remove the service and every choice Oxet made.
pub fn uninstall() -> Result<(), u32> {
    setup::stop(&SPEC)?;
    Store::system().remove_everything()?;
    setup::uninstall(&SPEC)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_accounts_that_turned_it_on_have_access() {
        let account = String::from("S-1-5-21-1-2-3-1001");
        for sddl in [
            service_sddl(std::slice::from_ref(&account)),
            pipe_sddl(std::slice::from_ref(&account)),
        ] {
            assert!(sddl.contains(&format!(";;;{account})")));
            // Everyone, signed-in people, users.
            for group in ["WD", "IU", "BU", "AU"] {
                assert!(!sddl.contains(&format!(";;;{group})")), "{sddl}");
            }
        }
        assert_eq!(pipe_sddl(&[]), "D:P(A;;GA;;;SY)");
    }

    #[test]
    fn an_account_can_start_it_but_not_change_or_stop_it() {
        let sddl = service_sddl(&[String::from("S-1-5-21-1-2-3-1001")]);
        let rule = sddl.split("(A;;").last().unwrap();
        let rights = rule.split(';').next().unwrap();
        assert!(rights.contains("RP"));
        for right in ["DC", "WP", "DT", "SD", "WD", "WO"] {
            assert!(!rights.contains(right), "{right}");
        }
    }
}
