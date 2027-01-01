//! Shortcuts: what a key press does, and changing it in Settings.

use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use tm_core::{
    AppCommand, KeyAction, Keys, LayoutContent, Page, ProcessSnapshot, ProcessTarget, Shortcuts,
};

use crate::own_commands::row_button;
use crate::priority::middle_of;
use crate::process_parts::shown_tab;
use crate::search_box::SearchField;
use crate::theme::rgb;
use crate::{DIM, MUTED, SpikeApp, TEXT, View, flat_action_button, process_targets, settings_row};

/// Behind the shortcut under the mouse, and the one being changed.
const ROW_LIT: u32 = 0x31363d;

/// A process, what End task ends, and what ending its tree does.
pub(crate) type ActionTarget = (ProcessSnapshot, Vec<ProcessTarget>, Vec<ProcessTarget>);

/// What Settings is waiting for while someone changes a shortcut.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum KeyEdit {
    /// The next key press is the new shortcut.
    Press(KeyAction),
    Refused(KeyAction, &'static str),
    /// Another action has these keys.
    Taken {
        action: KeyAction,
        keys: Keys,
        by: KeyAction,
    },
    /// Whether to reset every shortcut.
    ResetAll,
}

impl KeyEdit {
    fn action(&self) -> Option<KeyAction> {
        match self {
            Self::Press(action) | Self::Refused(action, _) | Self::Taken { action, .. } => {
                Some(*action)
            }
            Self::ResetAll => None,
        }
    }
}

/// Give an action new keys, or say why that has to wait.
fn try_keys(shortcuts: &mut Shortcuts, action: KeyAction, keys: Keys) -> Option<KeyEdit> {
    // Some keyboards have more keys than files have names for.
    if Keys::parse(&keys.id()).as_ref() != Some(&keys) {
        return Some(KeyEdit::Refused(action, "Oxet cannot use this key."));
    }
    if let Some(reason) = action.refuses(&keys) {
        return Some(KeyEdit::Refused(action, reason));
    }
    if let Some(by) = shortcuts.taken_by(action, &keys) {
        return Some(KeyEdit::Taken { action, keys, by });
    }
    shortcuts.give(action, keys);
    None
}

/// The pressed keys. The Windows key belongs to Windows.
pub(crate) fn pressed(event: &KeyDownEvent) -> Option<Keys> {
    let held = event.keystroke.modifiers;
    (!held.platform).then(|| Keys::new(held.control, held.alt, held.shift, &event.keystroke.key))
}

/// The tab an action opens.
pub(crate) fn tab_of(action: KeyAction) -> Option<Page> {
    match action {
        KeyAction::Processes => Some(Page::Processes),
        KeyAction::Performance => Some(Page::Performance),
        KeyAction::Details => Some(Page::Details),
        KeyAction::Services => Some(Page::Services),
        KeyAction::StartupApps => Some(Page::StartupApps),
        KeyAction::Users => Some(Page::Users),
        _ => None,
    }
}

