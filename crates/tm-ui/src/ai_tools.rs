//! AI tools the person connects: carrying out what they ask, taking it back,
//! and the page in Settings. Off until the person turns it on.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use flume::{Receiver, Sender};
use gpui::{
    AnyElement, ClipboardItem, Context, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, px,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tm_core::{
    Approval, Area, Changed, DeviceNames, Layout, LayoutSet, OwnCommand, Touched, change_layout,
    create_layout, own_command_id, rename_layout, switch_layout,
};
use tm_mcp::describe;
use tm_mcp::link::{Incoming, Listener};
use tm_mcp::protocol::{answer, client_label};
use tm_mcp::tools::{Request, SuggestedCommand, parse};

use crate::command_dialog::{CommandDraft, find_program, is_on_network};
use crate::command_store::CommandStore;
use crate::layout_store::{LayoutStore, LegacyTable, SharedSettings};
use crate::own_commands::row_button;
use crate::theme::rgb;
use crate::{
    DIM, MUTED, ModalState, SpikeApp, TEXT, ThemeMode, UiPrefs, accent_button, flat_action_button,
    flat_button, format_started_time, menu_button, settings_row,
};

/// Requests that can be taken back one by one. Everything before that can
/// still be restored from the copy.
const MAX_STEPS: usize = 20;
/// Changes that follow each other within this time belong together, whichever
/// tool made them. Only the first one makes a new copy of the layouts.
const ROUND_SECONDS: u64 = 60 * 60;
const MAX_WAITING: usize = 20;
const BUSY: &str =
    "The person has a menu or dialog open in Oxet, so nothing was changed. Try again in a moment.";
const CUSTOMIZING: &str = "The person is customizing Oxet right now, so nothing was changed. Try again when they are done.";

/// Whose changes the copy in `before-ai` is from before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct AiBackup {
    pub from: String,
    /// Seconds since 1970.
    pub at: u64,
    /// When a tool last changed something.
    #[serde(default)]
    pub last: u64,
}

/// Whether a change now is the first of a new round.
fn starts_round(backup: Option<&AiBackup>, now: u64) -> bool {
    backup.is_none_or(|backup| !(backup.last..=backup.last + ROUND_SECONDS).contains(&now))
}

fn seconds_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

/// One request that changed something.
struct Step {
    layouts: Touched,
    theme_before: ThemeMode,
    theme_after: ThemeMode,
}

impl Step {
    fn new(before: (&LayoutSet, ThemeMode), after: (&LayoutSet, ThemeMode)) -> Self {
        Self {
            layouts: Touched::between(before.0, after.0),
            theme_before: before.1,
            theme_after: after.1,
        }
    }
}

pub(crate) struct AiTools {
    /// Exists while the switch is on. Without it, there is no thread and no
    /// pipe.
    listener: Option<Listener>,
    /// Windows error, when listening did not work.
    pub error: Option<u32>,
    requests: Sender<Incoming>,
    /// Tells pipes of tests apart.
    room: String,
    steps: Vec<Step>,
    /// Which setup steps Settings shows.
    setup: Setup,
}

impl AiTools {
    pub(crate) fn new(room: &str) -> (Self, Receiver<Incoming>) {
        let (requests, incoming) = flume::unbounded();
        let tools = Self {
            listener: None,
            error: None,
            requests,
            room: room.to_string(),
            steps: Vec::new(),
            setup: Setup::OpenCode,
        };
        (tools, incoming)
    }

    /// Turning it off ends every connection before this returns.
    pub(crate) fn listen(&mut self, on: bool) {
        self.error = None;
        if !on {
            self.listener = None;
        } else if self.listener.is_none() {
            match Listener::start_in(&self.room, self.requests.clone()) {
                Ok(listener) => self.listener = Some(listener),
                Err(error) => self.error = Some(error),
            }
        }
    }

    fn record(&mut self, step: Step) {
        self.steps.push(step);
        if self.steps.len() > MAX_STEPS {
            self.steps.remove(0);
        }
    }

    /// How things would be without the last request. `None` when there is
    /// none, or when the person has changed the same thing since.
    fn without_last(
        &self,
        layouts: &LayoutSet,
        theme: ThemeMode,
    ) -> Option<(LayoutSet, ThemeMode)> {
        let step = self.steps.last()?;
        let theme = match step.theme_before == step.theme_after {
            true => theme,
            false if theme == step.theme_after => step.theme_before,
            false => return None,
        };
        Some((step.layouts.take_back(layouts)?, theme))
    }

    pub(crate) fn can_undo(&self, layouts: &LayoutSet, theme: ThemeMode) -> bool {
        self.without_last(layouts, theme).is_some()
    }
}

/// What a request finds.
struct World<'a> {
    layouts: &'a LayoutSet,
    theme: ThemeMode,
    devices: &'a DeviceNames,
    commands: &'a CommandStore,
    customizing: bool,
    /// A menu or dialog is open. Something could move under the pointer.
    busy: bool,
}

