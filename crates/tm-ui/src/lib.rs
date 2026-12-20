//! Native Win32 presentation layer for Oxet Task Manager.
//!
//! This crate uses only Win32 common controls (ListView, Edit, Button, Static)
//! and a classic message loop. There is no webview, GPU renderer, or embedded
//! runtime. `tm-core` and `tm-win` remain unchanged from the previous UI.

#![cfg_attr(not(windows), allow(unused))]

use std::cell::RefCell;
use std::collections::HashSet;
use std::ffi::c_void;
use std::mem::size_of;
use std::process::Command;

use flume::{Receiver, Sender};
use tm_core::{
    ActionResult, AppCommand, ProcessCategory, ProcessKey, ProcessSnapshot, ProcessSort,
    ProcessSortColumn, ProcessTarget, Snapshot, SortDirection, build_process_groups, format_bytes,
    format_disk_rate, format_gpu_percent, format_network_rate, format_percent,
    format_percent_header,
};
use windows::Win32::Foundation::{HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateFontW, DEFAULT_GUI_FONT, DeleteObject, FONT_CHARSET, FONT_CLIP_PRECISION,
    FONT_OUTPUT_PRECISION, FONT_QUALITY, GetStockObject, HFONT, HGDIOBJ,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::UI::Controls::{
    ICC_LISTVIEW_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx, LIST_VIEW_ITEM_STATE_FLAGS,
    LVCF_FMT, LVCF_SUBITEM, LVCF_TEXT, LVCF_WIDTH, LVCFMT_LEFT, LVCFMT_RIGHT, LVCOLUMNW,
    LVCOLUMNW_FORMAT, LVCOLUMNW_MASK, LVIS_FOCUSED, LVIS_SELECTED, LVITEMW, LVM_GETNEXTITEM,
    LVM_INSERTCOLUMNW, LVM_SETCOLUMNW, LVM_SETEXTENDEDLISTVIEWSTYLE, LVM_SETITEMCOUNT,
    LVM_SETITEMSTATE, LVN_COLUMNCLICK, LVN_GETDISPINFOW, LVN_ITEMCHANGED, LVN_KEYDOWN,
    LVNI_SELECTED, LVS_EX_DOUBLEBUFFER, LVS_EX_FULLROWSELECT, LVS_EX_INFOTIP, LVS_OWNERDATA,
    LVS_REPORT, LVS_SHOWSELALWAYS, LVS_SINGLESEL, NM_CLICK, NM_DBLCLK, NM_RCLICK, NMHDR,
    NMITEMACTIVATE, NMLISTVIEW, NMLVDISPINFOW, NMLVKEYDOWN,
};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
    DispatchMessageW, GetClientRect, GetMessageW, GetSystemMetrics, GetWindowTextLengthW,
    GetWindowTextW, HMENU, IDC_ARROW, LoadCursorW, MENU_ITEM_FLAGS, MESSAGEBOX_STYLE, MessageBoxW,
    MoveWindow, PostQuitMessage, RegisterClassExW, SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, SendMessageW,
    SetForegroundWindow, SetTimer, ShowWindow, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    TrackPopupMenu, TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WNDCLASSEXW,
    WS_OVERLAPPEDWINDOW,
};
use windows::core::{PCWSTR, PWSTR};

const ITEM_STATE_SELECTED_FOCUSED: LIST_VIEW_ITEM_STATE_FLAGS =
    LIST_VIEW_ITEM_STATE_FLAGS(LVIS_SELECTED.0 | LVIS_FOCUSED.0);

// Child control IDs.
const IDC_TITLE: usize = 101;
const IDC_SEARCH: usize = 102;
const IDC_RUN_TASK: usize = 103;
const IDC_END_TASK: usize = 104;
const IDC_EFFICIENCY: usize = 105;
const IDC_LIST: usize = 106;

const TIMER_POLL: usize = 1;

// Menu commands.
const CMD_EXPAND: usize = 1;
const CMD_END_TASK: usize = 2;
const CMD_EFFICIENCY: usize = 3;
const CMD_OPEN_LOCATION: usize = 4;
const CMD_COPY_DETAILS: usize = 5;

const IDYES: i32 = 6;

// Window messages.
const WM_DESTROY: u32 = 0x0002;
const WM_SIZE: u32 = 0x0005;
const WM_COMMAND: u32 = 0x0111;
const WM_NOTIFY: u32 = 0x004E;
const WM_TIMER: u32 = 0x0113;
const WM_SETFONT: u32 = 0x0030;

// Control messages.
const EM_SETCUEBANNER: u32 = 0x1501;
const EN_CHANGE: u16 = 0x0300;