/// Shortcut hints for the tabs that are shown and the Command center.
pub(crate) fn shortcut_hints(shortcuts: &Shortcuts, content: &LayoutContent) -> String {
    KeyAction::ALL
        .into_iter()
        .filter_map(|action| {
            if action != KeyAction::CommandCenter {
                shown_tab(tab_of(action)?, content)?;
            }
            let keys = shortcuts.keys(action)?;
            Some(format!("{}  {}", keys.label(), action.label()))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

impl SpikeApp {
    /// Run the shortcut of a key press. False if it has none here.
    pub(crate) fn handle_shortcut(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let action = pressed(event).and_then(|keys| self.shortcuts.action(&keys, self.view.page()));
        let Some(action) = action else {
            return false;
        };
        if !event.is_held || action.repeats() {
            self.run_shortcut(action, window, cx);
        }
        true
    }

    pub(crate) fn run_shortcut(
        &mut self,
        action: KeyAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            KeyAction::Processes
            | KeyAction::Performance
            | KeyAction::Details
            | KeyAction::Services
            | KeyAction::StartupApps
            | KeyAction::Users => {
                let content = &self.layouts.active().content;
                if let Some(view) = tab_of(action).and_then(|page| shown_tab(page, content)) {
                    self.set_view(view, window, cx);
                }
            }
            KeyAction::Settings => self.set_view(View::Settings, window, cx),
            KeyAction::Customize => {
                if self.view != View::Settings {
                    self.start_customizing(window, cx);
                }
            }
            KeyAction::Search => {
                if let Some(field) = self.view.page().and_then(SearchField::of) {
                    self.focus_search(field, true, window, cx);
                }
            }
            KeyAction::CommandCenter => self.open_command_center(window, cx),
            KeyAction::RunTask => self.open_run_dialog(window, cx),
            KeyAction::Pause => {
                self.paused = !self.paused;
                cx.notify();
            }
            KeyAction::EndTask
            | KeyAction::EndTree
            | KeyAction::Efficiency
            | KeyAction::Priority
            | KeyAction::OpenInDetails
            | KeyAction::SelectParent
            | KeyAction::OpenLocation
            | KeyAction::CopyDetails => {
                if let Some(target) = self.shortcut_target() {
                    self.run_on(action, target, window, cx);
                }
            }
            KeyAction::PreviousDevice => self.cycle_resource(-1, cx),
            KeyAction::NextDevice => self.cycle_resource(1, cx),
            KeyAction::ViewAll => self.toggle_view_all(cx),
            KeyAction::AllAdapters => self.toggle_all_adapters(cx),
        }
    }

    /// Run an action for a process.
    pub(crate) fn run_on(
        &mut self,
        action: KeyAction,
        (process, targets, tree): ActionTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            KeyAction::EndTask => self.open_end_dialog(&process, targets, false, window, cx),
            KeyAction::EndTree => self.open_end_dialog(&process, tree, true, window, cx),
            KeyAction::Efficiency => {
                let enabled = !targets.iter().all(|target| target.efficiency_mode);
                self.send_command(AppCommand::SetEfficiencyMode { targets, enabled }, cx);
            }
            KeyAction::Priority => {
                self.open_priority_menu(&process, targets, middle_of(window), cx);
            }
            KeyAction::OpenInDetails => {
                if shown_tab(Page::Details, &self.layouts.active().content).is_some() {
                    self.show_in_details(process.key, window, cx);
                }
            }
            KeyAction::SelectParent => self.select_parent(&process, window, cx),
            KeyAction::OpenLocation => {
                if let Some(path) = process.executable_path.clone() {
                    let display_name = process.display_name().to_string();
                    self.send_command(AppCommand::OpenFileLocation { display_name, path }, cx);
                }
            }
            KeyAction::CopyDetails => self.copy_details(&process, cx),
            _ => {}
        }
    }

    /// The selected process.
    pub(crate) fn shortcut_target(&self) -> Option<ActionTarget> {
        match self.view {
            View::Processes => {
                let data = self.selected_row()?;
                let tree = self.tree_targets_for(&data);
                Some((data.process, data.targets, tree))
            }
            View::Details => {
                let process = self.selected_detail()?;
                Some(self.only_process(process))
            }
            _ => None,
        }
    }

    /// One process, without the others of its program.
    pub(crate) fn only_process(&self, process: ProcessSnapshot) -> ActionTarget {
        let tree = self.tree_targets_for_process(&process);
        let targets = process_targets(&[&process]);
        (process, targets, tree)
    }

    /// The keys of an action as shown on screen, if it has any.
    pub(crate) fn shortcut_label(&self, action: KeyAction) -> Option<String> {
        self.shortcuts.keys(action).map(|keys| keys.label())
    }

    /// Key presses while a shortcut is being changed.
    pub(crate) fn handle_key_edit(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(edit) = self.key_edit.clone() else {
            return;
        };
        let key = event.keystroke.key.as_str();
        if event.is_held {
            return;
        }
        match edit {
            _ if key == "escape" => self.key_edit = None,
            KeyEdit::Taken { action, keys, .. } if key == "enter" => self.give(action, keys, cx),
            KeyEdit::ResetAll => {
                if key == "enter" {
                    self.reset_shortcuts(cx);
                }
            }
            KeyEdit::Press(action)
            | KeyEdit::Refused(action, _)
            | KeyEdit::Taken { action, .. } => {
                if let Some(keys) = pressed(event) {
                    self.try_shortcut(action, keys, cx);
                }
            }
        }
        cx.notify();
    }

    fn try_shortcut(&mut self, action: KeyAction, keys: Keys, cx: &mut Context<Self>) {
        self.key_edit = try_keys(&mut self.shortcuts, action, keys);
        if self.key_edit.is_none() {
            self.persist_preferences(cx);
        }
        cx.notify();
    }

    fn give(&mut self, action: KeyAction, keys: Keys, cx: &mut Context<Self>) {
        self.shortcuts.give(action, keys);
        self.key_edit = None;
        self.persist_preferences(cx);
        cx.notify();
    }

    fn clear_shortcut(&mut self, action: KeyAction, cx: &mut Context<Self>) {
        self.shortcuts.clear(action);
        self.key_edit = None;
        self.persist_preferences(cx);
        cx.notify();
    }

    fn reset_shortcut(&mut self, action: KeyAction, cx: &mut Context<Self>) {
        match action.default() {
            // Another action may have these keys by now.
            Some(keys) => self.try_shortcut(action, keys, cx),
            None => self.clear_shortcut(action, cx),
        }
    }

    fn reset_shortcuts(&mut self, cx: &mut Context<Self>) {
        self.shortcuts = Shortcuts::default();
        self.key_edit = None;
        self.persist_preferences(cx);
        self.show_notice(true, "Shortcuts reset.", cx);
        cx.notify();
    }

    fn edit_keys(&mut self, edit: Option<KeyEdit>, window: &mut Window, cx: &mut Context<Self>) {
        self.key_edit = edit;
        self.set_search_focus(SearchField::HiddenParts, false);
        window.focus(&self.focus, cx);
        cx.notify();
    }
}

/// Where a group of actions works.
fn place(action: KeyAction) -> &'static str {
    match action.pages() {
        None => "Everywhere",
        Some([Page::Performance]) => "Performance",
        Some([Page::Processes, Page::Performance]) => "Processes and Performance",
        Some(_) => "Processes and Details",
    }
}

