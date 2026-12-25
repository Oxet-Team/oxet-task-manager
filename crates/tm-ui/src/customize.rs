//! Customize mode: hide, move, and add back parts of the app in place.
//!
//! While it is on, [`CommandGate`] is locked, so nothing can end a process or
//! change the system whatever the user clicks or presses.

use flume::Sender;
use gpui::{
    AnyElement, AppContext, Context, DragMoveEvent, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, ParentElement, Pixels, Point, Render, StatefulInteractiveElement,
    Styled, Window, div, point, px,
};
use tm_core::{
    AppCommand, Area, EditHistory, LayoutContent, LayoutError, LayoutSet, Page, PartSpec, Side,
    TabBar, TabStyle, catalog, part,
};

use crate::search_box::SearchField;
use crate::tab_bar::{BarShape, next_of};
use crate::theme::rgb;
use crate::{DIM, MUTED, ModalState, SpikeApp, TEXT, View, accent_button, flat_action_button};

const DROP_LINE: u32 = 0x4c9be8;
const PANEL_WIDTH: f32 = 240.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GateError {
    Customizing,
    WorkerGone,
}

/// The only way to reach the action worker. Locked in Customize mode.
pub(crate) struct CommandGate {
    sender: Sender<AppCommand>,
    locked: bool,
}

impl CommandGate {
    pub(crate) fn new(sender: Sender<AppCommand>) -> Self {
        Self {
            sender,
            locked: false,
        }
    }

    pub(crate) fn set_locked(&mut self, locked: bool) {
        self.locked = locked;
    }

    pub(crate) fn send(&self, command: AppCommand) -> Result<(), GateError> {
        if self.locked {
            return Err(GateError::Customizing);
        }
        self.sender.send(command).map_err(|_| GateError::WorkerGone)
    }
}

/// Final position of a dragged part, counted after it left its old place.
fn drop_index(from: usize, target: usize, after: bool) -> usize {
    let insert = target + usize::from(after);
    if from < insert { insert - 1 } else { insert }
}

/// Apply an edit and remember how to undo it. A refused edit changes nothing,
/// and an edit without effect adds no undo step.
fn apply_edit(
    set: &mut LayoutSet,
    history: &mut EditHistory,
    change: impl FnOnce(&mut LayoutSet) -> Result<(), LayoutError>,
) -> Result<bool, LayoutError> {
    let before = set.clone();
    if let Err(error) = change(set) {
        *set = before;
        return Err(error);
    }
    if *set == before {
        return Ok(false);
    }
    history.record(&before);
    Ok(true)
}

/// Text being typed into the layout name field.
#[derive(Debug, Clone)]
pub(crate) struct NameEdit {
    text: String,
    /// The next key replaces everything.
    selected: bool,
}

impl NameEdit {
    fn selected(name: &str) -> Self {
        Self {
            text: name.to_string(),
            selected: true,
        }
    }

    fn push(&mut self, typed: &str) {
        if std::mem::take(&mut self.selected) {
            self.text.clear();
        }
        self.text.push_str(typed);
    }

    fn backspace(&mut self) {
        if std::mem::take(&mut self.selected) {
            self.text.clear();
        } else {
            self.text.pop();
        }
    }
}

/// Areas that can be edited on a page, in the order Tab visits them, with the
/// heading each has under + Add.
fn page_areas(page: Option<Page>) -> Vec<(&'static str, Area)> {
    let mut areas = vec![("Tabs", Area::Tabs), ("Tab bar", Area::Bar)];
    areas.extend_from_slice(match page {
        Some(Page::Processes) => &[
            ("Toolbar", Area::Toolbar),
            ("Columns", Area::Columns),
            ("Menu items", Area::Menu),
        ],
        Some(Page::Details) => &[
            ("Toolbar", Area::DetailsToolbar),
            ("Columns", Area::DetailsColumns),
            ("Menu items", Area::DetailsMenu),
        ],
        Some(Page::Services) => &[
            ("Toolbar", Area::ServicesToolbar),
            ("Columns", Area::ServicesColumns),
        ],
        Some(Page::Performance) | None => &[],
    });
    areas
}

/// The right-click menu of a page, if it has one.
fn page_menu(page: Option<Page>) -> Option<Area> {
    match page {
        Some(Page::Processes) => Some(Area::Menu),
        Some(Page::Details) => Some(Area::DetailsMenu),
        _ => None,
    }
}

/// Hidden parts of the open page, grouped for the + Add panel. Empty groups
/// are left out, and the tabs and their extras come last.
fn addable_parts(
    content: &LayoutContent,
    page: Option<Page>,
) -> Vec<(&'static str, Vec<&'static PartSpec>)> {
    let mut areas = page_areas(page);
    areas.rotate_left(2);
    areas
        .into_iter()
        .map(|(title, area)| {
            let parts = catalog()
                .iter()
                .filter(|part| part.area == area && !content.shows(area, part.id))
                .collect::<Vec<_>>();
            (title, parts)
        })
        .filter(|(_, parts)| !parts.is_empty())
        .collect()
}

/// What the keyboard is on: a control in the Customize bar, or a part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    Name,
    Add,
    Side,
    Style,
    Undo,
    Reset,
    Delete,
    Done,
    Part(Area, &'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CustomizeKey {
    Next,
    Previous,
    MoveBack,
    MoveForward,
    Remove,
    Undo,
    Finish,
    CloseLayer,
    NameInput,
    Activate,
    Ignore,
}

#[derive(Debug, Clone, Copy, Default)]
struct KeyContext {
    editing_name: bool,
    add_open: bool,
    /// Any popup is open.
    layer_open: bool,
}

