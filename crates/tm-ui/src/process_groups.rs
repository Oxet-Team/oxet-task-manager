//! Headings, groups and the tree of the Processes table: which rows there are,
//! opening and closing them, and the Group by menu.

use std::collections::{BTreeSet, HashSet};

use gpui::{
    AnyElement, Context, Entity, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Pixels, Point, ScrollStrategy, Styled, Window, div, px,
};
use tm_core::{
    Area, GroupBy, LayoutSet, ProcessKey, ProcessSnapshot, ProcessSort, ProcessTarget, Section,
    TreeRow, build_process_groups, filter_processes, part, sections, tree_rows,
};

use crate::customize::{Zone, customize_row, popup, popup_row};
use crate::process_table::process_sort;
use crate::search_box::SearchField;
use crate::theme::{MENU_LIT, rgb};
use crate::{
    DIM, FlatProcess, FlatRow, MUTED, RowKind, SELECTED_BG, SpikeApp, TABLE_BG, TEXT, View,
    process_targets,
};

const PART: &str = "group_by";

/// Everything that decides the rows.
pub(crate) struct RowSource<'a> {
    pub processes: &'a [ProcessSnapshot],
    pub sort: ProcessSort,
    pub by: GroupBy,
    /// What a search found, while there is one. It opens everything.
    pub found: Option<HashSet<ProcessKey>>,
    pub closed_headings: Option<&'a BTreeSet<String>>,
    /// Groups start closed, and a tree starts open.
    pub open_groups: &'a HashSet<ProcessKey>,
    pub closed_branches: &'a HashSet<ProcessKey>,
}

/// Rows from top to bottom, without their icons.
pub(crate) fn rows(source: &RowSource) -> Vec<FlatRow> {
    if source.by == GroupBy::StartedBy {
        return tree_rows(
            source.processes,
            source.sort,
            source.closed_branches,
            source.found.as_ref(),
        )
        .into_iter()
        .map(branch)
        .collect();
    }
    let groups = build_process_groups(source.processes, source.sort);
    let mut rows = Vec::new();
    for section in sections(groups, source.by) {
        add_section(&mut rows, section, source);
    }
    rows
}

/// Each program as one row, with everything that belongs to it.
pub(crate) fn programs(processes: &[ProcessSnapshot]) -> Vec<FlatProcess> {
    let rows = rows(&RowSource {
        processes,
        sort: ProcessSort::default(),
        by: GroupBy::Nothing,
        found: None,
        closed_headings: None,
        open_groups: &HashSet::new(),
        closed_branches: &HashSet::new(),
    });
    let programs = rows.into_iter().filter_map(|row| match row.kind {
        RowKind::Process(data) => Some(data),
        RowKind::Section { .. } => None,
    });
    programs.collect()
}

/// What has to be open to see a process: a heading, and what it is below.
fn way_to(source: &RowSource, key: ProcessKey) -> (Option<String>, Vec<ProcessKey>) {
    let rows = rows(&RowSource {
        found: Some(HashSet::from([key])),
        ..*source
    });
    let heading = rows
        .iter()
        .find_map(|row| row.heading())
        .map(str::to_string);
    let mut above = Vec::new();
    let mut at = key;
    while let Some(parent) = rows
        .iter()
        .find(|row| row.is(at))
        .and_then(|row| row.process()?.parent)
        .filter(|parent| !above.contains(parent))
    {
        above.push(parent);
        at = parent;
    }
    (heading, above)
}

/// A row of the tree stands for one process only, so ending it never ends
/// what it started.
fn branch(row: TreeRow) -> FlatRow {
    FlatRow {
        kind: RowKind::Process(FlatProcess {
            group_root: row.process.key,
            group_size: 1,
            is_root: true,
            depth: row.depth,
            parent: row.parent,
            has_children: row.has_children,
            expanded: row.open,
            targets: process_targets(&[&row.process]),
            process: row.process,
            icon: None,
        }),
    }
}

