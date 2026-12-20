//! WGPUI presentation layer for Oxet Task Manager.
//!
//! Everything that touches `wgpui` lives in this crate. Application code talks
//! to it through [`run`] and plain `tm-core` snapshot/command types.

use std::collections::HashSet;
use std::ops::Range;

use flume::{Receiver, Sender};
use tm_core::{
    ActionResult, AppCommand, ProcessCategory, ProcessKey, ProcessSnapshot, ProcessSort,
    ProcessSortColumn, ProcessTarget, Snapshot, SortDirection, build_process_groups, format_bytes,
    format_disk_rate, format_gpu_percent, format_network_rate, format_percent,
    format_percent_header,
};
use wgpui::{
    App, Application, Bounds, ClipboardItem, Colors, Context, Div, Entity, FocusHandle, FontWeight,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, Pixels, Render, Rgba, SharedString,
    Stateful, TitlebarOptions, Window, WindowBounds, WindowOptions, div, prelude::*, px, rgba,
    size, uniform_list,
};

const COL_STATUS: Pixels = px(118.);
const COL_PUBLISHER: Pixels = px(172.);
const COL_CPU: Pixels = px(66.);
const COL_MEMORY: Pixels = px(92.);
const COL_DISK: Pixels = px(92.);
const COL_NETWORK: Pixels = px(92.);
const COL_GPU: Pixels = px(62.);
const HEADER_HEIGHT: Pixels = px(48.);
const ROW_HEIGHT: Pixels = px(32.);

/// Open the Task Manager window and stream snapshots/actions through it.
pub fn run(
    snapshots: Receiver<Snapshot>,
    commands: Sender<AppCommand>,
    action_results: Receiver<ActionResult>,
) {
    Application::new().run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1320.0), px(820.0)), cx);

        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(1060.0), px(560.0))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Oxet Task Manager".into()),
                    ..Default::default()
                }),
                focus: true,
                ..Default::default()
            },
            |_, cx| cx.new(|cx| TaskManagerApp::new(snapshots, commands, action_results, cx)),
        )
        .expect("failed to open the Oxet Task Manager window");

        cx.activate(true);
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
    });
}

#[derive(Clone)]
struct Notice {
    message: String,
    is_error: bool,
}

#[derive(Clone)]
struct ContextMenuState {
    left: Pixels,
    top: Pixels,
    target_key: ProcessKey,
    group_root: ProcessKey,
    group_has_children: bool,
    group_expanded: bool,
    targets: Vec<ProcessTarget>,
    display_name: String,
    path: Option<String>,
    efficiency_enabled: bool,
    details: String,
}

#[derive(Clone)]
enum ModalState {
    None,
    EndTask {
        label: String,
        targets: Vec<ProcessTarget>,
    },
    RunNewTask {
        input: String,
    },
}

#[derive(Clone)]
struct ProcessRowData {
    process: ProcessSnapshot,
    group_root: ProcessKey,
    group_size: usize,
    is_root: bool,
    has_children: bool,
    expanded: bool,
    targets: Vec<ProcessTarget>,
    depth: usize,
}

#[derive(Clone)]
enum FlatRowKind {
    Section { title: String },
    Process(ProcessRowData),
}

#[derive(Clone)]
struct FlatRow {
    kind: FlatRowKind,
}

impl FlatRow {
    fn section(title: String) -> Self {
        Self {
            kind: FlatRowKind::Section { title },
        }
    }

    fn process_row(data: ProcessRowData) -> Self {
        Self {
            kind: FlatRowKind::Process(data),
        }
    }

    fn process_key(&self) -> Option<ProcessKey> {
        self.process().map(|data| data.process.key)
    }

    fn process(&self) -> Option<&ProcessRowData> {
        match &self.kind {
            FlatRowKind::Section { .. } => None,
            FlatRowKind::Process(data) => Some(data),
        }
    }
}

struct TaskManagerApp {
    snapshot: Option<Snapshot>,
    sort: ProcessSort,
    processes: Vec<ProcessSnapshot>,
    flat_rows: Vec<FlatRow>,
    expanded: HashSet<ProcessKey>,
    selected: Option<ProcessKey>,
    search_query: String,
    search_focus: FocusHandle,
    modal_focus: FocusHandle,
    context_menu: Option<ContextMenuState>,
    modal: ModalState,
    notice: Option<Notice>,
    command_sender: Sender<AppCommand>,
}