// Window/control styles (numeric to keep bindings independent).
const WS_CHILD: u32 = 0x4000_0000;
const WS_VISIBLE: u32 = 0x1000_0000;
const WS_TABSTOP: u32 = 0x0001_0000;
const WS_BORDER: u32 = 0x0080_0000;
const ES_AUTOHSCROLL: u32 = 0x0080;
const BS_PUSHBUTTON: u32 = 0x0000_0000;
const SS_LEFT: u32 = 0x0000_0000;

// Menu flags.
const MF_STRING: u32 = 0x0000;
const MF_GRAYED: u32 = 0x0001;
const MF_SEPARATOR: u32 = 0x0800;

// ListView extended style combination.
const EXT_LIST_STYLE: u32 = LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER | LVS_EX_INFOTIP;

// MessageBox flags.
const MB_OK: u32 = 0;
const MB_YESNO: u32 = 4;
const MB_ICONERROR: u32 = 0x10;
const MB_ICONWARNING: u32 = 0x30;
const MB_DEFBUTTON2: u32 = 0x100;

macro_rules! wide {
    ($s:expr) => {{
        let mut v: Vec<u16> = $s.encode_utf16().collect();
        v.push(0);
        v
    }};
}

thread_local! {
    static STATE: RefCell<Option<UiState>> = const { RefCell::new(None) };
}