fn add_section(rows: &mut Vec<FlatRow>, section: Section, source: &RowSource) {
    let mut groups = section.groups;
    if let Some(found) = &source.found {
        groups.retain(|group| {
            group
                .members
                .iter()
                .any(|member| found.contains(&member.key))
        });
    }
    if groups.is_empty() {
        return;
    }
    let searching = source.found.is_some();
    let has_heading = section.title.is_some();
    if let Some(title) = section.title {
        let closed = source
            .closed_headings
            .is_some_and(|closed| closed.contains(&section.id));
        let open = searching || !closed;
        rows.push(FlatRow {
            kind: RowKind::Section {
                id: section.id,
                title: format!("{title} ({})", groups.len()),
                open,
            },
        });
        if !open {
            return;
        }
    }
    let base_depth = usize::from(has_heading);
    for group in groups {
        let has_children = group.members.len() > 1;
        let expanded = has_children && (searching || source.open_groups.contains(&group.root));
        let row = |process: ProcessSnapshot, targets: Vec<ProcessTarget>, is_root: bool| FlatRow {
            kind: RowKind::Process(FlatProcess {
                process,
                group_root: group.root,
                group_size: group.members.len(),
                is_root,
                depth: base_depth + usize::from(!is_root),
                parent: (!is_root).then_some(group.root),
                has_children: is_root && has_children,
                expanded: is_root && expanded,
                targets,
                icon: None,
            }),
        };
        let members: Vec<&ProcessSnapshot> = group.members.iter().collect();
        rows.push(row(
            group.aggregate.clone(),
            process_targets(&members),
            true,
        ));
        if expanded {
            for child in &group.members[1..] {
                rows.push(row(child.clone(), process_targets(&[child]), false));
            }
        }
    }
}

/// The Group by menu. `row` is the choice the arrow keys are on.
#[derive(Clone, Copy)]
pub(crate) struct GroupMenu {
    at: Point<Pixels>,
    row: Option<usize>,
}

/// Headings offer Group by unless someone hid it. A layout that was changed
/// before Group by existed does not have it yet, which is not the same.
fn offers_group_by(layouts: &LayoutSet) -> bool {
    layouts.active().content.shows(Area::Menu, PART) || is_new(layouts)
}

fn is_new(layouts: &LayoutSet) -> bool {
    layouts
        .new_parts()
        .iter()
        .any(|part| part.area == Area::Menu && part.id == PART)
}

/// Change the grouping of the open layout. Someone who used it has it in the
/// menu of every process from then on, because not every grouping has headings.
fn choose(layouts: &mut LayoutSet, by: GroupBy) {
    if is_new(layouts) {
        layouts.show(Area::Menu, PART);
    }
    layouts.set_group_by(by);
}

impl SpikeApp {
    pub(crate) fn group_by(&self) -> GroupBy {
        self.layouts.active().content.group_by
    }

    pub(crate) fn rebuild_rows(&mut self) {
        let query = self.query.text();
        let found = (!query.trim().is_empty()).then(|| {
            filter_processes(&self.processes, query)
                .iter()
                .map(|process| process.key)
                .collect()
        });
        let layout = self.layouts.active();
        let mut rows = rows(&RowSource {
            processes: &self.processes,
            sort: process_sort(&layout.content),
            by: layout.content.group_by,
            found,
            closed_headings: self.preferences.closed_headings.get(&layout.id),
            open_groups: &self.expanded,
            closed_branches: &self.closed_branches,
        });
        for row in &mut rows {
            if let RowKind::Process(data) = &mut row.kind {
                data.icon = self.resolve_icon(data.process.executable_path.as_deref());
            }
        }
        self.rows = rows;
        if let Some(selected) = self.selected
            && !self.rows.iter().any(|row| row.is(selected))
        {
            self.selected = None;
        }
        if let Some(id) = &self.selected_heading
            && (self.selected.is_some() || !self.rows.iter().any(|row| row.heading() == Some(id)))
        {
            self.selected_heading = None;
        }
        if let Some(menu) = &self.menu {
            let key = self.selected.unwrap_or(menu.group_root);
            if !self.rows.iter().any(|row| row.is(key)) {
                self.menu = None;
            }
        }
    }