/// Meaning of a key while customizing. Anything unknown is ignored, so typing
/// never searches and no shortcut reaches a process.
fn customize_key(key: &str, control: bool, shift: bool, context: KeyContext) -> CustomizeKey {
    match key {
        "escape" if context.editing_name || context.layer_open => CustomizeKey::CloseLayer,
        "escape" => CustomizeKey::Finish,
        "tab" if shift => CustomizeKey::Previous,
        "tab" => CustomizeKey::Next,
        _ if context.editing_name => CustomizeKey::NameInput,
        "z" if control => CustomizeKey::Undo,
        _ if control => CustomizeKey::Ignore,
        "enter" | "space" => CustomizeKey::Activate,
        "up" if context.add_open => CustomizeKey::Previous,
        "down" if context.add_open => CustomizeKey::Next,
        _ if context.add_open => CustomizeKey::Ignore,
        "left" | "up" => CustomizeKey::MoveBack,
        "right" | "down" => CustomizeKey::MoveForward,
        "delete" => CustomizeKey::Remove,
        _ => CustomizeKey::Ignore,
    }
}

/// Visible parts of the open page in the order Tab visits them.
fn part_order(
    content: &LayoutContent,
    page: Option<Page>,
    shape: BarShape,
) -> Vec<(Area, &'static str)> {
    page_areas(page)
        .into_iter()
        .flat_map(|(_, area)| {
            content
                .visible(area)
                .into_iter()
                .map(move |part| (area, part.id))
        })
        .filter(|(area, id)| *area != Area::Bar || shape.has_room_for(id))
        .collect()
}

/// Everything Tab visits: usable controls, then parts.
fn focus_order(set: &LayoutSet, page: Option<Page>, shape: BarShape, can_undo: bool) -> Vec<Focus> {
    let controls = [
        Some(Focus::Name),
        Some(Focus::Add),
        Some(Focus::Side),
        Some(Focus::Style),
        can_undo.then_some(Focus::Undo),
        Some(Focus::Reset),
        (set.layouts().len() > 1).then_some(Focus::Delete),
        Some(Focus::Done),
    ];
    let parts = part_order(&set.active().content, page, shape)
        .into_iter()
        .map(|(area, id)| Focus::Part(area, id));
    controls.into_iter().flatten().chain(parts).collect()
}

/// Next or previous stop, wrapping around. Starts over when the current one is
/// gone.
fn step_focus(order: &[Focus], current: Option<Focus>, forward: bool) -> Focus {
    let position = current.and_then(|current| order.iter().position(|focus| *focus == current));
    let index = match (position, forward) {
        (Some(index), true) => (index + 1) % order.len(),
        (Some(index), false) => (index + order.len() - 1) % order.len(),
        (None, true) => 0,
        (None, false) => order.len() - 1,
    };
    order[index]
}

/// Way back from hiding one part outside Customize mode. Only offered while
/// nothing else about the layouts has changed.
#[derive(Clone)]
pub(crate) struct QuickUndo {
    before: LayoutSet,
    after: LayoutSet,
}

impl QuickUndo {
    fn new(before: LayoutSet, after: &LayoutSet) -> Self {
        Self {
            before,
            after: after.clone(),
        }
    }

    pub(crate) fn applies_to(&self, current: &LayoutSet) -> bool {
        self.after == *current
    }

    fn restore(self, current: &LayoutSet) -> Option<LayoutSet> {
        self.applies_to(current).then_some(self.before)
    }
}

#[derive(Clone, PartialEq)]
struct DropTarget {
    area: Area,
    id: &'static str,
    after: bool,
}

#[derive(Default)]
pub(crate) struct CustomizeState {
    history: EditHistory,
    focus: Option<Focus>,
    /// Highlighted row in the + Add panel, when it is used from the keyboard.
    add_row: Option<usize>,
    name: Option<NameEdit>,
    /// Where the + Add panel is open.
    add_at: Option<Point<Pixels>>,
    /// Where the editable process menu is open.
    menu_at: Option<Point<Pixels>>,
    drop: Option<DropTarget>,
}

/// Right-click menu for a part outside Customize mode.
#[derive(Clone, Copy)]
pub(crate) struct PartMenu {
    area: Area,
    id: &'static str,
    at: Point<Pixels>,
}

/// A part being dragged.
#[derive(Clone)]
struct DraggedPart {
    area: Area,
    id: &'static str,
    label: &'static str,
}

impl Render for DraggedPart {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_1()
            .rounded_md()
            .bg(rgb(0x2f6fb0))
            .text_color(rgb(0xffffff))
            .text_sm()
            .child(self.label)
    }
}

impl SpikeApp {
    pub(crate) fn customizing(&self) -> bool {
        self.customize.is_some()
    }

    pub(crate) fn start_customizing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_popups();
        if self.customize.is_some() {
            return;
        }
        self.modal = ModalState::None;
        self.notice_undo = None;
        // A filter would hide rows, and typing does not search from here on.
        for field in [
            SearchField::Processes,
            SearchField::Details,
            SearchField::Services,
        ] {
            self.clear_search(field);
            self.set_search_focus(field, false);
        }
        self.commands.set_locked(true);
        self.customize = Some(CustomizeState::default());
        if self.view == View::Settings {
            // Settings itself cannot be customized.
            self.view = View::Processes;
        }
        self.after_layout_change();
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(crate) fn finish_customizing(&mut self, cx: &mut Context<Self>) {
        if self.customize.is_none() {
            return;
        }
        self.commit_name(cx);
        self.customize = None;
        self.commands.set_locked(false);
        self.layouts.mark_parts_seen();
        self.persist_preferences(cx);
        cx.notify();
    }

    fn close_popups(&mut self) {
        self.menu = None;
        self.part_menu = None;
        self.bar_menu = None;
        self.switcher_menu = None;
    }

