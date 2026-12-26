//! Dialog to add or change one of the person's own commands. Its preview is
//! made by the same code that runs the command.

use std::path::{Path, PathBuf};

use gpui::{
    AnyElement, ClipboardItem, Context, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    ParentElement, PathPromptOptions, StatefulInteractiveElement, Styled, div, px,
};
use tm_core::{
    Approval, Area, CommandError, CommandTarget, OwnCommand, Prepared, ProcessKey, ProcessTarget,
    own_part_id, part, reveal,
};

use crate::ai_tools::{APPROVED_PLACE, approve};
use crate::text_field::{FieldKey, TextField};
use crate::theme::rgb;
use crate::{DIM, MUTED, ModalState, SpikeApp, TEXT};

const EXTENSIONS: [&str; 4] = ["exe", "com", "bat", "cmd"];
const CARD_WIDTH: f32 = 600.0;
/// Characters that fit in a field, a little less than the widest ones need.
const FIELD_ROOM: usize = 52;

/// What the keyboard is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DraftFocus {
    Name,
    Program,
    BrowseProgram,
    Options,
    Folder,
    BrowseFolder,
    Ask,
    Admin,
    Delete,
    Cancel,
    Save,
}

impl DraftFocus {
    const ALL: [Self; 11] = [
        Self::Name,
        Self::Program,
        Self::BrowseProgram,
        Self::Options,
        Self::Folder,
        Self::BrowseFolder,
        Self::Ask,
        Self::Admin,
        Self::Delete,
        Self::Cancel,
        Self::Save,
    ];
}

/// A command while it is being written.
#[derive(Debug, Clone)]
pub(crate) struct CommandDraft {
    /// The command being changed, or `None` for a new one.
    id: Option<String>,
    name: TextField,
    program: TextField,
    options: TextField,
    folder: TextField,
    ask: bool,
    admin: bool,
    focus: DraftFocus,
    /// Where a new command goes: an area and a position in it.
    place: Option<(Area, Option<usize>)>,
    /// Full path of the program that was typed.
    found: Option<String>,
    /// Whether the start folder that was typed exists.
    folder_found: bool,
    /// The process in the preview.
    selected: Option<CommandTarget>,
    /// Set for a suggestion that waits for the person's OK.
    suggestion: Option<Suggestion>,
}

#[derive(Debug, Clone)]
struct Suggestion {
    from: String,
    /// Name of the command it would change.
    replaces: Option<String>,
}

impl CommandDraft {
    pub(crate) fn new(
        place: Option<(Area, Option<usize>)>,
        selected: Option<CommandTarget>,
    ) -> Self {
        Self {
            id: None,
            name: TextField::default(),
            program: TextField::default(),
            options: TextField::default(),
            folder: TextField::default(),
            ask: false,
            admin: false,
            focus: DraftFocus::Name,
            place,
            found: None,
            folder_found: true,
            selected,
            suggestion: None,
        }
    }

    /// A suggestion to look at. The keyboard starts on "Later", so that
    /// pressing Enter by accident agrees to nothing.
    pub(crate) fn review(
        command: &OwnCommand,
        replaces: Option<String>,
        selected: Option<CommandTarget>,
    ) -> Self {
        let mut draft = Self::edit(command, selected);
        if let Approval::Waiting { from, .. } = &command.approval {
            draft.suggestion = Some(Suggestion {
                from: from.clone(),
                replaces,
            });
        }
        draft.set_focus(DraftFocus::Cancel);
        draft
    }

    pub(crate) fn edit(command: &OwnCommand, selected: Option<CommandTarget>) -> Self {
        let mut draft = Self::new(None, selected);
        draft.id = Some(command.id.clone());
        draft.name = TextField::new(&command.name);
        draft.program = TextField::new(&command.program);
        draft.options = TextField::new(&command.options);
        draft.folder = TextField::new(&command.folder);
        draft.ask = command.ask;
        draft.admin = command.admin;
        draft.name.select_all();
        draft.look_up();
        draft
    }