impl TaskManagerApp {
    fn new(
        snapshots: Receiver<Snapshot>,
        command_sender: Sender<AppCommand>,
        action_results: Receiver<ActionResult>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.spawn(async move |this, cx| {
            loop {
                let receiver = snapshots.clone();
                let next = cx
                    .background_spawn(async move { receiver.recv_async().await.ok() })
                    .await;

                let Some(snapshot) = next else {
                    break;
                };

                let updated = this.update(cx, |this, cx| {
                    this.apply_snapshot(snapshot);
                    cx.notify();
                });

                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();

        cx.spawn(async move |this, cx| {
            loop {
                let receiver = action_results.clone();
                let next = cx
                    .background_spawn(async move { receiver.recv_async().await.ok() })
                    .await;

                let Some(result) = next else {
                    break;
                };

                let updated = this.update(cx, |this, cx| {
                    this.notice = Some(Notice {
                        message: result.message,
                        is_error: !result.ok,
                    });
                    cx.notify();
                });

                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();

        Self {
            snapshot: None,
            sort: ProcessSort::default(),
            processes: Vec::new(),
            flat_rows: Vec::new(),
            expanded: HashSet::new(),
            selected: None,
            search_query: String::new(),
            search_focus: cx.focus_handle(),
            modal_focus: cx.focus_handle(),
            context_menu: None,
            modal: ModalState::None,
            notice: None,
            command_sender,
        }
    }

    fn apply_snapshot(&mut self, snapshot: Snapshot) {
        self.processes.clear();
        self.processes.extend(snapshot.processes.iter().cloned());
        self.rebuild_view();
        self.snapshot = Some(snapshot);
    }

    fn toggle_sort(&mut self, column: ProcessSortColumn, cx: &mut Context<Self>) {
        self.sort = self.sort.toggled(column);
        self.context_menu = None;
        self.rebuild_view();
        cx.notify();
    }

    fn toggle_group(&mut self, root: ProcessKey, cx: &mut Context<Self>) {
        if !self.expanded.remove(&root) {
            self.expanded.insert(root);
        }
        self.context_menu = None;
        self.rebuild_view();
        cx.notify();
    }

    fn select_row(&mut self, key: ProcessKey, cx: &mut Context<Self>) {
        if self.selected != Some(key) {
            self.selected = Some(key);
            cx.notify();
        }
    }

    fn rebuild_view(&mut self) {
        let groups = build_process_groups(&self.processes, self.sort);
        let query = self.search_query.trim().to_lowercase();
        let searching = !query.is_empty();

        let mut flat = Vec::new();
        for category in ProcessCategory::ALL {
            let mut category_rows = Vec::new();
            let mut group_count = 0usize;

            for group in groups.iter().filter(|group| group.category == category) {
                if searching && !group.members.iter().any(|p| matches_query(p, &query)) {
                    continue;
                }
                group_count += 1;

                let has_children = group.members.len() > 1;
                let expanded = has_children && (searching || self.expanded.contains(&group.root));
                let targets: Vec<ProcessTarget> = group
                    .members
                    .iter()
                    .map(|member| ProcessTarget {
                        key: member.key,
                        name: member.name.clone(),
                        efficiency_mode: member.efficiency_mode,
                    })
                    .collect();

                category_rows.push(FlatRow::process_row(ProcessRowData {
                    process: group.aggregate.clone(),
                    group_root: group.root,
                    group_size: group.members.len(),
                    is_root: true,
                    has_children,
                    expanded,
                    targets,
                    depth: 0,
                }));

                if expanded {
                    for child in group.members.iter().skip(1) {
                        if searching && !matches_query(child, &query) {
                            continue;
                        }
                        category_rows.push(FlatRow::process_row(ProcessRowData {
                            process: child.clone(),
                            group_root: group.root,
                            group_size: group.members.len(),
                            is_root: false,
                            has_children: false,
                            expanded: false,
                            targets: vec![ProcessTarget {
                                key: child.key,
                                name: child.name.clone(),
                                efficiency_mode: child.efficiency_mode,
                            }],
                            depth: 1,
                        }));
                    }
                }
            }

            if group_count > 0 {
                flat.push(FlatRow::section(format!(
                    "{} ({group_count})",
                    category.title()
                )));
                flat.extend(category_rows);
            }
        }

        self.flat_rows = flat;

        if let Some(selected) = self.selected
            && !self
                .flat_rows
                .iter()
                .any(|row| row.process_key() == Some(selected))
        {
            self.selected = None;
        }
        if let Some(menu) = &self.context_menu
            && !self
                .flat_rows
                .iter()
                .any(|row| row.process_key() == Some(menu.target_key))
        {
            self.context_menu = None;
        }
    }

    fn selected_row(&self) -> Option<FlatRow> {
        let key = self.selected?;
        self.flat_rows
            .iter()
            .find(|row| row.process_key() == Some(key))
            .cloned()
    }

    fn on_search_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keystroke = &event.keystroke;
        match keystroke.key.as_str() {
            "escape" => {
                if !self.search_query.is_empty() {
                    self.search_query.clear();
                    self.rebuild_view();
                    cx.notify();
                } else {
                    window.focus(&self.modal_focus, cx);
                }
                return;
            }
            "backspace" => {
                if self.search_query.pop().is_some() {
                    self.rebuild_view();
                    cx.notify();
                }
                return;
            }
            _ => {}
        }

        if keystroke.modifiers.control || keystroke.modifiers.platform || keystroke.modifiers.alt {
            return;
        }
        if let Some(text) = keystroke.key_char.as_ref() {
            self.search_query.push_str(text);
            self.rebuild_view();
            cx.notify();
        } else if keystroke.key == "space" {
            self.search_query.push(' ');
            self.rebuild_view();
            cx.notify();
        }
    }

    fn on_modal_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keystroke = &event.keystroke;
        match keystroke.key.as_str() {
            "escape" => {
                self.close_modal(window, cx);
                return;
            }
            "enter" => {
                self.confirm_modal(window, cx);
                return;
            }
            "backspace" => {
                if let ModalState::RunNewTask { input } = &mut self.modal
                    && input.pop().is_some()
                {
                    cx.notify();
                }
                return;
            }
            _ => {}
        }

        if keystroke.modifiers.control || keystroke.modifiers.platform || keystroke.modifiers.alt {
            return;
        }
        let editor = match &mut self.modal {
            ModalState::RunNewTask { input } => Some(input),
            _ => None,
        };
        if let Some(input) = editor {
            if let Some(text) = keystroke.key_char.as_ref() {
                input.push_str(text);
                cx.notify();
            } else if keystroke.key == "space" {
                input.push(' ');
                cx.notify();
            }
        }
    }

    fn close_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.modal = ModalState::None;
        window.focus(&self.search_focus, cx);
        cx.notify();
    }

    fn open_run_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.context_menu = None;
        self.notice = None;
        self.modal = ModalState::RunNewTask {
            input: String::new(),
        };
        window.focus(&self.modal_focus, cx);
        cx.notify();
    }

    fn request_end_targets(
        &mut self,
        targets: &[ProcessTarget],
        label: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if targets.is_empty() {
            return;
        }
        self.context_menu = None;
        self.notice = None;
        self.modal = ModalState::EndTask {
            label: label.to_string(),
            targets: targets.to_vec(),
        };
        window.focus(&self.modal_focus, cx);
        cx.notify();
    }

    fn request_end_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.selected_row() else {
            return;
        };
        let Some(data) = row.process() else {
            return;
        };
        let label = if data.is_root && data.group_size > 1 {
            format!("{} ({} processes)", data.process.name, data.group_size)
        } else {
            format!("{} (PID {})", data.process.name, data.process.key.pid)
        };
        self.request_end_targets(&data.targets, &label, window, cx);
    }

    fn toggle_targets_efficiency(&mut self, targets: Vec<ProcessTarget>, cx: &mut Context<Self>) {
        if targets.is_empty() {
            return;
        }
        let enabled = !targets.iter().all(|target| target.efficiency_mode);
        self.send_command(AppCommand::SetEfficiencyMode { targets, enabled }, cx);
    }

    fn toggle_selected_efficiency(&mut self, cx: &mut Context<Self>) {
        let Some(row) = self.selected_row() else {
            return;
        };
        let Some(data) = row.process() else {
            return;
        };
        self.toggle_targets_efficiency(data.targets.clone(), cx);
    }

    fn confirm_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let modal = std::mem::replace(&mut self.modal, ModalState::None);
        match modal {
            ModalState::None => {}
            ModalState::EndTask { targets, .. } => {
                self.send_command(AppCommand::EndTask { targets }, cx);
            }
            ModalState::RunNewTask { input } => {
                let command = input.trim().to_string();
                if command.is_empty() {
                    self.notice = Some(Notice {
                        message: "Type a program, folder, document, or Internet resource to run."
                            .to_string(),
                        is_error: true,
                    });
                    self.modal = ModalState::RunNewTask { input };
                } else {
                    self.send_command(AppCommand::RunNewTask { command }, cx);
                }
            }
        }
        window.focus(&self.search_focus, cx);
        cx.notify();
    }