    /// Edit the active layout as one undo step.
    pub(crate) fn edit_layout(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut LayoutSet) -> Result<(), LayoutError>,
    ) {
        self.commit_name(cx);
        self.apply_layout_edit(cx, change);
    }

    fn apply_layout_edit(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut LayoutSet) -> Result<(), LayoutError>,
    ) {
        let Some(state) = &mut self.customize else {
            return;
        };
        match apply_edit(&mut self.layouts, &mut state.history, change) {
            Ok(true) => {
                self.after_layout_change();
                self.persist_preferences(cx);
            }
            Ok(false) => {}
            Err(error) => self.show_notice(false, &error.to_string(), cx),
        }
        cx.notify();
    }

    /// Remember the layouts before a column is resized.
    pub(crate) fn record_resize(&mut self) {
        if let Some(state) = &mut self.customize {
            state.history.record(&self.layouts);
        }
    }

    fn undo_edit(&mut self, cx: &mut Context<Self>) {
        let Some(state) = &mut self.customize else {
            return;
        };
        state.name = None;
        if state.history.undo(&mut self.layouts) {
            self.after_layout_change();
            self.persist_preferences(cx);
        }
        cx.notify();
    }

    fn remove_part(&mut self, area: Area, id: &'static str, cx: &mut Context<Self>) {
        self.edit_layout(cx, |layouts| layouts.hide(area, id));
    }

    fn drop_part(&mut self, dragged: &DraggedPart, cx: &mut Context<Self>) {
        let Some(target) = self
            .customize
            .as_mut()
            .and_then(|state| state.drop.take())
            .filter(|target| target.area == dragged.area)
        else {
            cx.notify();
            return;
        };
        let visible = self.layouts.active().content.visible(dragged.area);
        let position = |id: &str| visible.iter().position(|part| part.id == id);
        let (Some(from), Some(onto)) = (position(dragged.id), position(target.id)) else {
            return;
        };
        let index = drop_index(from, onto, target.after);
        let (area, id) = (dragged.area, dragged.id);
        self.edit_layout(cx, |layouts| {
            layouts.move_part(area, id, index);
            Ok(())
        });
    }

    /// Start a new layout from the current one, ready to be named.
    pub(crate) fn new_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.start_customizing(window, cx);
        self.edit_layout(cx, |layouts| {
            layouts.create_from_active();
            Ok(())
        });
        let name = NameEdit::selected(&self.layouts.active().name);
        if let Some(state) = &mut self.customize {
            state.name = Some(name);
        }
        cx.notify();
    }

    /// Finish typing a name. A name that cannot be used is dropped.
    pub(crate) fn commit_name(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = self.customize.as_mut().and_then(|state| state.name.take()) else {
            return;
        };
        self.apply_layout_edit(cx, |layouts| layouts.rename_active(&edit.text));
    }

    /// Hide a part outside Customize mode, with a quick way back.
    fn quick_hide(&mut self, area: Area, id: &'static str, cx: &mut Context<Self>) {
        self.part_menu = None;
        let before = self.layouts.clone();
        match self.layouts.hide(area, id) {
            Ok(()) => {
                self.after_layout_change();
                self.persist_preferences(cx);
                let label = part(area, id).map_or("Part", |part| part.label);
                self.show_notice(true, &format!("{label} hidden."), cx);
                self.notice_undo = Some(QuickUndo::new(before, &self.layouts));
            }
            Err(error) => self.show_notice(false, &error.to_string(), cx),
        }
        cx.notify();
    }

    pub(crate) fn undo_quick_hide(&mut self, cx: &mut Context<Self>) {
        self.notice = None;
        if let Some(before) = self
            .notice_undo
            .take()
            .and_then(|undo| undo.restore(&self.layouts))
        {
            self.layouts = before;
            self.after_layout_change();
            self.persist_preferences(cx);
        }
        cx.notify();
    }

    pub(crate) fn open_part_menu(
        &mut self,
        area: Area,
        id: &'static str,
        event: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        self.close_popups();
        self.part_menu = Some(PartMenu {
            area,
            id,
            at: event.position,
        });
        cx.notify();
    }

    pub(crate) fn open_editable_menu(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.commit_name(cx);
        if let Some(state) = &mut self.customize {
            state.add_at = None;
            state.menu_at = Some(at);
        }
        cx.notify();
    }

    fn close_layer(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(state) = &mut self.customize else {
            return false;
        };
        let was_open = state.add_at.take().is_some()
            | state.menu_at.take().is_some()
            | state.name.take().is_some();
        state.add_row = None;
        cx.notify();
        was_open
    }

    /// Every key press while customizing. Nothing here reaches the normal
    /// shortcuts.
    pub(crate) fn handle_customize_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(state) = &self.customize else {
            return;
        };
        let modifiers = event.keystroke.modifiers;
        let context = KeyContext {
            editing_name: state.name.is_some(),
            add_open: state.add_at.is_some(),
            layer_open: state.add_at.is_some() || state.menu_at.is_some(),
        };
        let action = customize_key(
            event.keystroke.key.as_str(),
            modifiers.control,
            modifiers.shift,
            context,
        );
        match action {
            CustomizeKey::Next | CustomizeKey::Previous => {
                let forward = action == CustomizeKey::Next;
                if context.add_open {
                    self.step_add_row(forward);
                } else {
                    self.commit_name(cx);
                    self.step_customize_focus(forward);
                }
            }
            CustomizeKey::MoveBack => self.move_focused(-1, cx),
            CustomizeKey::MoveForward => self.move_focused(1, cx),
            CustomizeKey::Remove => self.remove_focused(cx),
            CustomizeKey::Undo => self.undo_edit(cx),
            CustomizeKey::Finish => self.finish_customizing(cx),
            CustomizeKey::CloseLayer => {
                self.close_layer(cx);
            }
            CustomizeKey::NameInput => self.type_name(event, cx),
            CustomizeKey::Activate => self.activate_focused(cx),
            CustomizeKey::Ignore => {}
        }
        cx.notify();
    }

    fn type_name(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(edit) = self
            .customize
            .as_mut()
            .and_then(|state| state.name.as_mut())
        else {
            return;
        };
        let modifiers = event.keystroke.modifiers;
        match event.keystroke.key.as_str() {
            "enter" => self.commit_name(cx),
            "backspace" => edit.backspace(),
            _ => {
                let typed = event
                    .keystroke
                    .key_char
                    .as_deref()
                    .filter(|typed| !typed.chars().any(char::is_control));
                // AltGr reports Control and Alt together and types a character.
                if let Some(typed) = typed
                    && modifiers.control == modifiers.alt
                {
                    edit.push(typed);
                }
            }
        }
    }

    fn step_customize_focus(&mut self, forward: bool) {
        let Some(state) = &mut self.customize else {
            return;
        };
        let page = self.view.page();
        let order = focus_order(
            &self.layouts,
            page,
            self.bar_shape,
            state.history.can_undo(),
        );
        let next = step_focus(&order, state.focus, forward);
        state.focus = Some(next);
        // Menu items are only on screen while the process menu is open.
        let on_menu = matches!(next, Focus::Part(area, _) if Some(area) == page_menu(page));
        state.menu_at = on_menu.then(|| state.menu_at.unwrap_or(point(px(420.0), px(220.0))));
    }

    fn step_add_row(&mut self, forward: bool) {
        let count: usize = addable_parts(&self.layouts.active().content, self.view.page())
            .iter()
            .map(|(_, parts)| parts.len())
            .sum();
        let Some(state) = &mut self.customize else {
            return;
        };
        state.add_row = match (count, state.add_row) {
            (0, _) => None,
            (_, None) => Some(if forward { 0 } else { count - 1 }),
            (_, Some(row)) if forward => Some((row + 1) % count),
            (_, Some(row)) => Some((row.min(count - 1) + count - 1) % count),
        };
    }

    fn focused_part(&self) -> Option<(Area, &'static str)> {
        match self.customize.as_ref()?.focus? {
            Focus::Part(area, id) => Some((area, id)),
            _ => None,
        }
    }

    fn move_focused(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some((area, id)) = self.focused_part() else {
            return;
        };
        let visible = self.layouts.active().content.visible(area);
        let Some(index) = visible.iter().position(|part| part.id == id) else {
            return;
        };
        let Some(to) = index
            .checked_add_signed(delta)
            .filter(|to| *to < visible.len())
        else {
            return;
        };
        self.edit_layout(cx, |layouts| {
            layouts.move_part(area, id, to);
            Ok(())
        });
    }

    /// Remove the focused part and move on to the one that takes its place.
    fn remove_focused(&mut self, cx: &mut Context<Self>) {
        let Some((area, id)) = self.focused_part() else {
            return;
        };
        let index = self
            .layouts
            .active()
            .content
            .visible(area)
            .iter()
            .position(|part| part.id == id);
        self.remove_part(area, id, cx);
        let visible = self.layouts.active().content.visible(area);
        if visible.iter().any(|part| part.id == id) {
            return; // The removal was refused.
        }
        let next = index.and_then(|index| visible.get(index).or(visible.last()));
        if let Some(state) = &mut self.customize {
            state.focus = next.map(|part| Focus::Part(area, part.id));
        }
    }

    fn activate_focused(&mut self, cx: &mut Context<Self>) {
        let Some(state) = &mut self.customize else {
            return;
        };
        if state.add_at.is_some() {
            let row = state.add_row;
            let chosen = row.and_then(|row| {
                addable_parts(&self.layouts.active().content, self.view.page())
                    .into_iter()
                    .flat_map(|(_, parts)| parts)
                    .nth(row)
            });
            if let Some(spec) = chosen {
                self.add_part(spec.area, spec.id, cx);
            }
            return;
        }
        match state.focus {
            Some(Focus::Name) => {
                state.name = Some(NameEdit::selected(&self.layouts.active().name));
            }
            Some(Focus::Add) => {
                state.menu_at = None;
                state.add_at = Some(point(px(320.0), px(40.0)));
                state.add_row = Some(0);
            }
            Some(Focus::Side) => self.next_side(cx),
            Some(Focus::Style) => self.next_style(cx),
            Some(Focus::Undo) => self.undo_edit(cx),
            Some(Focus::Reset) => self.reset_customized(cx),
            Some(Focus::Delete) => self.edit_layout(cx, LayoutSet::delete_active),
            Some(Focus::Done) => self.finish_customizing(cx),
            Some(Focus::Part(..)) | None => {}
        }
    }

    fn next_side(&mut self, cx: &mut Context<Self>) {
        let bar = self.tab_bar();
        let side = next_of(&Side::ALL, bar.side);
        self.set_tab_bar(TabBar { side, ..bar }, cx);
    }

    fn next_style(&mut self, cx: &mut Context<Self>) {
        let bar = self.tab_bar();
        let style = next_of(&TabStyle::ALL, bar.style);
        self.set_tab_bar(TabBar { style, ..bar }, cx);
    }

    pub(crate) fn part_menu_open(&self) -> bool {
        self.part_menu.is_some()
    }

    fn reset_customized(&mut self, cx: &mut Context<Self>) {
        self.edit_layout(cx, |layouts| {
            layouts.reset_active();
            Ok(())
        });
    }

    fn add_part(&mut self, area: Area, id: &'static str, cx: &mut Context<Self>) {
        self.edit_layout(cx, |layouts| {
            layouts.show(area, id);
            Ok(())
        });
        if let Some(state) = &mut self.customize {
            state.focus = Some(Focus::Part(area, id));
        }
    }
}

