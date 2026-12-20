//! WGPUI presentation layer for Oxet Task Manager.
//!
//! Everything that touches `wgpui` lives in this crate. Application code talks
//! to it through [`run`] and plain `tm-core` snapshot types.

use std::ops::Range;

use flume::Receiver;
use tm_core::{
    ProcessSnapshot, ProcessSort, ProcessSortColumn, Snapshot, SortDirection, format_bytes,
    format_disk_rate, format_gpu_percent, format_network_rate, format_percent,
    format_percent_header, sort_processes,
};
use wgpui::{
    App, Application, Bounds, Colors, Context, Div, FontWeight, IntoElement, Pixels, Render,
    RenderOnce, Rgba, SharedString, Stateful, TitlebarOptions, Window, WindowBounds, WindowOptions,
    div, prelude::*, px, size, uniform_list,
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

/// Open the Task Manager window and stream snapshots into it.
///
/// The receiver is moved into the UI task. When the channel closes or the
/// window is destroyed, the streaming task ends.
pub fn run(snapshots: Receiver<Snapshot>) {
    Application::new().run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1320.0), px(820.0)), cx);

        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(1000.0), px(560.0))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Oxet Task Manager".into()),
                    ..Default::default()
                }),
                focus: true,
                ..Default::default()
            },
            |_, cx| cx.new(|cx| TaskManagerApp::new(snapshots, cx)),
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

struct TaskManagerApp {
    snapshot: Option<Snapshot>,
    sort: ProcessSort,
    processes: Vec<ProcessSnapshot>,
    rows: Vec<ProcessRow>,
}

impl TaskManagerApp {
    fn new(snapshots: Receiver<Snapshot>, cx: &mut Context<Self>) -> Self {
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

        Self {
            snapshot: None,
            sort: ProcessSort::default(),
            processes: Vec::new(),
            rows: Vec::new(),
        }
    }

    fn apply_snapshot(&mut self, snapshot: Snapshot) {
        self.processes.clear();
        self.processes.extend(snapshot.processes.iter().cloned());
        self.rebuild_rows();
        self.snapshot = Some(snapshot);
    }

    fn toggle_sort(&mut self, column: ProcessSortColumn, cx: &mut Context<Self>) {
        self.sort = self.sort.toggled(column);
        self.rebuild_rows();
        cx.notify();
    }

    fn rebuild_rows(&mut self) {
        sort_processes(&mut self.processes, self.sort);
        self.rows = self.processes.iter().map(ProcessRow::from).collect();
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

        let row_count = self.rows.len();
        let row_colors = colors.clone();

        div()
            .id("oxet-task-manager-root")
            .flex()
            .flex_col()
            .size_full()
            .p_2()
            .overflow_hidden()
            .bg(colors.background)
            .text_color(colors.text)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.0))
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
                                    .child(if ready {
                                        "No processes reported in this sample."
                                    } else {
                                        "Starting native sampler…"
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
                                                    this.rows.get(index).cloned().map(|row| {
                                                        ProcessTableRow {
                                                            index,
                                                            row,
                                                            colors: row_colors.clone(),
                                                        }
                                                    })
                                                })
                                                .collect::<Vec<_>>()
                                        }),
                                    )
                                    .size_full(),
                                )
                            }),
                    ),
            )
    }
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

#[derive(Clone)]
struct ProcessRow {
    name: SharedString,
    status: SharedString,
    publisher: SharedString,
    cpu: SharedString,
    memory: SharedString,
    disk: SharedString,
    network: SharedString,
    gpu: SharedString,
}

impl From<&ProcessSnapshot> for ProcessRow {
    fn from(process: &ProcessSnapshot) -> Self {
        Self {
            name: process.name.clone().into(),
            status: if process.efficiency_mode {
                "Efficiency mode".into()
            } else {
                "".into()
            },
            publisher: process
                .publisher
                .clone()
                .unwrap_or_else(|| "—".into())
                .into(),
            cpu: format!("{}%", format_percent(process.cpu_percent)).into(),
            memory: format_bytes(process.working_set_bytes).into(),
            disk: format_disk_rate(process.disk_bytes_per_sec).into(),
            network: format_network_rate(process.network_megabits_per_sec).into(),
            gpu: format_gpu_percent(process.gpu_percent).into(),
        }
    }
}

#[derive(IntoElement)]
struct ProcessTableRow {
    index: usize,
    row: ProcessRow,
    colors: Colors,
}

impl RenderOnce for ProcessTableRow {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let hover_background = self.colors.surface_hover;
        let text_color = self.colors.text;
        let muted_color = self.colors.text_muted;

        div()
            .id(("process-row", self.index))
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .h(ROW_HEIGHT)
            .w_full()
            .px_2()
            .border_b_1()
            .border_color(self.colors.border)
            .hover(move |style| style.bg(hover_background))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .whitespace_nowrap()
                    .truncate()
                    .text_color(text_color)
                    .child(self.row.name),
            )
            .child(div_cell(self.row.status, COL_STATUS, text_color))
            .child(div_cell(self.row.publisher, COL_PUBLISHER, muted_color))
            .child(numeric_cell(self.row.cpu, COL_CPU, text_color))
            .child(numeric_cell(self.row.memory, COL_MEMORY, text_color))
            .child(numeric_cell(self.row.disk, COL_DISK, text_color))
            .child(numeric_cell(self.row.network, COL_NETWORK, text_color))
            .child(numeric_cell(self.row.gpu, COL_GPU, text_color))
    }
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