    fn send_command(&mut self, command: AppCommand, cx: &mut Context<Self>) {
        self.context_menu = None;
        self.notice = None;
        if self.command_sender.send(command).is_err() {
            self.notice = Some(Notice {
                message: "The action worker is not available.".to_string(),
                is_error: true,
            });
        }
        cx.notify();
    }

    fn open_context_menu(
        &mut self,
        key: ProcessKey,
        position: wgpui::Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self
            .flat_rows
            .iter()
            .find(|row| row.process_key() == Some(key))
            .cloned()
        else {
            return;
        };
        let Some(data) = row.process() else {
            return;
        };

        self.selected = Some(key);
        self.notice = None;

        let bounds = window.bounds().size;
        let left = (position.x - px(8.0)).clamp(px(8.0), (bounds.width - px(238.0)).max(px(8.0)));
        let top = (position.y - px(8.0)).clamp(px(8.0), (bounds.height - px(344.0)).max(px(8.0)));
        log::debug!("context menu: event={position:?} bounds={bounds:?} left={left:?} top={top:?}");
        let group_expanded = self.expanded.contains(&data.group_root);

        self.context_menu = Some(ContextMenuState {
            left,
            top,
            target_key: key,
            group_root: data.group_root,
            group_has_children: data.is_root && data.has_children,
            group_expanded,
            targets: data.targets.clone(),
            display_name: data.process.name.clone(),
            path: data.process.executable_path.clone(),
            efficiency_enabled: !data.targets.iter().all(|target| target.efficiency_mode),
            details: process_details(&data.process),
        });
        cx.notify();
    }

