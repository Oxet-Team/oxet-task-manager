//! Customize mode: hide, move, and add back parts of the app in place.
//!
//! While it is on, [`CommandGate`] is locked, so nothing can end a process or
//! change the system whatever the user clicks or presses.

use crate::performance_page::Device;
use crate::process_table::text_tooltip;
use flume::Sender;
use gpui::{
    AnyElement, AppContext, Bounds, Context, DragMoveEvent, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, ParentElement, Pixels, PlatformInput, Point, Render,
    ScrollHandle, StatefulInteractiveElement, Styled, Window, canvas, div, point, px,
};
use std::cell::RefCell;
use std::rc::Rc;
use tm_core::{
    AppCommand, Area, COMMAND_AREAS, DeviceKind, DeviceRef, EditHistory, GraphSize, KeyAction,
    LayoutContent, LayoutError, LayoutSet, ListSide, Page, PartSpec, PerformanceSetup, Scope, Side,
    TabBar, TabStyle, catalog, own_command_id, own_parts, part,
};

use crate::reveal::{RevealRequest, reveal_marker};
use crate::scroll_bar::scroll_bars;
use crate::search_box::SearchField;
use crate::tab_bar::{BarShape, next_of};
use crate::theme::{ACCENT_LINE, MENU_LIT, ON_ACCENT, rgb};
use crate::{DIM, MUTED, ModalState, SpikeApp, TEXT, View, accent_button, flat_action_button};

const DROP_LINE: u32 = ACCENT_LINE;
pub(crate) const PANEL_WIDTH: f32 = 240.0;
/// Width of the + over a table header.
const ADD_CHIP_ROOM: f32 = 40.0;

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

/// What is on screen while customizing: it decides which parts can be edited
/// and which devices a change applies to.
#[derive(Debug, Clone, PartialEq)]
struct Place {
    page: Option<Page>,
    shape: BarShape,
    /// Kind of the open device page.
    kind: Option<DeviceKind>,
    scope: Scope,
    /// Devices shown on Performance.
    devices: usize,
    /// Whether any device is hidden.
    more_devices: bool,
}

/// Areas that can be edited on a page, in the order Tab visits them, with the
/// heading each has under + Add.
fn page_areas(place: &Place) -> Vec<(&'static str, Area)> {
    let mut areas = vec![("Tabs", Area::Tabs), ("Tab bar", Area::Bar)];
    areas.extend_from_slice(match place.page {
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
        Some(Page::StartupApps) => &[
            ("Toolbar", Area::StartupToolbar),
            ("Columns", Area::StartupColumns),
        ],
        Some(Page::Users) => &[
            ("Toolbar", Area::UsersToolbar),
            ("Columns", Area::UsersColumns),
        ],
        Some(Page::Performance) => &[("Toolbar", Area::PerformanceToolbar)],
        None => &[],
    });
    if let (Some(Page::Performance), Some(kind)) = (place.page, place.kind) {
        areas.push(("Sections", Area::Sections(kind)));
        if !matches!(kind, DeviceKind::Cpu | DeviceKind::Ram) {
            areas.push(("Graphs", Area::Graphs(kind)));
        }
        areas.push(("Numbers", Area::Numbers(kind)));
    }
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

/// Where parts can be added: one area of the app, or the device list. The
/// extras around the tabs are added with the tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Zone {
    Area(Area),
    Devices,
}

impl Zone {
    fn of(area: Area) -> Self {
        Self::Area(if area == Area::Bar { Area::Tabs } else { area })
    }

    /// Ends the sentence "Add to ...".
    fn name(self) -> &'static str {
        match self {
            Self::Devices => "the device list",
            Self::Area(Area::Tabs | Area::Bar) => "the tabs",
            Self::Area(
                Area::Columns
                | Area::DetailsColumns
                | Area::ServicesColumns
                | Area::StartupColumns
                | Area::UsersColumns,
            ) => "the columns",
            Self::Area(Area::Menu | Area::DetailsMenu) => "the menu",
            Self::Area(Area::Sections(_)) => "this page",
            Self::Area(Area::Graphs(_)) => "the graphs",
            Self::Area(Area::Numbers(_)) => "the numbers",
            Self::Area(_) => "the toolbar",
        }
    }

    /// Stable number for element IDs.
    fn key(self) -> usize {
        match self {
            Self::Devices => Area::ALL.len(),
            Self::Area(area) => Area::ALL
                .iter()
                .position(|other| *other == area)
                .unwrap_or_default(),
        }
    }
}

/// Position among a zone's parts for a pointer, from where each part was last
/// drawn. Parts may be in a row, in several rows, or stacked.
fn insert_index(spots: &[Option<Bounds<Pixels>>], at: Point<Pixels>) -> usize {
    let drawn = || spots.iter().flatten();
    let distance = |spot: &Bounds<Pixels>| {
        let above = (spot.top() - at.y).as_f32();
        let below = (at.y - spot.bottom()).as_f32();
        above.max(below).max(0.0)
    };
    let Some(nearest) = drawn().min_by(|a, b| distance(a).total_cmp(&distance(b))) else {
        return spots.len();
    };
    let stacked = drawn().count() > 1
        && drawn().all(|spot| (spot.center().x - nearest.center().x).as_f32().abs() < 1.0);
    let before = |spot: &Bounds<Pixels>| {
        let center = spot.center();
        if stacked {
            center.y < at.y
        } else if center.y >= nearest.top() && center.y <= nearest.bottom() {
            center.x < at.x
        } else {
            center.y < nearest.top()
        }
    };
    spots
        .iter()
        .rposition(|spot| spot.as_ref().is_some_and(before))
        .map_or(0, |index| index + 1)
}

/// Something that can be added.
#[derive(Debug, Clone, PartialEq)]
enum Addable {
    Part(&'static PartSpec),
    Device(DeviceRef, String),
    /// Every device of a kind that was hidden as a whole.
    Kind(DeviceKind),
    /// Opens the dialog for one of the person's own.
    NewCommand(Area),
}

impl Addable {
    fn label(&self) -> String {
        match self {
            Self::Part(part) => part.label.to_string(),
            Self::Device(_, title) => title.clone(),
            Self::Kind(kind) => format!("All {}", kind.plural()),
            Self::NewCommand(_) => "New command…".to_string(),
        }
    }