/// Open the native Task Manager window and pump snapshots/action results.
pub fn run(
    snapshots: Receiver<Snapshot>,
    commands: Sender<AppCommand>,
    action_results: Receiver<ActionResult>,
) {
    unsafe {
        let icc = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_LISTVIEW_CLASSES,
        };
        let _ = InitCommonControlsEx(&icc);

        let module = GetModuleHandleW(None).unwrap_or_default();
        let instance = HINSTANCE(module.0);
        let class_name = wide!("OxetTaskManagerWindow");
        let window_title = wide!("Oxet Task Manager");

        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: Default::default(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(
                (windows::Win32::Graphics::Gdi::COLOR_WINDOW.0 + 1) as isize as *mut c_void,
            ),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            hIconSm: Default::default(),
        };
        let _ = RegisterClassExW(&wc);

        let style = WS_OVERLAPPEDWINDOW;
        let ex_style = WINDOW_EX_STYLE(0);
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 1320,
            bottom: 820,
        };
        let _ = AdjustWindowRectEx(&mut rect, style, false, ex_style);
        let win_w = rect.right - rect.left;
        let win_h = rect.bottom - rect.top;
        let screen_w = GetSystemMetrics(SM_CXSCREEN);
        let screen_h = GetSystemMetrics(SM_CYSCREEN);
        let x = ((screen_w - win_w) / 2).max(0);
        let y = ((screen_h - win_h) / 2).max(0);

        let hwnd = match CreateWindowExW(
            ex_style,
            PCWSTR(class_name.as_ptr()),
            PCWSTR(window_title.as_ptr()),
            style,
            x,
            y,
            win_w,
            win_h,
            None,
            None,
            Some(instance),
            None,
        ) {
            Ok(hwnd) => hwnd,
            Err(_) => return,
        };

        let state = UiState::new(hwnd, instance, snapshots, commands, action_results);
        STATE.with(|cell| *cell.borrow_mut() = Some(state));

        layout_children(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = windows::Win32::Graphics::Gdi::UpdateWindow(hwnd);

        let mut msg = windows::Win32::UI::WindowsAndMessaging::MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let destroying = msg == WM_DESTROY;
    let state = STATE.with(|cell| cell.borrow_mut().take());

    if let Some(mut state) = state {
        let result = state.handle_message(hwnd, msg, wparam, lparam);
        if !destroying {
            STATE.with(|cell| *cell.borrow_mut() = Some(state));
        }
        result
    } else {
        // SAFETY: Window procedure forwarding to the default handler.
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Column {
    Name = 0,
    Status = 1,
    Publisher = 2,
    Cpu = 3,
    Memory = 4,
    Disk = 5,
    Network = 6,
    Gpu = 7,
}

impl Column {
    const COUNT: usize = 8;

    fn from_index(index: usize) -> Option<Self> {
        match index {
            0 => Some(Self::Name),
            1 => Some(Self::Status),
            2 => Some(Self::Publisher),
            3 => Some(Self::Cpu),
            4 => Some(Self::Memory),
            5 => Some(Self::Disk),
            6 => Some(Self::Network),
            7 => Some(Self::Gpu),
            _ => None,
        }
    }

    fn sort_column(self) -> Option<ProcessSortColumn> {
        match self {
            Self::Name => Some(ProcessSortColumn::Name),
            Self::Status => Some(ProcessSortColumn::Status),
            Self::Publisher => Some(ProcessSortColumn::Publisher),
            Self::Cpu => Some(ProcessSortColumn::CpuPercent),
            Self::Memory => Some(ProcessSortColumn::Memory),
            Self::Disk => Some(ProcessSortColumn::Disk),
            Self::Network => Some(ProcessSortColumn::Network),
            Self::Gpu => Some(ProcessSortColumn::Gpu),
        }
    }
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
}

#[derive(Clone)]
struct DisplayRow {
    data: Option<ProcessRowData>,
    cells: [Vec<u16>; Column::COUNT],
}

impl DisplayRow {
    fn section(title: String) -> Self {
        let mut cells: [Vec<u16>; Column::COUNT] = std::array::from_fn(|_| vec![0]);
        cells[0] = wide!(title.as_str());
        Self { data: None, cells }
    }

    fn process(data: ProcessRowData) -> Self {
        let process = &data.process;
        let display_name = if data.is_root && data.has_children {
            format!(
                "{} {} ({})",
                if data.expanded { "▾" } else { "▸" },
                process.name,
                data.group_size
            )
        } else if data.is_root {
            format!("   {}", process.name)
        } else {
            format!("      {}", process.name)
        };
        let cells: [Vec<u16>; Column::COUNT] = [
            wide!(display_name.as_str()),
            wide!(if process.efficiency_mode {
                "Efficiency mode"
            } else {
                ""
            }),
            wide!(process.publisher.as_deref().unwrap_or("—")),
            wide!(format!("{}%", format_percent(process.cpu_percent)).as_str()),
            wide!(format_bytes(process.working_set_bytes).as_str()),
            wide!(format_disk_rate(process.disk_bytes_per_sec).as_str()),
            wide!(format_network_rate(process.network_megabits_per_sec).as_str()),
            wide!(format_gpu_percent(process.gpu_percent).as_str()),
        ];
        Self {
            data: Some(data),
            cells,
        }
    }

    fn process_key(&self) -> Option<ProcessKey> {
        self.data.as_ref().map(|data| data.process.key)
    }
}

struct UiState {
    hwnd: HWND,
    list: HWND,
    search: HWND,
    run_button: HWND,
    end_button: HWND,
    efficiency_button: HWND,
    title: HWND,
    title_font: HFONT,
    snapshots: Receiver<Snapshot>,
    commands: Sender<AppCommand>,
    results: Receiver<ActionResult>,
    snapshot: Option<Snapshot>,
    processes: Vec<ProcessSnapshot>,
    sort: ProcessSort,
    rows: Vec<DisplayRow>,
    expanded: HashSet<ProcessKey>,
    selected: Option<ProcessKey>,
    search_query: String,
}

impl UiState {
    fn new(
        hwnd: HWND,
        instance: HINSTANCE,
        snapshots: Receiver<Snapshot>,
        commands: Sender<AppCommand>,
        results: Receiver<ActionResult>,
    ) -> Self {
        let default_font = unsafe { GetStockObject(DEFAULT_GUI_FONT) };
        let title_font_name = wide!("Segoe UI");
        let title_font = unsafe {
            CreateFontW(
                -18,
                0,
                0,
                0,
                700,
                0,
                0,
                0,
                FONT_CHARSET(1),
                FONT_OUTPUT_PRECISION(0),
                FONT_CLIP_PRECISION(0),
                FONT_QUALITY(5),
                0,
                PCWSTR(title_font_name.as_ptr()),
            )
        };

        let title = create_control(
            "STATIC",
            "Processes",
            WS_CHILD | WS_VISIBLE | SS_LEFT,
            12,
            10,
            110,
            28,
            hwnd,
            IDC_TITLE,
            instance,
        );
        let search = create_control(
            "EDIT",
            "",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL,
            250,
            10,
            360,
            26,
            hwnd,
            IDC_SEARCH,
            instance,
        );
        let run_button = create_control(
            "BUTTON",
            "Run new task",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON,
            800,
            10,
            110,
            28,
            hwnd,
            IDC_RUN_TASK,
            instance,
        );
        let end_button = create_control(
            "BUTTON",
            "End task",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON,
            916,
            10,
            86,
            28,
            hwnd,
            IDC_END_TASK,
            instance,
        );
        let efficiency_button = create_control(
            "BUTTON",
            "Efficiency mode",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON,
            1008,
            10,
            120,
            28,
            hwnd,
            IDC_EFFICIENCY,
            instance,
        );

        let list_style = WS_CHILD
            | WS_VISIBLE
            | WS_TABSTOP
            | WS_BORDER
            | LVS_REPORT
            | LVS_SINGLESEL
            | LVS_SHOWSELALWAYS
            | LVS_OWNERDATA;
        let list = create_control(
            "SysListView32",
            "",
            list_style,
            12,
            48,
            1000,
            500,
            hwnd,
            IDC_LIST,
            instance,
        );

        for control in [title, search, run_button, end_button, efficiency_button] {
            set_font(control, default_font);
        }
        set_font(list, default_font);
        set_font(title, HGDIOBJ(title_font.0));

        // Search cue banner.
        let cue = wide!("Type a name, publisher, or PID to search");
        send(search, EM_SETCUEBANNER, 0, cue.as_ptr() as isize);

        // Extended ListView styles.
        send(
            list,
            LVM_SETEXTENDEDLISTVIEWSTYLE,
            0,
            EXT_LIST_STYLE as isize,
        );
        let columns: [(&str, i32, LVCOLUMNW_FORMAT); Column::COUNT] = [
            ("Name", 380, LVCFMT_LEFT),
            ("Status", 125, LVCFMT_LEFT),
            ("Publisher", 170, LVCFMT_LEFT),
            ("CPU", 85, LVCFMT_RIGHT),
            ("Memory", 95, LVCFMT_RIGHT),
            ("Disk", 95, LVCFMT_RIGHT),
            ("Network", 95, LVCFMT_RIGHT),
            ("GPU", 65, LVCFMT_RIGHT),
        ];
        for (index, (text, width, format)) in columns.iter().enumerate() {
            insert_column(list, index as i32, text, *width, *format);
        }

        let mut state = Self {
            hwnd,
            list,
            search,
            run_button,
            end_button,
            efficiency_button,
            title,
            title_font,
            snapshots,
            commands,
            results,
            snapshot: None,
            processes: Vec::new(),
            sort: ProcessSort::default(),
            rows: Vec::new(),
            expanded: HashSet::new(),
            selected: None,
            search_query: String::new(),
        };
        let _ = &mut state;
        state.sync_buttons();
        unsafe {
            SetTimer(Some(hwnd), TIMER_POLL, 120, None);
        }
        state
    }

    fn handle_message(&mut self, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match msg {
            WM_SIZE => {
                layout_children(hwnd);
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == TIMER_POLL => {
                self.poll_background();
                LRESULT(0)
            }
            WM_COMMAND => {
                let id = wparam.0 & 0xFFFF;
                let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
                match id {
                    IDC_SEARCH if code == EN_CHANGE => {
                        self.search_query = get_window_text(self.search);
                        self.rebuild_rows();
                        self.sync_list();
                    }
                    IDC_RUN_TASK => self.open_run_dialog(),
                    IDC_END_TASK => self.request_end_selected(),
                    IDC_EFFICIENCY => self.toggle_selected_efficiency(),
                    _ => {
                        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                    }
                }
                LRESULT(0)
            }
            WM_NOTIFY => self.handle_notify(hwnd, lparam),
            WM_DESTROY => {
                unsafe {
                    let _ = DeleteObject(HGDIOBJ(self.title_font.0));
                    PostQuitMessage(0);
                }
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    fn poll_background(&mut self) {
        let mut latest = None;
        while let Ok(snapshot) = self.snapshots.try_recv() {
            latest = Some(snapshot);
        }
        if let Some(snapshot) = latest {
            self.apply_snapshot(snapshot);
        }
        while let Ok(result) = self.results.try_recv() {
            if !result.ok {
                show_message(
                    self.hwnd,
                    &result.message,
                    "Oxet Task Manager",
                    MB_OK | MB_ICONERROR,
                );
            }
        }
    }

    fn apply_snapshot(&mut self, snapshot: Snapshot) {
        self.processes.clear();
        self.processes.extend(snapshot.processes.iter().cloned());
        self.snapshot = Some(snapshot);
        self.rebuild_rows();
        self.sync_list();
    }

    fn rebuild_rows(&mut self) {
        let groups = build_process_groups(&self.processes, self.sort);
        let query = self.search_query.trim().to_lowercase();
        let searching = !query.is_empty();
        let mut rows: Vec<DisplayRow> = Vec::new();

        for category in ProcessCategory::ALL {
            let mut category_rows: Vec<DisplayRow> = Vec::new();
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

                category_rows.push(DisplayRow::process(ProcessRowData {
                    process: group.aggregate.clone(),
                    group_root: group.root,
                    group_size: group.members.len(),
                    is_root: true,
                    has_children,
                    expanded,
                    targets,
                }));

                if expanded {
                    for child in group.members.iter().skip(1) {
                        if searching && !matches_query(child, &query) {
                            continue;
                        }
                        category_rows.push(DisplayRow::process(ProcessRowData {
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
                        }));
                    }
                }
            }

            if group_count > 0 {
                rows.push(DisplayRow::section(format!(
                    "{} ({group_count})",
                    category.title()
                )));
                rows.extend(category_rows);
            }
        }

        self.rows = rows;
        if let Some(selected) = self.selected
            && !self
                .rows
                .iter()
                .any(|row| row.process_key() == Some(selected))
        {
            self.selected = None;
        }
    }

    fn sync_list(&self) {
        let count = self.rows.len();
        send(self.list, LVM_SETITEMCOUNT, count, 0);

        let mut clear = LVITEMW {
            stateMask: ITEM_STATE_SELECTED_FOCUSED,
            state: Default::default(),
            ..Default::default()
        };
        send(
            self.list,
            LVM_SETITEMSTATE,
            usize::MAX,
            &mut clear as *mut LVITEMW as isize,
        );

        if let Some(selected) = self.selected
            && let Some(index) = self
                .rows
                .iter()
                .position(|row| row.process_key() == Some(selected))
        {
            let mut item = LVITEMW {
                stateMask: ITEM_STATE_SELECTED_FOCUSED,
                state: ITEM_STATE_SELECTED_FOCUSED,
                ..Default::default()
            };
            send(
                self.list,
                LVM_SETITEMSTATE,
                index,
                &mut item as *mut LVITEMW as isize,
            );
        }

        self.update_headers();
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(self.list), None, false);
        }
    }

    fn update_headers(&self) {
        let (cpu, memory, disk, network, gpu) = match &self.snapshot {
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
        let arrow = |column: Column| -> &'static str {
            let Some(sort_column) = column.sort_column() else {
                return "";
            };
            if self.sort.column != sort_column {
                return "";
            }
            match self.sort.direction {
                SortDirection::Ascending => " ↑",
                SortDirection::Descending => " ↓",
            }
        };
        let labels = [
            format!("Name{}", arrow(Column::Name)),
            format!("Status{}", arrow(Column::Status)),
            format!("Publisher{}", arrow(Column::Publisher)),
            format!("CPU {}{}", format_percent_header(cpu), arrow(Column::Cpu)),
            format!(
                "Memory {}{}",
                format_percent_header(memory),
                arrow(Column::Memory)
            ),
            format!(
                "Disk {}{}",
                format_percent_header(disk),
                arrow(Column::Disk)
            ),
            format!(
                "Network {}{}",
                format_percent_header(network),
                arrow(Column::Network)
            ),
            format!("GPU {}{}", format_percent_header(gpu), arrow(Column::Gpu)),
        ];
        for (index, label) in labels.iter().enumerate() {
            let mut text = wide!(label.as_str());
            let column = LVCOLUMNW {
                mask: LVCF_TEXT,
                pszText: PWSTR(text.as_mut_ptr()),
                ..Default::default()
            };
            send(
                self.list,
                LVM_SETCOLUMNW,
                index,
                &column as *const LVCOLUMNW as isize,
            );
        }
    }

    fn handle_notify(&mut self, hwnd: HWND, lparam: LPARAM) -> LRESULT {
        let header = unsafe { &*(lparam.0 as *const NMHDR) };
        if header.hwndFrom != self.list {
            return unsafe { DefWindowProcW(hwnd, WM_NOTIFY, WPARAM(0), lparam) };
        }

        match header.code {
            LVN_GETDISPINFOW => {
                let info = unsafe { &mut *(lparam.0 as *mut NMLVDISPINFOW) };
                let row_index = info.item.iItem as usize;
                let sub_index = info.item.iSubItem as usize;
                let cell = self
                    .rows
                    .get_mut(row_index)
                    .and_then(|row| row.cells.get_mut(sub_index));
                if let Some(cell) = cell {
                    info.item.pszText = PWSTR(cell.as_mut_ptr());
                    info.item.cchTextMax = cell.len() as i32;
                }
                LRESULT(0)
            }
            LVN_COLUMNCLICK => {
                let info = unsafe { &*(lparam.0 as *const NMLISTVIEW) };
                if let Some(column) = Column::from_index(info.iSubItem as usize)
                    && let Some(sort_column) = column.sort_column()
                {
                    self.sort = self.sort.toggled(sort_column);
                    self.rebuild_rows();
                    self.sync_list();
                }
                LRESULT(0)
            }
            LVN_ITEMCHANGED => {
                let info = unsafe { &*(lparam.0 as *const NMLISTVIEW) };
                let selected_now = info.uNewState & LVIS_SELECTED.0 != 0;
                let selected_before = info.uOldState & LVIS_SELECTED.0 != 0;
                if selected_now && !selected_before && info.iItem >= 0 {
                    let index = info.iItem as usize;
                    if self.rows.get(index).is_some_and(|row| row.data.is_none()) {
                        // Category headers are not processes: clear selection.
                        let mut item = LVITEMW {
                            stateMask: ITEM_STATE_SELECTED_FOCUSED,
                            state: Default::default(),
                            ..Default::default()
                        };
                        send(
                            self.list,
                            LVM_SETITEMSTATE,
                            index,
                            &mut item as *mut LVITEMW as isize,
                        );
                        self.selected = None;
                        self.sync_buttons();
                    } else {
                        self.set_selected_index(index, false);
                    }
                } else if selected_before && !selected_now && info.iItem >= 0 {
                    let current = self.current_selected_index();
                    if let Some(index) = current {
                        self.set_selected_index(index as usize, false);
                    } else {
                        self.selected = None;
                        self.sync_buttons();
                    }
                }
                LRESULT(0)
            }
            NM_CLICK | NM_DBLCLK => {
                let info = unsafe { &*(lparam.0 as *const NMITEMACTIVATE) };
                if info.iItem >= 0 {
                    let index = info.iItem as usize;
                    let row = self.rows.get(index);
                    let toggle_area =
                        header.code == NM_DBLCLK || info.iSubItem == 0 && info.ptAction.x < 44;
                    if toggle_area {
                        let target = row.and_then(|row| {
                            row.data.as_ref().and_then(|data| {
                                (data.is_root && data.has_children).then_some(data.group_root)
                            })
                        });
                        if let Some(group_root) = target {
                            self.expanded_toggle(group_root, index);
                            return LRESULT(0);
                        }
                    }
                }
                LRESULT(0)
            }
            NM_RCLICK => {
                let info = unsafe { &*(lparam.0 as *const NMITEMACTIVATE) };
                if info.iItem >= 0 {
                    self.show_context_menu(info.iItem as usize);
                }
                LRESULT(0)
            }
            LVN_KEYDOWN => {
                let info = unsafe { &*(lparam.0 as *const NMLVKEYDOWN) };
                if (info.wVKey == 0x20 || info.wVKey == 0x0D)
                    && let Some(index) = self.current_selected_index()
                {
                    let target = self.rows.get(index as usize).and_then(|row| {
                        row.data.as_ref().and_then(|data| {
                            (data.is_root && data.has_children)
                                .then_some((data.group_root, index as usize))
                        })
                    });
                    if let Some((root, idx)) = target {
                        self.expanded_toggle(root, idx);
                    }
                }
                LRESULT(0)
            }
            _ => LRESULT(0),
        }
    }

    fn current_selected_index(&self) -> Option<i32> {
        let result = send(
            self.list,
            LVM_GETNEXTITEM,
            usize::MAX,
            LVNI_SELECTED as isize,
        );
        (result.0 >= 0).then_some(result.0 as i32)
    }

    fn set_selected_index(&mut self, index: usize, focus_list: bool) {
        if focus_list {
            // Native selection via LVM_SETITEMSTATE below; focus not required.
        }
        self.selected = self.rows.get(index).and_then(|row| row.process_key());
        self.sync_buttons();
    }

    fn sync_buttons(&self) {
        let has_selection = self
            .selected
            .is_some_and(|key| self.rows.iter().any(|row| row.process_key() == Some(key)));
        unsafe {
            let _ = EnableWindow(self.end_button, has_selection);
            let _ = EnableWindow(self.efficiency_button, has_selection);
        }
    }

    fn expanded_toggle(&mut self, group_root: ProcessKey, selected_index: usize) {
        self.selected = self
            .rows
            .get(selected_index)
            .and_then(|row| row.process_key())
            .or(Some(group_root));
        if !self.expanded.remove(&group_root) {
            self.expanded.insert(group_root);
        }
        self.rebuild_rows();
        self.sync_list();
        self.sync_buttons();
    }

    fn selected_row(&self) -> Option<&DisplayRow> {
        let key = self.selected?;
        self.rows.iter().find(|row| row.process_key() == Some(key))
    }

    fn open_run_dialog(&self) {
        match Command::new("rundll32.exe")
            .args(["shell32.dll,#61"])
            .spawn()
        {
            Ok(_) => {}
            Err(error) => show_message(
                self.hwnd,
                &format!("Could not open the Run dialog: {error}"),
                "Oxet Task Manager",
                MB_OK | MB_ICONERROR,
            ),
        }
    }

    fn request_end_selected(&mut self) {
        let Some(row) = self.selected_row().cloned() else {
            return;
        };
        let Some(data) = row.data else {
            return;
        };
        let label = if data.is_root && data.group_size > 1 {
            format!("{} ({} processes)", data.process.name, data.group_size)
        } else {
            format!("{} (PID {})", data.process.name, data.process.key.pid)
        };
        let message = format!("End {label}? Unsaved data may be lost.");
        let answer = unsafe {
            MessageBoxW(
                Some(self.hwnd),
                PCWSTR(wide!(message.as_str()).as_ptr()),
                PCWSTR(wide!("End task").as_ptr()),
                MESSAGEBOX_STYLE(MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2),
            )
        };
        if answer.0 == IDYES {
            self.send_command(AppCommand::EndTask {
                targets: data.targets,
            });
        }
    }

    fn toggle_selected_efficiency(&mut self) {
        let Some(row) = self.selected_row().cloned() else {
            return;
        };
        let Some(data) = row.data else {
            return;
        };
        let enabled = !data.targets.iter().all(|target| target.efficiency_mode);
        self.send_command(AppCommand::SetEfficiencyMode {
            targets: data.targets,
            enabled,
        });
    }

    fn send_command(&self, command: AppCommand) {
        if self.commands.send(command).is_err() {
            show_message(
                self.hwnd,
                "The action worker is not available.",
                "Oxet Task Manager",
                MB_OK | MB_ICONERROR,
            );
        }
    }

    fn show_context_menu(&mut self, index: usize) {
        let Some(clicked_key) = self.rows.get(index).and_then(|row| row.process_key()) else {
            return;
        };
        self.selected = Some(clicked_key);

        // Resolve the row by identity at action time. The snapshot timer may
        // rebuild/reorder rows while the menu is open, so indices are never
        // trusted for actions.
        let Some(current_index) = self
            .rows
            .iter()
            .position(|row| row.process_key() == Some(clicked_key))
        else {
            return;
        };
        let Some(data) = self.rows[current_index].data.clone() else {
            return;
        };

        let mut item = LVITEMW {
            stateMask: ITEM_STATE_SELECTED_FOCUSED,
            state: ITEM_STATE_SELECTED_FOCUSED,
            ..Default::default()
        };
        send(
            self.list,
            LVM_SETITEMSTATE,
            current_index,
            &mut item as *mut LVITEMW as isize,
        );
        self.sync_buttons();

        let mut point = POINT::default();
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut point) };
        let menu = unsafe { CreatePopupMenu() }.unwrap_or_default();
        if menu.0.is_null() {
            return;
        }

        if data.group_size > 1 {
            let expanded =
                self.expanded.contains(&data.group_root) || !self.search_query.trim().is_empty();
            menu_append(
                menu,
                if expanded { "Collapse" } else { "Expand" },
                CMD_EXPAND,
                true,
            );
            menu_separator(menu);
        }
        menu_append(menu, "End task", CMD_END_TASK, true);
        let all_efficiency = data.targets.iter().all(|target| target.efficiency_mode);
        menu_append(
            menu,
            if all_efficiency {
                "Turn off efficiency mode"
            } else {
                "Efficiency mode"
            },
            CMD_EFFICIENCY,
            true,
        );
        menu_separator(menu);
        menu_append(
            menu,
            "Open file location",
            CMD_OPEN_LOCATION,
            data.process.executable_path.is_some(),
        );
        menu_append(menu, "Copy details", CMD_COPY_DETAILS, true);

        let command = unsafe {
            TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_LEFTALIGN,
                point.x,
                point.y,
                None,
                self.hwnd,
                None,
            )
        }
        .0 as usize;
        unsafe {
            let _ = DestroyMenu(menu);
        }

        match command {
            CMD_EXPAND => {
                let root = data.group_root;
                self.selected = Some(data.process.key);
                if !self.expanded.remove(&root) {
                    self.expanded.insert(root);
                }
                self.rebuild_rows();
                self.sync_list();
                self.sync_buttons();
            }
            CMD_END_TASK => self.request_end_selected(),
            CMD_EFFICIENCY => self.toggle_selected_efficiency(),
            CMD_OPEN_LOCATION => {
                if let Some(path) = data.process.executable_path {
                    self.send_command(AppCommand::OpenFileLocation {
                        display_name: data.process.name,
                        path,
                    });
                }
            }
            CMD_COPY_DETAILS => {
                let details = process_details(&data.process);
                if copy_to_clipboard(self.hwnd, &details) {
                    // Successful copy is silent, like native Task Manager.
                } else {
                    show_message(
                        self.hwnd,
                        "Could not copy process details to the clipboard.",
                        "Oxet Task Manager",
                        MB_OK | MB_ICONERROR,
                    );
                }
            }
            _ => {}
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn create_control(
    class: &str,
    text: &str,
    style: u32,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    parent: HWND,
    id: usize,
    instance: HINSTANCE,
) -> HWND {
    let class = wide!(class);
    let text = wide!(text);
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class.as_ptr()),
            PCWSTR(text.as_ptr()),
            WINDOW_STYLE(style),
            x,
            y,
            width,
            height,
            Some(parent),
            Some(HMENU(id as *mut c_void)),
            Some(instance),
            None,
        )
        .unwrap_or_default()
    }
}