    fn close_context_menu(&mut self, cx: &mut Context<Self>) {
        if self.context_menu.take().is_some() {
            cx.notify();
        }
    }

    fn copy_details(&mut self, details: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(details));
        self.context_menu = None;
        self.notice = Some(Notice {
            message: "Process details copied to the clipboard.".to_string(),
            is_error: false,
        });
        cx.notify();
    }
}

impl Render for TaskManagerApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = Colors::for_appearance(window);
        let ready = self.snapshot.is_some();
        let (cpu_percent, memory_percent, disk_percent, network_percent, gpu_percent) =
            match &self.snapshot {
                Some(snapshot) => {
                    let system = &snapshot.system;
                    (
                        Some(system.cpu_percent),
                        Some(system.memory_used_percent()),
                        system.disk_busy_percent,
                        system.network_percent,
                        system.gpu_percent,
                    )
                }
                None => (None, None, None, None, None),
            };

        let selected_row = self.selected_row();
        let has_selection = selected_row.is_some();
        let search_focused = self.search_focus.is_focused(window);
        let search_text = if self.search_query.is_empty() {
            "Type a name, publisher, or PID to search".to_string()
        } else {
            self.search_query.clone()
        };
        let search_color = if self.search_query.is_empty() {
            colors.text_muted
        } else {
            colors.text
        };
        let row_count = self.flat_rows.len();
        let row_colors = colors.clone();
        let entity = cx.entity();

        let toolbar = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_3()
            .px_3()
            .pt_2()
            .pb_2()
            .flex_shrink_0()
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::BOLD)
                    .text_color(colors.text)
                    .child("Processes"),
            )
            .child(
                div().flex().flex_1().justify_center().child(
                    div()
                        .id("search-box")
                        .track_focus(&self.search_focus)
                        .flex()
                        .flex_row()
                        .items_center()
                        .w(px(360.0))
                        .h(px(30.0))
                        .px_3()
                        .rounded_md()
                        .border_1()
                        .border_color(if search_focused {
                            colors.accent
                        } else {
                            colors.border
                        })
                        .bg(colors.surface)
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, window, cx| {
                            window.focus(&this.search_focus, cx);
                            cx.notify();
                        }))
                        .on_key_down(cx.listener(Self::on_search_key_down))
                        .child(
                            div()
                                .text_sm()
                                .whitespace_nowrap()
                                .text_color(search_color)
                                .child(search_text),
                        ),
                ),
            )
            .child(
                toolbar_button("run-new-task", "Run new task", true, &colors)
                    .on_click(cx.listener(|this, _, window, cx| this.open_run_dialog(window, cx))),
            )
            .child(
                toolbar_button("end-task", "End task", has_selection, &colors).on_click(
                    cx.listener(|this, _, window, cx| this.request_end_selected(window, cx)),
                ),
            )
            .child(
                toolbar_button("efficiency-mode", "Efficiency mode", has_selection, &colors)
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_selected_efficiency(cx))),
            );

        let mut root = div()
            .id("oxet-task-manager-root")
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .bg(colors.background)
            .text_color(colors.text)
            .child(toolbar)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.0))
                    .mx_2()
                    .mb_2()
                    .overflow_hidden()
                    .rounded_md()
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.surface)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .h(HEADER_HEIGHT)
                            .flex_shrink_0()
                            .px_2()
                            .bg(colors.container)
                            .border_b_1()
                            .border_color(colors.border)
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(colors.text_muted)
                            .child(
                                div()
                                    .id("sort-name")
                                    .flex()
                                    .items_center()
                                    .flex_1()
                                    .min_w(px(170.0))
                                    .cursor_pointer()
                                    .hover(move |style| style.text_color(colors.text))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_sort(ProcessSortColumn::Name, cx);
                                    }))
                                    .child(header_label(
                                        "Name",
                                        self.sort,
                                        ProcessSortColumn::Name,
                                    )),
                            )
                            .child(text_header(
                                "sort-status",
                                "Status",
                                ProcessSortColumn::Status,
                                COL_STATUS,
                                self.sort,
                                &colors,
                                cx,
                            ))
                            .child(text_header(
                                "sort-publisher",
                                "Publisher",
                                ProcessSortColumn::Publisher,
                                COL_PUBLISHER,
                                self.sort,
                                &colors,
                                cx,
                            ))
                            .child(metric_header(
                                "sort-cpu",
                                format_percent_header(cpu_percent),
                                "CPU",
                                ProcessSortColumn::CpuPercent,
                                COL_CPU,
                                self.sort,
                                &colors,
                                cx,
                            ))
                            .child(metric_header(
                                "sort-memory",
                                format_percent_header(memory_percent),
                                "Memory",
                                ProcessSortColumn::Memory,
                                COL_MEMORY,
                                self.sort,
                                &colors,
                                cx,
                            ))
                            .child(metric_header(
                                "sort-disk",
                                format_percent_header(disk_percent),
                                "Disk",
                                ProcessSortColumn::Disk,
                                COL_DISK,
                                self.sort,
                                &colors,
                                cx,
                            ))
                            .child(metric_header(
                                "sort-network",
                                format_percent_header(network_percent),
                                "Network",
                                ProcessSortColumn::Network,
                                COL_NETWORK,
                                self.sort,
                                &colors,
                                cx,
                            ))
                            .child(metric_header(
                                "sort-gpu",
                                format_percent_header(gpu_percent),
                                "GPU",
                                ProcessSortColumn::Gpu,
                                COL_GPU,
                                self.sort,
                                &colors,
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_h(px(0.0))
                            .overflow_hidden()
                            .when(row_count == 0, |element| {
                                element
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_sm()
                                    .text_color(colors.text_muted)
                                    .child(if !ready {
                                        "Starting native sampler…".to_string()
                                    } else if self.search_query.trim().is_empty() {
                                        "No processes reported in this sample.".to_string()
                                    } else {
                                        "No processes match your search.".to_string()
                                    })
                            })
                            .when(row_count > 0, |element| {
                                element.child(
                                    uniform_list(
                                        "process-list",
                                        row_count,
                                        cx.processor(move |this, range: Range<usize>, _, _| {
                                            range
                                                .filter_map(|index| {
                                                    this.flat_rows.get(index).map(|row| {
                                                        render_flat_row(
                                                            index,
                                                            row,
                                                            this.selected == row.process_key(),
                                                            row_colors.clone(),
                                                            entity.clone(),
                                                        )
                                                    })
                                                })
                                                .collect::<Vec<_>>()
                                        }),
                                    )
                                    .size_full(),
                                )
                            }),
                    ),
            );

        if let Some(notice) = self.notice.clone() {
            let border_color = if notice.is_error {
                colors.error
            } else {
                colors.success
            };
            root = root.child(
                div()
                    .id("notice-toast")
                    .absolute()
                    .right(px(14.0))
                    .bottom(px(14.0))
                    .max_w(px(440.0))
                    .occlude()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_4()
                    .py_3()
                    .rounded_lg()
                    .border_1()
                    .border_color(border_color)
                    .bg(colors.surface)
                    .shadow_lg()
                    .text_sm()
                    .text_color(colors.text)
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.notice = None;
                        cx.notify();
                    }))
                    .child(notice.message),
            );
        }

        if let Some(menu) = self.context_menu.clone() {
            root = root.child(
                div()
                    .id("context-menu-backdrop")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .occlude()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| this.close_context_menu(cx)),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|this, _, _, cx| this.close_context_menu(cx)),
                    ),
            );

            let separator = || div().h(px(1.0)).w_full().my_1().bg(colors.border);

            let mut menu_el = div()
                .id("context-menu")
                .absolute()
                .left(menu.left)
                .top(menu.top)
                .w(px(230.0))
                .occlude()
                .flex()
                .flex_col()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(colors.border)
                .bg(colors.surface)
                .shadow_lg()
                .text_sm()
                .text_color(colors.text);

            if menu.group_has_children {
                let group_root = menu.group_root;
                menu_el = menu_el.child(
                    context_item(
                        "ctx-expand",
                        if menu.group_expanded {
                            "Collapse"
                        } else {
                            "Expand"
                        },
                        true,
                        &colors,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_group(group_root, cx);
                    })),
                );
            }

            let end_targets = menu.targets.clone();
            let end_label = if menu.group_has_children {
                format!("{} ({} processes)", menu.display_name, menu.targets.len())
            } else {
                format!("{} (PID {})", menu.display_name, menu.target_key.pid)
            };
            menu_el = menu_el.child(
                context_item("ctx-end-task", "End task", true, &colors).on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.request_end_targets(&end_targets, &end_label, window, cx);
                    },
                )),
            );

            let eff_targets = menu.targets.clone();
            menu_el = menu_el.child(
                context_item(
                    "ctx-efficiency",
                    if menu.efficiency_enabled {
                        "Efficiency mode"
                    } else {
                        "Turn off efficiency mode"
                    },
                    true,
                    &colors,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_targets_efficiency(eff_targets.clone(), cx);
                })),
            );

            menu_el = menu_el.child(separator());

            match menu.path.clone() {
                Some(path) => {
                    let display_name = menu.display_name.clone();
                    menu_el = menu_el.child(
                        context_item("ctx-open-location", "Open file location", true, &colors)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.send_command(
                                    AppCommand::OpenFileLocation {
                                        display_name: display_name.clone(),
                                        path: path.clone(),
                                    },
                                    cx,
                                );
                            })),
                    );
                }
                None => {
                    menu_el = menu_el.child(context_item(
                        "ctx-open-location",
                        "Open file location",
                        false,
                        &colors,
                    ));
                }
            }

            let details = menu.details.clone();
            menu_el = menu_el.child(
                context_item("ctx-copy-details", "Copy details", true, &colors).on_click(
                    cx.listener(move |this, _, _, cx| this.copy_details(details.clone(), cx)),
                ),
            );

            root = root.child(menu_el);
        }

        match self.modal.clone() {
            ModalState::None => {}
            ModalState::EndTask { label, .. } => {
                root = root.child(
                    div()
                        .id("modal-backdrop")
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .occlude()
                        .bg(rgba(0x00000080))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| this.close_modal(window, cx)),
                        ),
                );
                let card = div()
                    .id("end-task-modal")
                    .flex()
                    .flex_col()
                    .gap_3()
                    .w(px(430.0))
                    .p_5()
                    .rounded_lg()
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.surface)
                    .shadow_lg()
                    .track_focus(&self.modal_focus)
                    .on_key_down(cx.listener(Self::on_modal_key_down))
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::BOLD)
                            .text_color(colors.text)
                            .child("End task"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(colors.text_muted)
                            .child(format!("End {label}? Unsaved data may be lost.")),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .gap_2()
                            .child(
                                dialog_button("end-cancel", "Cancel", false, &colors).on_click(
                                    cx.listener(|this, _, window, cx| this.close_modal(window, cx)),
                                ),
                            )
                            .child(
                                dialog_button("end-confirm", "End task", true, &colors).on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.confirm_modal(window, cx)
                                    }),
                                ),
                            ),
                    );
                root = root.child(modal_layer(card));
            }
            ModalState::RunNewTask { input } => {
                root = root.child(
                    div()
                        .id("modal-backdrop")
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .occlude()
                        .bg(rgba(0x00000080))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| this.close_modal(window, cx)),
                        ),
                );
                let has_input = !input.is_empty();
                let card = div()
                    .id("run-task-modal")
                    .flex()
                    .flex_col()
                    .gap_3()
                    .w(px(500.0))
                    .p_5()
                    .rounded_lg()
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.surface)
                    .shadow_lg()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::BOLD)
                            .text_color(colors.text)
                            .child("Create new task"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(colors.text_muted)
                            .child(
                                "Type the name of a program, folder, document, or Internet resource, and Windows will open it for you.",
                            ),
                    )
                    .child(
                        div()
                            .id("run-task-input")
                            .track_focus(&self.modal_focus)
                            .flex()
                            .items_center()
                            .h(px(32.0))
                            .w_full()
                            .px_3()
                            .rounded_md()
                            .border_1()
                            .border_color(colors.accent)
                            .bg(colors.container)
                            .text_sm()
                            .text_color(if has_input {
                                colors.text
                            } else {
                                colors.text_muted
                            })
                            .on_key_down(cx.listener(Self::on_modal_key_down))
                            .child(if has_input {
                                input.clone()
                            } else {
                                "Type a program, folder, document, or URL".to_string()
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .gap_2()
                            .child(
                                dialog_button("run-cancel", "Cancel", false, &colors).on_click(
                                    cx.listener(|this, _, window, cx| this.close_modal(window, cx)),
                                ),
                            )
                            .child(
                                dialog_button("run-confirm", "OK", true, &colors).on_click(
                                    cx.listener(|this, _, window, cx| this.confirm_modal(window, cx)),
                                ),
                            ),
                    );
                root = root.child(modal_layer(card));
            }
        }

        let _ = selected_row;
        root
    }
}