/// How an editable part is laid out.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flow {
    /// Neighbors are left and right.
    Row,
    /// Neighbors are above and below.
    Column,
    /// Like `Column`, in the icon-only sidebar: the × sits in the corner.
    IconColumn,
}

/// Spoken name such as "CPU column, 5 of 9".
fn part_label(content: &LayoutContent, spec: &PartSpec) -> String {
    let kind = match spec.area {
        Area::Tabs => "tab",
        Area::Columns | Area::DetailsColumns | Area::ServicesColumns => "column",
        Area::Toolbar | Area::DetailsToolbar | Area::ServicesToolbar | Area::PerformanceToolbar => {
            "toolbar item"
        }
        Area::Menu | Area::DetailsMenu => "menu item",
        Area::Bar => "tab bar item",
        Area::Sections(_) => "section",
        Area::Graphs(_) => "graph",
        Area::Numbers(_) => "number",
    };
    let visible = content.visible(spec.area);
    let index = visible.iter().position(|part| part.id == spec.id);
    format!(
        "{} {kind}, {} of {}",
        spec.label,
        index.map_or(0, |index| index + 1),
        visible.len()
    )
}

/// Outline around a Customize bar control the keyboard is on.
fn focus_ring(state: &CustomizeState, focus: Focus, control: AnyElement) -> gpui::Div {
    let focused = state.focus == Some(focus);
    div()
        .rounded_md()
        .border_1()
        .border_color(rgb(if focused { 0xdbeafe } else { 0x223247 }))
        .child(control)
}