    /// Whether what is below a row is shown when nobody searches.
    pub(crate) fn is_open(&self, key: ProcessKey) -> bool {
        if self.group_by() == GroupBy::StartedBy {
            !self.closed_branches.contains(&key)
        } else {
            self.expanded.contains(&key)
        }
    }

    /// Open or close what is below a process.
    pub(crate) fn toggle_group(&mut self, root: ProcessKey, cx: &mut Context<Self>) {
        let changed = if self.group_by() == GroupBy::StartedBy {
            &mut self.closed_branches
        } else {
            &mut self.expanded
        };
        if !changed.remove(&root) {
            changed.insert(root);
        }
        self.rebuild_rows();
        cx.notify();
    }

    fn toggle_heading(&mut self, id: &str, cx: &mut Context<Self>) {
        let layout = self.layouts.active().id.clone();
        let closed = self.preferences.closed_headings.entry(layout).or_default();
        if !closed.remove(id) {
            closed.insert(id.to_string());
        }
        self.rebuild_rows();
        self.persist_preferences(cx);
        cx.notify();
    }

    pub(crate) fn open_all_headings(&mut self) {
        let layout = &self.layouts.active().id;
        self.preferences.closed_headings.remove(layout);
    }

    pub(crate) fn select_process(&mut self, key: ProcessKey) {
        self.selected = Some(key);
        self.selected_heading = None;
        self.set_search_focus(SearchField::Processes, false);
    }

    /// Open Processes with a process selected and in sight.
    pub(crate) fn show_in_processes(
        &mut self,
        key: ProcessKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.query.clear();
        self.set_view(View::Processes, window, cx);
        let layout = self.layouts.active();
        let by = layout.content.group_by;
        let (heading, above) = way_to(
            &RowSource {
                processes: &self.processes,
                sort: process_sort(&layout.content),
                by,
                found: None,
                closed_headings: None,
                open_groups: &self.expanded,
                closed_branches: &self.closed_branches,
            },
            key,
        );
        let closed = self.preferences.closed_headings.get_mut(&layout.id);
        if let Some(heading) = heading
            && closed.is_some_and(|closed| closed.remove(&heading))
        {
            self.persist_preferences(cx);
        }
        for parent in above {
            if by == GroupBy::StartedBy {
                self.closed_branches.remove(&parent);
            } else {
                self.expanded.insert(parent);
            }
        }
        self.rebuild_rows();
        if let Some(index) = self.rows.iter().position(|row| row.is(key)) {
            self.select_row(index, cx);
            self.followed = Some(key);
            // The list keeps sorting itself, so leave room above and below.
            self.list_scroll
                .scroll_to_item(index, ScrollStrategy::Center);
        }
    }