    fn about(&self) -> String {
        match self {
            Self::Part(part) => part.about.to_string(),
            Self::Device(..) | Self::Kind(_) => self.label(),
            Self::NewCommand(_) => "Add a program of your own.".to_string(),
        }
    }
}

/// Hidden parts that belong in a zone of the open page, by heading. Empty
/// groups are left out, and so is what the window has no room for.
fn addable_parts(
    content: &LayoutContent,
    place: &Place,
    zone: Zone,
) -> Vec<(&'static str, Vec<Addable>)> {
    page_areas(place)
        .into_iter()
        .filter(|(_, area)| Zone::of(*area) == zone)
        .map(|(title, area)| {
            let parts = catalog()
                .iter()
                .filter(|part| part.area == area)
                .chain(own_parts(area))
                .filter(|part| !content.shows_for(area, part.id, &place.scope))
                .filter(|part| area != Area::Bar || place.shape.has_room_for(part.id))
                .map(Addable::Part)
                .chain(
                    COMMAND_AREAS
                        .contains(&area)
                        .then_some(Addable::NewCommand(area)),
                )
                .collect::<Vec<_>>();
            (title, parts)
        })
        .filter(|(_, parts)| !parts.is_empty())
        .collect()
}

/// Hidden devices, after any kind that was hidden as a whole.
fn addable_devices(setup: &PerformanceSetup, present: Vec<(DeviceRef, String)>) -> Vec<Addable> {
    let kinds = setup.hidden_kinds.iter().copied().map(Addable::Kind);
    let devices = present
        .into_iter()
        .filter(|(device, _)| !setup.shows(device))
        .map(|(device, title)| Addable::Device(device, title));
    kinds.chain(devices).collect()
}

/// What the keyboard is on: a control in the Customize bar, or a part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Focus {
    Name,
    Side,
    Style,
    ListSide,
    GraphSize,
    Scope,
    Undo,
    Reset,
    Delete,
    Done,
    Part(Area, &'static str),
    /// The + at the end of a zone.
    AddTo(Zone),
    /// A device on Performance, by its position among the shown ones.
    Device(usize),
}

/// Kinds a PC can have several of, so one of them can be set up on its own.
fn has_scope(kind: DeviceKind) -> bool {
    !matches!(kind, DeviceKind::Cpu | DeviceKind::Ram)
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
fn part_order(content: &LayoutContent, place: &Place) -> Vec<(Area, &'static str)> {
    page_areas(place)
        .into_iter()
        .flat_map(|(_, area)| {
            content
                .visible_for(area, &place.scope)
                .into_iter()
                .map(move |part| (area, part.id))
        })
        .filter(|(area, id)| *area != Area::Bar || place.shape.has_room_for(id))
        .collect()
}

/// Everything Tab visits: usable controls, then parts.
fn focus_order(set: &LayoutSet, place: &Place, can_undo: bool) -> Vec<Focus> {
    let on_performance = place.page == Some(Page::Performance);
    let controls = [
        Some(Focus::Name),
        Some(Focus::Side),
        Some(Focus::Style),
        on_performance.then_some(Focus::ListSide),
        place.kind.map(|_| Focus::GraphSize),
        place
            .kind
            .filter(|kind| has_scope(*kind))
            .map(|_| Focus::Scope),
        can_undo.then_some(Focus::Undo),
        Some(Focus::Reset),
        (set.layouts().len() > 1).then_some(Focus::Delete),
        Some(Focus::Done),
    ];
    let content = &set.active().content;
    let parts = part_order(content, place);
    let mut order: Vec<Focus> = controls.into_iter().flatten().collect();
    for (_, area) in page_areas(place) {
        let of_area = parts.iter().filter(|(other, _)| *other == area);
        order.extend(of_area.map(|(area, id)| Focus::Part(*area, id)));
        // The tabs and their extras share one +, after both.
        if area != Area::Tabs && has_add_chip(content, place, Zone::of(area)) {
            order.push(Focus::AddTo(Zone::of(area)));
        }
    }
    order.extend((0..place.devices).map(Focus::Device));
    if has_add_chip(content, place, Zone::Devices) {
        order.push(Focus::AddTo(Zone::Devices));
    }
    order
}

/// Whether a zone is on screen and has something hidden to add.
fn has_add_chip(content: &LayoutContent, place: &Place, zone: Zone) -> bool {
    let section = match zone {
        Zone::Devices => return place.more_devices,
        Zone::Area(Area::Graphs(kind)) => Some((kind, "extra_graphs")),
        Zone::Area(Area::Numbers(kind)) => Some((kind, "numbers")),
        Zone::Area(_) => None,
    };
    let on_screen =
        section.is_none_or(|(kind, id)| content.shows_for(Area::Sections(kind), id, &place.scope));
    on_screen && !addable_parts(content, place, zone).is_empty()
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
    /// Scroll to what the keyboard is on in the next frame.
    reveal: RevealRequest,
    /// Highlighted row in the list of things to add, when it is used from the
    /// keyboard.
    add_row: Option<usize>,
    name: Option<NameEdit>,
    /// The open list of things to add.
    add: Option<AddPanel>,
    /// Where the editable process menu is open.
    menu_at: Option<Point<Pixels>>,
    drop: Option<DropTarget>,
    /// Device a dragged device would land next to, and whether after it.
    device_drop: Option<(usize, bool)>,
    /// The next changes are for this device only.
    only: Option<String>,
}

/// Where each part was drawn in the current frame.
pub(crate) type Spots = Rc<RefCell<Vec<(Focus, Bounds<Pixels>)>>>;

/// List opened from the + of a zone. It adds at the end.
#[derive(Clone, Copy)]
struct AddPanel {
    zone: Zone,
    at: Point<Pixels>,
}

/// Right-click menu of a part, or of the space around the parts of a zone.
#[derive(Clone, Copy)]
pub(crate) struct PartMenu {
    zone: Zone,
    part: Option<(Area, &'static str)>,
    at: Point<Pixels>,
    /// Where something added from this menu goes.
    index: usize,
}

/// A part being dragged.
#[derive(Clone)]
struct DraggedPart {
    area: Area,
    id: &'static str,
    label: &'static str,
}

/// What follows the pointer while something is dragged.
fn drag_chip(label: impl IntoElement) -> impl IntoElement {
    div()
        .px_3()
        .py_1()
        .rounded_md()
        .bg(rgb(0x2f6fb0))
        .text_color(rgb(ON_ACCENT))
        .text_sm()
        .child(label)
}

impl Render for DraggedPart {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        drag_chip(self.label)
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
        self.outside_notice = crate::outside::OutsideNotice::default();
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
        self.device_menu = None;
        self.group_menu = None;
        self.priority_menu = None;
        self.switcher_menu = None;
    }

    fn place(&self) -> Place {
        let page = self.view.page();
        let on_performance = page == Some(Page::Performance);
        let open = on_performance
            .then(|| self.open_device())
            .flatten()
            .filter(|_| !self.performance().view_all);
        let scope = open.as_ref().map_or(Scope::Shared, |device| {
            self.device_scope(&device.reference.id)
        });
        let more_devices = on_performance && !self.addable_devices().is_empty();
        Place {
            page,
            shape: self.bar_shape,
            kind: open.map(|device| device.reference.kind),
            scope,
            devices: if on_performance {
                self.shown_devices().len()
            } else {
                0
            },
            more_devices,
        }
    }

    /// Whether changes to an open device page are for this device or for all
    /// of its kind.
    fn device_scope(&self, id: &str) -> Scope {
        let own = self.performance().own.contains_key(id);
        let chosen = self
            .customize
            .as_ref()
            .is_some_and(|state| state.only.as_deref() == Some(id));
        if own || chosen {
            Scope::Device(id.to_string())
        } else {
            Scope::Shared
        }
    }

    /// Switch between "all disks" and "only this disk". Going back to all
    /// drops the device's own setup, which Undo brings back.
    fn toggle_scope(&mut self, cx: &mut Context<Self>) {
        let Some(device) = self.open_device() else {
            return;
        };
        let id = device.reference.id;
        let shared = self.device_scope(&id) == Scope::Shared;
        if let Some(state) = &mut self.customize {
            state.only = shared.then(|| id.clone());
        }
        if !shared && self.performance().own.contains_key(&id) {
            self.edit_layout(cx, |layouts| {
                layouts.use_shared_setup(&id);
                Ok(())
            });
        }
        cx.notify();
    }

    fn next_list_side(&mut self, cx: &mut Context<Self>) {
        self.change_performance(cx, |page| {
            page.list_side = next_of(&ListSide::ALL, page.list_side);
        });
    }

    fn next_graph_size(&mut self, cx: &mut Context<Self>) {
        let place = self.place();
        let Some(kind) = place.kind else {
            return;
        };
        let size = self.layouts.active().content.graph_size(kind, &place.scope);
        self.edit_layout(cx, |layouts| {
            layouts.set_graph_size(&place.scope, kind, next_of(&GraphSize::ALL, size));
            Ok(())
        });
    }

    fn addable_devices(&self) -> Vec<Addable> {
        let present = self
            .present_devices()
            .into_iter()
            .map(|device| {
                let item = device.item;
                let title = if item.detail.is_empty() {
                    item.title
                } else {
                    format!("{} · {}", item.title, item.detail)
                };
                (device.reference, title)
            })
            .collect();
        addable_devices(self.performance(), present)
    }

    /// What can be added to a zone, by heading.
    fn addable(&self, zone: Zone) -> Vec<(&'static str, Vec<Addable>)> {
        if zone == Zone::Devices {
            let devices = self.addable_devices();
            return if devices.is_empty() {
                Vec::new()
            } else {
                vec![("Devices", devices)]
            };
        }
        addable_parts(&self.layouts.active().content, &self.place(), zone)
    }

    /// Whether the + of a zone is shown.
    fn shows_add_chip(&self, zone: Zone) -> bool {
        self.customizing() && has_add_chip(&self.layouts.active().content, &self.place(), zone)
    }

    /// Room to leave after the last column for the + over the header.
    pub(crate) fn add_chip_room(&self, zone: Zone) -> f32 {
        if self.shows_add_chip(zone) {
            ADD_CHIP_ROOM
        } else {
            0.0
        }
    }

    /// Where a pointer falls among the parts of a zone.
    pub(crate) fn index_at(&self, zone: Zone, at: Point<Pixels>) -> usize {
        let spots = self.spots.borrow();
        let find = |focus: Focus| {
            let found = spots.iter().find(|(other, _)| *other == focus);
            found.map(|(_, bounds)| *bounds)
        };
        let bounds: Vec<_> = match zone {
            Zone::Devices => (0..self.shown_devices().len())
                .map(|index| find(Focus::Device(index)))
                .collect(),
            Zone::Area(area) => self
                .layouts
                .active()
                .content
                .visible_for(area, &self.place().scope)
                .iter()
                .map(|part| find(Focus::Part(area, part.id)))
                .collect(),
        };
        insert_index(&bounds, at)
    }

    fn remove_device(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(device) = self.shown_devices().into_iter().nth(index) else {
            return;
        };
        let present = self.present_refs();
        self.edit_layout(cx, |layouts| {
            layouts.hide_device(&device.reference.id, &present)
        });
    }

    fn move_device(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        let Some(device) = self.shown_devices().into_iter().nth(from) else {
            return;
        };
        let present = self.present_refs();
        self.edit_layout(cx, |layouts| {
            layouts.move_device(&device.reference.id, to, &present);
            Ok(())
        });
        if let Some(state) = &mut self.customize {
            state.focus = Some(Focus::Device(to));
        }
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
        let scope = self.place().scope;
        self.edit_layout(cx, |layouts| layouts.hide_in(&scope, area, id));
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
        let scope = self.place().scope;
        let visible = self
            .layouts
            .active()
            .content
            .visible_for(dragged.area, &scope);
        let position = |id: &str| visible.iter().position(|part| part.id == id);
        let (Some(from), Some(onto)) = (position(dragged.id), position(target.id)) else {
            return;
        };
        let index = drop_index(from, onto, target.after);
        let (area, id) = (dragged.area, dragged.id);
        self.edit_layout(cx, |layouts| {
            layouts.move_part_in(&scope, area, id, index);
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
        let scope = self.place().scope;
        let label = part(area, id).map_or("Part", |part| part.label);
        let notice = format!("{label} hidden.");
        self.quick_edit(&notice, cx, |layouts| layouts.hide_in(&scope, area, id));
    }

    /// Change the layout outside Customize mode, offering Undo in a notice.
    pub(crate) fn quick_edit(
        &mut self,
        notice: &str,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut LayoutSet) -> Result<(), LayoutError>,
    ) {
        let before = self.layouts.clone();
        match change(&mut self.layouts) {
            Ok(()) => {
                self.after_layout_change();
                self.persist_preferences(cx);
                self.show_notice(true, notice, cx);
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
        self.open_zone_menu(Zone::of(area), Some((area, id)), event.position, cx);
    }

    pub(crate) fn open_zone_menu(
        &mut self,
        zone: Zone,
        part: Option<(Area, &'static str)>,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.commit_name(cx);
        self.close_popups();
        self.part_scrolls.add_panel.set_offset(Point::default());
        self.part_menu = Some(PartMenu {
            zone,
            part,
            at,
            index: self.index_at(zone, at),
        });
        cx.notify();
    }

    pub(crate) fn open_editable_menu(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.commit_name(cx);
        if let Some(state) = &mut self.customize {
            state.add = None;
            state.menu_at = Some(at);
        }
        cx.notify();
    }

    /// List what can be added to a zone, from its first row wherever it was
    /// scrolled to before. An open process menu comes back afterwards.
    fn open_add_panel(&mut self, zone: Zone, at: Point<Pixels>) {
        self.part_scrolls.add_panel.set_offset(Point::default());
        if let Some(state) = &mut self.customize {
            state.add = Some(AddPanel { zone, at });
        }
    }

    /// Close whatever is on top: a menu, the list of things to add, the
    /// process menu under it, or the name being typed.
    fn close_layer(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let had_menu = self.popup_open();
        self.part_menu = None;
        self.bar_menu = None;
        self.device_menu = None;
        self.group_menu = None;
        self.priority_menu = None;
        if had_menu {
            return;
        }
        let Some(state) = &mut self.customize else {
            return;
        };
        state.add_row = None;
        if state.add.take().is_none() && state.menu_at.take().is_none() {
            state.name = None;
        }
    }

    pub(crate) fn popup_open(&self) -> bool {
        self.part_menu.is_some()
            || self.bar_menu.is_some()
            || self.device_menu.is_some()
            || self.group_menu.is_some()
            || self.priority_menu.is_some()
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
            add_open: state.add.is_some() && !self.popup_open(),
            layer_open: state.add.is_some() || state.menu_at.is_some() || self.popup_open(),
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
        let moved = matches!(
            action,
            CustomizeKey::Next
                | CustomizeKey::Previous
                | CustomizeKey::MoveBack
                | CustomizeKey::MoveForward
                | CustomizeKey::Remove
        );
        if let Some(state) = self.customize.as_ref().filter(|_| moved) {
            state.reveal.set(true);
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
        let place = self.place();
        let Some(state) = &mut self.customize else {
            return;
        };
        let order = focus_order(&self.layouts, &place, state.history.can_undo());
        let next = step_focus(&order, state.focus, forward);
        state.focus = Some(next);
        // Menu items are only on screen while the process menu is open.
        let menu = page_menu(place.page);
        let on_menu = match next {
            Focus::Part(area, _) | Focus::AddTo(Zone::Area(area)) => Some(area) == menu,
            _ => false,
        };
        state.menu_at = on_menu.then(|| state.menu_at.unwrap_or(point(px(420.0), px(220.0))));
    }

    fn step_add_row(&mut self, forward: bool) {
        let Some(zone) = self
            .customize
            .as_ref()
            .and_then(|state| Some(state.add?.zone))
        else {
            return;
        };
        let groups = self.addable(zone);
        let count: usize = groups.iter().map(|(_, parts)| parts.len()).sum();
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

    fn focused_device(&self) -> Option<usize> {
        match self.customize.as_ref()?.focus? {
            Focus::Device(index) => Some(index),
            _ => None,
        }
    }

    fn move_focused(&mut self, delta: isize, cx: &mut Context<Self>) {
        let place = self.place();
        let step =
            |index: usize, count: usize| index.checked_add_signed(delta).filter(|to| *to < count);
        if let Some(index) = self.focused_device() {
            if let Some(to) = step(index, place.devices) {
                self.move_device(index, to, cx);
            }
            return;
        }
        let Some((area, id)) = self.focused_part() else {
            return;
        };
        let visible = self
            .layouts
            .active()
            .content
            .visible_for(area, &place.scope);
        let Some(index) = visible.iter().position(|part| part.id == id) else {
            return;
        };
        let Some(to) = step(index, visible.len()) else {
            return;
        };
        self.edit_layout(cx, |layouts| {
            layouts.move_part_in(&place.scope, area, id, to);
            Ok(())
        });
    }

    /// Remove the focused part and move on to the one that takes its place.
    fn remove_focused(&mut self, cx: &mut Context<Self>) {
        if let Some(index) = self.focused_device() {
            self.remove_device(index, cx);
            let left = self.shown_devices().len();
            if let Some(state) = &mut self.customize {
                state.focus = Some(Focus::Device(index.min(left.saturating_sub(1))));
            }
            return;
        }
        let Some((area, id)) = self.focused_part() else {
            return;
        };
        let visible = |app: &Self| {
            let scope = app.place().scope;
            app.layouts.active().content.visible_for(area, &scope)
        };
        let index = visible(self).iter().position(|part| part.id == id);
        self.remove_part(area, id, cx);
        let left = visible(self);
        if left.iter().any(|part| part.id == id) {
            return; // The removal was refused.
        }
        let next = index.and_then(|index| left.get(index).or(left.last()));
        if let Some(state) = &mut self.customize {
            state.focus = next.map(|part| Focus::Part(area, part.id));
        }
    }

    fn activate_focused(&mut self, cx: &mut Context<Self>) {
        let Some(state) = &mut self.customize else {
            return;
        };
        if let Some(panel) = state.add {
            let row = state.add_row;
            let chosen = row.and_then(|row| {
                self.addable(panel.zone)
                    .into_iter()
                    .flat_map(|(_, parts)| parts)
                    .nth(row)
            });
            if let Some(chosen) = chosen {
                self.add(chosen, None, cx);
            }
            return;
        }
        match state.focus {
            Some(Focus::Name) => {
                state.name = Some(NameEdit::selected(&self.layouts.active().name));
            }
            Some(focus @ Focus::AddTo(zone)) => {
                let spots = self.spots.borrow();
                let chip = spots.iter().find(|(other, _)| *other == focus);
                let at = chip.map_or(point(px(320.0), px(40.0)), |(_, chip)| chip.bottom_left());
                drop(spots);
                self.open_add_panel(zone, at);
                if let Some(state) = &mut self.customize {
                    state.add_row = Some(0);
                }
            }
            Some(Focus::Side) => self.next_side(cx),
            Some(Focus::Style) => self.next_style(cx),
            Some(Focus::Undo) => self.undo_edit(cx),
            Some(Focus::Reset) => self.reset_customized(cx),
            Some(Focus::Delete) => self.edit_layout(cx, LayoutSet::delete_active),
            Some(Focus::Done) => self.finish_customizing(cx),
            Some(Focus::ListSide) => self.next_list_side(cx),
            Some(Focus::GraphSize) => self.next_graph_size(cx),
            Some(Focus::Scope) => self.toggle_scope(cx),
            Some(Focus::Device(index)) => {
                if let Some(device) = self.shown_devices().into_iter().nth(index) {
                    self.select_resource(device.item.key, cx);
                }
            }
            Some(Focus::Part(_, id)) => {
                if let Some(command) = own_command_id(id) {
                    self.edit_command(command, cx);
                }
            }
            None => {}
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

    fn reset_customized(&mut self, cx: &mut Context<Self>) {
        self.open_all_headings();
        self.edit_layout(cx, |layouts| {
            layouts.reset_active();
            Ok(())
        });
    }

    /// Show a part that was just made.
    pub(crate) fn add_part(
        &mut self,
        part: &'static PartSpec,
        index: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        self.add(Addable::Part(part), index, cx);
    }

    /// Add something at a position of its zone, or at the end. An undo step
    /// while customizing, and a notice with Undo otherwise.
    fn add(&mut self, chosen: Addable, index: Option<usize>, cx: &mut Context<Self>) {
        let scope = self.place().scope;
        let present = self.present_refs();
        self.close_popups();
        if let Addable::NewCommand(area) = chosen {
            if let Some(state) = &mut self.customize {
                state.add = None;
                state.add_row = None;
            }
            self.new_command(Some((area, index)), cx);
            return;
        }
        let change = |layouts: &mut LayoutSet| {
            put(layouts, &chosen, &scope, index, &present);
            Ok(())
        };
        if !self.customizing() {
            let notice = format!("{} added.", chosen.label());
            self.quick_edit(&notice, cx, change);
            return;
        }
        self.edit_layout(cx, change);
        let focus = match &chosen {
            Addable::Part(part) => Some(Focus::Part(part.area, part.id)),
            Addable::Device(device, _) => self
                .shown_devices()
                .iter()
                .position(|shown| shown.reference.id == device.id)
                .map(Focus::Device),
            Addable::Kind(_) | Addable::NewCommand(_) => None,
        };
        if let Some(state) = &mut self.customize {
            state.add = None;
            state.add_row = None;
            state.focus = focus;
            state.reveal.set(focus.is_some());
        }
    }
}

/// Show something hidden, at a position of its zone or at the end.
fn put(
    layouts: &mut LayoutSet,
    chosen: &Addable,
    scope: &Scope,
    index: Option<usize>,
    present: &[DeviceRef],
) {
    match chosen {
        Addable::Part(part) => {
            layouts.show_in(scope, part.area, part.id);
            if let Some(index) = index {
                layouts.move_part_in(scope, part.area, part.id, index);
            }
        }
        Addable::Device(device, _) => {
            layouts.show_device(device);
            if let Some(index) = index {
                layouts.move_device(&device.id, index, present);
            }
        }
        Addable::Kind(kind) => layouts.show_kind(*kind),
        Addable::NewCommand(_) => {}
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

impl Flow {
    /// Whether a pointer over a part means "after it".
    fn is_after(self, pointer: Point<Pixels>, center: Point<Pixels>) -> bool {
        match self {
            Self::Row => pointer.x > center.x,
            Self::Column | Self::IconColumn => pointer.y > center.y,
        }
    }

    /// Line showing where a dragged part will land.
    fn drop_line(self, after: bool) -> gpui::Div {
        let line = div().absolute().bg(rgb(DROP_LINE));
        match (self, after) {
            (Self::Row, false) => line.left_0().top_0().bottom_0().w(px(2.0)),
            (Self::Row, true) => line.right_0().top_0().bottom_0().w(px(2.0)),
            (_, false) => line.top_0().left_0().right_0().h(px(2.0)),
            (_, true) => line.bottom_0().left_0().right_0().h(px(2.0)),
        }
    }
}

/// Spoken name such as "CPU column, 5 of 9".
fn part_label(content: &LayoutContent, spec: &PartSpec, scope: &Scope) -> String {
    let kind = match spec.area {
        Area::Tabs => "tab",
        Area::Columns
        | Area::DetailsColumns
        | Area::ServicesColumns
        | Area::StartupColumns
        | Area::UsersColumns => "column",
        Area::Toolbar
        | Area::DetailsToolbar
        | Area::ServicesToolbar
        | Area::StartupToolbar
        | Area::UsersToolbar
        | Area::PerformanceToolbar => "toolbar item",
        Area::Menu | Area::DetailsMenu => "menu item",
        Area::Bar => "tab bar item",
        Area::Sections(_) => "section",
        Area::Graphs(_) => "graph",
        Area::Numbers(_) => "number",
    };
    let visible = content.visible_for(spec.area, scope);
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

/// The scrolling area a part or device is in, if it is in one.
fn scroll_around(app: &SpikeApp, focus: Focus) -> Option<&ScrollHandle> {
    let scrolls = &app.part_scrolls;
    let area = match focus {
        Focus::Device(_) | Focus::AddTo(Zone::Devices) if app.performance().view_all => {
            return Some(&scrolls.tiles);
        }
        Focus::Device(_) | Focus::AddTo(Zone::Devices) => return Some(&scrolls.devices),
        // The + of the columns stays put over the header.
        Focus::AddTo(Zone::Area(
            Area::Columns
            | Area::DetailsColumns
            | Area::ServicesColumns
            | Area::StartupColumns
            | Area::UsersColumns,
        )) => {
            return None;
        }
        Focus::Part(area, _) | Focus::AddTo(Zone::Area(area)) => area,
        _ => return None,
    };
    match area {
        Area::Tabs => Some(&scrolls.tabs),
        Area::Columns => Some(&app.process_h_scroll),
        Area::DetailsColumns => Some(&app.details_h_scroll),
        Area::ServicesColumns => Some(&app.services_h_scroll),
        Area::StartupColumns => Some(&app.startup_h_scroll),
        Area::UsersColumns => Some(&app.users_h_scroll),
        Area::Sections(_) | Area::Graphs(_) | Area::Numbers(_) => Some(&scrolls.device_page),
        _ => None,
    }
}

/// Keeps the part or device in view while the keyboard is on it. Its parent
/// must be positioned.
fn keep_in_view(app: &SpikeApp, focus: Focus) -> Option<AnyElement> {
    let state = app.customize.as_ref()?;
    if state.focus != Some(focus) {
        return None;
    }
    Some(reveal_marker(&state.reveal, scroll_around(app, focus)?))
}

/// Remembers where a part is drawn, so a right-click can add right there. Its
/// parent must be positioned.
fn spot(app: &SpikeApp, focus: Focus) -> AnyElement {
    let spots = app.spots.clone();
    canvas(
        move |bounds, _, _| spots.borrow_mut().push((focus, bounds)),
        |_, (), _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .into_any_element()
}

pub(crate) fn part_spot(app: &SpikeApp, spec: &PartSpec) -> AnyElement {
    spot(app, Focus::Part(spec.area, spec.id))
}

/// The same for a part whose block is larger than its editable strip.
pub(crate) fn keep_block_in_view(app: &SpikeApp, spec: &PartSpec) -> Option<AnyElement> {
    keep_in_view(app, Focus::Part(spec.area, spec.id))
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
    // Every part stays at one address, own commands included.
    let key = std::ptr::from_ref(spec) as usize;
    let line = drop.map(|target| flow.drop_line(target.after));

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
        .aria_label(part_label(
            &app.layouts.active().content,
            spec,
            &app.place().scope,
        ))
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
                    let after = flow.is_after(position, event.bounds.center());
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
        .children(
            // Sections and graphs show their whole block, not just the strip.
            (!matches!(area, Area::Sections(_) | Area::Graphs(_)))
                .then(|| keep_in_view(app, Focus::Part(area, id)))
                .flatten(),
        )
        .child(part_spot(app, spec))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.open_part_menu(area, id, event, cx);
            }),
        )
}

/// The + at the end of a zone, while customizing and something is hidden.
pub(crate) fn add_chip(
    app: &SpikeApp,
    zone: Zone,
    cx: &mut Context<SpikeApp>,
) -> Option<gpui::Stateful<gpui::Div>> {
    if !app.shows_add_chip(zone) {
        return None;
    }
    let focus = Focus::AddTo(zone);
    let state = app.customize.as_ref()?;
    let focused = state.focus == Some(focus);
    let label = format!("Add to {}", zone.name());
    // Out of the way once the list is open.
    let tooltip = state.add.is_none().then(|| label.clone());
    let mut chip = div()
        .id(("add-chip", zone.key()))
        .relative()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .h(px(26.0))
        .min_w(px(28.0))
        .rounded_md()
        .border_1()
        .border_color(rgb(if focused { 0xdbeafe } else { 0x3f6f9f }))
        .bg(rgb(0x2f6fb0))
        .text_color(rgb(ON_ACCENT))
        .cursor_pointer()
        .aria_label(label)
        .hover(|s| s.bg(rgb(0x3b82c4)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.commit_name(cx);
                this.open_add_panel(zone, event.position);
                cx.notify();
            }),
        )
        .child("+")
        .children(keep_in_view(app, focus))
        .child(spot(app, focus));
    if let Some(tooltip) = tooltip {
        chip = chip.tooltip(text_tooltip(tooltip));
    }
    Some(chip)
}

/// The + over the right end of a table header, which scrolls under it.
pub(crate) fn header_add_chip(
    app: &SpikeApp,
    area: Area,
    height: f32,
    cx: &mut Context<SpikeApp>,
) -> Option<AnyElement> {
    let chip = add_chip(app, Zone::Area(area), cx)?;
    Some(
        div()
            .absolute()
            .top_0()
            .right_0()
            .flex()
            .items_center()
            .justify_center()
            .w(px(ADD_CHIP_ROOM))
            .h(px(height - 1.0))
            .bg(rgb(crate::HEADER_BG))
            .child(chip)
            .into_any_element(),
    )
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
                    .text_color(rgb(ON_ACCENT))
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
    let performance = performance_controls(app, state, cx);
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
            .children(performance)
            .into_any_element(),
    )
}

/// Second row of the bar on Performance.
fn performance_controls(
    app: &SpikeApp,
    state: &CustomizeState,
    cx: &mut Context<SpikeApp>,
) -> Option<AnyElement> {
    let place = app.place();
    if place.page != Some(Page::Performance) {
        return None;
    }
    let side = app.performance().list_side.label();
    let mut row = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(focus_ring(
            state,
            Focus::ListSide,
            flat_action_button(
                "customize-list-side",
                &format!("Device list: {side}"),
                true,
                cx.listener(|this, _, _, cx| this.next_list_side(cx)),
            ),
        ));
    if let Some(kind) = place.kind {
        let size = app.layouts.active().content.graph_size(kind, &place.scope);
        row = row.child(focus_ring(
            state,
            Focus::GraphSize,
            flat_action_button(
                "customize-graph-size",
                &format!("Graphs: {}", size.label()),
                true,
                cx.listener(|this, _, _, cx| this.next_graph_size(cx)),
            ),
        ));
        if has_scope(kind) {
            let only = place.scope != Scope::Shared;
            let label = if only {
                format!("Changes: only this {}", kind.singular())
            } else {
                format!("Changes: all {}", kind.plural())
            };
            row = row
                .child(focus_ring(
                    state,
                    Focus::Scope,
                    flat_action_button(
                        "customize-scope",
                        &label,
                        true,
                        cx.listener(|this, _, _, cx| this.toggle_scope(cx)),
                    ),
                ))
                .child(div().text_xs().text_color(rgb(0xdbeafe)).child(if only {
                    "This one has its own setup."
                } else {
                    "Click to change only this one."
                }));
        }
    }
    Some(row.into_any_element())
}

/// Popups that belong to customizing: things to add, the editable process
/// menu, and the right-click menu of a part or zone.
pub(crate) fn customize_popups(
    app: &SpikeApp,
    viewport: gpui::Size<Pixels>,
    cx: &mut Context<SpikeApp>,
) -> Option<AnyElement> {
    if let Some(menu) = app.part_menu {
        return Some(part_menu(app, menu, viewport, cx));
    }
    let state = app.customize.as_ref()?;
    if let Some(panel) = state.add {
        return Some(add_panel(app, panel, viewport, cx));
    }
    let at = state.menu_at?;
    Some(editable_menu(app, at, viewport, cx))
}

/// Covers the window behind an open menu. A click beside the menu closes it,
/// and a right-click also opens the menu of what is there.
pub(crate) fn backdrop(
    id: &'static str,
    close: fn(&mut SpikeApp, &mut Context<SpikeApp>),
    cx: &mut Context<SpikeApp>,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .occlude()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| close(this, cx)),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                close(this, cx);
                // What is behind can only be clicked once a frame without the
                // menu is drawn, which happens between these two.
                let event = event.clone();
                window.on_next_frame(move |window, _| {
                    window.on_next_frame(move |window, cx| {
                        window.dispatch_event(PlatformInput::MouseDown(event), cx);
                    });
                });
            }),
        )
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
    backdrop("customize-backdrop", SpikeApp::close_layer, cx)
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
        .hover(|s| s.bg(rgb(MENU_LIT)))
}

fn part_menu(
    app: &SpikeApp,
    menu: PartMenu,
    viewport: gpui::Size<Pixels>,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let PartMenu {
        zone,
        part: clicked,
        at,
        index,
    } = menu;
    let customizing = app.customizing();
    let scope = app.place().scope;
    let content = &app.layouts.active().content;
    let hide = clicked
        .filter(|(area, id)| content.shows_for(*area, id, &scope))
        .map(|(area, id)| {
            let label = part(area, id).map_or("", |part| part.label);
            popup_row("part-menu-hide")
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        if this.customizing() {
                            this.part_menu = None;
                            this.remove_part(area, id, cx);
                        } else {
                            this.quick_hide(area, id, cx);
                        }
                    }),
                )
                .child(format!("Hide {label}"))
        });
    let command = clicked.and_then(|(_, id)| own_command_id(id));
    let edit = command.map(|id| {
        popup_row("part-menu-edit-command")
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.close_popups();
                    this.edit_command(id, cx);
                }),
            )
            .child("Edit command…")
    });
    let delete = command.map(|id| {
        popup_row("part-menu-delete-command")
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.close_popups();
                    this.ask_to_delete_command(id, cx);
                }),
            )
            .child("Delete command…")
    });
    let position = (zone == Zone::Area(Area::Tabs)).then(|| {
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
    let customize = (!customizing).then(|| customize_row(app, cx));
    let rows = [&hide, &edit, &delete, &position]
        .into_iter()
        .map(Option::is_some)
        .chain([customize.is_some()])
        .filter(|shown| *shown)
        .count();
    let own = rows as f32 * 30.0 + 10.0;
    let room = viewport.height.as_f32() - own - 24.0;
    let (list, list_height) = add_here(app, zone, index, hide.is_none(), room, cx);
    let content = div()
        .id("part-menu")
        .children(hide)
        .children(edit)
        .children(delete)
        .children(list)
        .children(position)
        .children(customize);
    popup(at, own + list_height, viewport, content, cx)
}

/// "Add here" for a right-click menu, with its height, or nothing when all of
/// the zone is shown. `first` when the menu has nothing above it.
pub(crate) fn add_here(
    app: &SpikeApp,
    zone: Zone,
    index: usize,
    first: bool,
    room: f32,
    cx: &mut Context<SpikeApp>,
) -> (Option<AnyElement>, f32) {
    let groups = app.addable(zone);
    if groups.is_empty() {
        return (None, 0.0);
    }
    let (list, height) = add_list(app, groups, Some(index), None, room - 9.0, cx);
    let line = || div().h(px(1.0)).w_full().flex_shrink_0().bg(rgb(0x3a3a3a));
    let element = div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .children((!first).then(|| line().mt_1()))
        .child(list)
        .child(line().mb_1());
    (Some(element.into_any_element()), height + 10.0)
}

/// The "Customize..." entry shared by every menu.
pub(crate) fn customize_row(app: &SpikeApp, cx: &mut Context<SpikeApp>) -> AnyElement {
    popup_row("menu-customize")
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, window, cx| this.start_customizing(window, cx)),
        )
        .child("Customize…")
        .children(
            app.shortcut_label(KeyAction::Customize)
                .map(|keys| div().text_xs().text_color(rgb(DIM)).child(keys)),
        )
        .into_any_element()
}