/// A part in Customize mode: select, drag, or remove it.
pub(crate) fn editable(
    app: &SpikeApp,
    spec: &'static PartSpec,
    flow: Flow,
    body: AnyElement,
    cx: &mut Context<SpikeApp>,
) -> gpui::Stateful<gpui::Div> {
    let (area, id) = (spec.area, spec.id);
    let state = app.customize.as_ref();
    let selected = state.is_some_and(|state| state.focus == Some(Focus::Part(area, id)));
    let drop = state
        .and_then(|state| state.drop.as_ref())
        .filter(|target| target.area == area && target.id == id);
    let key = catalog()
        .iter()
        .position(|part| part.area == area && part.id == id)
        .unwrap_or_default();
    let line = drop.map(|target| {
        let line = div().absolute().bg(rgb(DROP_LINE));
        match (flow, target.after) {
            (Flow::Row, false) => line.left_0().top_0().bottom_0().w(px(2.0)),
            (Flow::Row, true) => line.right_0().top_0().bottom_0().w(px(2.0)),
            (_, false) => line.top_0().left_0().right_0().h(px(2.0)),
            (_, true) => line.bottom_0().left_0().right_0().h(px(2.0)),
        }
    });

    let mut remove = div()
        .id(("customize-remove", key))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .size(px(18.0))
        .rounded_sm()
        .cursor_pointer()
        .aria_label(format!("Remove {}", spec.label))
        .hover(|s| s.bg(rgb(0x844545)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.remove_part(area, id, cx);
            }),
        )
        .child("×");
    if flow == Flow::IconColumn {
        remove = remove
            .absolute()
            .top_0()
            .right_0()
            .size(px(15.0))
            .bg(rgb(0x2c4f72));
    }

    div()
        .id(("customize-part", key))
        .relative()
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .px(px(if flow == Flow::IconColumn { 0.0 } else { 4.0 }))
        .rounded_sm()
        .border_1()
        .border_dashed()
        .border_color(rgb(if selected { 0xdbeafe } else { 0x4c7fb8 }))
        .bg(rgb(if selected { 0x2c4f72 } else { 0x223247 }))
        .text_color(rgb(0xdbeafe))
        .cursor_grab()
        .aria_label(part_label(&app.layouts.active().content, spec))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                this.commit_name(cx);
                if let Some(state) = &mut this.customize {
                    state.focus = Some(Focus::Part(area, id));
                }
                cx.notify();
            }),
        )
        .on_drag(
            DraggedPart {
                area,
                id,
                label: spec.label,
            },
            |dragged, _, _, cx| cx.new(|_| dragged.clone()),
        )
        .on_drag_move(
            cx.listener(move |this, event: &DragMoveEvent<DraggedPart>, _, cx| {
                let same_area = event.drag(cx).area == area;
                let position = event.event.position;
                let Some(state) = &mut this.customize else {
                    return;
                };
                let next = if same_area && event.bounds.contains(&position) {
                    let center = event.bounds.center();
                    let after = match flow {
                        Flow::Row => position.x > center.x,
                        Flow::Column | Flow::IconColumn => position.y > center.y,
                    };
                    Some(DropTarget { area, id, after })
                } else if state
                    .drop
                    .as_ref()
                    .is_some_and(|target| target.area == area && target.id == id)
                {
                    None
                } else {
                    return;
                };
                if state.drop != next {
                    state.drop = next;
                    cx.notify();
                }
            }),
        )
        .on_drop(cx.listener(|this, dragged: &DraggedPart, _, cx| {
            this.drop_part(dragged, cx);
        }))
        .child(div().flex_1().min_w(px(0.0)).truncate().child(body))
        .child(remove)
        .children(line)
}