    fn select_row(&mut self, index: usize, cx: &mut Context<Self>) {
        match self.rows.get(index).map(|row| &row.kind) {
            Some(RowKind::Process(data)) => {
                let key = data.process.key;
                self.select_process(key);
            }
            Some(RowKind::Section { id, .. }) => {
                self.selected_heading = Some(id.clone());
                self.selected = None;
                self.set_search_focus(SearchField::Processes, false);
            }
            None => return,
        }
        self.list_scroll
            .scroll_to_item(index, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn selected_index(&self) -> Option<usize> {
        self.rows.iter().position(|row| match self.selected {
            Some(key) => row.is(key),
            None => row.heading().is_some() && row.heading() == self.selected_heading.as_deref(),
        })
    }

    pub(crate) fn select_process_row(
        &mut self,
        offset: isize,
        absolute: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        if let Some(index) = next_row(&self.rows, self.selected_index(), offset, absolute) {
            self.select_row(index, cx);
        }
    }

    /// Enter: open or close the selected row.
    pub(crate) fn toggle_selected_group(&mut self, cx: &mut Context<Self>) {
        // A search keeps everything open.
        if !self.query.text().trim().is_empty() {
            return;
        }
        let Some(row) = self.selected_index().map(|index| self.rows[index].clone()) else {
            return;
        };
        match row.kind {
            RowKind::Section { id, .. } => self.toggle_heading(&id, cx),
            RowKind::Process(data) if data.has_children => {
                self.toggle_group(data.process.key, cx);
            }
            RowKind::Process(_) => {}
        }
    }

    /// Left and Right, as in File Explorer.
    pub(crate) fn step_row(&mut self, inward: bool, cx: &mut Context<Self>) {
        let Some(index) = self.selected_index() else {
            return;
        };
        let searching = !self.query.text().trim().is_empty();
        match step(&self.rows, index, inward, searching) {
            Step::Toggle => self.toggle_selected_group(cx),
            Step::Select(index) => self.select_row(index, cx),
            Step::Stay => {}
        }
    }

    pub(crate) fn open_group_menu(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.menu = None;
        self.group_menu = Some(GroupMenu { at, row: None });
        cx.notify();
    }

    pub(crate) fn set_group_by(&mut self, by: GroupBy, cx: &mut Context<Self>) {
        self.group_menu = None;
        self.menu = None;
        self.update_layouts(cx, |layouts| choose(layouts, by));
        // Keep the selected process in sight. It moved to another heading.
        let index = self.selected_index().unwrap_or(0);
        self.list_scroll
            .scroll_to_item(index, ScrollStrategy::Nearest);
    }

    /// Keys while the Group by menu is open.
    pub(crate) fn handle_group_menu_key(&mut self, key: &str, cx: &mut Context<Self>) {
        let by = self.group_by();
        let Some(menu) = &mut self.group_menu else {
            return;
        };
        match key {
            "down" | "up" => menu.row = Some(next_group(menu.row, by, key == "down")),
            "enter" => {
                let by = menu.row.map_or(by, |row| GroupBy::ALL[row]);
                self.set_group_by(by, cx);
            }
            "escape" => self.group_menu = None,
            _ => return,
        }
        cx.notify();
    }
}

/// The choice after a key press, starting at the current one.
pub(crate) fn next_group(row: Option<usize>, by: GroupBy, down: bool) -> usize {
    let count = GroupBy::ALL.len();
    let now = row
        .or_else(|| GroupBy::ALL.iter().position(|choice| *choice == by))
        .unwrap_or(0);
    (now + if down { 1 } else { count - 1 }) % count
}

/// Row to select next. The first press of an arrow key goes to a process and
/// not to the heading above it.
fn next_row(
    rows: &[FlatRow],
    current: Option<usize>,
    offset: isize,
    absolute: Option<usize>,
) -> Option<usize> {
    let last = rows.len().checked_sub(1)?;
    Some(match (absolute, current) {
        (Some(index), _) => index.min(last),
        (None, Some(current)) => current.saturating_add_signed(offset).min(last),
        (None, None) if offset < 0 => last,
        (None, None) => rows
            .iter()
            .position(|row| row.process().is_some())
            .unwrap_or(0),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Toggle,
    Select(usize),
    Stay,
}

/// Right opens a row and then goes in, Left closes it and then goes out. A
/// search keeps everything open, so there is nothing to close then.
fn step(rows: &[FlatRow], index: usize, inward: bool, searching: bool) -> Step {
    let (can_open, open) = match &rows[index].kind {
        RowKind::Section { open, .. } => (true, *open),
        RowKind::Process(data) => (data.has_children, data.expanded),
    };
    if inward {
        return match (can_open, open) {
            (true, false) => Step::Toggle,
            (true, true) if index + 1 < rows.len() => Step::Select(index + 1),
            _ => Step::Stay,
        };
    }
    if open && !searching {
        return Step::Toggle;
    }
    let above = rows[..index]
        .iter()
        .rposition(|row| match &rows[index].kind {
            RowKind::Section { .. } => false,
            RowKind::Process(data) => match data.parent {
                Some(parent) => row.is(parent),
                None => row.heading().is_some(),
            },
        });
    above.map_or(Step::Stay, Step::Select)
}

pub(crate) fn render_heading(
    app: &SpikeApp,
    index: usize,
    id: String,
    title: String,
    open: bool,
    cx: &mut Context<SpikeApp>,
) -> AnyElement {
    let selected = app.selected_heading.as_deref() == Some(id.as_str());
    let mut heading = div()
        .id(("sec", index))
        .flex()
        .items_center()
        .w_full()
        .h(px(32.0))
        .px_3()
        .bg(rgb(if selected { SELECTED_BG } else { TABLE_BG }))
        .text_color(rgb(TEXT))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                if this.customizing() {
                    return;
                }
                this.selected = None;
                this.selected_heading = Some(id.clone());
                this.set_search_focus(SearchField::Processes, false);
                // A search keeps every heading open.
                if this.query.text().trim().is_empty() {
                    this.toggle_heading(&id, cx);
                }
                cx.notify();
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                if this.popup_open() {
                    return;
                }
                if !this.customizing() && offers_group_by(&this.layouts) {
                    this.open_group_menu(event.position, cx);
                } else {
                    this.open_zone_menu(Zone::Area(Area::Columns), None, event.position, cx);
                }
            }),
        )
        .child(arrow(open))
        .child(
            div()
                .ml(px(6.0))
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .child(title),
        );
    if !selected && !app.customizing() {
        heading = heading.hover(|style| style.bg(rgb(0x26282b)));
    }
    heading.into_any_element()
}

/// Shows whether something is open.
pub(crate) fn arrow(open: bool) -> gpui::Div {
    div()
        .w(px(16.0))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .text_color(rgb(MUTED))
        .child(if open { "▾" } else { "▸" })
}

/// Arrow of a row in the tree. Only the arrow opens and closes there, so that
/// selecting a program does not hide everything it started.
pub(crate) fn tree_arrow(
    key: ProcessKey,
    open: bool,
    app: Entity<SpikeApp>,
) -> gpui::Stateful<gpui::Div> {
    arrow(open)
        .id(("tree-arrow", key.pid as usize))
        .h_full()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
            app.update(cx, |this, cx| {
                if !this.customizing() {
                    this.select_process(key);
                    this.toggle_group(key, cx);
                }
            });
            cx.stop_propagation();
        })
}

