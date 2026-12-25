//! The switch for network use per app: one approval the first time, then a
//! saved setting like any other.

use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, div};
use tm_core::{AppCommand, DataNeeds, NetworkAccess};

use crate::theme::rgb;
use crate::{DIM, ModalState, SpikeApp, flat_action_button, flat_button, settings_row};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NetworkSwitch {
    /// `needs_approval` when Windows has to ask for an administrator first.
    Off {
        needs_approval: bool,
    },
    Starting,
    On,
    /// On, but Windows refuses with this error.
    Failed(u32),
}

/// What to show for the saved setting and what Windows says.
pub(crate) fn network_switch(
    wanted: bool,
    access: NetworkAccess,
    error: Option<u32>,
) -> NetworkSwitch {
    let needs_approval = access == NetworkAccess::NeedsSetup;
    match error {
        _ if !wanted || needs_approval => NetworkSwitch::Off { needs_approval },
        Some(code) => NetworkSwitch::Failed(code),
        None if access == NetworkAccess::Active => NetworkSwitch::On,
        None => NetworkSwitch::Starting,
    }
}

/// Whether to count network use. Until someone chooses, it is on wherever
/// Windows allows it without asking.
pub(crate) fn network_wanted(chosen: Option<bool>, access: NetworkAccess) -> bool {
    chosen.unwrap_or(matches!(
        access,
        NetworkAccess::Ready | NetworkAccess::Active
    ))
}

/// Data to collect: what the layout shows, without network use while its
/// switch is off.
pub(crate) fn wanted_data(needs: DataNeeds, network_wanted: bool) -> DataNeeds {
    if network_wanted {
        needs
    } else {
        needs.without(DataNeeds::PROCESS_NETWORK)
    }
}

impl SpikeApp {
    pub(crate) fn network_tracking(&self) -> bool {
        network_wanted(self.network_use, self.network_at_start)
    }

    pub(crate) fn network_switch(&self) -> NetworkSwitch {
        let Some(snapshot) = &self.snapshot else {
            return NetworkSwitch::Starting;
        };
        let integration = &snapshot.system.integration;
        network_switch(
            self.network_tracking(),
            integration.network_access,
            integration.network_error_code,
        )
    }

    /// Turn it on or off. The first time, ask before Windows does.
    pub(crate) fn toggle_network(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.network_switch() {
            NetworkSwitch::Off {
                needs_approval: true,
            } => {
                self.modal = ModalState::NetworkActivation;
                window.focus(&self.focus, cx);
                cx.notify();
            }
            NetworkSwitch::Off { .. } => self.set_network_tracking(true, cx),
            _ => self.set_network_tracking(false, cx),
        }
    }

    fn set_network_tracking(&mut self, on: bool, cx: &mut Context<Self>) {
        self.network_use = Some(on);
        self.request_data();
        self.persist_preferences(cx);
        cx.notify();
    }

    /// Set up the helper. If that is refused, the switch still shows as off,
    /// because the helper is not there.
    pub(crate) fn set_up_network(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.modal = ModalState::None;
        window.focus(&self.focus, cx);
        self.set_network_tracking(true, cx);
        self.send_command(AppCommand::SetUpNetworkHelper, cx);
    }
}