/// Bar above the page while customizing.
pub(crate) fn customize_bar(app: &SpikeApp, cx: &mut Context<SpikeApp>) -> Option<AnyElement> {
    let state = app.customize.as_ref()?;
    let only_layout = app.layouts.layouts().len() == 1;
    let name = match &state.name {
        Some(edit) => {
            let field = div().min_w(px(0.0)).truncate();
            if edit.selected {
                field
                    .bg(rgb(0x2f6fb0))
                    .text_color(rgb(0xffffff))
                    .child(edit.text.clone())
            } else {
                field.child(format!("{}|", edit.text))
            }
        }
        None => div()
            .min_w(px(0.0))
            .truncate()
            .child(app.layouts.active().name.clone()),
    };
    let controls = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(div().text_color(rgb(0xdbeafe)).child("Customizing"))
        .child(
            div()
                .id("customize-name")
                .flex()
                .items_center()
                .w(px(180.0))
                .h(px(28.0))
                .px_2()
                .rounded_md()
                .border_1()
                .border_color(rgb(
                    if state.name.is_some() || state.focus == Some(Focus::Name) {
                        0xdbeafe
                    } else {
                        0x4c7fb8
                    },
                ))
                .bg(rgb(0x282828))
                .text_color(rgb(TEXT))
                .cursor_text()
                .aria_label(format!("Layout name: {}", app.layouts.active().name))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        let name = NameEdit::selected(&this.layouts.active().name);
                        if let Some(state) = &mut this.customize
                            && state.name.is_none()
                        {
                            state.name = Some(name);
                        }
                        window.focus(&this.focus, cx);
                        cx.notify();
                    }),
                )
                .child(name),
        )
        .child(focus_ring(
            state,
            Focus::Add,
            flat_action_button(
                "customize-add",
                "+ Add",
                true,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.commit_name(cx);
                    if let Some(state) = &mut this.customize {
                        state.menu_at = None;
                        state.add_at = Some(event.position);
                    }
                    cx.notify();
                }),
            ),
        ))
        .child(focus_ring(
            state,
            Focus::Side,
            flat_action_button(
                "customize-side",
                &format!("Tabs: {}", app.tab_bar().side.label()),
                true,
                cx.listener(|this, _, _, cx| this.next_side(cx)),
            ),
        ))
        .child(focus_ring(
            state,
            Focus::Style,
            flat_action_button(
                "customize-style",
                app.tab_bar().style.label(),
                true,
                cx.listener(|this, _, _, cx| this.next_style(cx)),
            ),
        ))
        .child(div().flex_1())
        .child(focus_ring(
            state,
            Focus::Undo,
            flat_action_button(
                "customize-undo",
                "Undo",
                state.history.can_undo(),
                cx.listener(|this, _, _, cx| this.undo_edit(cx)),
            ),
        ))
        .child(focus_ring(
            state,
            Focus::Reset,
            flat_action_button(
                "customize-reset",
                "Reset",
                true,
                cx.listener(|this, _, _, cx| {
                    this.reset_customized(cx);
                }),
            ),
        ))
        .child(focus_ring(
            state,
            Focus::Delete,
            flat_action_button(
                "customize-delete",
                "Delete layout",
                !only_layout,
                cx.listener(|this, _, _, cx| {
                    this.edit_layout(cx, LayoutSet::delete_active);
                }),
            ),
        ))
        .child(focus_ring(
            state,
            Focus::Done,
            accent_button(
                "customize-done",
                "Done",
                cx.listener(|this, _, _, cx| this.finish_customizing(cx)),
            )
            .into_any_element(),
        ));
    let note = (app.view == View::Performance).then(|| {
        div()
            .text_xs()
            .text_color(rgb(0xdbeafe))
            .child("Only the tabs can be changed on this page for now.")
    });
    Some(
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap_1()
            .px_4()
            .py_2()
            .bg(rgb(0x223247))
            .border_b_1()
            .border_color(rgb(0x3f6f9f))
            .child(controls)
            .children(note)
            .into_any_element(),
    )
}

/// Popups that belong to customizing: + Add, the editable process menu, and
/// the right-click menu for hiding a part.
pub(crate) fn customize_popups(
    app: &SpikeApp,
    viewport: gpui::Size<Pixels>,
    cx: &mut Context<SpikeApp>,
) -> Option<AnyElement> {
    if let Some(menu) = app.part_menu {
        return Some(part_menu(app, menu, viewport, cx));
    }
    let state = app.customize.as_ref()?;
    if let Some(at) = state.add_at {
        return Some(add_panel(app, at, viewport, cx));
    }
    let at = state.menu_at?;
    Some(editable_menu(app, at, viewport, cx))
}

pub(crate) fn popup(
    at: Point<Pixels>,
    height: f32,
    viewport: gpui::Size<Pixels>,
    content: gpui::Stateful<gpui::Div>,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let max_left = (viewport.width.as_f32() - PANEL_WIDTH - 8.0).max(8.0);
    let max_top = (viewport.height.as_f32() - height - 8.0).max(8.0);
    div()
        .id("customize-backdrop")
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .occlude()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.part_menu = None;
                this.bar_menu = None;
                this.close_layer(cx);
                cx.notify();
            }),
        )
        .child(
            content
                .absolute()
                .left(px(at.x.as_f32().clamp(8.0, max_left)))
                .top(px((at.y.as_f32() + 8.0).clamp(8.0, max_top)))
                .w(px(PANEL_WIDTH))
                .occlude()
                .flex()
                .flex_col()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(rgb(0x3a3a3a))
                .bg(rgb(0x2b2b2b))
                .text_color(rgb(TEXT)),
        )
        .into_any_element()
}

pub(crate) fn popup_row(id: impl Into<gpui::ElementId>) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .flex_shrink_0()
        .h(px(30.0))
        .px_3()
        .cursor_pointer()
        .hover(|s| s.bg(rgb(0x3a3a3a)))
}

fn part_menu(
    app: &SpikeApp,
    menu: PartMenu,
    viewport: gpui::Size<Pixels>,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let PartMenu { area, id, at } = menu;
    let label = part(area, id).map_or("", |part| part.label);
    let hide = app.layouts.active().content.shows(area, id).then(|| {
        popup_row("part-menu-hide")
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| this.quick_hide(area, id, cx)),
            )
            .child(format!("Hide {label}"))
    });
    let on_bar = matches!(area, Area::Tabs | Area::Bar);
    let position = on_bar.then(|| {
        popup_row("part-menu-position")
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.part_menu = None;
                    this.bar_menu = Some(at);
                    cx.notify();
                }),
            )
            .child("Tabs position…")
    });
    let content = div()
        .id("part-menu")
        .children(hide)
        .children(position)
        .child(customize_row(cx));
    popup(at, if on_bar { 100.0 } else { 70.0 }, viewport, content, cx)
}

/// The "Customize..." entry shared by every menu.
pub(crate) fn customize_row(cx: &mut Context<SpikeApp>) -> AnyElement {
    popup_row("menu-customize")
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, window, cx| this.start_customizing(window, cx)),
        )
        .child("Customize…")
        .child(div().text_xs().text_color(rgb(DIM)).child("Ctrl+E"))
        .into_any_element()
}