/// What a request leads to.
#[derive(Debug)]
enum Outcome {
    /// Only an answer.
    Say(Value),
    Change {
        layouts: Box<LayoutSet>,
        theme: ThemeMode,
        /// Such as "changed Gaming".
        what: String,
        ignored: Vec<String>,
    },
    Suggest(Box<OwnCommand>),
}

/// Work out a request without carrying it out. An error changes nothing and
/// goes back to the tool.
fn decide(body: &Value, from: &str, world: &World) -> Result<Outcome, String> {
    let request = parse(
        body["tool"].as_str().unwrap_or_default(),
        &body["arguments"],
    )?;
    let reads = matches!(request, Request::Parts | Request::Layouts);
    if world.customizing && !reads {
        return Err(CUSTOMIZING.to_string());
    }
    if world.busy && !reads {
        return Err(BUSY.to_string());
    }
    let layouts = world.layouts;
    let changed = |result: Result<Changed, tm_core::AssistError>, what: &str| {
        let Changed {
            set,
            layout,
            ignored,
        } = result.map_err(|error| error.to_string())?;
        Ok(Outcome::Change {
            layouts: Box::new(set),
            theme: world.theme,
            what: format!("{what} {layout}"),
            ignored,
        })
    };
    match request {
        Request::Parts => Ok(Outcome::Say(describe::parts(world.devices))),
        Request::Layouts => Ok(Outcome::Say(describe::layouts(
            layouts,
            world.theme.pref_value(),
            world.devices,
        ))),
        Request::Change { layout, edits } => changed(
            change_layout(layouts, layout.as_deref(), &edits, world.devices),
            "changed",
        ),
        Request::Create {
            name,
            copy_of,
            edits,
        } => changed(
            create_layout(layouts, &name, copy_of.as_deref(), &edits, world.devices),
            "made the layout",
        ),
        Request::Rename { layout, name } => changed(
            rename_layout(layouts, &layout, &name),
            "renamed a layout to",
        ),
        Request::Switch { layout } => changed(switch_layout(layouts, &layout), "opened"),
        Request::SetTheme(theme) => Ok(Outcome::Change {
            layouts: Box::new(layouts.clone()),
            theme: ThemeMode::from_pref(&theme),
            what: "changed the theme".to_string(),
            ignored: Vec::new(),
        }),
        Request::SuggestCommand(suggested) => suggest(suggested, from, world.commands),
    }
}

/// Turn a suggestion into a command that waits for the person.
fn suggest(
    suggested: SuggestedCommand,
    from: &str,
    commands: &CommandStore,
) -> Result<Outcome, String> {
    let replaces = suggested
        .replaces
        .as_deref()
        .map(|id| {
            let id = own_command_id(id).unwrap_or(id);
            commands
                .get(id)
                .filter(|command| command.approval == Approval::Approved)
                .map(|command| command.id.clone())
                .ok_or("arguments.replaces is not a command from get_parts.")
        })
        .transpose()?;
    if [&suggested.program, &suggested.start_folder]
        .iter()
        .any(|path| is_on_network(path.trim().trim_start_matches('"')))
    {
        return Err("Use a program and folder on this PC.".to_string());
    }
    let program = find_program(&suggested.program).ok_or_else(|| {
        "Oxet can't find that program. Use its full path, or a name that is in PATH.".to_string()
    })?;
    let command = OwnCommand {
        id: commands.new_id(),
        name: suggested.name.trim().to_string(),
        program,
        options: suggested.options.trim().to_string(),
        folder: suggested.start_folder.trim().to_string(),
        ask: suggested.ask,
        admin: suggested.admin,
        approval: Approval::Waiting {
            from: from.to_string(),
            replaces,
        },
    };
    command.check().map_err(|error| error.to_string())?;
    if !command.folder.is_empty() && !Path::new(&command.folder).is_dir() {
        return Err("arguments.start_folder does not exist.".to_string());
    }
    let waiting = |known: &&OwnCommand| known.approval != Approval::Approved;
    let same = |known: &OwnCommand| {
        let known = OwnCommand {
            id: command.id.clone(),
            ..known.clone()
        };
        known == command
    };
    if commands.all().iter().any(same) {
        return Ok(Outcome::Say(json!(
            "That command is already waiting for the person's OK."
        )));
    }
    if commands.all().iter().filter(waiting).count() >= MAX_WAITING {
        return Err(format!(
            "{MAX_WAITING} commands are already waiting for the person's OK."
        ));
    }
    Ok(Outcome::Suggest(Box::new(command)))
}

/// Button in the notice about what a tool did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AiNotice {
    Undo,
    Review(String),
}

fn backup_folder() -> PathBuf {
    UiPrefs::path().with_file_name("before-ai")
}

/// Keep the layouts as they are now, in place of the last copy.
fn save_backup(folder: &Path, layouts: &LayoutSet) -> std::io::Result<()> {
    let mut store = LayoutStore::new(folder.to_path_buf());
    // Reading first lets it remove layouts that are not in the new copy.
    store.load(&[], "", &LegacyTable::default(), &SharedSettings::default());
    store.save(layouts, true)
}