fn modal_layer(card: Stateful<Div>) -> Stateful<Div> {
    div()
        .id("modal-layer")
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .child(card)
}

fn toolbar_button(
    id: &'static str,
    label: &'static str,
    enabled: bool,
    colors: &Colors,
) -> Stateful<Div> {
    let hover_background = colors.surface_hover;
    let border = colors.border;
    let text = colors.text;
    let disabled_text = colors.disabled;
    div()
        .id(id)
        .flex()
        .items_center()
        .h(px(30.0))
        .px_3()
        .rounded_md()
        .border_1()
        .border_color(border)
        .bg(colors.surface)
        .text_sm()
        .text_color(if enabled { text } else { disabled_text })
        .when(enabled, |element| {
            element
                .cursor_pointer()
                .hover(move |style| style.bg(hover_background))
        })
        .when(!enabled, |element| element.opacity(0.55))
        .child(label)
}

fn dialog_button(
    id: &'static str,
    label: &'static str,
    primary: bool,
    colors: &Colors,
) -> Stateful<Div> {
    let hover_background = if primary {
        colors.accent_hover
    } else {
        colors.surface_hover
    };
    let background = if primary {
        colors.accent
    } else {
        colors.surface
    };
    let text_color = if primary {
        colors.selected_text
    } else {
        colors.text
    };
    let border = if primary {
        colors.accent
    } else {
        colors.border
    };
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .h(px(30.0))
        .px_4()
        .rounded_md()
        .border_1()
        .border_color(border)
        .bg(background)
        .text_sm()
        .text_color(text_color)
        .cursor_pointer()
        .hover(move |style| style.bg(hover_background))
        .child(label)
}