fn add_panel(
    app: &SpikeApp,
    at: Point<Pixels>,
    viewport: gpui::Size<Pixels>,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let highlighted = app.customize.as_ref().and_then(|state| state.add_row);
    let mut row = 0;
    let new_parts = app.layouts.new_parts();
    let groups = addable_parts(&app.layouts.active().content, app.view.page());
    let rows: usize = groups.iter().map(|(_, parts)| parts.len() + 1).sum();
    let height = (rows.max(1) as f32 * 30.0 + 10.0).min(viewport.height.as_f32() - 90.0);
    let mut content = div()
        .id("customize-add-panel")
        .max_h(px(height))
        .overflow_y_scroll();
    if groups.is_empty() {
        content = content.child(
            div()
                .px_3()
                .py_1()
                .text_color(rgb(DIM))
                .child("Everything is already shown."),
        );
    }
    for (title, parts) in groups {
        content = content.child(
            div()
                .flex_shrink_0()
                .px_3()
                .pt_2()
                .pb_1()
                .text_xs()
                .text_color(rgb(MUTED))
                .child(title),
        );
        for spec in parts {
            let (area, id) = (spec.area, spec.id);
            let new = new_parts
                .iter()
                .any(|part| part.area == area && part.id == id);
            let background = if highlighted == Some(row) {
                0x2c4f72
            } else {
                0x2b2b2b
            };
            row += 1;
            content = content.child(
                popup_row(gpui::SharedString::from(format!("add-{title}-{id}")))
                    .bg(rgb(background))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.add_part(area, id, cx);
                        }),
                    )
                    .child(spec.label)
                    .children(new.then(|| div().text_xs().text_color(rgb(0x4c9be8)).child("New"))),
            );
        }
    }
    popup(at, height, viewport, content, cx)
}

fn editable_menu(
    app: &SpikeApp,
    at: Point<Pixels>,
    viewport: gpui::Size<Pixels>,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let area = page_menu(app.view.page()).unwrap_or(Area::Menu);
    let parts = app.layouts.active().content.visible(area);
    let height = parts.len().max(1) as f32 * 32.0 + 40.0;
    let mut content = div().id("customize-menu").px_1().gap(px(2.0)).child(
        div()
            .px_2()
            .py_1()
            .text_xs()
            .text_color(rgb(MUTED))
            .child("Process menu"),
    );
    if parts.is_empty() {
        content = content.child(
            div()
                .px_2()
                .py_1()
                .text_color(rgb(DIM))
                .child("Empty. Use + Add to bring items back."),
        );
    }
    for spec in parts {
        content = content.child(
            editable(app, spec, Flow::Column, spec.label.into_any_element(), cx).h(px(30.0)),
        );
    }
    popup(at, height, viewport, content, cx)
}

/// Covers pages whose contents cannot be customized yet, so their buttons and
/// menus do nothing.
pub(crate) fn page_shield(app: &SpikeApp) -> Option<AnyElement> {
    (app.customizing() && app.view == View::Performance).then(|| {
        div()
            .id("customize-shield")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .bg(rgb(0x000000))
            .opacity(0.25)
            .into_any_element()
    })
}