/// Rows for Settings > Keyboard shortcuts.
pub(crate) fn keyboard_settings(app: &SpikeApp, cx: &mut Context<SpikeApp>) -> Vec<AnyElement> {
    let asking = app.key_edit == Some(KeyEdit::ResetAll);
    let mut control = div().flex().flex_row().items_center().gap_2();
    if asking {
        control = control
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child("Reset every shortcut?"),
            )
            .child(flat_action_button(
                "keys-reset-cancel",
                "Cancel",
                true,
                cx.listener(|this, _, window, cx| {
                    cx.stop_propagation();
                    this.edit_keys(None, window, cx);
                }),
            ))
            .child(flat_action_button(
                "keys-reset-confirm",
                "Reset",
                true,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.reset_shortcuts(cx);
                }),
            ));
    } else {
        control = control.child(flat_action_button(
            "keys-reset-all",
            "Reset all",
            app.shortcuts.any_changed(),
            cx.listener(|this, _, window, cx| {
                cx.stop_propagation();
                this.edit_keys(Some(KeyEdit::ResetAll), window, cx);
            }),
        ));
    }
    let mut list = div().flex().flex_col().rounded_md().bg(rgb(0x202020));
    let mut last = "";
    for (index, action) in KeyAction::ALL.into_iter().enumerate() {
        let place = place(action);
        if place != last {
            last = place;
            list = list.child(
                div()
                    .px_3()
                    .pt_3()
                    .pb_1()
                    .text_xs()
                    .text_color(rgb(DIM))
                    .child(place),
            );
        }
        list = list.child(shortcut_row(app, index, action, cx));
    }
    vec![
        settings_row(
            "Change a shortcut",
            "Click the keys, then press the new ones. Esc cancels. The arrows, Enter, Esc and Tab always work the same.",
            control.into_any_element(),
        ),
        div().py_4().child(list).into_any_element(),
    ]
}