/// A row for each way to group.
pub(crate) fn group_rows(
    app: &SpikeApp,
    lit: Option<usize>,
    cx: &mut Context<SpikeApp>,
) -> Vec<AnyElement> {
    let row = |(index, by): (usize, GroupBy)| {
        let mut row = popup_row(("group-by", index))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.set_group_by(by, cx);
                    cx.stop_propagation();
                }),
            )
            .child(by.label())
            .children((app.group_by() == by).then_some("✓"));
        if lit == Some(index) {
            row = row.bg(rgb(MENU_LIT));
        }
        row.into_any_element()
    };
    GroupBy::ALL.into_iter().enumerate().map(row).collect()
}

pub(crate) fn group_menu(
    app: &SpikeApp,
    viewport: gpui::Size<Pixels>,
    cx: &mut Context<SpikeApp>,
) -> Option<AnyElement> {
    let menu = app.group_menu?;
    let title = part(Area::Menu, PART).map_or("", |part| part.label);
    let content = div()
        .id("group-menu")
        .child(
            div()
                .px_3()
                .py_1()
                .text_xs()
                .text_color(rgb(DIM))
                .child(title),
        )
        .children(group_rows(app, menu.row, cx))
        .child(div().h(px(1.0)).w_full().bg(rgb(0x3a3a3a)).my_1())
        .child(customize_row(app, cx));
    let height = 30.0 * (GroupBy::ALL.len() + 1) as f32 + 44.0;
    Some(popup(menu.at, height, viewport, content, cx))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process_table::tests::process;

    fn key(pid: u32) -> ProcessKey {
        ProcessKey {
            pid,
            start_time_100ns: u64::from(pid),
        }
    }

    /// 1 started 2 and 3, which have its name, and 4, which has not.
    fn browser() -> Vec<ProcessSnapshot> {
        let mut main = process(1, 0);
        main.has_window = true;
        let mut other = process(4, 1);
        other.name = "helper.exe".to_string();
        other.description = Some("Helper".to_string());
        vec![main, process(2, 1), process(3, 1), other]
    }

    #[derive(Default)]
    struct Setup {
        by: GroupBy,
        found: Option<Vec<u32>>,
        closed_headings: BTreeSet<String>,
        open_groups: HashSet<ProcessKey>,
        closed_branches: HashSet<ProcessKey>,
    }

    impl Setup {
        fn by(by: GroupBy) -> Self {
            Self {
                by,
                ..Self::default()
            }
        }

        fn rows(&self) -> Vec<FlatRow> {
            rows(&RowSource {
                processes: &browser(),
                sort: ProcessSort::default(),
                by: self.by,
                found: self
                    .found
                    .as_ref()
                    .map(|found| found.iter().map(|pid| key(*pid)).collect()),
                closed_headings: Some(&self.closed_headings),
                open_groups: &self.open_groups,
                closed_branches: &self.closed_branches,
            })
        }

        /// Headings by title, processes by "depth:PID".
        fn shape(&self) -> Vec<String> {
            self.rows()
                .iter()
                .map(|row| match &row.kind {
                    RowKind::Section { title, .. } => title.clone(),
                    RowKind::Process(data) => format!("{}:{}", data.depth, data.process.key.pid),
                })
                .collect()
        }
    }

    #[test]
    fn a_closed_heading_keeps_its_count() {
        let mut setup = Setup::default();
        assert_eq!(
            setup.shape(),
            ["Apps (1)", "1:1", "Background processes (1)", "1:4"]
        );
        setup.closed_headings.insert("type:apps".to_string());
        assert_eq!(
            setup.shape(),
            ["Apps (1)", "Background processes (1)", "1:4"]
        );
        // Closed headings of one grouping do nothing in another.
        setup.by = GroupBy::Name;
        assert_eq!(setup.shape(), ["H (1)", "1:4", "W (1)", "1:1"]);
    }

    #[test]
    fn a_search_opens_everything_until_it_ends() {
        let mut setup = Setup::default();
        setup.closed_headings.insert("type:apps".to_string());
        setup.found = Some(vec![3]);
        assert_eq!(setup.shape(), ["Apps (1)", "1:1", "2:2", "2:3"]);
        setup.found = Some(Vec::new());
        assert!(setup.shape().is_empty());
        setup.found = None;
        assert_eq!(setup.shape()[..2], ["Apps (1)", "Background processes (1)"]);
    }

    #[test]
    fn a_process_can_be_brought_into_sight() {
        let way = |by, pid| {
            let closed_branches = HashSet::from([key(1)]);
            let (heading, above) = way_to(
                &RowSource {
                    processes: &browser(),
                    sort: ProcessSort::default(),
                    by,
                    found: None,
                    closed_headings: None,
                    open_groups: &HashSet::new(),
                    closed_branches: &closed_branches,
                },
                key(pid),
            );
            (heading, above.iter().map(|key| key.pid).collect::<Vec<_>>())
        };
        let apps = || Some("type:apps".to_string());
        assert_eq!(way(GroupBy::Type, 3), (apps(), vec![1]));
        assert_eq!(way(GroupBy::Type, 1), (apps(), vec![]));
        assert_eq!(way(GroupBy::StartedBy, 4), (None, vec![1]));
        // It has ended.
        assert_eq!(way(GroupBy::Type, 99), (None, vec![]));
    }

    #[test]
    fn one_list_has_no_headings() {
        let mut setup = Setup::by(GroupBy::Nothing);
        assert_eq!(setup.shape(), ["0:1", "0:4"]);
        setup.open_groups.insert(key(1));
        assert_eq!(setup.shape(), ["0:1", "1:2", "1:3", "0:4"]);
    }

    #[test]
    fn publisher_headings_indent_rows_and_children() {
        let mut setup = Setup::by(GroupBy::Publisher);
        assert_eq!(setup.shape(), ["Unknown publisher (2)", "1:1", "1:4"]);
        setup.open_groups.insert(key(1));
        assert_eq!(
            setup.shape(),
            ["Unknown publisher (2)", "1:1", "2:2", "2:3", "1:4"]
        );
    }

    /// The browser's own row stands for all of its processes, but the same row
    /// in the tree must not end what it started.
    #[test]
    fn ending_a_row_of_the_tree_ends_that_process_only() {
        let targets = |rows: &[FlatRow]| -> Vec<usize> {
            rows.iter()
                .filter_map(FlatRow::process)
                .map(|data| data.targets.len())
                .collect()
        };
        assert_eq!(targets(&Setup::default().rows()), [3, 1]);
        let tree = Setup::by(GroupBy::StartedBy);
        assert_eq!(tree.shape(), ["0:1", "1:2", "1:3", "1:4"]);
        for row in tree.rows() {
            let data = row.process().unwrap();
            assert_eq!(data.targets.len(), 1);
            assert_eq!(data.targets[0].key, data.process.key);
        }
    }

    #[test]
    fn branches_start_open_and_groups_start_closed() {
        let mut setup = Setup::by(GroupBy::StartedBy);
        setup.closed_branches.insert(key(1));
        assert_eq!(setup.shape(), ["0:1"]);
        let mut setup = Setup::default();
        setup.open_groups.insert(key(1));
        assert_eq!(setup.shape()[..4], ["Apps (1)", "1:1", "2:2", "2:3"]);
    }

    #[test]
    fn left_and_right_open_close_and_move() {
        let mut setup = Setup::default();
        let rows = setup.rows();
        assert_eq!(step(&rows, 0, false, false), Step::Toggle);
        assert_eq!(step(&rows, 0, true, false), Step::Select(1));
        assert_eq!(step(&rows, 1, true, false), Step::Toggle);
        assert_eq!(step(&rows, 1, false, false), Step::Select(0));
        assert_eq!(step(&rows, 3, true, false), Step::Stay);
        // While searching nothing closes, but Left still goes out.
        assert_eq!(step(&rows, 0, false, true), Step::Stay);

        setup.open_groups.insert(key(1));
        let rows = setup.rows();
        assert_eq!(step(&rows, 3, false, false), Step::Select(1));
        assert_eq!(step(&rows, 1, false, false), Step::Toggle);
        assert_eq!(step(&rows, 1, false, true), Step::Select(0));

        let rows = Setup::by(GroupBy::StartedBy).rows();
        assert_eq!(step(&rows, 3, false, false), Step::Select(0));
        assert_eq!(step(&rows, 3, true, false), Step::Stay);
    }

    #[test]
    fn arrow_keys_reach_headings_and_stay_in_the_list() {
        let rows = Setup::default().rows();
        assert_eq!(next_row(&rows, None, 1, None), Some(1));
        assert_eq!(next_row(&rows, None, -1, None), Some(3));
        assert_eq!(next_row(&rows, Some(1), 1, None), Some(2));
        assert_eq!(next_row(&rows, Some(1), -10, None), Some(0));
        assert_eq!(next_row(&rows, Some(1), 10, None), Some(3));
        assert_eq!(next_row(&rows, Some(1), 0, Some(usize::MAX)), Some(3));
        assert_eq!(next_row(&[], None, 1, None), None);
        // Every heading is closed.
        assert_eq!(next_row(&rows[..1], None, 1, None), Some(0));
    }

    #[test]
    fn an_older_layout_gets_the_menu_item_when_it_is_used() {
        let mut layout = LayoutSet::built_ins().active().clone();
        layout.content.lists.get_mut(&Area::Menu).unwrap().pop();
        layout.edited = true;
        layout.seen = 2;
        let mut layouts = LayoutSet::from_parts(vec![layout], "full", Vec::new()).unwrap();
        assert!(!layouts.active().content.shows(Area::Menu, PART));
        assert!(offers_group_by(&layouts));
        choose(&mut layouts, GroupBy::Nothing);
        assert!(layouts.active().content.shows(Area::Menu, PART));

        // Hidden on purpose, so it stays hidden.
        layouts.hide(Area::Menu, PART).unwrap();
        layouts.mark_parts_seen();
        assert!(!offers_group_by(&layouts));
        choose(&mut layouts, GroupBy::Type);
        assert!(!layouts.active().content.shows(Area::Menu, PART));
    }
}