/// Open the hide menu on right-click, outside Customize mode.
pub(crate) fn with_part_menu(
    area: Area,
    id: &'static str,
    element: gpui::Div,
    cx: &mut Context<SpikeApp>,
) -> gpui::Div {
    element.on_mouse_down(
        MouseButton::Right,
        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
            if !this.customizing() {
                this.open_part_menu(area, id, event, cx);
            }
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_command_reaches_the_worker_while_customizing() {
        let (sender, receiver) = flume::unbounded();
        let mut gate = CommandGate::new(sender);
        gate.set_locked(true);
        assert_eq!(
            gate.send(AppCommand::OpenServices),
            Err(GateError::Customizing)
        );
        assert!(receiver.is_empty());
        gate.set_locked(false);
        assert_eq!(gate.send(AppCommand::OpenServices), Ok(()));
        assert_eq!(receiver.len(), 1);
        drop(receiver);
        assert_eq!(
            gate.send(AppCommand::OpenServices),
            Err(GateError::WorkerGone)
        );
    }

    #[test]
    fn drop_index_accounts_for_the_removed_part() {
        assert_eq!(drop_index(0, 2, false), 1);
        assert_eq!(drop_index(0, 2, true), 2);
        assert_eq!(drop_index(3, 1, false), 1);
        assert_eq!(drop_index(3, 1, true), 2);
        assert_eq!(drop_index(1, 1, true), 1);
        assert_eq!(drop_index(1, 1, false), 1);
    }

    #[test]
    fn failed_or_empty_edits_add_no_undo_step() {
        let mut set = LayoutSet::built_ins();
        let mut history = EditHistory::default();
        // Same place: nothing changed.
        let moved = apply_edit(&mut set, &mut history, |set| {
            set.move_part(Area::Columns, "name", 0);
            Ok(())
        });
        assert_eq!(moved, Ok(false));
        set.switch("simple");
        let refused = apply_edit(&mut set, &mut history, |set| {
            set.hide(Area::Columns, "ram")?;
            set.hide(Area::Columns, "name")
        });
        assert_eq!(refused, Err(LayoutError::LastIdentityColumn));
        // A refused edit leaves nothing half done.
        assert!(set.active().content.shows(Area::Columns, "ram"));
        assert!(!history.can_undo());
        let hidden = apply_edit(&mut set, &mut history, |set| set.hide(Area::Columns, "ram"));
        assert_eq!(hidden, Ok(true));
        assert!(history.can_undo());
    }

    #[test]
    fn typing_replaces_a_selected_name() {
        let mut edit = NameEdit::selected("My layout");
        edit.push("W");
        edit.push("k");
        assert_eq!(edit.text, "Wk");
        edit.backspace();
        assert_eq!(edit.text, "W");
        let mut edit = NameEdit::selected("My layout");
        edit.backspace();
        assert_eq!(edit.text, "");
    }

    #[test]
    fn add_lists_only_hidden_parts_by_area() {
        let mut set = LayoutSet::built_ins();
        set.switch("simple");
        let groups = addable_parts(&set.active().content, Some(Page::Processes));
        let titles: Vec<&str> = groups.iter().map(|(title, _)| *title).collect();
        // Simple hides no menu items, so that group is left out.
        assert_eq!(titles, ["Toolbar", "Columns", "Tabs"]);
        assert!(groups[1].1.iter().all(|part| part.id != "cpu"));
        assert_eq!(groups[2].1.len(), 2);
    }

    fn press(key: &str, control: bool, shift: bool, context: KeyContext) -> CustomizeKey {
        customize_key(key, control, shift, context)
    }

    #[test]
    fn keys_edit_the_layout_instead_of_acting() {
        let idle = KeyContext::default();
        assert_eq!(press("delete", false, false, idle), CustomizeKey::Remove);
        assert_eq!(press("z", true, false, idle), CustomizeKey::Undo);
        assert_eq!(press("a", false, false, idle), CustomizeKey::Ignore);
        assert_eq!(press("1", true, false, idle), CustomizeKey::Ignore);
        assert_eq!(press("escape", false, false, idle), CustomizeKey::Finish);
        assert_eq!(press("tab", false, false, idle), CustomizeKey::Next);
        assert_eq!(press("tab", false, true, idle), CustomizeKey::Previous);
        assert_eq!(press("left", false, false, idle), CustomizeKey::MoveBack);
        assert_eq!(press("down", false, false, idle), CustomizeKey::MoveForward);
        assert_eq!(press("enter", false, false, idle), CustomizeKey::Activate);
        assert_eq!(press("space", false, false, idle), CustomizeKey::Activate);
    }

    #[test]
    fn typing_a_name_never_removes_or_moves_parts() {
        let naming = KeyContext {
            editing_name: true,
            ..Default::default()
        };
        for key in ["delete", "left", "a", "space", "backspace", "enter"] {
            assert_eq!(press(key, false, false, naming), CustomizeKey::NameInput);
        }
        assert_eq!(
            press("escape", false, false, naming),
            CustomizeKey::CloseLayer
        );
        assert_eq!(press("tab", false, false, naming), CustomizeKey::Next);
    }

    #[test]
    fn the_add_panel_is_used_with_arrows_and_enter() {
        let adding = KeyContext {
            add_open: true,
            layer_open: true,
            ..Default::default()
        };
        assert_eq!(press("down", false, false, adding), CustomizeKey::Next);
        assert_eq!(press("up", false, false, adding), CustomizeKey::Previous);
        assert_eq!(press("enter", false, false, adding), CustomizeKey::Activate);
        assert_eq!(press("delete", false, false, adding), CustomizeKey::Ignore);
        assert_eq!(
            press("escape", false, false, adding),
            CustomizeKey::CloseLayer
        );
    }

    fn wide() -> BarShape {
        BarShape::new(TabBar::default(), 1280.0)
    }

    #[test]
    fn parts_without_room_are_skipped_by_the_keyboard() {
        let content = LayoutSet::built_ins().active().content.clone();
        let small = BarShape::new(TabBar::default(), 840.0);
        let extras = |shape| -> Vec<&str> {
            part_order(&content, Some(Page::Services), shape)
                .into_iter()
                .filter(|(area, _)| *area == Area::Bar)
                .map(|(_, id)| id)
                .collect()
        };
        assert_eq!(extras(wide()), ["logo", "label", "hints"]);
        assert_eq!(extras(small), ["logo"]);
    }

    #[test]
    fn every_visible_part_of_the_open_page_can_be_reached() {
        let set = LayoutSet::built_ins();
        let content = &set.active().content;
        for page in [Page::Processes, Page::Details, Page::Services] {
            let visible: usize = Area::ALL
                .into_iter()
                .filter(|area| area.page() == Some(page) || matches!(area, Area::Tabs | Area::Bar))
                .map(|area| content.visible(area).len())
                .sum();
            let parts = part_order(content, Some(page), wide());
            assert_eq!(parts.len(), visible, "{page:?}");
            let order = focus_order(&set, Some(page), wide(), false);
            for (area, id) in parts {
                assert!(order.contains(&Focus::Part(area, id)));
            }
            assert_eq!(order[0], Focus::Name);
            assert!(!order.contains(&Focus::Undo));
            assert!(focus_order(&set, Some(page), wide(), true).contains(&Focus::Undo));
        }
    }

    #[test]
    fn add_lists_only_the_open_page_and_tabs() {
        let mut set = LayoutSet::built_ins();
        set.hide(Area::DetailsColumns, "path").unwrap();
        set.hide(Area::ServicesToolbar, "stop").unwrap();
        set.hide(Area::Tabs, "services").unwrap();
        let listed = |page: Page| -> Vec<(Area, &str)> {
            addable_parts(&set.active().content, Some(page))
                .into_iter()
                .flat_map(|(_, parts)| parts)
                .map(|part| (part.area, part.id))
                .collect()
        };
        assert_eq!(
            listed(Page::Details),
            [(Area::DetailsColumns, "path"), (Area::Tabs, "services")]
        );
        assert_eq!(
            listed(Page::Services),
            [(Area::ServicesToolbar, "stop"), (Area::Tabs, "services")]
        );
        assert!(!listed(Page::Processes).contains(&(Area::DetailsColumns, "path")));
    }

    #[test]
    fn focus_wraps_and_survives_a_removed_part() {
        let order = [Focus::Name, Focus::Add, Focus::Done];
        assert_eq!(step_focus(&order, None, true), Focus::Name);
        assert_eq!(step_focus(&order, None, false), Focus::Done);
        assert_eq!(step_focus(&order, Some(Focus::Done), true), Focus::Name);
        assert_eq!(step_focus(&order, Some(Focus::Name), false), Focus::Done);
        assert_eq!(step_focus(&order, Some(Focus::Reset), true), Focus::Name);
    }

    #[test]
    fn quick_undo_never_discards_later_changes() {
        let before = LayoutSet::built_ins();
        let mut set = before.clone();
        set.hide(Area::Columns, "gpu").unwrap();
        let undo = QuickUndo::new(before.clone(), &set);
        assert!(undo.applies_to(&set));
        assert_eq!(undo.clone().restore(&set), Some(before));
        set.create_from_active();
        assert!(!undo.applies_to(&set));
        assert_eq!(undo.restore(&set), None);
    }
}