    /// Find the program that was typed. It is saved with its full path, so a
    /// program of the same name that appears later is never used instead.
    ///
    /// Only done when something was typed. Asking the disk for every frame
    /// would make the window stutter.
    fn look_up(&mut self) {
        self.found = find_program(self.program.text());
        self.folder_found = folder_exists(self.folder.text().trim().trim_matches('"'));
    }

    /// The command as it would be saved.
    fn command(&self, id: String) -> OwnCommand {
        let typed = self.program.text().trim();
        OwnCommand {
            id,
            name: self.name.text().trim().to_string(),
            program: self.found.clone().unwrap_or_else(|| typed.to_string()),
            options: self.options.text().trim().to_string(),
            folder: self.folder.text().trim().trim_matches('"').to_string(),
            ask: self.ask,
            admin: self.admin,
            approval: Approval::Approved,
        }
    }

    /// What it would run right now, and whether that is for an example, or
    /// what is still wrong.
    ///
    /// The selected process can be one this command does not suit. That does
    /// not make the command wrong, so the example is used then.
    fn preview(&self) -> Result<(Prepared, bool), CommandError> {
        let command = self.command(String::new());
        command.check()?;
        if self.found.is_none() {
            return Err(CommandError::ProgramPath);
        }
        if !self.folder_found {
            return Err(CommandError::FolderPath);
        }
        if let Some(selected) = &self.selected {
            match command.prepare(Some(selected)) {
                Err(CommandError::NoPath(_) | CommandError::OptionName(_)) => {}
                result => return Ok((result?, false)),
            }
        }
        Ok((command.prepare(Some(&example_process()))?, true))
    }

    fn field(&mut self) -> Option<&mut TextField> {
        match self.focus {
            DraftFocus::Name => Some(&mut self.name),
            DraftFocus::Program => Some(&mut self.program),
            DraftFocus::Options => Some(&mut self.options),
            DraftFocus::Folder => Some(&mut self.folder),
            _ => None,
        }
    }

    fn set_focus(&mut self, focus: DraftFocus) {
        if let Some(field) = self.field() {
            field.leave();
        }
        self.focus = focus;
    }

    fn step_focus(&mut self, forward: bool) {
        // A new command has nothing to delete yet.
        let stops: Vec<DraftFocus> = DraftFocus::ALL
            .into_iter()
            .filter(|focus| *focus != DraftFocus::Delete || self.id.is_some())
            .collect();
        let at = stops
            .iter()
            .position(|focus| *focus == self.focus)
            .unwrap_or(0);
        let step = if forward { 1 } else { stops.len() - 1 };
        self.set_focus(stops[(at + step) % stops.len()]);
        if let Some(field) = self.field() {
            field.select_all();
        }
    }

    fn insert(&mut self, text: &str) {
        if let Some(field) = self.field() {
            field.insert(text);
            self.look_up();
        }
    }
}

fn example_process() -> CommandTarget {
    CommandTarget {
        process: ProcessTarget {
            key: ProcessKey {
                pid: 1234,
                start_time_100ns: 1,
            },
            name: "example.exe".to_string(),
            efficiency_mode: false,
        },
        path: Some(r"C:\Apps\example.exe".to_string()),
    }
}

/// A path on another computer. Looking there can take long, and tells that
/// computer who is asking, so it only happens when a command is started.
pub(crate) fn is_on_network(path: &str) -> bool {
    let mut start = path.chars();
    let slash = |c: Option<char>| matches!(c, Some('\\' | '/'));
    slash(start.next()) && slash(start.next())
}

fn folder_exists(folder: &str) -> bool {
    folder.is_empty() || is_on_network(folder) || Path::new(folder).is_dir()
}

/// Apps from the Microsoft Store are links that only starting them follows.
fn is_program(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|file| !file.is_dir())
}

/// Full path of a program someone typed. Folders in `PATH` count, but never
/// the current folder.
pub(crate) fn find_program(typed: &str) -> Option<String> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    find_in(typed.trim().trim_matches('"'), std::env::split_paths(&path))
}

