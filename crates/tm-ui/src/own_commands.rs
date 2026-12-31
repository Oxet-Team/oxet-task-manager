//! Running the person's own commands, asking first where that is needed, and
//! their list in Settings.

use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled, Window, div, px,
};
use tm_core::{
    AppCommand, CommandTarget, OwnCommand, Prepared, ProcessSnapshot, ProcessTarget, own_command_id,
};

use crate::command_dialog::full_command;
use crate::theme::rgb;
use crate::toolbar::{ButtonLook, ToolButton, tool_button};
use crate::{
    DIM, MUTED, ModalState, SpikeApp, TEXT, View, accent_button, flat_action_button, menu_button,
};

/// Icon of an own command in a small window.
pub(crate) const COMMAND_ICON: &str = "\u{E756}";

/// A command that is ready to run, once the person agrees.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ReadyCommand {
    pub name: String,
    pub prepared: Prepared,
    pub target: Option<ProcessTarget>,
    pub admin: bool,
    /// Everything on this PC runs as administrator, and so does this.
    pub like_admin: bool,
}

impl ReadyCommand {
    fn new(command: &OwnCommand, target: Option<CommandTarget>) -> Result<Self, String> {
        let prepared = command
            .prepare(target.as_ref())
            .map_err(|error| error.to_string())?;
        Ok(Self {
            name: command.name.clone(),
            prepared,
            // Without a value from the process, it does not matter whether
            // that is still running.
            target: target
                .filter(|_| command.needs_process())
                .map(|target| target.process),
            admin: command.admin,
            like_admin: false,
        })
    }

    fn into_command(self, confirmed: bool) -> AppCommand {
        AppCommand::RunOwn {
            name: self.name,
            prepared: self.prepared,
            target: self.target,
            admin: self.admin,
            confirmed,
        }
    }
}

/// Administrator rights are never given without showing the full command.
fn asks_first(command: &OwnCommand) -> bool {
    command.ask || command.admin
}

pub(crate) fn target_of(process: &ProcessSnapshot) -> CommandTarget {
    CommandTarget {
        process: ProcessTarget {
            key: process.key,
            name: process.name.clone(),
            efficiency_mode: process.efficiency_mode,
        },
        path: process.executable_path.clone(),
    }
}

impl SpikeApp {
    /// The selected process of the open page. For a group, its main one.
    pub(crate) fn command_target(&self) -> Option<CommandTarget> {
        match self.view {
            View::Processes => self.selected_row().map(|row| target_of(&row.process)),
            View::Details => self.selected_detail().map(|process| target_of(&process)),
            _ => None,
        }
    }

    /// Whether a command can be used right now.
    pub(crate) fn command_works(&self, id: &str) -> bool {
        self.own_commands
            .get(id)
            .is_some_and(|command| !command.needs_process() || self.command_target().is_some())
    }

    pub(crate) fn run_own(
        &mut self,
        id: &str,
        target: Option<CommandTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu = None;
        cx.notify();
        let Some(command) = self.own_commands.get(id) else {
            return;
        };
        let like_admin = self
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.system.integration.everything_elevated);
        let asks = asks_first(command) || like_admin;
        let ready = ReadyCommand::new(command, target).map(|ready| ReadyCommand {
            like_admin,
            ..ready
        });
        match ready {
            Err(reason) => self.show_notice(false, &reason, cx),
            Ok(ready) if asks => {
                self.modal = ModalState::RunOwn(Box::new(ready));
                window.focus(&self.focus, cx);
            }
            Ok(ready) => self.send_command(ready.into_command(false), cx),
        }
    }

    /// The person agreed to what the dialog showed.
    pub(crate) fn run_confirmed(&mut self, cx: &mut Context<Self>) {
        if let ModalState::RunOwn(ready) = std::mem::replace(&mut self.modal, ModalState::None) {
            self.send_command(ready.into_command(true), cx);
        }
    }

    pub(crate) fn ask_to_delete_command(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(command) = self.own_commands.get(id) {
            self.modal = ModalState::DeleteCommand {
                id: id.to_string(),
                name: command.name.clone(),
            };
            cx.notify();
        }
    }

    pub(crate) fn delete_command(&mut self, id: &str, name: &str, cx: &mut Context<Self>) {
        self.modal = ModalState::None;
        self.own_commands.delete(id);
        if self.save_commands(cx) {
            self.show_notice(true, &format!("{name} deleted."), cx);
        }
        self.after_layout_change();
        cx.notify();
    }

    /// Returns whether it worked, and says so when it did not.
    pub(crate) fn save_commands(&mut self, cx: &mut Context<Self>) -> bool {
        let saved = self.own_commands.save();
        if matches!(saved, Ok(false)) {
            // Someone else changed the file. That is looked at first, and
            // then it is saved.
            self.look_later(cx);
        }
        if saved.is_err() {
            self.show_notice(
                false,
                "Could not save your commands. Changes will be lost when Oxet closes.",
                cx,
            );
        }
        saved.is_ok()
    }
}