/// Layouts of the copy that are different or gone now.
fn changed_since(folder: &Path, now: &LayoutSet) -> Vec<Layout> {
    if !folder.is_dir() {
        return Vec::new();
    }
    let mut store = LayoutStore::new(folder.to_path_buf());
    let copy = store.load(&[], "", &LegacyTable::default(), &SharedSettings::default());
    copy.set
        .layouts()
        .iter()
        .filter(|layout| !now.layouts().contains(layout))
        .cloned()
        .collect()
}

impl SpikeApp {
    fn device_names(&self) -> DeviceNames {
        let devices = self.present_devices();
        let titles: Option<BTreeMap<String, String>> = self.ai_device_names.then(|| {
            devices
                .iter()
                .map(|device| {
                    let item = &device.item;
                    let title = format!("{} · {}", item.title, item.detail);
                    let title = title.trim_end_matches(" · ").to_string();
                    (device.reference.id.clone(), title)
                })
                .collect()
        });
        DeviceNames::new(&self.present_refs(), titles.as_ref())
    }

    /// Carry out one request of a connected tool.
    pub(crate) fn answer_ai(&mut self, incoming: &Incoming, cx: &mut Context<Self>) -> Value {
        if !self.ai_tools {
            return answer(Err("AI tools are off in Oxet.".to_string()));
        }
        let from = client_label(&incoming.from);
        let devices = self.device_names();
        let outcome = decide(
            &incoming.body,
            &from,
            &World {
                layouts: &self.layouts,
                theme: self.theme_mode,
                devices: &devices,
                commands: &self.own_commands,
                customizing: self.customizing(),
                busy: self.has_something_open(),
            },
        );
        answer(match outcome {
            Err(reason) => Err(reason),
            Ok(Outcome::Say(text)) => Ok(text),
            Ok(Outcome::Suggest(command)) => self.take_suggestion(*command, &from, cx),
            Ok(Outcome::Change {
                layouts,
                theme,
                what,
                ignored,
            }) => {
                let same = *layouts == self.layouts && theme == self.theme_mode;
                if same {
                    let note = "Nothing is different: it was like that already.";
                    return answer(Ok(json!({ "note": note, "ignored": ignored })));
                }
                self.make_ai_change(&from, *layouts, theme, &what, cx)
                    .map(|()| json!({ "done": what, "ignored": ignored }))
            }
        })
    }

    fn make_ai_change(
        &mut self,
        from: &str,
        layouts: LayoutSet,
        theme: ThemeMode,
        what: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let now = seconds_now();
        if starts_round(self.ai_backup.as_ref(), now) {
            if save_backup(&backup_folder(), &self.layouts).is_err() {
                return Err(
                    "Oxet could not keep a copy of the layouts first, so nothing was changed."
                        .to_string(),
                );
            }
            self.ai_backup = Some(AiBackup {
                from: from.to_string(),
                at: now,
                last: now,
            });
        } else if let Some(backup) = &mut self.ai_backup {
            backup.last = now;
        }
        let step = Step::new((&self.layouts, self.theme_mode), (&layouts, theme));
        self.ai.record(step);
        self.layouts = layouts;
        self.theme_mode = theme;
        self.after_layout_change();
        self.persist_preferences(cx);
        self.show_ai_notice(&format!("{from} {what}."), AiNotice::Undo, cx);
        Ok(())
    }

    fn take_suggestion(
        &mut self,
        command: OwnCommand,
        from: &str,
        cx: &mut Context<Self>,
    ) -> Result<Value, String> {
        let (id, name) = (command.id.clone(), command.name.clone());
        self.own_commands.put(command);
        if self.own_commands.save().is_err() {
            self.own_commands.delete(&id);
            return Err("Oxet could not save the suggestion.".to_string());
        }
        let notice = format!("{from} suggests a command: {name}");
        self.show_ai_notice(&notice, AiNotice::Review(id), cx);
        Ok(json!(
            "Suggested. It does nothing until the person has seen it and approved it."
        ))
    }

    fn has_something_open(&self) -> bool {
        !matches!(self.modal, ModalState::None)
            || self.menu.is_some()
            || self.switcher_menu.is_some()
            || self.popup_open()
            || self.resizing.is_some()
    }

    pub(crate) fn undo_ai(&mut self, cx: &mut Context<Self>) {
        self.notice = None;
        self.ai_notice = None;
        if self.customizing() {
            // Customize mode has undo steps of its own.
            return cx.notify();
        }
        if let Some((layouts, theme)) = self.ai.without_last(&self.layouts, self.theme_mode) {
            self.ai.steps.pop();
            self.layouts = layouts;
            self.theme_mode = theme;
            self.after_layout_change();
            self.persist_preferences(cx);
        }
        cx.notify();
    }