fn shortcut_row(
    app: &SpikeApp,
    index: usize,
    action: KeyAction,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let edit = app
        .key_edit
        .as_ref()
        .filter(|edit| edit.action() == Some(action));
    let label = app.shortcut_label(action);
    let shown = match edit {
        Some(KeyEdit::Taken { keys, .. }) => keys.label(),
        Some(_) => "Press keys…".to_string(),
        None => label.clone().unwrap_or_else(|| "None".to_string()),
    };
    let message = match edit {
        Some(KeyEdit::Refused(_, reason)) => Some((*reason).to_string()),
        Some(KeyEdit::Taken { by, .. }) => Some(format!("{} has these keys.", by.label())),
        _ => None,
    };
    let spoken = format!("{}: {shown}", action.label());
    let button = div()
        .id(("shortcut-keys", index))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(px(28.0))
        .min_w(px(120.0))
        .px_3()
        .border_1()
        .border_color(rgb(if edit.is_some() { 0x3f6f9f } else { 0x343434 }))
        .bg(rgb(if edit.is_some() { 0x223247 } else { 0x1f1f1f }))
        .text_sm()
        .text_color(rgb(match (edit, &label) {
            (Some(_), _) => 0xdbeafe,
            (None, Some(_)) => TEXT,
            (None, None) => DIM,
        }))
        .cursor_pointer()
        .aria_label(spoken)
        .hover(|s| s.bg(rgb(0x262b31)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.edit_keys(Some(KeyEdit::Press(action)), window, cx);
            }),
        )
        .child(shown);
    let taken = match edit {
        Some(KeyEdit::Taken { keys, .. }) => Some(keys.clone()),
        _ => None,
    };
    // The name and the keys are far apart: light the whole row up to connect them.
    let mut row = div()
        .id(("shortcut-row", index))
        .flex()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .gap_2()
        .px_3()
        .py_1()
        .rounded_md()
        .hover(|s| s.bg(rgb(ROW_LIT)))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_color(rgb(TEXT))
                .child(action.label())
                .children(message.map(|text| div().text_xs().text_color(rgb(MUTED)).child(text))),
        );
    if edit.is_some() {
        row = row.bg(rgb(ROW_LIT));
    }
    if let Some(keys) = taken {
        return row
            .child(row_button(
                "shortcut-take",
                index,
                "Use here",
                move |this, cx| {
                    cx.stop_propagation();
                    this.give(action, keys.clone(), cx);
                },
                cx,
            ))
            .child(button)
            .into_any_element();
    }
    let changed = app.shortcuts.is_changed(action);
    row.children((changed && edit.is_none()).then(|| {
        row_button(
            "shortcut-reset",
            index,
            "Reset",
            move |this, cx| {
                cx.stop_propagation();
                this.reset_shortcut(action, cx);
            },
            cx,
        )
    }))
    .children((label.is_some() && edit.is_none()).then(|| {
        row_button(
            "shortcut-clear",
            index,
            "Clear",
            move |this, cx| {
                cx.stop_propagation();
                this.clear_shortcut(action, cx);
            },
            cx,
        )
    }))
    .child(button)
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::Keystroke;
    use tm_core::{Area, LayoutSet};

    fn event(text: &'static str) -> KeyDownEvent {
        KeyDownEvent {
            keystroke: Keystroke::parse(text).unwrap(),
            is_held: false,
            prefer_character_input: false,
        }
    }

    #[test]
    fn key_presses_become_keys() {
        let id = |text: &'static str| pressed(&event(text)).map(|keys| keys.id());
        assert_eq!(id("ctrl-shift-f").as_deref(), Some("ctrl+shift+f"));
        assert_eq!(id("f5").as_deref(), Some("f5"));
        assert_eq!(id("cmd-e"), None);
    }

    #[test]
    fn new_keys_are_used_refused_or_asked_about() {
        let mut shortcuts = Shortcuts::default();
        let keys = |text| Keys::parse(text).unwrap();
        let mut attempt = |action, keys| try_keys(&mut shortcuts, action, keys);
        assert_eq!(attempt(KeyAction::Pause, keys("f5")), None);
        assert!(matches!(
            attempt(KeyAction::Pause, keys("p")),
            Some(KeyEdit::Refused(KeyAction::Pause, _))
        ));
        let odd = Keys::new(true, false, false, "browserback");
        assert!(matches!(
            attempt(KeyAction::Pause, odd),
            Some(KeyEdit::Refused(..))
        ));
        assert_eq!(
            attempt(KeyAction::Pause, keys("ctrl+f")),
            Some(KeyEdit::Taken {
                action: KeyAction::Pause,
                keys: keys("ctrl+f"),
                by: KeyAction::Search,
            })
        );
        // Nothing changed until the person says so.
        assert_eq!(shortcuts.keys(KeyAction::Pause), Some(keys("f5")));
        assert_eq!(shortcuts.keys(KeyAction::Search), Some(keys("ctrl+f")));
    }

    #[test]
    fn hints_follow_the_shortcuts_and_the_layout() {
        let mut set = LayoutSet::built_ins();
        let mut shortcuts = Shortcuts::default();
        let hints = |shortcuts: &Shortcuts, set: &LayoutSet| {
            shortcut_hints(shortcuts, &set.active().content)
        };
        assert_eq!(
            hints(&shortcuts, &set),
            "Ctrl+1  Processes\nCtrl+2  Performance\nCtrl+3  Details\nCtrl+4  Services\nCtrl+5  Startup apps\nCtrl+6  Users\nCtrl+K  Command center"
        );
        shortcuts.give(KeyAction::Details, Keys::parse("f3").unwrap());
        shortcuts.clear(KeyAction::Performance);
        set.hide(Area::Tabs, "services").unwrap();
        set.hide(Area::Tabs, "startup_apps").unwrap();
        set.hide(Area::Tabs, "users").unwrap();
        shortcuts.clear(KeyAction::CommandCenter);
        assert_eq!(hints(&shortcuts, &set), "Ctrl+1  Processes\nF3  Details");
    }

    #[test]
    fn a_lit_row_can_be_read_in_both_themes() {
        for light in [false, true] {
            crate::theme::set_light_theme(light);
            let brightness = |color: gpui::Rgba| (color.r + color.g + color.b) / 3.0;
            let contrast = (brightness(rgb(TEXT)) - brightness(rgb(ROW_LIT))).abs();
            crate::theme::set_light_theme(false);
            assert!(contrast > 0.5, "light theme: {light}, contrast {contrast}");
        }
    }

    #[test]
    fn actions_of_one_place_are_listed_together() {
        let mut places: Vec<&str> = KeyAction::ALL.map(place).to_vec();
        places.dedup();
        let mut once = places.clone();
        once.sort_unstable();
        once.dedup();
        assert_eq!(places.len(), once.len());
    }
}