/// Rows for Settings > Integration.
pub(crate) fn network_settings(app: &SpikeApp, cx: &mut Context<SpikeApp>) -> Vec<AnyElement> {
    let switch = app.network_switch();
    let needs = app.layouts.active().content.needs();
    let shown = needs.contains(DataNeeds::PROCESS_NETWORK);
    let integration = app
        .snapshot
        .as_ref()
        .map(|snapshot| &snapshot.system.integration);
    let elevated = integration.is_some_and(|integration| integration.elevated);
    let off = matches!(switch, NetworkSwitch::Off { .. });
    let description = match switch {
        NetworkSwitch::Off {
            needs_approval: true,
        } => {
            "Shows how much each app sends and receives. Windows asks for an administrator once, to set up a small helper. After that it stays on."
        }
        NetworkSwitch::Off { .. } => "Shows how much each app sends and receives.",
        _ if !shown => {
            "On. The current layout doesn't show Network, so nothing is counted right now."
        }
        NetworkSwitch::Starting => "Starting. The numbers appear in a moment.",
        NetworkSwitch::On => {
            "On, also the next time you open Oxet. The helper stops when Oxet closes."
        }
        NetworkSwitch::Failed(_) => {
            "The helper doesn't work right now. Oxet keeps trying. If this stays, turn it off, remove the helper, and turn it on again."
        }
    };
    let mut control = div().flex().flex_row().items_center().gap_2();
    if let NetworkSwitch::Failed(code) = switch {
        let text = format!("Windows error {code}");
        control = control.child(div().text_xs().text_color(rgb(DIM)).child(text));
    }
    let can_remove = !elevated
        && switch
            == NetworkSwitch::Off {
                needs_approval: false,
            };
    if can_remove {
        control = control.child(flat_action_button(
            "settings-network-remove",
            "Remove helper",
            true,
            cx.listener(|this, _, _, cx| this.send_command(AppCommand::RemoveNetworkHelper, cx)),
        ));
    }
    control = control.child(flat_button(
        "settings-network",
        if off { "Off" } else { "On" },
        !off,
        cx.listener(|this, _, window, cx| this.toggle_network(window, cx)),
    ));
    let mut rows = vec![settings_row(
        "Network use per app",
        description,
        control.into_any_element(),
    )];
    if !elevated {
        rows.push(settings_row(
            "Run as administrator",
            "Lets Oxet end apps and control services that need an administrator, until you close it.",
            flat_action_button(
                "settings-elevate",
                "Restart as administrator",
                true,
                cx.listener(|this, _, _, cx| this.send_command(AppCommand::RelaunchElevated, cx)),
            ),
        ));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_on_only_when_wanted_and_set_up() {
        use NetworkAccess::{Active, NeedsSetup, Ready};
        let off = |needs_approval| NetworkSwitch::Off { needs_approval };
        assert_eq!(network_switch(false, NeedsSetup, None), off(true));
        assert_eq!(network_switch(false, Ready, None), off(false));
        // Turned off, while the last numbers are still coming in.
        assert_eq!(network_switch(false, Active, None), off(false));
        // Wanted, but the approval was refused or the helper was removed.
        assert_eq!(network_switch(true, NeedsSetup, None), off(true));
        assert_eq!(network_switch(true, Ready, None), NetworkSwitch::Starting);
        assert_eq!(network_switch(true, Active, None), NetworkSwitch::On);
        assert_eq!(
            network_switch(true, Ready, Some(5)),
            NetworkSwitch::Failed(5)
        );
    }

    #[test]
    fn it_works_without_a_click_when_windows_already_allows_it() {
        use NetworkAccess::{Active, NeedsSetup, Ready};
        // Running as administrator, or the installer set up the helper.
        assert!(network_wanted(None, Ready));
        assert!(network_wanted(None, Active));
        // Windows would have to ask first, so wait for a click.
        assert!(!network_wanted(None, NeedsSetup));
        assert!(!network_wanted(None, NetworkAccess::Unavailable));
        // A choice always counts.
        assert!(!network_wanted(Some(false), Ready));
        assert!(network_wanted(Some(true), NeedsSetup));
    }

    #[test]
    fn nothing_is_collected_while_it_is_off() {
        let layout = DataNeeds::ALL;
        assert_eq!(wanted_data(layout, true), layout);
        let off = wanted_data(layout, false);
        assert!(!off.contains(DataNeeds::PROCESS_NETWORK));
        assert_eq!(off.union(DataNeeds::PROCESS_NETWORK), layout);
        // The switch never adds something the layout does not show.
        assert_eq!(wanted_data(DataNeeds::NONE, true), DataNeeds::NONE);
    }
}