fn add_panel(
    app: &SpikeApp,
    panel: AddPanel,
    viewport: gpui::Size<Pixels>,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let highlighted = app.customize.as_ref().and_then(|state| state.add_row);
    let room = viewport.height.as_f32() - 90.0;
    let groups = app.addable(panel.zone);
    let (list, height) = add_list(app, groups, None, highlighted, room, cx);
    let content = div().id("customize-add-panel").child(list);
    popup(panel.at, height + 10.0, viewport, content, cx)
}

/// Rows that add something at `index`, or at the end, and their height.
fn add_list(
    app: &SpikeApp,
    groups: Vec<(&'static str, Vec<Addable>)>,
    index: Option<usize>,
    highlighted: Option<usize>,
    room: f32,
    cx: &mut Context<SpikeApp>,
) -> (AnyElement, f32) {
    let state = app.customize.as_ref();
    let new_parts = app.layouts.new_parts();
    let rows: usize = groups.iter().map(|(_, parts)| parts.len()).sum();
    let height = (rows as f32 * 30.0 + groups.len() as f32 * 28.0).min(room.max(90.0));
    let several = groups.len() > 1;
    let mut list = div()
        .id("add-list")
        .flex()
        .flex_col()
        .h(px(height))
        .track_scroll(&app.part_scrolls.add_panel)
        .overflow_y_scroll();
    let mut row = 0;
    for (title, parts) in groups {
        let heading = match index {
            Some(_) if !several => "Add here".to_string(),
            _ => format!("Add: {title}"),
        };
        list = list.child(
            div()
                .flex_shrink_0()
                .h(px(28.0))
                .px_3()
                .pt_2()
                .text_xs()
                .text_color(rgb(MUTED))
                .child(heading),
        );
        for choice in parts {
            let new = matches!(&choice, Addable::Part(spec) if new_parts.contains(spec));
            let background = if highlighted == Some(row) {
                0x2c4f72
            } else {
                0x2b2b2b
            };
            let label = choice.label();
            let about = choice.about();
            list =
                list.child(
                    popup_row(("add-row", row))
                        .relative()
                        .bg(rgb(background))
                        .tooltip(text_tooltip(about))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| this.add(choice.clone(), index, cx)),
                        )
                        .child(div().min_w(px(0.0)).truncate().child(label))
                        .children(
                            new.then(|| div().text_xs().text_color(rgb(ACCENT_LINE)).child("New")),
                        )
                        .children(state.filter(|_| highlighted == Some(row)).map(|state| {
                            reveal_marker(&state.reveal, &app.part_scrolls.add_panel)
                        })),
                );
            row += 1;
        }
    }
    let place = Some(&app.part_scrolls.add_panel);
    let list = scroll_bars("add-list-bar", list, place, None);
    (list.into_any_element(), height)
}