/// Toolbar button of an own command.
pub(crate) fn command_button(
    app: &SpikeApp,
    part: &'static str,
    cx: &mut Context<SpikeApp>,
) -> Option<AnyElement> {
    let id = own_command_id(part)?;
    let label = tm_core::part(tm_core::Area::Toolbar, part)?.label;
    Some(tool_button(
        app,
        ToolButton {
            id: part,
            icon: COMMAND_ICON,
            label,
            enabled: app.command_works(id),
            look: ButtonLook::Plain,
        },
        cx.listener(move |this, _, window, cx| {
            let target = this.command_target();
            this.run_own(id, target, window, cx);
        }),
    ))
}

/// Room the labels of own commands need in a toolbar.
pub(crate) fn command_labels_width(labels: impl Iterator<Item = &'static str>) -> f32 {
    labels
        .map(|label| label.chars().count() as f32 * 7.5 + 56.0)
        .sum()
}

pub(crate) fn dialog(id: &'static str, title: &str, text: &str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .occlude()
        .flex()
        .flex_col()
        .gap_4()
        .w(px(560.0))
        .p_5()
        .rounded_lg()
        .border_1()
        .border_color(rgb(0x3a3a3a))
        .bg(rgb(0x2b2b2b))
        .child(
            div()
                .text_xl()
                .font_weight(gpui::FontWeight::BOLD)
                .child(title.to_string()),
        )
        .child(div().text_color(rgb(MUTED)).child(text.to_string()))
}

pub(crate) fn close_button(cx: &mut Context<SpikeApp>) -> impl IntoElement {
    menu_button(
        "command-dialog-cancel",
        "Cancel",
        cx.listener(|this, _, _, cx| {
            this.modal = ModalState::None;
            cx.notify();
        }),
    )
}

pub(crate) fn run_dialog(ready: &ReadyCommand, cx: &mut Context<SpikeApp>) -> AnyElement {
    let text = if ready.admin {
        "This runs as administrator, so it can change anything on this PC:"
    } else if ready.like_admin {
        "Everything on this PC runs as administrator, so this can change anything on it:"
    } else {
        "This will run:"
    };
    dialog("run-own-dialog", &ready.name, text)
        .child(full_command(
            &ready.prepared.command_line(),
            ready.prepared.folder.as_deref(),
            12,
        ))
        .child(
            div()
                .flex()
                .flex_row()
                .justify_end()
                .gap_2()
                .child(close_button(cx))
                .child(accent_button(
                    "run-own-confirm",
                    if ready.admin {
                        "Run as administrator"
                    } else {
                        "Run"
                    },
                    cx.listener(|this, _, _, cx| this.run_confirmed(cx)),
                )),
        )
        .into_any_element()
}

pub(crate) fn delete_dialog(id: &str, name: &str, cx: &mut Context<SpikeApp>) -> AnyElement {
    let (id, label) = (id.to_string(), name.to_string());
    dialog(
        "delete-command-dialog",
        "Delete command",
        &format!("Delete {name}? It goes away in every layout, and Undo does not bring it back."),
    )
    .child(
        div()
            .flex()
            .flex_row()
            .justify_end()
            .gap_2()
            .child(close_button(cx))
            .child(accent_button(
                "delete-command-confirm",
                "Delete",
                cx.listener(move |this, _, _, cx| this.delete_command(&id, &label, cx)),
            )),
    )
    .into_any_element()
}

/// A button in a list, where every row has the same ones.
pub(crate) fn row_button(
    id: &'static str,
    index: usize,
    label: &'static str,
    act: impl Fn(&mut SpikeApp, &mut Context<SpikeApp>) + 'static,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    div()
        .id((id, index))
        .flex_shrink_0()
        .child(flat_action_button(
            "row-button",
            label,
            true,
            cx.listener(move |this, _, _, cx| act(this, cx)),
        ))
        .into_any_element()
}