    pub(crate) fn review_command(&mut self, id: &str, cx: &mut Context<Self>) {
        self.notice = None;
        self.ai_notice = None;
        let Some(command) = self.own_commands.get(id) else {
            return;
        };
        let Approval::Waiting { replaces, .. } = &command.approval else {
            return;
        };
        let replaces = replaces
            .as_deref()
            .and_then(|id| self.own_commands.get(id))
            .map(|command| command.name.clone());
        let draft = CommandDraft::review(command, replaces, self.command_target());
        self.modal = ModalState::Command(Box::new(draft));
        cx.notify();
    }

    pub(crate) fn set_ai_tools(&mut self, on: bool, cx: &mut Context<Self>) {
        self.ai.listen(on);
        self.ai_tools = on;
        self.persist_preferences(cx);
        cx.notify();
    }

    fn open_restore(&mut self, cx: &mut Context<Self>) {
        let layouts = changed_since(&backup_folder(), &self.layouts);
        self.modal = ModalState::RestoreLayouts(layouts);
        cx.notify();
    }

    pub(crate) fn restore_layouts(&mut self, chosen: Vec<Layout>, cx: &mut Context<Self>) {
        self.modal = ModalState::None;
        let notice = match chosen.as_slice() {
            [] => return cx.notify(),
            [layout] => format!("{} restored.", layout.name),
            layouts => format!("{} layouts restored.", layouts.len()),
        };
        self.quick_edit(&notice, cx, |layouts| {
            for layout in chosen {
                layouts.restore(layout);
            }
            Ok(())
        });
    }
}

/// Tools with setup steps of their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Setup {
    OpenCode,
    ClaudeCode,
    DeepSeek,
    Other,
}

impl Setup {
    const ALL: [Self; 4] = [
        Self::OpenCode,
        Self::ClaudeCode,
        Self::DeepSeek,
        Self::Other,
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::OpenCode => "OpenCode",
            Self::ClaudeCode => "Claude Code",
            Self::DeepSeek => "DeepSeek Harness",
            Self::Other => "Any other tool",
        }
    }

    const fn how(self) -> &'static str {
        match self {
            Self::OpenCode | Self::ClaudeCode => {
                "Run this in a terminal, then start the tool again:"
            }
            Self::DeepSeek => {
                "Add this to the file .dsh\\cordis.patch.yml in your user folder, or make that file. Then start the tool again:"
            }
            Self::Other => {
                "Add an MCP server that is started as a program (often called \"stdio\" or \"local\"):"
            }
        }
    }

    /// Ready to copy, for the Oxet that is running.
    fn steps(self, program: &str) -> String {
        match self {
            Self::OpenCode => format!("opencode mcp add --global oxet \"--\" \"{program}\" --mcp"),
            Self::ClaudeCode => {
                format!(
                    "claude mcp add --transport stdio --scope user oxet \"--\" \"{program}\" --mcp"
                )
            }
            Self::DeepSeek => format!(
                "- insert:\n    - id: oxet\n      name: '@deepseek-ai/dsh-mcp-client'\n      config:\n        serverName: oxet\n        transport: stdio\n        command: '{}'\n        args: ['--mcp']",
                program.replace('\'', "''")
            ),
            Self::Other => format!("\"{program}\" --mcp"),
        }
    }
}

fn setup_rows(app: &SpikeApp, cx: &mut Context<SpikeApp>) -> AnyElement {
    let setup = app.ai.setup;
    let program = std::env::current_exe()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|_| "oxet-task-manager.exe".to_string());
    let steps = setup.steps(&program);
    let mut choices = div().flex().flex_row().flex_wrap().gap_1();
    for (index, tool) in Setup::ALL.into_iter().enumerate() {
        choices = choices.child(div().id(("ai-setup", index)).child(flat_button(
            "ai-setup-choice",
            tool.label(),
            tool == setup,
            cx.listener(move |this, _, _, cx| {
                this.ai.setup = tool;
                cx.notify();
            }),
        )));
    }
    let copied = steps.clone();
    let mut text = div()
        .id("ai-setup-steps")
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .px_3()
        .py_2()
        .rounded_md()
        .bg(rgb(0x202020))
        .text_color(rgb(TEXT));
    for line in steps.lines() {
        // Leading spaces matter in YAML, so they are kept visible.
        let indent = line.len() - line.trim_start().len();
        text = text.child(
            div()
                .pl(px(indent as f32 * 7.0))
                .child(line.trim_start().to_string()),
        );
    }
    div()
        .flex()
        .flex_col()
        .gap_2()
        .py_4()
        .child(div().text_color(rgb(TEXT)).child("Connect a tool"))
        .child(choices)
        .child(div().text_xs().text_color(rgb(DIM)).child(setup.how()))
        .child(
            div()
                .flex()
                .flex_row()
                .items_start()
                .gap_2()
                .child(text)
                .child(flat_action_button(
                    "ai-setup-copy",
                    "Copy",
                    true,
                    cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                        this.show_notice(true, "Copied.", cx);
                    }),
                )),
        )
        .into_any_element()
}

