//! WGPUI presentation layer for Oxet Task Manager.
//!
//! Everything that touches `wgpui` lives in this crate. Application code talks
//! to it through [`run`] and plain `tm-core` snapshot types.

use std::ops::Range;

use flume::Receiver;
use tm_core::{
    ProcessSnapshot, ProcessSort, ProcessSortColumn, Snapshot, SortDirection, format_bytes,
    format_percent, sort_processes,
};
use wgpui::{
    App, Application, Bounds, Colors, Context, FontWeight, IntoElement, Pixels, Render, RenderOnce,
    SharedString, TitlebarOptions, Window, WindowBounds, WindowOptions, div, prelude::*, px,
    relative, size, uniform_list,
};

const COL_PID: Pixels = px(96.);
const COL_CPU: Pixels = px(96.);
const COL_WORKING_SET: Pixels = px(128.);
const COL_PRIVATE: Pixels = px(136.);
const ROW_HEIGHT: Pixels = px(32.);

/// Open the Task Manager window and stream snapshots into it.
///
/// The receiver is moved into the UI task. When the channel closes or the
/// window is destroyed, the streaming task ends.
pub fn run(snapshots: Receiver<Snapshot>) {
    Application::new().run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1180.0), px(760.0)), cx);

        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(900.0), px(560.0))),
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

        let (
            sequence,
            cpu_percent,
            physical_used,
            physical_total,
            commit_used,
            commit_limit,
            process_count,
            thread_count,
            handle_count,
            logical_processors,
            memory_percent,
        ) = match &self.snapshot {
            Some(snapshot) => {
                let system = &snapshot.system;
                (
                    snapshot.sequence,
                    system.cpu_percent,
                    system.physical_used_bytes,
                    system.physical_total_bytes,
                    system.commit_used_bytes,
                    system.commit_limit_bytes,
                    system.process_count,
                    system.thread_count,
                    system.handle_count,
                    system.logical_processor_count,
                    system.memory_used_percent(),
                )
            }
            None => (0, 0.0, 0, 0, 0, 0, 0, 0, 0, 0, 0.0),
        };

        let status_text = if ready {
            format!("Live · sample #{sequence} · 1 s refresh")
        } else {
            "Starting native sampler…".to_string()
        };
        let status_dot_color = if ready {
            colors.success
        } else {
            colors.warning
        };
        let row_count = self.rows.len();
        let row_colors = colors.clone();

        div()
            .id("oxet-task-manager-root")
            .flex()
            .flex_col()
            .gap_4()
            .size_full()
            .p_6()
            .overflow_hidden()
            .bg(colors.background)
            .text_color(colors.text)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_2xl()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(colors.text)
                                    .child("Oxet Task Manager"),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(colors.text_muted)
                                    .child("Native Windows process monitor · read-only M0 preview"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .px_3()
                            .py_1p5()
                            .rounded_full()
                            .bg(colors.surface)
                            .border_1()
                            .border_color(colors.border)
                            .child(div().size_2().rounded_full().bg(status_dot_color))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(colors.text_muted)
                                    .child(status_text),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_4()
                    .child(metric_card(
                        "CPU",
                        format!("{}%", format_percent(cpu_percent)),
                        format!("{logical_processors} logical processors"),
                        Some(cpu_percent / 100.0),
                        &colors,
                    ))
                    .child(metric_card(
                        "MEMORY",
                        format_bytes(physical_used),
                        format!(
                            "of {} · {}%",
                            format_bytes(physical_total),
                            format_percent(memory_percent)
                        ),
                        Some(memory_percent / 100.0),
                        &colors,
                    ))
                    .child(metric_card(
                        "PROCESSES",
                        process_count.to_string(),
                        format!("{thread_count} threads · {handle_count} handles"),
                        None,
                        &colors,
                    ))
                    .child(metric_card(
                        "COMMIT CHARGE",
                        format_bytes(commit_used),
                        format!("of {} committed", format_bytes(commit_limit)),
                        None,
                        &colors,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_hidden()
                    .rounded_lg()
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.surface)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_3()
                            .h(px(38.0))
                            .flex_shrink_0()
                            .px_4()
                            .bg(colors.container)
                            .border_b_1()
                            .border_color(colors.border)
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(colors.text_muted)
                            .child(
                                div()
                                    .id("sort-name")
                                    .flex_1()
                                    .min_w(px(0.0))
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
                            .child(
                                div()
                                    .id("sort-pid")
                                    .flex()
                                    .justify_end()
                                    .w(COL_PID)
                                    .flex_shrink_0()
                                    .cursor_pointer()
                                    .hover(move |style| style.text_color(colors.text))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_sort(ProcessSortColumn::Pid, cx);
                                    }))
                                    .child(header_label("PID", self.sort, ProcessSortColumn::Pid)),
                            )
                            .child(
                                div()
                                    .id("sort-cpu")
                                    .flex()
                                    .justify_end()
                                    .w(COL_CPU)
                                    .flex_shrink_0()
                                    .cursor_pointer()
                                    .hover(move |style| style.text_color(colors.text))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_sort(ProcessSortColumn::CpuPercent, cx);
                                    }))
                                    .child(header_label(
                                        "CPU %",
                                        self.sort,
                                        ProcessSortColumn::CpuPercent,
                                    )),
                            )
                            .child(
                                div()
                                    .id("sort-working-set")
                                    .flex()
                                    .justify_end()
                                    .w(COL_WORKING_SET)
                                    .flex_shrink_0()
                                    .cursor_pointer()
                                    .hover(move |style| style.text_color(colors.text))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_sort(ProcessSortColumn::WorkingSet, cx);
                                    }))
                                    .child(header_label(
                                        "Working set",
                                        self.sort,
                                        ProcessSortColumn::WorkingSet,
                                    )),
                            )
                            .child(
                                div()
                                    .id("sort-private")
                                    .flex()
                                    .justify_end()
                                    .w(COL_PRIVATE)
                                    .flex_shrink_0()
                                    .cursor_pointer()
                                    .hover(move |style| style.text_color(colors.text))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_sort(ProcessSortColumn::PrivateBytes, cx);
                                    }))
                                    .child(header_label(
                                        "Private commit",
                                        self.sort,
                                        ProcessSortColumn::PrivateBytes,
                                    )),
                            ),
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
                                        "Waiting for the first Windows snapshot…"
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
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .text_xs()
                    .text_color(colors.text_muted)
                    .child(format!(
                        "{row_count} processes shown · click a column header to sort"
                    ))
                    .child("Win32 counters · no webview · no telemetry"),
            )
    }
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