fn set_font(control: HWND, font: HGDIOBJ) {
    send(control, WM_SETFONT, font.0 as usize, 1);
}

fn insert_column(list: HWND, index: i32, text: &str, width: i32, format: LVCOLUMNW_FORMAT) {
    let mut text = wide!(text);
    let column = LVCOLUMNW {
        mask: LVCOLUMNW_MASK(LVCF_TEXT.0 | LVCF_WIDTH.0 | LVCF_FMT.0 | LVCF_SUBITEM.0),
        fmt: format,
        cx: width,
        pszText: PWSTR(text.as_mut_ptr()),
        iSubItem: index,
        ..Default::default()
    };
    send(
        list,
        LVM_INSERTCOLUMNW,
        index as usize,
        &column as *const LVCOLUMNW as isize,
    );
}

fn layout_children(hwnd: HWND) {
    STATE.with(|cell| {
        let borrow = cell.borrow();
        let Some(state) = borrow.as_ref() else {
            return;
        };
        let mut rect = RECT::default();
        unsafe {
            let _ = GetClientRect(hwnd, &mut rect);
        }
        let width = (rect.right - rect.left).max(800);
        let height = (rect.bottom - rect.top).max(400);
        unsafe {
            let _ = MoveWindow(state.title, 14, 10, 110, 28, true);
            let buttons_w = 112 + 8 + 88 + 8 + 128;
            let buttons_x = (width - 14 - buttons_w).max(400);
            let _ = MoveWindow(
                state.efficiency_button,
                buttons_x + 112 + 8 + 88 + 8,
                10,
                128,
                28,
                true,
            );
            let _ = MoveWindow(state.end_button, buttons_x + 112 + 8, 10, 88, 28, true);
            let _ = MoveWindow(state.run_button, buttons_x, 10, 112, 28, true);
            let search_w = 360.min((buttons_x - 230).max(160));
            let _ = MoveWindow(state.search, 132, 10, search_w, 26, true);
            let _ = MoveWindow(state.list, 12, 48, width - 24, height - 60, true);
        }
    });
}