fn waiting_rows(app: &SpikeApp, cx: &mut Context<SpikeApp>) -> Option<AnyElement> {
    let mut list = div().flex().flex_col().rounded_md().bg(rgb(0x202020));
    let mut any = false;
    for (index, command) in app.own_commands.all().iter().enumerate() {
        let Approval::Waiting { from, .. } = &command.approval else {
            continue;
        };
        any = true;
        let id = command.id.clone();
        list = list.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .px_3()
                .py_2()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .child(format!("{}, from {from}", command.name)),
                )
                .child(row_button(
                    "ai-review",
                    index,
                    "Look at it",
                    move |this, cx| this.review_command(&id, cx),
                    cx,
                )),
        );
    }
    any.then(|| {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .py_4()
            .child(div().text_color(rgb(TEXT)).child("Waiting for your OK"))
            .child(list)
            .into_any_element()
    })
}

/// Rows for Settings > AI tools.
pub(crate) fn ai_settings(app: &SpikeApp, cx: &mut Context<SpikeApp>) -> Vec<AnyElement> {
    let on = app.ai_tools;
    let about = match app.ai.error {
        Some(_) => {
            "Oxet could not start listening for tools. Turn this off and on again to try once more."
        }
        None => {
            "A tool you connect can change layouts and the theme. It cannot end apps, control services, run commands or see what is running."
        }
    };
    let mut control = div().flex().flex_row().items_center().gap_2();
    if let Some(error) = app.ai.error {
        control = control.child(
            div()
                .text_xs()
                .text_color(rgb(DIM))
                .child(format!("Windows error {error}")),
        );
    }
    let control = control.child(flat_button(
        "ai-tools",
        if on { "On" } else { "Off" },
        on,
        cx.listener(move |this, _, _, cx| this.set_ai_tools(!on, cx)),
    ));
    let mut rows = vec![settings_row(
        "Let AI tools customize Oxet",
        about,
        control.into_any_element(),
    )];
    if on {
        let names = app.ai_device_names;
        rows.push(settings_row(
            "Share the names of disks and adapters",
            "Tools see names such as Disk 0 and Network 1. Turn this on to share the real ones too.",
            flat_button(
                "ai-device-names",
                if names { "On" } else { "Off" },
                names,
                cx.listener(move |this, _, _, cx| {
                    this.ai_device_names = !names;
                    this.persist_preferences(cx);
                    cx.notify();
                }),
            ),
        ));
        rows.push(setup_rows(app, cx));
    }
    // What a tool left behind stays within reach after turning it off.
    rows.extend(waiting_rows(app, cx));
    if let Some(backup) = &app.ai_backup {
        let ticks = (backup.at + 11_644_473_600) * 10_000_000;
        let undo = app.ai.can_undo(&app.layouts, app.theme_mode);
        let control = div()
            .flex()
            .flex_row()
            .gap_2()
            .children(undo.then(|| {
                flat_action_button(
                    "ai-undo",
                    "Undo last change",
                    true,
                    cx.listener(|this, _, _, cx| this.undo_ai(cx)),
                )
            }))
            .child(flat_action_button(
                "ai-restore",
                "Restore layouts…",
                true,
                cx.listener(|this, _, _, cx| this.open_restore(cx)),
            ));
        rows.push(settings_row(
            "Changes by a tool",
            &format!(
                "Oxet kept your layouts as they were before {} changed them, {}.",
                backup.from,
                format_started_time(ticks)
            ),
            control.into_any_element(),
        ));
    }
    rows
}

pub(crate) fn restore_dialog(layouts: &[Layout], cx: &mut Context<SpikeApp>) -> AnyElement {
    let mut list = div()
        .id("restore-list")
        .flex()
        .flex_col()
        .max_h(px(260.0))
        .overflow_y_scroll()
        .rounded_md()
        .bg(rgb(0x1f1f1f));
    for (index, layout) in layouts.iter().enumerate() {
        let chosen = layout.clone();
        list = list.child(
            div()
                .flex()
                .flex_row()
                .flex_shrink_0()
                .items_center()
                .gap_2()
                .px_3()
                .py_2()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .child(layout.name.clone()),
                )
                .child(row_button(
                    "restore-layout",
                    index,
                    "Restore",
                    move |this, cx| this.restore_layouts(vec![chosen.clone()], cx),
                    cx,
                )),
        );
    }
    let text = if layouts.is_empty() {
        "Every layout is as it was before."
    } else {
        "These are different now, or gone. Restoring one also takes back your own changes to it since then. You can undo it."
    };
    let all = layouts.to_vec();
    div()
        .id("restore-dialog")
        .occlude()
        .flex()
        .flex_col()
        .gap_4()
        .w(px(480.0))
        .p_5()
        .rounded_lg()
        .border_1()
        .border_color(rgb(0x3a3a3a))
        .bg(rgb(0x2b2b2b))
        .child(
            div()
                .text_xl()
                .font_weight(gpui::FontWeight::BOLD)
                .child("Restore layouts"),
        )
        .child(div().text_color(rgb(MUTED)).child(text))
        .children((!layouts.is_empty()).then_some(list))
        .child(
            div()
                .flex()
                .flex_row()
                .justify_end()
                .gap_2()
                .child(menu_button(
                    "restore-cancel",
                    "Close",
                    cx.listener(|this, _, _, cx| {
                        this.modal = ModalState::None;
                        cx.notify();
                    }),
                ))
                .children((!layouts.is_empty()).then(|| {
                    accent_button(
                        "restore-all",
                        "Restore all",
                        cx.listener(move |this, _, _, cx| this.restore_layouts(all.clone(), cx)),
                    )
                })),
        )
        .into_any_element()
}