fn editable_menu(
    app: &SpikeApp,
    at: Point<Pixels>,
    viewport: gpui::Size<Pixels>,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let area = page_menu(app.view.page()).unwrap_or(Area::Menu);
    let parts = app.layouts.active().content.visible(area);
    let chip = add_chip(app, Zone::Area(area), cx);
    let rows = parts.len().max(1) + usize::from(chip.is_some());
    let height = rows as f32 * 32.0 + 40.0;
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
                .child("Empty. Use + to bring items back."),
        );
    }
    for spec in parts {
        content = content.child(
            editable(app, spec, Flow::Column, spec.label.into_any_element(), cx).h(px(30.0)),
        );
    }
    content = content.children(chip);
    popup(at, height, viewport, content, cx)
}

/// A device being dragged.
#[derive(Clone)]
struct DraggedDevice {
    index: usize,
    title: String,
}

impl Render for DraggedDevice {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        drag_chip(self.title.clone())
    }
}

/// A device in Customize mode: open, drag, or remove it.
pub(crate) fn editable_device(
    app: &SpikeApp,
    index: usize,
    device: &Device,
    flow: Flow,
    body: AnyElement,
    cx: &mut Context<SpikeApp>,
) -> gpui::Stateful<gpui::Div> {
    let state = app.customize.as_ref();
    let selected = state.is_some_and(|state| state.focus == Some(Focus::Device(index)));
    let drop = state
        .and_then(|state| state.device_drop)
        .filter(|(target, _)| *target == index);
    let title = device.item.title.clone();
    let remove = div()
        .id(("device-remove", index))
        .absolute()
        .top(px(2.0))
        .right(px(2.0))
        .flex()
        .items_center()
        .justify_center()
        .size(px(18.0))
        .rounded_sm()
        .bg(rgb(0x2c4f72))
        .text_color(rgb(0xdbeafe))
        .cursor_pointer()
        .aria_label(format!("Remove {title}"))
        .hover(|s| s.bg(rgb(0x844545)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.remove_device(index, cx);
            }),
        )
        .child("×");
    div()
        .id(("device-part", index))
        .relative()
        .border_1()
        .border_dashed()
        .border_color(rgb(if selected { 0xdbeafe } else { 0x4c7fb8 }))
        .cursor_grab()
        .aria_label(format!("{title}, device {}", index + 1))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                this.commit_name(cx);
                if let Some(state) = &mut this.customize {
                    state.focus = Some(Focus::Device(index));
                }
                cx.notify();
            }),
        )
        .on_drag(DraggedDevice { index, title }, |dragged, _, _, cx| {
            cx.new(|_| dragged.clone())
        })
        .on_drag_move(
            cx.listener(move |this, event: &DragMoveEvent<DraggedDevice>, _, cx| {
                let position = event.event.position;
                let Some(state) = &mut this.customize else {
                    return;
                };
                let next = if event.bounds.contains(&position) {
                    Some((index, flow.is_after(position, event.bounds.center())))
                } else if state.device_drop.is_some_and(|(target, _)| target == index) {
                    None
                } else {
                    return;
                };
                if state.device_drop != next {
                    state.device_drop = next;
                    cx.notify();
                }
            }),
        )
        .on_drop(cx.listener(|this, dragged: &DraggedDevice, _, cx| {
            let target = this
                .customize
                .as_mut()
                .and_then(|state| state.device_drop.take());
            if let Some((target, after)) = target {
                this.move_device(dragged.index, drop_index(dragged.index, target, after), cx);
            }
            cx.notify();
        }))
        .child(body)
        .child(remove)
        .children(drop.map(|(_, after)| flow.drop_line(after)))
        .children(keep_in_view(app, Focus::Device(index)))
        .child(device_spot(app, index))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, event: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.open_zone_menu(Zone::Devices, None, event.position, cx);
            }),
        )
}

