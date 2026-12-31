//! Registers, starts and removes the network service.

use tm_service::setup::{self, Spec};

pub use tm_service::setup::ServiceState;

pub const SERVICE_NAME: &str = "OxetNetworkHelper";
pub const HELPER_EXE: &str = "oxet-network-helper.exe";
const SPEC: Spec = Spec {
    name: SERVICE_NAME,
    exe: HELPER_EXE,
    display: "Oxet Network Helper",
    description: "Counts how many bytes each app sends and receives, for Oxet Task Manager. Runs only while Oxet shows per-app network use.",
    // All it needs to start a system trace.
    privileges: "SeSystemProfilePrivilege\0SeChangeNotifyPrivilege\0",
};
/// SYSTEM and administrators manage the service. People signed in at this PC
/// can see and start it, not stop or change it.
const SERVICE_SDDL: &str =
    "D:(A;;CCLCSWRPWPDTLOCRRC;;;SY)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)(A;;CCLCRPRC;;;IU)";

/// Whether the service is registered and this user may start it.
pub fn is_installed() -> bool {
    setup::is_installed(&SPEC)
}

/// What the service is doing, or the error that says it is not set up.
pub fn state() -> Result<ServiceState, u32> {
    setup::state(&SPEC)
}

/// Ask Windows to start the service. It is ready a moment later.
pub fn start() -> Result<(), u32> {
    setup::start(&SPEC)
}

/// Register this program as the service, or update it. Needs administrator
/// rights. Safe to repeat.
pub fn install() -> Result<(), u32> {
    setup::install(&SPEC, SERVICE_SDDL)
}

/// Stop and remove the service, and its own folder if it has one.
pub fn uninstall() -> Result<(), u32> {
    setup::uninstall(&SPEC)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_normal_user_cannot_change_or_stop_the_service() {
        let user = SERVICE_SDDL
            .split("(A;;")
            .find(|rule| rule.ends_with(";;;IU)"))
            .unwrap();
        // DC changes it, WP stops it, SD, WD and WO take it over.
        for right in ["DC", "WP", "DT", "SD", "WD", "WO"] {
            assert!(!user.contains(right), "{right}");
        }
    }
}