fn context_item(
    id: &'static str,
    label: &'static str,
    enabled: bool,
    colors: &Colors,
) -> Stateful<Div> {
    let hover_background = colors.surface_hover;
    let text = colors.text;
    let disabled = colors.disabled;
    div()
        .id(id)
        .flex()
        .items_center()
        .h(px(30.0))
        .w_full()
        .px_3()
        .text_sm()
        .text_color(if enabled { text } else { disabled })
        .when(enabled, |element| {
            element
                .cursor_pointer()
                .hover(move |style| style.bg(hover_background))
        })
        .when(!enabled, |element| element.opacity(0.5))
        .child(label)
}

fn render_flat_row(
    index: usize,
    row: &FlatRow,
    selected: bool,
    colors: Colors,
    entity: Entity<TaskManagerApp>,
) -> Stateful<Div> {
    match &row.kind {
        FlatRowKind::Section { title } => div()
            .id(("section-row", index))
            .flex()
            .items_center()
            .h(ROW_HEIGHT)
            .w_full()
            .px_3()
            .bg(colors.container)
            .border_b_1()
            .border_color(colors.border)
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(colors.text)
            .child(title.clone()),
        FlatRowKind::Process(data) => {
            let key = data.process.key;
            let group_root = data.group_root;
            let selected_background = colors.surface_hover;
            let hover_background = colors.surface_hover;
            let border_color = colors.border;
            let text_color = colors.text;
            let muted_color = colors.text_muted;
            let accent_color = colors.accent;

            let display_name = if data.is_root && data.has_children {
                format!("{} ({})", data.process.name, data.group_size)
            } else {
                data.process.name.clone()
            };
            let chevron = if data.is_root && data.has_children {
                if data.expanded { "▾" } else { "▸" }
            } else {
                ""
            };

            let can_toggle = data.is_root && data.has_children;
            let toggle_entity = entity.clone();
            let chevron_el = div()
                .id(("toggle-row", index))
                .flex()
                .items_center()
                .justify_center()
                .w(px(16.0))
                .flex_shrink_0()
                .text_color(muted_color)
                .when(can_toggle, move |element| {
                    element
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                            toggle_entity.update(cx, |this, cx| {
                                this.toggle_group(group_root, cx);
                            });
                        })
                })
                .child(chevron);

            let name_text = div()
                .whitespace_nowrap()
                .truncate()
                .text_color(text_color)
                .child(display_name);

            let left_entity = entity.clone();
            let right_entity = entity.clone();

            let status = if data.process.efficiency_mode {
                "Efficiency mode"
            } else {
                ""
            };
            let publisher = data.process.publisher.as_deref().unwrap_or("—");

            div()
                .id(("process-row", index))
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .h(ROW_HEIGHT)
                .w_full()
                .px_2()
                .border_b_1()
                .border_color(border_color)
                .when(selected, |element| element.bg(selected_background))
                .when(!selected, |element| {
                    element.hover(move |style| style.bg(hover_background))
                })
                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    left_entity.update(cx, |this, cx| this.select_row(key, cx));
                })
                .on_mouse_down(
                    MouseButton::Right,
                    move |event: &MouseDownEvent, window: &mut Window, cx: &mut App| {
                        right_entity.update(cx, |this, cx| {
                            this.open_context_menu(key, event.position, window, cx);
                        });
                    },
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .flex_1()
                        .min_w(px(0.0))
                        .when(selected, |element| element.text_color(accent_color))
                        .child(chevron_el)
                        .child(
                            div()
                                .pl(px(if data.depth > 0 { 22.0 } else { 0.0 }))
                                .flex_1()
                                .min_w(px(0.0))
                                .when(data.depth > 0, |element| {
                                    element.font_weight(FontWeight::NORMAL)
                                })
                                .child(name_text),
                        ),
                )
                .child(div_cell(status.into(), COL_STATUS, text_color))
                .child(div_cell(
                    publisher.to_string().into(),
                    COL_PUBLISHER,
                    muted_color,
                ))
                .child(numeric_cell(
                    format!("{}%", format_percent(data.process.cpu_percent)).into(),
                    COL_CPU,
                    text_color,
                ))
                .child(numeric_cell(
                    format_bytes(data.process.working_set_bytes).into(),
                    COL_MEMORY,
                    text_color,
                ))
                .child(numeric_cell(
                    format_disk_rate(data.process.disk_bytes_per_sec).into(),
                    COL_DISK,
                    text_color,
                ))
                .child(numeric_cell(
                    format_network_rate(data.process.network_megabits_per_sec).into(),
                    COL_NETWORK,
                    text_color,
                ))
                .child(numeric_cell(
                    format_gpu_percent(data.process.gpu_percent).into(),
                    COL_GPU,
                    text_color,
                ))
        }
    }
}