pub(crate) fn device_spot(app: &SpikeApp, index: usize) -> AnyElement {
    spot(app, Focus::Device(index))
}

/// Right-click menu of a part: hide it, or add something in its place.
pub(crate) fn with_part_menu(
    app: &SpikeApp,
    area: Area,
    id: &'static str,
    element: gpui::Div,
    cx: &mut Context<SpikeApp>,
) -> gpui::Div {
    element
        .relative()
        .child(spot(app, Focus::Part(area, id)))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                // A part inside this one may have opened its own menu.
                if !this.popup_open() {
                    this.open_part_menu(area, id, event, cx);
                }
            }),
        )
}

/// Right-click menu of the free space in a zone: add something there.
pub(crate) fn with_zone_menu<E: InteractiveElement>(
    element: E,
    zone: Zone,
    cx: &mut Context<SpikeApp>,
) -> E {
    element.on_mouse_down(
        MouseButton::Right,
        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
            if !this.popup_open() {
                this.open_zone_menu(zone, None, event.position, cx);
            }
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::size;
    use tm_core::{own_part_id, set_own_part};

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
    fn only_hidden_parts_can_be_added() {
        let mut set = LayoutSet::built_ins();
        set.switch("simple");
        let offered = |area: Area| {
            let place = place(Page::Processes);
            addable_parts(&set.active().content, &place, Zone::Area(area))
        };
        // Simple hides no menu items, but a command can always be added.
        assert_eq!(offered(Area::Menu)[0].1, [Addable::NewCommand(Area::Menu)]);
        let columns = offered(Area::Columns);
        assert_eq!(columns[0].0, "Columns");
        assert!(columns[0].1.iter().all(|choice| choice.label() != "CPU"));
        assert_eq!(offered(Area::Tabs)[0].1.len(), 4);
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

    /// A page in a wide window; Performance shows a disk among five devices.
    fn place(page: Page) -> Place {
        let performance = page == Page::Performance;
        Place {
            page: Some(page),
            shape: wide(),
            kind: performance.then_some(DeviceKind::Disk),
            scope: Scope::Shared,
            devices: if performance { 5 } else { 0 },
            more_devices: false,
        }
    }

    #[test]
    fn everything_on_a_device_page_can_be_reached() {
        let set = LayoutSet::built_ins();
        let content = &set.active().content;
        for kind in DeviceKind::ALL {
            let place = Place {
                kind: Some(kind),
                ..place(Page::Performance)
            };
            let order = focus_order(&set, &place, false);
            for area in kind.areas() {
                for part in content.visible(area) {
                    assert!(order.contains(&Focus::Part(area, part.id)), "{kind:?}");
                }
            }
            assert!(order.contains(&Focus::ListSide) && order.contains(&Focus::GraphSize));
            assert_eq!(order.contains(&Focus::Scope), has_scope(kind));
            assert_eq!(order.last(), Some(&Focus::Device(4)));
        }
        let processes = focus_order(&set, &place(Page::Processes), false);
        assert!(!processes.contains(&Focus::ListSide));
    }

    #[test]
    fn add_offers_what_this_device_hides() {
        let mut set = LayoutSet::built_ins();
        let only = Scope::Device("disk:A".to_string());
        let area = Area::Numbers(DeviceKind::Disk);
        set.hide_in(&only, area, "model").unwrap();
        let offered = |scope: Scope| {
            let place = Place {
                scope,
                ..place(Page::Performance)
            };
            addable_parts(&set.active().content, &place, Zone::Area(area)).len()
        };
        assert_eq!(offered(only), 1);
        assert_eq!(offered(Scope::Shared), 0);
    }

    #[test]
    fn own_commands_can_be_added_where_they_are_not_shown() {
        set_own_part("one", "Zip it");
        let mut set = LayoutSet::built_ins();
        let offered = |set: &LayoutSet, area: Area| {
            addable_parts(
                &set.active().content,
                &place(Page::Processes),
                Zone::of(area),
            )
            .into_iter()
            .flat_map(|(_, parts)| parts)
            .any(|part| part.label() == "Zip it")
        };
        assert!(offered(&set, Area::Toolbar) && offered(&set, Area::Menu));
        assert!(!offered(&set, Area::Columns));
        set.show(Area::Menu, &own_part_id("one"));
        assert!(offered(&set, Area::Toolbar) && !offered(&set, Area::Menu));
    }

    #[test]
    fn hidden_devices_and_kinds_can_be_added_back() {
        let device = |id: &str, kind| {
            let reference = DeviceRef {
                id: id.to_string(),
                kind,
                extra: false,
            };
            (reference, id.to_string())
        };
        let present = vec![
            device("cpu", DeviceKind::Cpu),
            device("disk:A", DeviceKind::Disk),
        ];
        let mut setup = PerformanceSetup::default();
        assert!(addable_devices(&setup, present.clone()).is_empty());
        setup.hidden_kinds.insert(DeviceKind::Disk);
        let labels: Vec<String> = addable_devices(&setup, present)
            .iter()
            .map(Addable::label)
            .collect();
        assert_eq!(labels, ["All disks", "disk:A"]);
    }

    fn wide() -> BarShape {
        BarShape::new(TabBar::default(), 1280.0)
    }

    #[test]
    fn parts_without_room_are_skipped_by_the_keyboard() {
        let content = LayoutSet::built_ins().active().content.clone();
        let small = BarShape::new(TabBar::default(), 840.0);
        let extras = |shape| -> Vec<&str> {
            part_order(
                &content,
                &Place {
                    shape,
                    ..place(Page::Services)
                },
            )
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
            let parts = part_order(content, &place(page));
            assert_eq!(parts.len(), visible, "{page:?}");
            let order = focus_order(&set, &place(page), false);
            for (area, id) in parts {
                assert!(order.contains(&Focus::Part(area, id)));
            }
            assert_eq!(order[0], Focus::Name);
            assert!(!order.contains(&Focus::Undo));
            assert!(focus_order(&set, &place(page), true).contains(&Focus::Undo));
        }
    }

    #[test]
    fn each_zone_offers_only_what_belongs_there() {
        let mut set = LayoutSet::built_ins();
        set.hide(Area::DetailsColumns, "path").unwrap();
        set.hide(Area::ServicesToolbar, "stop").unwrap();
        set.hide(Area::Tabs, "services").unwrap();
        set.hide(Area::Bar, "logo").unwrap();
        let content = &set.active().content;
        let listed = |page: Page, area: Area| -> Vec<&str> {
            addable_parts(content, &place(page), Zone::Area(area))
                .into_iter()
                .flat_map(|(_, parts)| parts)
                .map(|choice| match choice {
                    Addable::Part(part) => part.id,
                    Addable::NewCommand(_) => "new command",
                    other => panic!("{other:?}"),
                })
                .collect()
        };
        assert_eq!(listed(Page::Details, Area::DetailsColumns), ["path"]);
        assert_eq!(listed(Page::Details, Area::DetailsToolbar), ["new command"]);
        assert_eq!(listed(Page::Services, Area::ServicesToolbar), ["stop"]);
        assert_eq!(listed(Page::Services, Area::Tabs), ["services", "logo"]);
        // Areas of another page are not on screen.
        assert!(listed(Page::Processes, Area::DetailsColumns).is_empty());
    }

    #[test]
    fn a_plus_follows_the_parts_of_each_zone_with_something_hidden() {
        let mut set = LayoutSet::built_ins();
        set.hide(Area::ServicesToolbar, "stop").unwrap();
        set.hide(Area::Tabs, "details").unwrap();
        let order = focus_order(&set, &place(Page::Services), false);
        let position = |focus: Focus| order.iter().position(|other| *other == focus);
        let toolbar = position(Focus::AddTo(Zone::Area(Area::ServicesToolbar))).unwrap();
        assert_eq!(
            order[toolbar - 1],
            Focus::Part(Area::ServicesToolbar, "open")
        );
        assert!(position(Focus::AddTo(Zone::Area(Area::Tabs))).is_some());
        assert_eq!(
            position(Focus::AddTo(Zone::Area(Area::ServicesColumns))),
            None
        );
    }

    #[test]
    fn no_plus_for_graphs_that_are_not_on_screen() {
        let mut set = LayoutSet::built_ins();
        let place = place(Page::Performance);
        let zone = Zone::Area(Area::Graphs(DeviceKind::Disk));
        set.hide(Area::Graphs(DeviceKind::Disk), "read").unwrap();
        assert!(has_add_chip(&set.active().content, &place, zone));
        set.hide(Area::Sections(DeviceKind::Disk), "extra_graphs")
            .unwrap();
        assert!(!has_add_chip(&set.active().content, &place, zone));
        let more = Place {
            more_devices: true,
            ..place
        };
        assert_eq!(
            focus_order(&set, &more, false).last(),
            Some(&Focus::AddTo(Zone::Devices))
        );
    }

    fn spot_at(x: f32, y: f32, width: f32, height: f32) -> Option<Bounds<Pixels>> {
        Some(Bounds::new(
            point(px(x), px(y)),
            size(px(width), px(height)),
        ))
    }

    #[test]
    fn a_click_adds_between_the_parts_around_it() {
        let at = |x: f32, y: f32| point(px(x), px(y));
        let row = [
            spot_at(100.0, 10.0, 50.0, 30.0),
            spot_at(160.0, 10.0, 50.0, 30.0),
            spot_at(400.0, 10.0, 50.0, 30.0),
        ];
        assert_eq!(insert_index(&row, at(90.0, 20.0)), 0);
        // On a part: before or after it, by half.
        assert_eq!(insert_index(&row, at(165.0, 20.0)), 1);
        assert_eq!(insert_index(&row, at(205.0, 20.0)), 2);
        // In the gap, and above or below the buttons.
        assert_eq!(insert_index(&row, at(300.0, 2.0)), 2);
        assert_eq!(insert_index(&row, at(300.0, 60.0)), 2);
        assert_eq!(insert_index(&row, at(900.0, 20.0)), 3);
        assert_eq!(insert_index(&[], at(1.0, 1.0)), 0);
    }

    #[test]
    fn a_click_finds_its_place_in_stacks_and_wrapped_rows() {
        let at = |x: f32, y: f32| point(px(x), px(y));
        let stack = [
            spot_at(0.0, 0.0, 200.0, 40.0),
            spot_at(0.0, 50.0, 200.0, 40.0),
        ];
        assert_eq!(insert_index(&stack, at(190.0, 5.0)), 0);
        assert_eq!(insert_index(&stack, at(10.0, 35.0)), 1);
        assert_eq!(insert_index(&stack, at(10.0, 300.0)), 2);
        let wrapped = [
            spot_at(0.0, 0.0, 50.0, 30.0),
            spot_at(60.0, 0.0, 50.0, 30.0),
            spot_at(0.0, 40.0, 50.0, 30.0),
        ];
        assert_eq!(insert_index(&wrapped, at(200.0, 10.0)), 2);
        assert_eq!(insert_index(&wrapped, at(5.0, 50.0)), 2);
        assert_eq!(insert_index(&wrapped, at(200.0, 50.0)), 3);
        // A part that is not drawn right now is skipped.
        assert_eq!(insert_index(&[None, wrapped[0]], at(200.0, 10.0)), 2);
    }

    #[test]
    fn something_added_lands_where_it_was_clicked() {
        let mut set = LayoutSet::built_ins();
        set.hide(Area::Toolbar, "search").unwrap();
        let search = Addable::Part(part(Area::Toolbar, "search").unwrap());
        let ids = |set: &LayoutSet| -> Vec<&str> {
            let content = &set.active().content;
            content
                .visible(Area::Toolbar)
                .iter()
                .map(|p| p.id)
                .collect()
        };
        let mut at_two = set.clone();
        put(&mut at_two, &search, &Scope::Shared, Some(2), &[]);
        assert_eq!(ids(&at_two)[2], "search");
        put(&mut set, &search, &Scope::Shared, None, &[]);
        assert_eq!(ids(&set).last(), Some(&"search"));
    }

    #[test]
    fn focus_wraps_and_survives_a_removed_part() {
        let order = [Focus::Name, Focus::Side, Focus::Done];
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