/// Rows for Settings > Your commands.
pub(crate) fn commands_settings(app: &SpikeApp, cx: &mut Context<SpikeApp>) -> Vec<AnyElement> {
    let mut commands: Vec<&OwnCommand> = app
        .own_commands
        .all()
        .iter()
        .filter(|command| command.approval == tm_core::Approval::Approved)
        .collect();
    commands.sort_by_key(|command| command.name.to_lowercase());
    let mut list = div().flex().flex_col().rounded_md().bg(rgb(0x202020));
    if commands.is_empty() {
        list = list.child(
            div()
                .p_3()
                .text_color(rgb(DIM))
                .child("You have not added any commands yet."),
        );
    }
    for (index, command) in commands.into_iter().enumerate() {
        let (edit, delete) = (command.id.clone(), command.id.clone());
        let mut line = format!("\"{}\" {}", command.program, command.options);
        if command.admin {
            line.push_str("  (administrator)");
        }
        list = list.child(
            div()
                .id(("own-command", index))
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .px_3()
                .py_2()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w(px(0.0))
                        .child(
                            div()
                                .truncate()
                                .text_color(rgb(TEXT))
                                .child(command.name.clone()),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_xs()
                                .text_color(rgb(MUTED))
                                .child(line),
                        ),
                )
                .child(row_button(
                    "own-command-edit",
                    index,
                    "Edit",
                    move |this, cx| this.edit_command(&edit, cx),
                    cx,
                ))
                .child(row_button(
                    "own-command-delete",
                    index,
                    "Delete",
                    move |this, cx| this.ask_to_delete_command(&delete, cx),
                    cx,
                )),
        );
    }
    let about = "Your own items for the right-click menus and toolbars of Processes and Details. Add them where you want them with + while customizing, or here.";
    vec![
        div()
            .flex()
            .flex_col()
            .gap_3()
            .py_4()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_4()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .text_xs()
                            .text_color(rgb(DIM))
                            .child(about),
                    )
                    .child(flat_action_button(
                        "settings-new-command",
                        "New command…",
                        true,
                        cx.listener(|this, _, _, cx| {
                            this.new_command(Some((tm_core::Area::Menu, None)), cx);
                        }),
                    )),
            )
            .child(list)
            .into_any_element(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use tm_core::{Approval, ProcessKey};

    fn command(options: &str, ask: bool, admin: bool) -> OwnCommand {
        OwnCommand {
            id: "a1".to_string(),
            name: "Open".to_string(),
            program: r"C:\Tools\a.exe".to_string(),
            options: options.to_string(),
            folder: String::new(),
            ask,
            admin,
            approval: Approval::Approved,
        }
    }

    fn target() -> CommandTarget {
        CommandTarget {
            process: ProcessTarget {
                key: ProcessKey {
                    pid: 77,
                    start_time_100ns: 5,
                },
                name: "demo.exe".to_string(),
                efficiency_mode: false,
            },
            path: None,
        }
    }

    #[test]
    fn administrator_always_asks() {
        assert!(asks_first(&command("", false, true)));
        assert!(asks_first(&command("", true, false)));
        assert!(!asks_first(&command("", false, false)));
        // The worker refuses it as well when nobody was asked.
        let ready = ReadyCommand::new(&command("", false, true), None).unwrap();
        assert!(matches!(
            ready.into_command(false),
            AppCommand::RunOwn {
                admin: true,
                confirmed: false,
                ..
            }
        ));
    }

    #[test]
    fn only_a_command_that_uses_the_process_depends_on_it() {
        let ready = ReadyCommand::new(&command("{pid}", false, false), Some(target())).unwrap();
        assert_eq!(ready.target, Some(target().process));
        assert_eq!(ready.prepared.arguments(), ["77"]);
        let ready = ReadyCommand::new(&command("-n", false, false), Some(target())).unwrap();
        assert_eq!(ready.target, None);
        assert!(ReadyCommand::new(&command("-n", false, false), None).is_ok());
        assert!(ReadyCommand::new(&command("{pid}", false, false), None).is_err());
        assert!(ReadyCommand::new(&command("{path}", false, false), Some(target())).is_err());
    }
}