fn send(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> LRESULT {
    unsafe { SendMessageW(hwnd, msg, Some(WPARAM(wparam)), Some(LPARAM(lparam))) }
}

fn get_window_text(hwnd: HWND) -> String {
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 {
        return String::new();
    }
    let mut buffer = vec![0u16; len as usize + 1];
    let copied = unsafe { GetWindowTextW(hwnd, &mut buffer) };
    if copied <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buffer[..copied as usize])
}

fn menu_append(menu: HMENU, label: &str, id: usize, enabled: bool) {
    let text = wide!(label);
    let mut flags = MF_STRING;
    if !enabled {
        flags |= MF_GRAYED;
    }
    unsafe {
        let _ = AppendMenuW(menu, MENU_ITEM_FLAGS(flags), id, PCWSTR(text.as_ptr()));
    }
}

fn menu_separator(menu: HMENU) {
    unsafe {
        let _ = AppendMenuW(menu, MENU_ITEM_FLAGS(MF_SEPARATOR), 0, PCWSTR::null());
    }
}

fn show_message(hwnd: HWND, message: &str, title: &str, flags: u32) {
    let message = wide!(message);
    let title = wide!(title);
    unsafe {
        let _ = MessageBoxW(
            Some(hwnd),
            PCWSTR(message.as_ptr()),
            PCWSTR(title.as_ptr()),
            MESSAGEBOX_STYLE(flags),
        );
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
        "{} (PID {})\r\nPublisher: {}\r\nStatus: {}\r\nCPU: {}%\r\nMemory: {}\r\nDisk: {}\r\nNetwork: {}\r\nGPU: {}\r\nPath: {}",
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

fn copy_to_clipboard(hwnd: HWND, text: &str) -> bool {
    let data: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = data.len() * size_of::<u16>();
    unsafe {
        if OpenClipboard(Some(hwnd)).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let Ok(handle) = GlobalAlloc(GMEM_MOVEABLE, bytes) else {
            let _ = CloseClipboard();
            return false;
        };
        let pointer = GlobalLock(handle);
        if pointer.is_null() {
            let _ = CloseClipboard();
            return false;
        }
        std::ptr::copy_nonoverlapping(data.as_ptr() as *const u8, pointer as *mut u8, bytes);
        let _ = GlobalUnlock(handle);
        // CF_UNICODETEXT = 13.
        let success = SetClipboardData(13, Some(HANDLE(handle.0))).is_ok();
        let _ = CloseClipboard();
        success
    }
}