fn matches_query(process: &ProcessSnapshot, query: &str) -> bool {
    process.name.to_lowercase().contains(query)
        || process
            .publisher
            .as_deref()
            .is_some_and(|publisher| publisher.to_lowercase().contains(query))
        || process.key.pid.to_string().contains(query)
}

fn process_details(process: &ProcessSnapshot) -> String {
    format!(
        "{} (PID {})\nPublisher: {}\nStatus: {}\nCPU: {}%\nMemory: {}\nDisk: {}\nNetwork: {}\nGPU: {}\nPath: {}",
        process.name,
        process.key.pid,
        process.publisher.as_deref().unwrap_or("—"),
        if process.efficiency_mode {
            "Efficiency mode"
        } else {
            "Normal"
        },
        format_percent(process.cpu_percent),
        format_bytes(process.working_set_bytes),
        format_disk_rate(process.disk_bytes_per_sec),
        format_network_rate(process.network_megabits_per_sec),
        format_gpu_percent(process.gpu_percent),
        process.executable_path.as_deref().unwrap_or("—"),
    )
}

#[allow(clippy::too_many_arguments)]
fn text_header(
    id: &'static str,
    label: &'static str,
    column: ProcessSortColumn,
    width: Pixels,
    sort: ProcessSort,
    colors: &Colors,
    cx: &mut Context<TaskManagerApp>,
) -> Stateful<Div> {
    let hover_color = colors.text;
    div()
        .id(id)
        .flex()
        .items_center()
        .w(width)
        .flex_shrink_0()
        .cursor_pointer()
        .hover(move |style| style.text_color(hover_color))
        .on_click(cx.listener(move |this, _, _, cx| this.toggle_sort(column, cx)))
        .child(header_label(label, sort, column))
}