fn find_in(typed: &str, folders: impl Iterator<Item = PathBuf>) -> Option<String> {
    if typed.is_empty() {
        return None;
    }
    let path = Path::new(typed);
    if is_on_network(typed) {
        return Some(typed.to_string());
    }
    if path.is_absolute() {
        return is_program(path).then(|| typed.to_string());
    }
    if typed.contains(['\\', '/', ':']) {
        return None;
    }
    let known = path.extension().is_some_and(|extension| {
        EXTENSIONS
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    });
    let names: Vec<String> = if known {
        vec![typed.to_string()]
    } else {
        EXTENSIONS
            .iter()
            .map(|extension| format!("{typed}.{extension}"))
            .collect()
    };
    folders
        .filter(|folder| folder.is_absolute() && !is_on_network(&folder.to_string_lossy()))
        .flat_map(|folder| {
            names
                .iter()
                .map(move |name| folder.join(name))
                .collect::<Vec<_>>()
        })
        .find(|candidate| is_program(candidate))
        .map(|found| found.display().to_string())
}

impl SpikeApp {
    pub(crate) fn new_command(
        &mut self,
        place: Option<(Area, Option<usize>)>,
        cx: &mut Context<Self>,
    ) {
        let draft = CommandDraft::new(place, self.command_target());
        self.modal = ModalState::Command(Box::new(draft));
        cx.notify();
    }

    pub(crate) fn edit_command(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(command) = self.own_commands.get(id) else {
            return;
        };
        let draft = CommandDraft::edit(command, self.command_target());
        self.modal = ModalState::Command(Box::new(draft));
        cx.notify();
    }

    fn draft(&mut self) -> Option<&mut CommandDraft> {
        match &mut self.modal {
            ModalState::Command(draft) => Some(draft),
            _ => None,
        }
    }