fn metric_card(
    title: &'static str,
    value: String,
    detail: String,
    fraction: Option<f32>,
    colors: &Colors,
) -> impl IntoElement {
    let mut card = div()
        .flex()
        .flex_col()
        .gap_1()
        .flex_1()
        .min_w(px(0.0))
        .p_4()
        .rounded_lg()
        .bg(colors.surface)
        .border_1()
        .border_color(colors.border)
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(colors.text_muted)
                .child(title),
        )
        .child(
            div()
                .text_2xl()
                .font_weight(FontWeight::BOLD)
                .text_color(colors.text)
                .child(value),
        );

    if let Some(fraction) = fraction {
        card = card.child(
            div()
                .h(px(4.0))
                .w_full()
                .rounded_full()
                .bg(colors.border)
                .overflow_hidden()
                .child(
                    div()
                        .h_full()
                        .rounded_full()
                        .bg(colors.accent)
                        .w(relative(fraction.clamp(0.0, 1.0))),
                ),
        );
    }

    card.child(div().text_xs().text_color(colors.text_muted).child(detail))
}

#[derive(Clone)]
struct ProcessRow {
    name: SharedString,
    pid: SharedString,
    cpu: SharedString,
    working_set: SharedString,
    private: SharedString,
}

impl From<&ProcessSnapshot> for ProcessRow {
    fn from(process: &ProcessSnapshot) -> Self {
        Self {
            name: process.name.clone().into(),
            pid: process.key.pid.to_string().into(),
            cpu: format_percent(process.cpu_percent).into(),
            working_set: format_bytes(process.working_set_bytes).into(),
            private: format_bytes(process.private_bytes).into(),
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
            .gap_3()
            .h(ROW_HEIGHT)
            .w_full()
            .px_4()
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
            .child(numeric_cell(self.row.pid, COL_PID, muted_color))
            .child(numeric_cell(self.row.cpu, COL_CPU, text_color))
            .child(numeric_cell(
                self.row.working_set,
                COL_WORKING_SET,
                text_color,
            ))
            .child(numeric_cell(self.row.private, COL_PRIVATE, muted_color))
    }
}

fn numeric_cell(value: SharedString, width: Pixels, color: wgpui::Rgba) -> impl IntoElement {
    div()
        .flex()
        .justify_end()
        .w(width)
        .flex_shrink_0()
        .whitespace_nowrap()
        .text_color(color)
        .child(value)
}