#[allow(clippy::too_many_arguments)]
fn metric_header(
    id: &'static str,
    total: String,
    label: &'static str,
    column: ProcessSortColumn,
    width: Pixels,
    sort: ProcessSort,
    colors: &Colors,
    cx: &mut Context<TaskManagerApp>,
) -> Stateful<Div> {
    let hover_color = colors.text;
    let label_color = colors.text_muted;
    div()
        .id(id)
        .flex()
        .flex_col()
        .items_end()
        .justify_center()
        .gap_0p5()
        .w(width)
        .flex_shrink_0()
        .cursor_pointer()
        .hover(move |style| style.text_color(hover_color))
        .on_click(cx.listener(move |this, _, _, cx| this.toggle_sort(column, cx)))
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(colors.text)
                .child(total),
        )
        .child(
            div()
                .text_xs()
                .text_color(label_color)
                .child(header_label(label, sort, column)),
        )
}

fn header_label(title: &str, sort: ProcessSort, column: ProcessSortColumn) -> String {
    let indicator = if sort.column == column {
        match sort.direction {
            SortDirection::Ascending => " ↑",
            SortDirection::Descending => " ↓",
        }
    } else {
        ""
    };
    format!("{title}{indicator}")
}

fn div_cell(value: SharedString, width: Pixels, color: Rgba) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .w(width)
        .flex_shrink_0()
        .whitespace_nowrap()
        .truncate()
        .text_color(color)
        .child(value)
}

fn numeric_cell(value: SharedString, width: Pixels, color: Rgba) -> impl IntoElement {
    div()
        .flex()
        .justify_end()
        .w(width)
        .flex_shrink_0()
        .whitespace_nowrap()
        .text_color(color)
        .child(value)
}