    pub(crate) fn handle_draft_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let (key, modifiers) = (keystroke.key.as_str(), keystroke.modifiers);
        // AltGr reports Control and Alt together and types a character.
        let control = modifiers.control && !modifiers.alt;
        let clipboard = (control && key == "v")
            .then(|| cx.read_from_clipboard().and_then(|item| item.text()))
            .flatten();
        let Some(draft) = self.draft() else {
            return;
        };
        cx.notify();
        match key {
            "escape" => {
                self.modal = ModalState::None;
                return;
            }
            "tab" => return draft.step_focus(!modifiers.shift),
            "enter" if draft.field().is_some() => return self.save_draft(cx),
            "enter" | "space" if draft.field().is_none() => {
                let focus = draft.focus;
                return self.press_draft(focus, cx);
            }
            _ => {}
        }
        if let Some(text) = clipboard {
            return draft.insert(&text);
        }
        let Some(field) = draft.field() else {
            return;
        };
        if control && key == "c" {
            let text = field.text().to_string();
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            return;
        }
        if field.key(key, control) != FieldKey::Ignored {
            return draft.look_up();
        }
        let typed = keystroke
            .key_char
            .as_deref()
            .filter(|typed| !typed.chars().any(char::is_control));
        if let Some(typed) = typed
            && modifiers.control == modifiers.alt
        {
            draft.insert(typed);
        }
    }

    /// Use a button or switch of the dialog.
    fn press_draft(&mut self, focus: DraftFocus, cx: &mut Context<Self>) {
        cx.notify();
        let Some(draft) = self.draft() else {
            return;
        };
        draft.set_focus(focus);
        match focus {
            DraftFocus::Name | DraftFocus::Program | DraftFocus::Options | DraftFocus::Folder => {}
            DraftFocus::BrowseProgram => self.browse(false, cx),
            DraftFocus::BrowseFolder => self.browse(true, cx),
            DraftFocus::Ask => draft.ask = !draft.ask,
            DraftFocus::Admin => draft.admin = !draft.admin,
            DraftFocus::Delete => {
                if let Some(id) = draft.id.clone() {
                    self.ask_to_delete_command(&id, cx);
                }
            }
            DraftFocus::Cancel => self.modal = ModalState::None,
            DraftFocus::Save => self.save_draft(cx),
        }
    }

    fn browse(&mut self, folder: bool, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: !folder,
            directories: folder,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let Some(path) = paths.first().map(|path| path.display().to_string()) else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if let Some(draft) = this.draft() {
                    if folder {
                        draft.folder = TextField::new(&path);
                    } else {
                        draft.program = TextField::new(&path);
                        draft.look_up();
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn save_draft(&mut self, cx: &mut Context<Self>) {
        let ModalState::Command(draft) = &self.modal else {
            return;
        };
        if draft.preview().is_err() {
            return; // The dialog already says what is wrong.
        }
        let draft = draft.clone();
        let new = draft.id.is_none();
        let id = draft
            .id
            .clone()
            .unwrap_or_else(|| self.own_commands.new_id());
        let mut command = draft.command(id.clone());
        let name = command.name.clone();
        let mut place = draft.place;
        if draft.suggestion.is_some() {
            let (approved, done) = approve(command, &self.own_commands);
            // One that changes another command is shown where that one is.
            place = done.is_none().then_some(APPROVED_PLACE);
            if let Some(done) = done {
                self.own_commands.delete(&done);
            }
            command = approved;
        }
        let id = command.id.clone();
        self.own_commands.put(command);
        self.modal = ModalState::None;
        if !self.save_commands(cx) {
            return;
        }
        let shown = place.and_then(|(area, index)| {
            let part = part(area, &own_part_id(&id))?;
            Some((part, index))
        });
        match shown {
            Some((part, index)) => self.add_part(part, index, cx),
            None => {
                self.after_layout_change();
                let what = if new { "added" } else { "saved" };
                self.show_notice(true, &format!("{name} {what}."), cx);
            }
        }
    }
}

fn text_input(
    draft: &CommandDraft,
    id: &'static str,
    focus: DraftFocus,
    field: &TextField,
    hint: &'static str,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let focused = draft.focus == focus;
    let empty = field.text().is_empty() && !focused;
    let text = if empty {
        hint.to_string()
    } else {
        field.shown(focused, FIELD_ROOM)
    };
    let selected = focused && field.is_selected();
    div()
        .id(id)
        .flex()
        .flex_1()
        .items_center()
        .min_w(px(0.0))
        .h(px(30.0))
        .px_2()
        .rounded_md()
        .border_1()
        .border_color(rgb(if focused { 0x4c7fb8 } else { 0x383838 }))
        .bg(rgb(0x202020))
        .text_color(rgb(if empty { DIM } else { TEXT }))
        .aria_label(hint)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| this.press_draft(focus, cx)),
        )
        .child(
            div()
                .truncate()
                .bg(rgb(if selected { 0x2c4f72 } else { 0x202020 }))
                .child(text),
        )
        .into_any_element()
}

fn dialog_button(
    draft: &CommandDraft,
    id: &'static str,
    label: &'static str,
    focus: DraftFocus,
    accent: bool,
    enabled: bool,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let focused = draft.focus == focus;
    let (background, text) = match (accent, enabled) {
        (true, true) => (0x2f6fb0, 0xffffff),
        (true, false) => (0x2c4f72, 0x8d9aa8),
        (false, _) => (0x303030, TEXT),
    };
    let mut button = div()
        .id(id)
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .h(px(30.0))
        .px_4()
        .rounded_md()
        .border_1()
        .border_color(rgb(if focused { 0x4c9be8 } else { 0x3a3a3a }))
        .bg(rgb(background))
        .text_color(rgb(text))
        .aria_label(label)
        .child(label);
    if enabled {
        button = button.cursor_pointer().on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| this.press_draft(focus, cx)),
        );
    }
    button.into_any_element()
}