/// Where an approved suggestion goes: the command as it is saved, and the
/// waiting one that has done its job.
pub(crate) fn approve(
    command: OwnCommand,
    commands: &CommandStore,
) -> (OwnCommand, Option<String>) {
    let waiting = command.id.clone();
    let replaces = match commands.get(&waiting).map(|command| &command.approval) {
        Some(Approval::Waiting {
            replaces: Some(id), ..
        }) => commands.get(id),
        _ => None,
    };
    let command = OwnCommand {
        id: replaces.map_or(waiting.clone(), |command| command.id.clone()),
        approval: Approval::Approved,
        ..command
    };
    let done = (command.id != waiting).then_some(waiting);
    (command, done)
}

/// Menu a newly approved command appears in.
pub(crate) const APPROVED_PLACE: (Area, Option<usize>) = (Area::Menu, None);

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    use tm_core::{own_part_id, own_parts};
    use tm_mcp::link::{Link, LinkError};

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("oxet-ai-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn commands(&self) -> CommandStore {
            CommandStore::load(self.0.join("commands.json"))
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn ask(
        layouts: &LayoutSet,
        commands: &CommandStore,
        customizing: bool,
        tool: &str,
        arguments: Value,
    ) -> Result<Outcome, String> {
        decide(
            &json!({ "tool": tool, "arguments": arguments }),
            "A tool",
            &World {
                layouts,
                theme: ThemeMode::Dark,
                devices: &DeviceNames::default(),
                commands,
                customizing,
                busy: false,
            },
        )
    }

    #[test]
    fn nothing_moves_while_a_menu_or_dialog_is_open() {
        let folder = Folder::new("busy");
        let (layouts, commands) = (LayoutSet::built_ins(), folder.commands());
        let world = World {
            layouts: &layouts,
            theme: ThemeMode::Dark,
            devices: &DeviceNames::default(),
            commands: &commands,
            customizing: false,
            busy: true,
        };
        let body = json!({ "tool": "change_layout", "arguments": hide_gpu("full") });
        assert_eq!(decide(&body, "A tool", &world).unwrap_err(), BUSY);
        let read = json!({ "tool": "read_layouts" });
        assert!(decide(&read, "A tool", &world).is_ok());
    }

    #[test]
    fn a_copy_is_from_before_a_whole_round_of_changes() {
        let backup = |last: u64| AiBackup {
            from: "A tool".to_string(),
            at: 1000,
            last,
        };
        assert!(starts_round(None, 5000));
        // Also when another tool, or the same one restarted, goes on.
        assert!(!starts_round(Some(&backup(5000)), 5001));
        assert!(!starts_round(Some(&backup(5000)), 5000 + ROUND_SECONDS));
        assert!(starts_round(Some(&backup(5000)), 5001 + ROUND_SECONDS));
        // The clock was set back.
        assert!(starts_round(Some(&backup(5000)), 4000));
    }

    fn hide_gpu(layout: &str) -> Value {
        json!({ "layout": layout, "edits": [{ "do": "hide", "area": "columns", "part": "gpu" }] })
    }

    #[test]
    fn nothing_listens_while_the_switch_is_off() {
        let room = format!("test-{}", std::process::id());
        let (mut tools, incoming) = AiTools::new(&room);
        let mut link = Link::in_room(&room);
        let mut ask = || link.ask("A tool", &json!({}));
        assert_eq!(ask(), Err(LinkError::Closed));
        tools.listen(true);
        assert_eq!(tools.error, None);
        std::thread::spawn(move || {
            for request in incoming {
                let _ = request.reply.send(json!("hello"));
            }
        });
        assert_eq!(ask(), Ok(json!("hello")));
        // Turning it off ends open connections at once.
        let start = Instant::now();
        tools.listen(false);
        assert!(start.elapsed() < Duration::from_secs(1));
        assert_eq!(ask(), Err(LinkError::Closed));
    }

    #[test]
    fn requests_wait_while_customizing() {
        let folder = Folder::new("customizing");
        let (layouts, commands) = (LayoutSet::built_ins(), folder.commands());
        for (tool, arguments) in [
            ("change_layout", hide_gpu("full")),
            ("create_layout", json!({ "name": "Work" })),
            ("rename_layout", json!({ "layout": "full", "name": "Work" })),
            ("switch_layout", json!({ "layout": "simple" })),
            ("set_theme", json!({ "theme": "light" })),
            ("suggest_command", json!({ "name": "a", "program": "cmd" })),
        ] {
            let now = ask(&layouts, &commands, true, tool, arguments.clone());
            assert_eq!(now.unwrap_err(), CUSTOMIZING, "{tool}");
            assert!(ask(&layouts, &commands, false, tool, arguments).is_ok());
        }
        for tool in ["get_parts", "read_layouts"] {
            let read = ask(&layouts, &commands, true, tool, Value::Null);
            assert!(matches!(read, Ok(Outcome::Say(_))));
        }
    }

    fn step(tools: &mut AiTools, layouts: &mut LayoutSet, theme: &mut ThemeMode, change: Outcome) {
        let Outcome::Change {
            layouts: next,
            theme: next_theme,
            ..
        } = change
        else {
            panic!("{change:?}");
        };
        tools.record(Step::new((layouts, *theme), (&next, next_theme)));
        (*layouts, *theme) = (*next, next_theme);
    }

    #[test]
    fn one_request_is_one_undo_step() {
        let folder = Folder::new("steps");
        let commands = folder.commands();
        let (mut tools, _incoming) = AiTools::new("");
        let (mut layouts, mut theme) = (LayoutSet::built_ins(), ThemeMode::Dark);
        let start = layouts.clone();
        for (tool, arguments) in [
            ("change_layout", hide_gpu("gaming")),
            ("set_theme", json!({ "theme": "light" })),
            ("create_layout", json!({ "name": "Work" })),
        ] {
            let change = ask(&layouts, &commands, false, tool, arguments).unwrap();
            step(&mut tools, &mut layouts, &mut theme, change);
        }
        let mut undo = |layouts: &mut LayoutSet, theme: &mut ThemeMode| {
            let Some(back) = tools.without_last(layouts, *theme) else {
                return false;
            };
            tools.steps.pop();
            (*layouts, *theme) = back;
            true
        };
        assert!(undo(&mut layouts, &mut theme));
        assert_eq!((layouts.layouts().len(), theme), (3, ThemeMode::Light));
        assert!(undo(&mut layouts, &mut theme));
        assert_eq!(theme, ThemeMode::Dark);
        assert_ne!(layouts, start);
        assert!(undo(&mut layouts, &mut theme));
        assert_eq!(layouts, start);
        assert!(!undo(&mut layouts, &mut theme));
    }

    #[test]
    fn undo_never_discards_your_own_later_changes() {
        let folder = Folder::new("later");
        let commands = folder.commands();
        let (mut tools, _incoming) = AiTools::new("");
        let (mut layouts, mut theme) = (LayoutSet::built_ins(), ThemeMode::Dark);
        let light = json!({ "theme": "light" });
        let change = ask(&layouts, &commands, false, "set_theme", light).unwrap();
        step(&mut tools, &mut layouts, &mut theme, change);
        // Something else changed: only the theme goes back.
        layouts.hide(Area::Columns, "disk").unwrap();
        let (kept, back) = tools.without_last(&layouts, theme).unwrap();
        assert_eq!((&kept, back), (&layouts, ThemeMode::Dark));
        // The person chose another theme since.
        assert!(!tools.can_undo(&layouts, ThemeMode::System));
        let change = ask(
            &layouts,
            &commands,
            false,
            "change_layout",
            hide_gpu("full"),
        )
        .unwrap();
        step(&mut tools, &mut layouts, &mut theme, change);
        assert!(tools.can_undo(&layouts, theme));
        layouts.hide(Area::Columns, "network").unwrap();
        assert!(!tools.can_undo(&layouts, theme));
    }

    #[test]
    fn a_new_session_keeps_the_layouts_from_before_it() {
        let folder = Folder::new("backup");
        let place = folder.0.join("before-ai");
        let mut layouts = LayoutSet::built_ins();
        assert!(changed_since(&place, &layouts).is_empty());
        layouts.create_from_active();
        save_backup(&place, &layouts).unwrap();
        assert!(changed_since(&place, &layouts).is_empty());
        let before = layouts.clone();
        layouts.delete_active().unwrap();
        layouts.switch("gaming");
        layouts.hide(Area::Columns, "gpu").unwrap();
        let changed = changed_since(&place, &layouts);
        let names: Vec<&str> = changed.iter().map(|layout| &*layout.name).collect();
        assert_eq!(names, ["Gaming", "My layout"]);
        for layout in changed {
            layouts.restore(layout);
        }
        assert_eq!(layouts.layouts(), before.layouts());
        // The next session replaces the copy, and what it no longer has.
        layouts.switch("layout-1");
        layouts.delete_active().unwrap();
        save_backup(&place, &layouts).unwrap();
        assert!(changed_since(&place, &layouts).is_empty());
        assert!(!place.join("layout-1.json").exists());
    }

    #[test]
    fn undo_steps_do_not_pile_up() {
        let (mut tools, _incoming) = AiTools::new("");
        let layouts = LayoutSet::built_ins();
        for _ in 0..MAX_STEPS * 2 {
            let now = (&layouts, ThemeMode::Dark);
            tools.record(Step::new(now, now));
        }
        assert_eq!(tools.steps.len(), MAX_STEPS);
    }

    fn suggestion(commands: &CommandStore, arguments: Value) -> Result<OwnCommand, String> {
        let layouts = LayoutSet::built_ins();
        match ask(&layouts, commands, false, "suggest_command", arguments)? {
            Outcome::Suggest(command) => Ok(*command),
            other => Err(format!("{other:?}")),
        }
    }

    #[test]
    fn a_suggestion_appears_nowhere_until_approved() {
        let folder = Folder::new("suggest");
        let mut commands = folder.commands();
        let command = suggestion(
            &commands,
            json!({ "name": "List", "program": "cmd", "options": "/c dir" }),
        )
        .unwrap();
        assert!(command.program.to_lowercase().ends_with(r"\cmd.exe"));
        commands.put(command.clone());
        assert!(own_parts(Area::Menu).is_empty());
        assert!(command.prepare(None).is_err(), "it cannot run");
        let (approved, done) = approve(command.clone(), &commands);
        assert_eq!((&approved.id, done), (&command.id, None));
        commands.put(approved.clone());
        assert_eq!(own_parts(Area::Menu)[0].label, "List");
        assert!(approved.prepare(None).is_ok());
    }

    #[test]
    fn changing_an_approved_command_needs_a_new_ok() {
        let folder = Folder::new("replace");
        let mut commands = folder.commands();
        let first = suggestion(&commands, json!({ "name": "List", "program": "cmd" })).unwrap();
        commands.put(first.clone());
        let id = own_part_id(&first.id);
        // Not even a waiting one can be changed.
        let change =
            json!({ "name": "Worse", "program": "cmd", "options": "/c del x", "replaces": id });
        assert!(suggestion(&commands, change.clone()).is_err());
        let (approved, _) = approve(first, &commands);
        commands.put(approved.clone());
        let second = suggestion(&commands, change).unwrap();
        commands.put(second.clone());
        // The approved one stays as it is until the person agrees.
        assert_eq!(commands.get(&approved.id), Some(&approved));
        assert_eq!(own_parts(Area::Menu)[0].label, "List");
        let (changed, done) = approve(second.clone(), &commands);
        assert_eq!((&changed.id, done), (&approved.id, Some(second.id.clone())));
        assert_eq!(changed.name, "Worse");
        // Deleted in the meantime: it becomes a command of its own.
        commands.delete(&approved.id);
        assert_eq!(approve(second.clone(), &commands).0.id, second.id);
    }

    #[test]
    fn bad_suggestions_are_refused_with_a_reason() {
        let folder = Folder::new("bad");
        let mut commands = folder.commands();
        let error = |commands: &CommandStore, arguments: Value| {
            suggestion(commands, arguments).unwrap_err()
        };
        for (arguments, reason) in [
            (
                json!({ "name": "a", "program": "oxet-no-such" }),
                "full path",
            ),
            (json!({ "name": " ", "program": "cmd" }), "name"),
            (
                json!({ "name": "a", "program": "cmd", "options": "/c {name}" }),
                "{pid}",
            ),
            (
                json!({ "name": "a", "program": "cmd", "start_folder": r"C:\no such" }),
                "start_folder",
            ),
            (
                json!({ "name": "a", "program": "cmd", "replaces": "x" }),
                "replaces",
            ),
            (
                json!({ "name": "a", "program": r"\\192.0.2.1\s\a.exe" }),
                "this PC",
            ),
            (
                json!({ "name": "a", "program": "\"//192.0.2.1/s/a.exe" }),
                "this PC",
            ),
            (
                json!({ "name": "a", "program": "cmd", "start_folder": r"\\192.0.2.1\s" }),
                "this PC",
            ),
            (
                json!({ "name": "a\u{202E}b", "program": "cmd" }),
                "characters",
            ),
            (
                json!({ "name": "a", "program": r"C:\Windows\win.ini" }),
                "program file",
            ),
        ] {
            let text = error(&commands, arguments);
            assert!(text.contains(reason), "{text}");
        }
        let arguments = |index: usize| json!({ "name": format!("n{index}"), "program": "cmd" });
        for index in 0..MAX_WAITING {
            commands.put(suggestion(&commands, arguments(index)).unwrap());
        }
        assert!(error(&commands, arguments(99)).contains("already waiting"));
        // The same one again is not added twice.
        assert!(error(&commands, arguments(3)).contains("already waiting"));
        assert_eq!(commands.all().len(), MAX_WAITING);
    }

    #[test]
    fn the_setup_steps_name_this_program() {
        let program = r"C:\Program Files\It's Oxet\oxet-task-manager.exe";
        for setup in Setup::ALL {
            let steps = setup.steps(program);
            assert!(steps.contains("--mcp"), "{steps}");
            // PowerShell drops a bare `--` before a script such as these.
            let terminal = matches!(setup, Setup::OpenCode | Setup::ClaudeCode);
            assert_eq!(steps.contains(" \"--\" "), terminal, "{steps}");
        }
        assert!(Setup::Other.steps(program).contains(program));
        assert!(Setup::DeepSeek.steps(program).contains("It''s Oxet"));
    }
}