/// Checkbox with its label.
fn switch(
    draft: &CommandDraft,
    id: &'static str,
    label: &'static str,
    on: bool,
    focus: DraftFocus,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let focused = draft.focus == focus;
    div()
        .id(id)
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .px_1()
        .rounded_sm()
        .border_1()
        .border_color(rgb(if focused { 0x4c9be8 } else { 0x2b2b2b }))
        .cursor_pointer()
        .aria_label(format!("{label}, {}", if on { "on" } else { "off" }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| this.press_draft(focus, cx)),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(16.0))
                .rounded_sm()
                .border_1()
                .border_color(rgb(if on { 0x4c9be8 } else { 0x6a6a6a }))
                .bg(rgb(if on { 0x2f6fb0 } else { 0x202020 }))
                .text_xs()
                .text_color(rgb(0xffffff))
                .child(if on { "✓" } else { "" }),
        )
        .child(label)
        .into_any_element()
}

fn row(label: &'static str, controls: Vec<AnyElement>) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .child(
            div()
                .w(px(90.0))
                .flex_shrink_0()
                .text_color(rgb(MUTED))
                .child(label),
        )
        .children(controls)
}

/// Lines a text of this length takes at most in the box of [`full_command`].
fn wrapped_lines(characters: usize) -> usize {
    characters.div_ceil(56)
}

/// A command in full. It wraps, and says so when there is more to scroll to:
/// nobody should agree to something they could not see.
pub(crate) fn full_command(line: &str, folder: Option<&str>, lines: usize) -> gpui::Div {
    let line = reveal(line);
    let folder = folder.map(|folder| format!("Starts in {}", reveal(folder)));
    let needed = wrapped_lines(line.chars().count())
        + folder
            .as_ref()
            .map_or(0, |folder| wrapped_lines(folder.chars().count()));
    let more = needed > lines;
    let text = div()
        .id("full-command")
        .flex()
        .flex_col()
        .gap_1()
        .max_h(px(lines as f32 * 22.0 + 20.0))
        .overflow_y_scroll()
        .px_3()
        .py_2()
        .rounded_md()
        .bg(rgb(0x1f1f1f))
        .child(div().text_color(rgb(TEXT)).child(line.to_string()))
        .children(folder.map(|folder| div().text_xs().text_color(rgb(MUTED)).child(folder)));
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(text)
        .children(more.then(|| {
            div()
                .text_xs()
                .text_color(rgb(0xf0b24a))
                .child("This is longer than the box. Scroll to see all of it.")
        }))
}

pub(crate) fn command_dialog(
    draft: &CommandDraft,
    room: f32,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let preview = draft.preview();
    let runs = match &preview {
        Ok((prepared, example)) => {
            let about = if *example {
                "Runs, for an example process:"
            } else {
                "Runs, for the selected process:"
            };
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_xs().text_color(rgb(MUTED)).child(about))
                .child(full_command(
                    &prepared.command_line(),
                    prepared.folder.as_deref(),
                    4,
                ))
        }
        Err(error) => div()
            .min_h(px(40.0))
            .text_color(rgb(MUTED))
            .child(error.to_string()),
    };
    let new = draft.id.is_none();
    let suggested = draft.suggestion.is_some();
    let (title, save) = match (suggested, new) {
        (true, _) => ("Suggested command", "Approve"),
        (false, true) => ("New command", "Add"),
        (false, false) => ("Edit command", "Save"),
    };
    let about = draft.suggestion.as_ref().map(|suggestion| {
        let change = suggestion
            .replaces
            .as_ref()
            .map(|name| format!(" It would change your command {name}."))
            .unwrap_or_default();
        div().text_color(rgb(MUTED)).child(format!(
            "{} suggests this.{change} It only runs once you approve it, so check what it starts.",
            suggestion.from
        ))
    });
    let mut buttons = div().flex().flex_row().items_center().gap_2();
    if !new {
        buttons = buttons.child(dialog_button(
            draft,
            "command-delete",
            "Delete…",
            DraftFocus::Delete,
            false,
            true,
            cx,
        ));
    }
    let buttons = buttons
        .child(div().flex_1())
        .child(dialog_button(
            draft,
            "command-cancel",
            if suggested { "Later" } else { "Cancel" },
            DraftFocus::Cancel,
            false,
            true,
            cx,
        ))
        .child(dialog_button(
            draft,
            "command-save",
            save,
            DraftFocus::Save,
            true,
            preview.is_ok(),
            cx,
        ));
    let name = text_input(
        draft,
        "command-name",
        DraftFocus::Name,
        &draft.name,
        "Name",
        cx,
    );
    let program = vec![
        text_input(
            draft,
            "command-program",
            DraftFocus::Program,
            &draft.program,
            "A program, such as notepad",
            cx,
        ),
        dialog_button(
            draft,
            "command-browse",
            "Browse…",
            DraftFocus::BrowseProgram,
            false,
            true,
            cx,
        ),
    ];
    let options = text_input(
        draft,
        "command-options",
        DraftFocus::Options,
        &draft.options,
        "Optional, such as \"{path}\"",
        cx,
    );
    let folder = vec![
        text_input(
            draft,
            "command-folder",
            DraftFocus::Folder,
            &draft.folder,
            "The program's own folder",
            cx,
        ),
        dialog_button(
            draft,
            "command-browse-folder",
            "Browse…",
            DraftFocus::BrowseFolder,
            false,
            true,
            cx,
        ),
    ];
    let switches = div()
        .flex()
        .flex_row()
        .gap_4()
        .child(switch(
            draft,
            "command-ask",
            "Ask before running",
            draft.ask,
            DraftFocus::Ask,
            cx,
        ))
        .child(switch(
            draft,
            "command-admin",
            "Run as administrator (always asks)",
            draft.admin,
            DraftFocus::Admin,
            cx,
        ));
    div()
        .id("command-dialog")
        .occlude()
        .flex()
        .flex_col()
        .gap_3()
        .w(px(CARD_WIDTH))
        .max_h(px(room))
        .overflow_y_scroll()
        .p_5()
        .rounded_lg()
        .border_1()
        .border_color(rgb(0x3a3a3a))
        .bg(rgb(0x2b2b2b))
        .child(
            div()
                .text_xl()
                .font_weight(gpui::FontWeight::BOLD)
                .child(title),
        )
        .children(about)
        .child(row("Name", vec![name]))
        .child(row("Program", program))
        .child(row("Options", vec![options]))
        .child(
            div()
                .pl(px(98.0))
                .text_xs()
                .text_color(rgb(MUTED))
                .child("Filled in from the process: {pid} {name} {path} {folder}. Put quotes around ones that can contain spaces."),
        )
        .child(row("Start folder", folder))
        .child(switches)
        .child(runs)
        .child(buttons)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn selected() -> CommandTarget {
        CommandTarget {
            process: ProcessTarget {
                key: ProcessKey {
                    pid: 77,
                    start_time_100ns: 5,
                },
                name: "demo app.exe".to_string(),
                efficiency_mode: false,
            },
            path: Some(r"C:\My Apps\demo app.exe".to_string()),
        }
    }

    fn draft(program: &str, options: &str) -> CommandDraft {
        let mut draft = CommandDraft::new(None, Some(selected()));
        draft.name.insert("Open");
        draft.program.insert(program);
        draft.options.insert(options);
        draft.look_up();
        draft
    }

    #[test]
    fn the_preview_is_what_runs() {
        let draft = draft("cmd", "/c echo {pid}");
        let saved = draft.command("a1".to_string());
        assert!(saved.program.to_lowercase().ends_with(r"\cmd.exe"));
        let runs = saved.prepare(Some(&selected())).unwrap();
        assert_eq!(draft.preview().unwrap(), (runs.clone(), false));
        assert!(runs.command_line().ends_with("/c echo 77"));
    }

    #[test]
    fn an_unsuitable_process_does_not_stop_a_command_from_being_saved() {
        let mut system = selected();
        system.path = None;
        system.process.name = "-x.exe".to_string();
        for (options, shown) in [
            ("\"{path}\"", r"C:\Apps\example.exe"),
            ("{folder}", r"C:\Apps"),
            ("{name}", "example.exe"),
        ] {
            let mut draft = CommandDraft::new(None, Some(system.clone()));
            draft.name.insert("Open");
            draft.program.insert(r"C:\Windows\explorer.exe");
            draft.options.insert(options);
            draft.look_up();
            let (prepared, example) = draft.preview().unwrap();
            assert!(example);
            assert_eq!(prepared.arguments(), [shown]);
        }
    }

    #[test]
    fn nothing_on_another_computer_is_looked_at() {
        // Asking for one of these would take seconds.
        let start = std::time::Instant::now();
        for path in [
            r"\\192.0.2.1\share\a.exe",
            "//192.0.2.1/share/a.exe",
            r"\/192.0.2.1\s\a.exe",
        ] {
            assert!(is_on_network(path));
            assert_eq!(find_in(path, std::iter::empty()).as_deref(), Some(path));
            assert!(folder_exists(path));
            assert_eq!(find_in("a", [PathBuf::from(path)].into_iter()), None);
        }
        assert!(!is_on_network(r"C:\a") && !is_on_network(r"\a"));
        assert!(start.elapsed() < std::time::Duration::from_millis(200));
    }

    #[test]
    fn problems_are_named_before_saving() {
        let error = |draft: &CommandDraft| draft.preview().unwrap_err();
        assert_eq!(
            error(&draft("oxet-no-such-program", "")),
            CommandError::ProgramPath
        );
        assert!(matches!(
            error(&draft("cmd", "{name}")),
            CommandError::ShellValue(_)
        ));
        assert_eq!(error(&draft("cmd", "\"open")), CommandError::OpenQuote);
        let mut elsewhere = draft("cmd", "");
        elsewhere.folder.insert(r"C:\no such folder");
        elsewhere.look_up();
        assert_eq!(error(&elsewhere), CommandError::FolderPath);
        assert_eq!(
            error(&CommandDraft::new(None, None)),
            CommandError::EmptyName
        );
    }

    #[test]
    fn tab_visits_everything_and_delete_only_when_editing() {
        let count = |draft: &mut CommandDraft| {
            let start = draft.focus;
            let mut seen = vec![start];
            loop {
                draft.step_focus(true);
                if draft.focus == start {
                    return seen;
                }
                seen.push(draft.focus);
            }
        };
        let mut new = CommandDraft::new(None, None);
        let seen = count(&mut new);
        assert_eq!(seen.len(), DraftFocus::ALL.len() - 1);
        assert!(!seen.contains(&DraftFocus::Delete));
        new.step_focus(false);
        assert_eq!(new.focus, DraftFocus::Save);
        let command = draft("cmd", "").command("a1".to_string());
        let mut edit = CommandDraft::edit(&command, None);
        assert_eq!(count(&mut edit).len(), DraftFocus::ALL.len());
        assert_eq!(edit.command("a1".to_string()), command);
    }

    #[test]
    fn enter_does_not_approve_a_suggestion_by_accident() {
        let mut command = draft("cmd", "").command("a1".to_string());
        command.approval = Approval::Waiting {
            from: "A tool".to_string(),
            replaces: None,
        };
        let review = CommandDraft::review(&command, None, None);
        assert_eq!(review.focus, DraftFocus::Cancel);
        assert!(review.preview().is_ok(), "it is shown in full");
    }

    #[test]
    fn programs_are_not_looked_up_in_the_current_folder() {
        let folder = std::env::temp_dir().join(format!("oxet-find-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("oxet-find.exe");
        std::fs::write(&file, "x").unwrap();
        let here = format!("oxet-here-{}.exe", std::process::id());
        std::fs::write(&here, "x").unwrap();
        let find = |typed: &str, folders: &[&Path]| {
            find_in(typed, folders.iter().map(|folder| folder.to_path_buf()))
        };
        let full = file.display().to_string();
        let found = [
            find("oxet-find", &[&folder]),
            find("oxet-find.exe", &[&folder]),
            find(&full, &[]),
        ];
        // `.` is the current folder, however it got into `PATH`.
        let in_current = find(&here, &[Path::new("."), Path::new("")]);
        let below = find(r"sub\oxet-find", &[&folder]);
        std::fs::remove_file(&here).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(found.iter().all(|found| found.as_ref() == Some(&full)));
        assert_eq!((in_current, below), (None, None));
        assert_eq!(find("", &[&folder]), None);
    }
}
