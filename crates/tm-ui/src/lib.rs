//! Native Win32 presentation layer for Oxet Task Manager.
//!
//! This crate uses only Win32 common controls (ListView, Edit, Button, Static)
//! and a classic message loop. There is no webview, GPU renderer, or embedded
//! runtime. `tm-core` and `tm-win` remain unchanged from the previous UI.

#![cfg_attr(not(windows), allow(unused))]

use std::collections::{HashMap, HashSet};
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
use windows::Win32::Foundation::{
    COLORREF, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Dwm::{DWMWINDOWATTRIBUTE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreatePen, CreateSolidBrush, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT,
    DT_RIGHT, DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawTextW, EndPaint, FONT_CHARSET,
    FONT_CLIP_PRECISION, FONT_OUTPUT_PRECISION, FONT_QUALITY, FillRect, HBRUSH, HDC, HFONT,
    HGDIOBJ, HPEN, InvalidateRect, PAINTSTRUCT, PS_SOLID, RestoreDC, RoundRect, SaveDC,
    SelectObject, SetBkColor, SetBkMode, SetTextColor, TRANSPARENT, UpdateWindow,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::UI::Controls::{
    CDDS_ITEMPREPAINT, CDDS_PREPAINT, CDRF_DODEFAULT, CDRF_NOTIFYITEMDRAW, CDRF_SKIPDEFAULT,
    DRAWITEMSTRUCT, HIMAGELIST, ICC_LISTVIEW_CLASSES, ILC_COLOR32, INITCOMMONCONTROLSEX,
    ImageList_Create, ImageList_Destroy, InitCommonControlsEx, LIST_VIEW_ITEM_STATE_FLAGS,
    LVCF_FMT, LVCF_SUBITEM, LVCF_TEXT, LVCF_WIDTH, LVCFMT_LEFT, LVCFMT_RIGHT, LVCOLUMNW,
    LVCOLUMNW_FORMAT, LVCOLUMNW_MASK, LVHITTESTINFO, LVIS_FOCUSED, LVIS_SELECTED, LVITEMW,
    LVM_GETNEXTITEM, LVM_HITTEST, LVM_INSERTCOLUMNW, LVM_SETBKCOLOR, LVM_SETCOLUMNWIDTH,
    LVM_SETEXTENDEDLISTVIEWSTYLE, LVM_SETIMAGELIST, LVM_SETITEMCOUNT, LVM_SETITEMSTATE,
    LVM_SETTEXTBKCOLOR, LVM_SETTEXTCOLOR, LVN_COLUMNCLICK, LVN_GETDISPINFOW, LVN_ITEMCHANGED,
    LVN_KEYDOWN, LVNI_SELECTED, LVS_EX_DOUBLEBUFFER, LVS_EX_FULLROWSELECT, LVS_EX_INFOTIP,
    LVS_NOCOLUMNHEADER, LVS_OWNERDATA, LVS_REPORT, LVS_SHOWSELALWAYS, LVS_SINGLESEL, LVSIL_SMALL,
    NM_CLICK, NM_CUSTOMDRAW, NM_DBLCLK, NM_RCLICK, NMHDR, NMITEMACTIVATE, NMLISTVIEW,
    NMLVCUSTOMDRAW, NMLVDISPINFOW, NMLVKEYDOWN, SetWindowTheme,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, ReleaseCapture, SetCapture};
use windows::Win32::UI::Shell::{SHFILEINFOW, SHGFI_ICON, SHGFI_SMALLICON, SHGetFileInfoW};
use windows::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, AppendMenuW, CreatePopupMenu, CreateWindowExW, DI_NORMAL, DefWindowProcW,
    DestroyIcon, DestroyMenu, DispatchMessageW, DrawIconEx, GWLP_USERDATA, GetClientRect,
    GetCursorPos, GetMessageW, GetSystemMetrics, GetWindowLongPtrW, GetWindowTextLengthW,
    GetWindowTextW, HICON, HMENU, IDC_ARROW, IDC_SIZEWE, IDI_APPLICATION, LoadCursorW, LoadIconW,
    MENU_ITEM_FLAGS, MESSAGEBOX_STYLE, MessageBoxW, MoveWindow, PostQuitMessage, RegisterClassExW,
    SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, SendMessageW, SetCursor, SetForegroundWindow, SetTimer,
    SetWindowLongPtrW, ShowWindow, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu,
    TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
    WindowFromPoint,
};
use windows::core::{PCSTR, PCWSTR, PWSTR};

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
const WM_PAINT: u32 = 0x000F;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_DRAWITEM: u32 = 0x002B;
const WM_COMMAND: u32 = 0x0111;
const WM_NOTIFY: u32 = 0x004E;
const WM_TIMER: u32 = 0x0113;
const WM_SETFONT: u32 = 0x0030;
const WM_CTLCOLOREDIT: u32 = 0x0133;
const WM_CTLCOLORSTATIC: u32 = 0x0138;
const WM_GETMINMAXINFO: u32 = 0x0024;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_SETCURSOR: u32 = 0x0020;
const WM_CAPTURECHANGED: u32 = 0x0215;

// Owner-draw button states.
const ODS_SELECTED: u32 = 0x0001;
const ODS_DISABLED: u32 = 0x0004;

// Dark theme palette (COLORREF is 0x00BBGGRR).
const C_BG: COLORREF = COLORREF(0x001C1C1C);
const C_TABLE_BG: COLORREF = COLORREF(0x001A1A1A);
const C_HEADER_BG: COLORREF = COLORREF(0x00242424);
const C_SECTION_BG: COLORREF = COLORREF(0x00222222);
const C_SELECTED_BG: COLORREF = COLORREF(0x003C3833);
const C_HEAT_BASE: COLORREF = COLORREF(0x00402E1F);
const C_HEAT_TOP: COLORREF = COLORREF(0x00B56D2D);
const C_CELL_LINE: COLORREF = COLORREF(0x00383838);
const C_TEXT: COLORREF = COLORREF(0x00F0F0F0);
const C_MUTED: COLORREF = COLORREF(0x00B8B8B8);
const C_DIM: COLORREF = COLORREF(0x008E8E8E);
const C_ACCENT: COLORREF = COLORREF(0x00FFC24C);
const C_GREEN: COLORREF = COLORREF(0x008FD87B);
const C_BUTTON_BG: COLORREF = COLORREF(0x002B2B2B);
const C_BUTTON_DISABLED: COLORREF = COLORREF(0x00232323);
const C_BUTTON_PRESSED: COLORREF = COLORREF(0x00363636);
const C_BORDER: COLORREF = COLORREF(0x00363636);
const C_SEARCH_BG: COLORREF = COLORREF(0x00282828);
const C_SEPARATOR: COLORREF = COLORREF(0x002A2A2A);

// Fixed column widths; Name takes the remaining width.
const COLUMN_WIDTHS: [i32; 8] = [0, 124, 170, 76, 88, 88, 88, 66];
const MIN_WIDTHS: [i32; 8] = [220, 104, 120, 68, 76, 76, 76, 60];

const CDDS_PREPAINT_STAGE: u32 = CDDS_PREPAINT.0;
const CDDS_ITEMPREPAINT_STAGE: u32 = CDDS_ITEMPREPAINT.0;

// Control messages.
const EM_SETCUEBANNER: u32 = 0x1501;
const EN_CHANGE: u16 = 0x0300;

// Window/control styles (numeric to keep bindings independent).
const WS_CHILD: u32 = 0x4000_0000;
const WS_VISIBLE: u32 = 0x1000_0000;
const WS_TABSTOP: u32 = 0x0001_0000;
const ES_AUTOHSCROLL: u32 = 0x0080;
const BS_OWNERDRAW: u32 = 0x0000_000B;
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

/// Open the native Task Manager window and pump snapshots/action results.
pub fn run(
    snapshots: Receiver<Snapshot>,
    commands: Sender<AppCommand>,
    action_results: Receiver<ActionResult>,
) {
    unsafe {
        enable_dark_native_menus();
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
            hbrBackground: HBRUSH(std::ptr::null_mut()),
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

        // Dark Windows 11 title bar and rounded corners.
        let dark = 1i32;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWINDOWATTRIBUTE(20),
            &dark as *const i32 as *const c_void,
            size_of::<i32>() as u32,
        );
        let corners = 2i32;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWINDOWATTRIBUTE(33),
            &corners as *const i32 as *const c_void,
            size_of::<i32>() as u32,
        );

        let state = UiState::new(hwnd, instance, snapshots, commands, action_results);
        let state_ptr = Box::into_raw(Box::new(state));
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);

        layout_children(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = UpdateWindow(hwnd);

        let mut msg = windows::Win32::UI::WindowsAndMessaging::MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// Ask Windows' built-in menu/control theme engine for dark native popups
/// (context menus, message boxes) where the OS supports it.
unsafe fn enable_dark_native_menus() {
    let name = wide!("uxtheme.dll");
    // SAFETY: Standard dynamic lookup; failures simply leave system defaults.
    let Ok(module) = (unsafe { LoadLibraryW(PCWSTR(name.as_ptr())) }) else {
        return;
    };
    let set_mode = unsafe { GetProcAddress(module, PCSTR(c"SetPreferredAppMode".as_ptr().cast())) };
    if let Some(function) = set_mode {
        // SAFETY: Signature is the documented-by-community SetPreferredAppMode(int).
        let function: unsafe extern "system" fn(i32) -> i32 =
            unsafe { std::mem::transmute(function) };
        let _ = unsafe { function(2) }; // ForceDark
    }
    let flush = unsafe { GetProcAddress(module, PCSTR(c"FlushMenuThemes".as_ptr().cast())) };
    if let Some(function) = flush {
        // SAFETY: FlushMenuThemes takes no arguments.
        let function: unsafe extern "system" fn() = unsafe { std::mem::transmute(function) };
        unsafe { function() };
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: The pointer is installed in GWLP_USERDATA right after UiState is
    // boxed, stays valid until WM_DESTROY, and is cleared before freeing.
    let pointer = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut UiState;
    if pointer.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    // SAFETY: See above. Keeping state reachable during re-entrant messages
    // (custom draw, virtual-list text, nested popup loops) is essential.
    let state = unsafe { &mut *pointer };
    let result = state.handle_message(hwnd, msg, wparam, lparam);
    if msg == WM_DESTROY {
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(Box::from_raw(pointer));
        }
    }
    result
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
    icon: Option<HICON>,
}

impl DisplayRow {
    fn section(title: String) -> Self {
        let mut cells: [Vec<u16>; Column::COUNT] = std::array::from_fn(|_| vec![0]);
        cells[0] = wide!(title.as_str());
        Self {
            data: None,
            cells,
            icon: None,
        }
    }

    fn process(data: ProcessRowData) -> Self {
        let process = &data.process;
        let display_name = if data.is_root && data.has_children {
            format!("{} ({})", process.name, data.group_size)
        } else {
            process.name.clone()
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
            wide!(format_bytes(process.private_working_set_bytes).as_str()),
            wide!(format_disk_rate(process.disk_bytes_per_sec).as_str()),
            wide!(format_network_rate(process.network_megabits_per_sec).as_str()),
            wide!(format_gpu_percent(process.gpu_percent).as_str()),
        ];
        Self {
            data: Some(data),
            cells,
            icon: None,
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
    image_list: HIMAGELIST,
    brush_bg: HBRUSH,
    brush_table: HBRUSH,
    brush_header: HBRUSH,
    brush_section: HBRUSH,
    brush_selected: HBRUSH,
    brush_button: HBRUSH,
    brush_button_disabled: HBRUSH,
    brush_button_pressed: HBRUSH,
    brush_search: HBRUSH,
    brush_line: HBRUSH,
    icon_font: HFONT,
    default_icon: HICON,
    icon_cache: HashMap<String, HICON>,
    hovered_row: Option<usize>,
    hovered_button: Option<u32>,
    resize: Option<ResizeState>,
    pen_border: HPEN,
    pen_separator: HPEN,
    font_title: HFONT,
    font_cell: HFONT,
    font_bold: HFONT,
    font_header_value: HFONT,
    font_header_label: HFONT,
    font_button: HFONT,
    col_widths: [i32; Column::COUNT],
    header_rect: RECT,
    search_rect: RECT,
    list_width: i32,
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

#[derive(Clone, Copy)]
struct ResizeState {
    boundary: usize,
    start_x: i32,
    left_width: i32,
    right_width: i32,
}

impl Drop for UiState {
    fn drop(&mut self) {
        unsafe {
            for (_, icon) in self.icon_cache.drain() {
                let _ = DestroyIcon(icon);
            }
            let _ = ImageList_Destroy(Some(self.image_list));
            let _ = DeleteObject(HGDIOBJ(self.icon_font.0));
            let _ = DeleteObject(HGDIOBJ(self.brush_line.0));
            for font in [
                self.font_title,
                self.font_cell,
                self.font_bold,
                self.font_header_value,
                self.font_header_label,
                self.font_button,
            ] {
                let _ = DeleteObject(HGDIOBJ(font.0));
            }
            for brush in [
                self.brush_bg,
                self.brush_table,
                self.brush_header,
                self.brush_section,
                self.brush_selected,
                self.brush_button,
                self.brush_button_disabled,
                self.brush_button_pressed,
                self.brush_search,
            ] {
                let _ = DeleteObject(HGDIOBJ(brush.0));
            }
            let _ = DeleteObject(HGDIOBJ(self.pen_border.0));
            let _ = DeleteObject(HGDIOBJ(self.pen_separator.0));
        }
    }
}

impl UiState {
    fn new(
        hwnd: HWND,
        instance: HINSTANCE,
        snapshots: Receiver<Snapshot>,
        commands: Sender<AppCommand>,
        results: Receiver<ActionResult>,
    ) -> Self {
        let font_title = make_font(-28, 600);
        let font_cell = make_font(-14, 400);
        let font_bold = make_font(-14, 600);
        let font_header_value = make_font(-15, 600);
        let font_header_label = make_font(-12, 400);
        let font_button = make_font(-14, 600);

        let brush_bg = make_brush(C_BG);
        let brush_table = make_brush(C_TABLE_BG);
        let brush_header = make_brush(C_HEADER_BG);
        let brush_section = make_brush(C_SECTION_BG);
        let brush_selected = make_brush(C_SELECTED_BG);
        let brush_button = make_brush(C_BUTTON_BG);
        let brush_button_disabled = make_brush(C_BUTTON_DISABLED);
        let brush_button_pressed = make_brush(C_BUTTON_PRESSED);
        let brush_search = make_brush(C_SEARCH_BG);
        let brush_line = make_brush(C_CELL_LINE);
        let icon_font = make_font_face(-17, 400, "Segoe Fluent Icons");
        let default_icon = unsafe { LoadIconW(None, IDI_APPLICATION) }.unwrap_or_default();
        let pen_border = make_pen(C_BORDER);
        let pen_separator = make_pen(C_SEPARATOR);

        let title = create_control(
            "STATIC",
            "Processes",
            WS_CHILD | WS_VISIBLE | SS_LEFT,
            20,
            12,
            140,
            34,
            hwnd,
            IDC_TITLE,
            instance,
        );
        let search = create_control(
            "EDIT",
            "",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL,
            250,
            14,
            360,
            26,
            hwnd,
            IDC_SEARCH,
            instance,
        );
        let run_button = create_control(
            "BUTTON",
            "Run new task",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
            800,
            12,
            124,
            30,
            hwnd,
            IDC_RUN_TASK,
            instance,
        );
        let end_button = create_control(
            "BUTTON",
            "End task",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
            920,
            12,
            96,
            30,
            hwnd,
            IDC_END_TASK,
            instance,
        );
        let efficiency_button = create_control(
            "BUTTON",
            "Efficiency mode",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
            1020,
            12,
            136,
            30,
            hwnd,
            IDC_EFFICIENCY,
            instance,
        );

        let list_style = WS_CHILD
            | WS_VISIBLE
            | WS_TABSTOP
            | LVS_REPORT
            | LVS_SINGLESEL
            | LVS_SHOWSELALWAYS
            | LVS_OWNERDATA
            | LVS_NOCOLUMNHEADER;
        let list = create_control(
            "SysListView32",
            "",
            list_style,
            16,
            100,
            1000,
            500,
            hwnd,
            IDC_LIST,
            instance,
        );

        set_font(search, HGDIOBJ(font_cell.0));
        set_font(list, HGDIOBJ(font_cell.0));
        set_font(title, HGDIOBJ(font_title.0));

        // Dark theme for native controls where Windows supports it.
        let dark_cfd = wide!("DarkMode_CFD");
        let dark_explorer = wide!("DarkMode_Explorer");
        unsafe {
            let _ = SetWindowTheme(search, PCWSTR(dark_cfd.as_ptr()), None);
            let _ = SetWindowTheme(list, PCWSTR(dark_explorer.as_ptr()), None);
        }

        // Search cue banner.
        let cue = wide!("Type a name, publisher, or PID to search");
        send(search, EM_SETCUEBANNER, 1, cue.as_ptr() as isize);
        // EM_SETMARGINS: 10 px horizontal padding on both sides.
        send(search, 0x00D3, 0, (10 | (10 << 16)) as isize);

        // Extended ListView styles and dark palette.
        send(
            list,
            LVM_SETEXTENDEDLISTVIEWSTYLE,
            0,
            EXT_LIST_STYLE as isize,
        );
        send(list, LVM_SETBKCOLOR, 0, C_TABLE_BG.0 as isize);
        send(list, LVM_SETTEXTBKCOLOR, 0, C_TABLE_BG.0 as isize);
        send(list, LVM_SETTEXTCOLOR, 0, C_TEXT.0 as isize);

        // Row height comes from the small image list height.
        let image_list = unsafe { ImageList_Create(1, 32, ILC_COLOR32, 1, 0) };
        send(
            list,
            LVM_SETIMAGELIST,
            LVSIL_SMALL as usize,
            image_list.0 as isize,
        );

        // Columns exist for hit-testing/scroll geometry; the header is drawn by us.
        for (index, width) in COLUMN_WIDTHS.iter().enumerate() {
            let format = if index >= 3 {
                LVCFMT_RIGHT
            } else {
                LVCFMT_LEFT
            };
            insert_column(
                list,
                index as i32,
                "",
                if *width == 0 { 400 } else { *width },
                format,
            );
        }

        let state = Self {
            hwnd,
            list,
            search,
            run_button,
            end_button,
            efficiency_button,
            title,
            image_list,
            brush_bg,
            brush_table,
            brush_header,
            brush_section,
            brush_selected,
            brush_button,
            brush_button_disabled,
            brush_button_pressed,
            brush_search,
            brush_line,
            icon_font,
            default_icon,
            icon_cache: HashMap::new(),
            hovered_row: None,
            hovered_button: None,
            resize: None,
            pen_border,
            pen_separator,
            font_title,
            font_cell,
            font_bold,
            font_header_value,
            font_header_label,
            font_button,
            col_widths: [0; Column::COUNT],
            header_rect: RECT::default(),
            search_rect: RECT::default(),
            list_width: 1000,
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
        state.sync_buttons();
        unsafe {
            SetTimer(Some(hwnd), TIMER_POLL, 120, None);
        }
        state
    }

    fn handle_message(&mut self, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match msg {
            WM_SIZE => {
                self.layout(hwnd);
                LRESULT(0)
            }
            WM_GETMINMAXINFO => {
                let info = unsafe {
                    &mut *(lparam.0 as *mut windows::Win32::UI::WindowsAndMessaging::MINMAXINFO)
                };
                info.ptMinTrackSize.x = 856;
                info.ptMinTrackSize.y = 620;
                LRESULT(0)
            }
            WM_ERASEBKGND => {
                let hdc = HDC(wparam.0 as *mut c_void);
                let mut rect = RECT::default();
                unsafe {
                    let _ = GetClientRect(hwnd, &mut rect);
                    FillRect(hdc, &rect, self.brush_bg);
                }
                LRESULT(1)
            }
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let hdc = unsafe { BeginPaint(hwnd, &mut paint) };
                self.paint_main(hdc);
                unsafe {
                    let _ = EndPaint(hwnd, &paint);
                }
                LRESULT(0)
            }
            WM_CTLCOLORSTATIC => {
                let hdc = HDC(wparam.0 as *mut c_void);
                unsafe {
                    SetTextColor(hdc, C_TEXT);
                    SetBkColor(hdc, C_BG);
                    SetBkMode(hdc, TRANSPARENT);
                }
                LRESULT(self.brush_bg.0 as isize)
            }
            WM_CTLCOLOREDIT => {
                let hdc = HDC(wparam.0 as *mut c_void);
                unsafe {
                    SetTextColor(hdc, C_TEXT);
                    SetBkColor(hdc, C_SEARCH_BG);
                }
                LRESULT(self.brush_search.0 as isize)
            }
            WM_DRAWITEM => {
                let item = unsafe { &*(lparam.0 as *const DRAWITEMSTRUCT) };
                self.draw_button(item);
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                self.on_header_mouse_down(hwnd, lparam);
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                self.on_header_mouse_move(lparam);
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                if self.resize.take().is_some() {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                }
                LRESULT(0)
            }
            WM_CAPTURECHANGED => {
                self.resize = None;
                LRESULT(0)
            }
            WM_SETCURSOR => {
                if self.on_set_cursor(hwnd) {
                    LRESULT(1)
                } else {
                    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
                }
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
                unsafe { PostQuitMessage(0) };
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    fn update_hover(&mut self) {
        let mut point = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut point);
        }
        let target = unsafe { WindowFromPoint(point) };

        let row = if target == self.list {
            let mut client_point = point;
            unsafe {
                let _ = windows::Win32::Graphics::Gdi::ScreenToClient(self.list, &mut client_point);
            }
            let mut hit = LVHITTESTINFO {
                pt: client_point,
                ..Default::default()
            };
            send(
                self.list,
                LVM_HITTEST,
                0,
                &mut hit as *mut LVHITTESTINFO as isize,
            );
            (hit.iItem >= 0).then_some(hit.iItem as usize)
        } else {
            None
        };
        if row != self.hovered_row {
            self.hovered_row = row;
            unsafe {
                let _ = InvalidateRect(Some(self.list), None, false);
            }
        }

        let button = if target == self.run_button {
            Some(IDC_RUN_TASK as u32)
        } else if target == self.end_button {
            Some(IDC_END_TASK as u32)
        } else if target == self.efficiency_button {
            Some(IDC_EFFICIENCY as u32)
        } else {
            None
        };
        if button != self.hovered_button {
            self.hovered_button = button;
            for control in [self.run_button, self.end_button, self.efficiency_button] {
                unsafe {
                    let _ = InvalidateRect(Some(control), None, false);
                }
            }
        }
    }

    fn poll_background(&mut self) {
        self.update_hover();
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

        for row in &mut rows {
            if let Some(data) = &row.data {
                let path = data.process.executable_path.clone();
                row.icon = Some(self.resolve_icon(path.as_deref()));
            }
        }
        self.rows = rows;
        if self
            .hovered_row
            .is_some_and(|index| index >= self.rows.len())
        {
            self.hovered_row = None;
        }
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

        self.redraw_header();
        unsafe {
            let _ = InvalidateRect(Some(self.list), None, false);
        }
    }

    fn resolve_icon(&mut self, path: Option<&str>) -> HICON {
        if let Some(path) = path {
            if let Some(icon) = self.icon_cache.get(path) {
                return *icon;
            }
            let mut info = SHFILEINFOW::default();
            let wide = wide!(path);
            let result = unsafe {
                SHGetFileInfoW(
                    PCWSTR(wide.as_ptr()),
                    Default::default(),
                    Some(&mut info),
                    size_of::<SHFILEINFOW>() as u32,
                    SHGFI_ICON | SHGFI_SMALLICON,
                )
            };
            if result != 0 && !info.hIcon.0.is_null() {
                self.icon_cache.insert(path.to_string(), info.hIcon);
                return info.hIcon;
            }
        }
        self.default_icon
    }

    fn redraw_header(&self) {
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), Some(&self.header_rect), false);
        }
    }

    fn handle_notify(&mut self, hwnd: HWND, lparam: LPARAM) -> LRESULT {
        let header = unsafe { &*(lparam.0 as *const NMHDR) };
        if header.hwndFrom != self.list {
            return unsafe { DefWindowProcW(hwnd, WM_NOTIFY, WPARAM(0), lparam) };
        }

        match header.code {
            NM_CUSTOMDRAW => {
                let custom = unsafe { &mut *(lparam.0 as *mut NMLVCUSTOMDRAW) };
                let stage = custom.nmcd.dwDrawStage.0;
                if stage == CDDS_PREPAINT_STAGE {
                    LRESULT(CDRF_NOTIFYITEMDRAW as isize)
                } else if stage == CDDS_ITEMPREPAINT_STAGE {
                    self.draw_row(
                        custom.nmcd.hdc,
                        custom.nmcd.dwItemSpec,
                        custom.nmcd.rc,
                        custom.nmcd.uItemState.0,
                    );
                    LRESULT(CDRF_SKIPDEFAULT as isize)
                } else {
                    LRESULT(CDRF_DODEFAULT as isize)
                }
            }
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
                    unsafe {
                        let _ = InvalidateRect(Some(self.list), None, false);
                    }
                } else if selected_before && !selected_now && info.iItem >= 0 {
                    let current = self.current_selected_index();
                    if let Some(index) = current {
                        self.set_selected_index(index as usize, false);
                    } else {
                        self.selected = None;
                        self.sync_buttons();
                    }
                    unsafe {
                        let _ = InvalidateRect(Some(self.list), None, false);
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

impl UiState {
    fn layout(&mut self, hwnd: HWND) {
        let mut rect = RECT::default();
        unsafe {
            let _ = GetClientRect(hwnd, &mut rect);
        }
        let width = (rect.right - rect.left).max(840);
        let height = (rect.bottom - rect.top).max(460);

        let run_w = 124;
        let end_w = 96;
        let eff_w = 136;
        let gap = 8;
        let buttons_total = run_w + gap + end_w + gap + eff_w;
        let compact = width < 1120;
        let buttons_x = (width - 20 - buttons_total).max(160);
        let title_w = 130;

        let (search_x, search_y, search_w, header_top) = if compact {
            // Narrow windows: title + actions on the first row, full-width search below.
            (20, 54, (width - 40).max(160), 94)
        } else {
            let search_w = 380.min((buttons_x - 150 - 12).max(160));
            let search_x = 150 + ((buttons_x - 150 - search_w) / 2).max(0);
            (search_x, 15, search_w, 52)
        };

        self.search_rect = RECT {
            left: search_x - 2,
            top: search_y - 3,
            right: search_x + search_w + 2,
            bottom: search_y + 29,
        };
        unsafe {
            let _ = MoveWindow(self.title, 20, 10, title_w, 36, true);
            let _ = MoveWindow(self.search, search_x, search_y, search_w, 26, true);
            let _ = MoveWindow(self.run_button, buttons_x, 12, run_w, 30, true);
            let _ = MoveWindow(
                self.end_button,
                buttons_x + run_w + gap,
                12,
                end_w,
                30,
                true,
            );
            let _ = MoveWindow(
                self.efficiency_button,
                buttons_x + run_w + gap + end_w + gap,
                12,
                eff_w,
                30,
                true,
            );
        }

        self.header_rect = RECT {
            left: 16,
            top: header_top,
            right: width - 16,
            bottom: header_top + 48,
        };
        let list_top = header_top + 48;
        let list_w = (width - 32).max(400);
        let list_h = (height - list_top - 16).max(120);
        unsafe {
            let _ = MoveWindow(self.list, 16, list_top, list_w, list_h, true);
        }
        let new_list_width = (list_w - 2).max(300);
        if self.col_widths[0] == 0 {
            self.col_widths = COLUMN_WIDTHS;
            let fixed: i32 = COLUMN_WIDTHS[1..].iter().sum();
            self.col_widths[0] = (new_list_width - fixed - 6).max(MIN_WIDTHS[0]);
        } else {
            let delta = new_list_width - self.list_width;
            self.col_widths[0] = (self.col_widths[0] + delta).max(MIN_WIDTHS[0]);
        }
        self.list_width = new_list_width;
        for (index, width) in self.col_widths.iter().enumerate() {
            send(self.list, LVM_SETCOLUMNWIDTH, index, *width as isize);
        }

        self.redraw_header();
        unsafe {
            let _ = InvalidateRect(Some(self.list), None, false);
        }
    }

    fn header_metrics(&self) -> [String; 5] {
        match &self.snapshot {
            Some(snapshot) => {
                let system = &snapshot.system;
                [
                    format_percent_header(Some(system.cpu_percent)),
                    format_percent_header(Some(system.memory_used_percent())),
                    format_percent_header(system.disk_busy_percent),
                    format_percent_header(system.network_percent),
                    format_percent_header(system.gpu_percent),
                ]
            }
            None => std::array::from_fn(|_| "—".to_string()),
        }
    }

    fn paint_main(&self, hdc: HDC) {
        let mut rect = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rect);
            FillRect(hdc, &rect, self.brush_bg);
            let _ = SaveDC(hdc);
            let old_brush = SelectObject(hdc, HGDIOBJ(self.brush_header.0));
            let old_pen = SelectObject(hdc, HGDIOBJ(self.pen_border.0));
            let header = self.header_rect;
            let _ = RoundRect(
                hdc,
                header.left,
                header.top,
                header.right,
                header.bottom,
                10,
                10,
            );
            SelectObject(hdc, HGDIOBJ(self.brush_search.0));
            let search = self.search_rect;
            let _ = RoundRect(
                hdc,
                search.left,
                search.top,
                search.right,
                search.bottom,
                10,
                10,
            );
            SelectObject(hdc, old_brush);
            SelectObject(hdc, old_pen);
            let _ = RestoreDC(hdc, -1);
        }
        self.draw_header(hdc);
    }

    fn draw_header(&self, hdc: HDC) {
        let labels = [
            "Name",
            "Status",
            "Publisher",
            "CPU",
            "Memory",
            "Disk",
            "Network",
            "GPU",
        ];
        let metrics = self.header_metrics();
        let sort_arrow = |column: Column| -> &'static str {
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

        let mut x = self.header_rect.left;
        for index in 0..Column::COUNT {
            let width = self.col_widths[index];
            let column = Column::from_index(index).unwrap_or(Column::Name);
            let active = column
                .sort_column()
                .is_some_and(|sort_column| self.sort.column == sort_column);
            let cell = RECT {
                left: x + 10,
                top: self.header_rect.top + 3,
                right: x + width - 10,
                bottom: self.header_rect.bottom - 3,
            };
            unsafe {
                let _ = SaveDC(hdc);
                SetBkMode(hdc, TRANSPARENT);
                if index >= 3 {
                    let mut percent = wide!(metrics[index - 3].as_str());
                    let mut top_rect = RECT {
                        top: cell.top + 1,
                        bottom: cell.top + 22,
                        ..cell
                    };
                    SelectObject(hdc, HGDIOBJ(self.font_header_value.0));
                    SetTextColor(hdc, C_TEXT);
                    DrawTextW(
                        hdc,
                        &mut percent,
                        &mut top_rect,
                        windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(
                            DT_RIGHT.0 | DT_SINGLELINE.0 | DT_VCENTER.0,
                        ),
                    );
                    let mut label_text =
                        wide!(format!("{}{}", labels[index], sort_arrow(column)).as_str());
                    let mut bottom_rect = RECT {
                        top: cell.top + 21,
                        bottom: self.header_rect.bottom - 2,
                        ..cell
                    };
                    SelectObject(hdc, HGDIOBJ(self.font_header_label.0));
                    SetTextColor(hdc, if active { C_ACCENT } else { C_MUTED });
                    DrawTextW(
                        hdc,
                        &mut label_text,
                        &mut bottom_rect,
                        windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(
                            DT_RIGHT.0 | DT_SINGLELINE.0 | DT_VCENTER.0,
                        ),
                    );
                } else {
                    let mut label_text =
                        wide!(format!("{}{}", labels[index], sort_arrow(column)).as_str());
                    let mut text_rect = RECT {
                        top: self.header_rect.top,
                        bottom: self.header_rect.bottom,
                        ..cell
                    };
                    SelectObject(hdc, HGDIOBJ(self.font_bold.0));
                    SetTextColor(hdc, if active { C_ACCENT } else { C_MUTED });
                    DrawTextW(
                        hdc,
                        &mut label_text,
                        &mut text_rect,
                        windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(
                            DT_LEFT.0 | DT_SINGLELINE.0 | DT_VCENTER.0,
                        ),
                    );
                }
                let _ = RestoreDC(hdc, -1);
                if index < Column::COUNT - 1 {
                    let line = RECT {
                        left: x + width - 1,
                        top: self.header_rect.top + 1,
                        right: x + width,
                        bottom: self.header_rect.bottom - 1,
                    };
                    FillRect(hdc, &line, self.brush_line);
                }
            }
            x += width;
        }
    }

    fn header_boundary_at(&self, x: i32, y: i32) -> Option<usize> {
        if x < self.header_rect.left
            || x >= self.header_rect.right
            || y < self.header_rect.top
            || y >= self.header_rect.bottom
        {
            return None;
        }
        let mut boundary = self.header_rect.left;
        for (index, width) in self.col_widths[..Column::COUNT - 1].iter().enumerate() {
            boundary += *width;
            if (x - boundary).abs() <= 5 {
                return Some(index + 1);
            }
        }
        None
    }

    fn on_header_mouse_down(&mut self, _hwnd: HWND, lparam: LPARAM) {
        let x = (lparam.0 & 0xFFFF) as u16 as i16 as i32;
        let y = ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
        if let Some(boundary) = self.header_boundary_at(x, y) {
            self.resize = Some(ResizeState {
                boundary,
                start_x: x,
                left_width: self.col_widths[boundary - 1],
                right_width: self.col_widths[boundary],
            });
            unsafe {
                SetCapture(self.hwnd);
                SetCursor(Some(LoadCursorW(None, IDC_SIZEWE).unwrap_or_default()));
            }
            return;
        }
        self.on_header_click(lparam);
    }

    fn on_header_mouse_move(&mut self, lparam: LPARAM) {
        let Some(resize) = self.resize else {
            return;
        };
        let x = (lparam.0 & 0xFFFF) as u16 as i16 as i32;
        let dx = x - resize.start_x;
        let total = resize.left_width + resize.right_width;
        let left_min = MIN_WIDTHS[resize.boundary - 1];
        let right_min = MIN_WIDTHS[resize.boundary];
        let left_new = (resize.left_width + dx).clamp(left_min, total - right_min);
        let right_new = total - left_new;
        if self.col_widths[resize.boundary - 1] != left_new {
            self.col_widths[resize.boundary - 1] = left_new;
            self.col_widths[resize.boundary] = right_new;
            // Name takes the remaining width so the table always fits the list.
            let others: i32 = self.col_widths[1..].iter().sum();
            self.col_widths[0] = (self.list_width - others).max(MIN_WIDTHS[0]);
            for (index, width) in self.col_widths.iter().enumerate() {
                send(self.list, LVM_SETCOLUMNWIDTH, index, *width as isize);
            }
            unsafe {
                let _ = InvalidateRect(Some(self.list), None, false);
            }
            self.redraw_header();
        }
    }

    fn on_set_cursor(&self, hwnd: HWND) -> bool {
        let mut point = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut point);
            let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut point);
        }
        if self.header_boundary_at(point.x, point.y).is_some() {
            unsafe {
                SetCursor(Some(LoadCursorW(None, IDC_SIZEWE).unwrap_or_default()));
            }
            true
        } else {
            false
        }
    }

    fn on_header_click(&mut self, lparam: LPARAM) {
        let x = (lparam.0 & 0xFFFF) as u16 as i16 as i32;
        let y = ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
        if x < self.header_rect.left
            || x >= self.header_rect.right
            || y < self.header_rect.top
            || y >= self.header_rect.bottom
        {
            return;
        }
        let mut column_x = self.header_rect.left;
        for index in 0..Column::COUNT {
            let width = self.col_widths[index];
            if x >= column_x && x < column_x + width {
                if let Some(column) = Column::from_index(index)
                    && let Some(sort_column) = column.sort_column()
                {
                    self.sort = self.sort.toggled(sort_column);
                    self.rebuild_rows();
                    self.sync_list();
                }
                return;
            }
            column_x += width;
        }
    }

    fn draw_button(&self, item: &DRAWITEMSTRUCT) {
        let (label, glyph): (&str, &str) = match item.CtlID as usize {
            IDC_RUN_TASK => ("Run new task", "\u{E710}"),
            IDC_END_TASK => ("End task", "\u{E733}"),
            IDC_EFFICIENCY => ("Efficiency mode", "\u{F1E8}"),
            _ => return,
        };
        let disabled = (item.itemState.0 & ODS_DISABLED) != 0;
        let pressed = (item.itemState.0 & ODS_SELECTED) != 0;
        let hovered = self.hovered_button == Some(item.CtlID);
        unsafe {
            let _ = SaveDC(item.hDC);
            let rc = item.rcItem;
            // Erase any default button background so transparent buttons stay dark.
            FillRect(item.hDC, &rc, self.brush_bg);
            // Transparent normally; lighter on hover; grayer while pressed.
            if !disabled && (hovered || pressed) {
                let brush = if pressed {
                    self.brush_button_pressed
                } else {
                    self.brush_button
                };
                let old_brush = SelectObject(item.hDC, HGDIOBJ(brush.0));
                let old_pen = SelectObject(item.hDC, HGDIOBJ(self.pen_border.0));
                let _ = RoundRect(item.hDC, rc.left, rc.top, rc.right, rc.bottom, 12, 12);
                SelectObject(item.hDC, old_brush);
                SelectObject(item.hDC, old_pen);
            }
            SetBkMode(item.hDC, TRANSPARENT);
            let color = if disabled { C_DIM } else { C_TEXT };
            SetTextColor(item.hDC, color);

            let mut label_text = wide!(label);
            let mut measure = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            SelectObject(item.hDC, HGDIOBJ(self.font_button.0));
            DrawTextW(
                item.hDC,
                &mut label_text,
                &mut measure,
                windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(
                    DT_SINGLELINE.0 | windows::Win32::Graphics::Gdi::DT_CALCRECT.0,
                ),
            );
            let label_width = measure.right - measure.left;
            let icon_size = 18;
            let gap = 7;
            let content_width = icon_size + gap + label_width;
            let start_x = rc.left + ((rc.right - rc.left) - content_width) / 2;
            let center_y = (rc.top + rc.bottom) / 2;

            let mut icon_text = wide!(glyph);
            let mut icon_rect = RECT {
                left: start_x,
                top: center_y - 10,
                right: start_x + icon_size,
                bottom: center_y + 10,
            };
            SelectObject(item.hDC, HGDIOBJ(self.icon_font.0));
            DrawTextW(
                item.hDC,
                &mut icon_text,
                &mut icon_rect,
                windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(
                    DT_CENTER.0 | DT_SINGLELINE.0 | DT_VCENTER.0,
                ),
            );
            SelectObject(item.hDC, HGDIOBJ(self.font_button.0));
            let mut text_rect = RECT {
                left: start_x + icon_size + gap,
                top: rc.top,
                right: rc.right,
                bottom: rc.bottom,
            };
            DrawTextW(
                item.hDC,
                &mut label_text,
                &mut text_rect,
                windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(
                    DT_LEFT.0 | DT_SINGLELINE.0 | DT_VCENTER.0,
                ),
            );
            let _ = RestoreDC(item.hDC, -1);
        }
    }

    #[allow(clippy::unnecessary_unwrap, unused_unsafe)]
    fn draw_row(&self, hdc: HDC, row_index: usize, item_rect: RECT, _item_state: u32) {
        let Some(row) = self.rows.get(row_index) else {
            return;
        };
        let top = item_rect.top;
        let bottom = item_rect.bottom;
        unsafe {
            let _ = SaveDC(hdc);
            SetBkMode(hdc, TRANSPARENT);

            if row.data.is_none() {
                let bg = RECT {
                    left: 0,
                    top,
                    right: self.list_width,
                    bottom: bottom + 1,
                };
                FillRect(hdc, &bg, self.brush_table);
                SelectObject(hdc, HGDIOBJ(self.font_bold.0));
                SetTextColor(hdc, C_TEXT);
                let mut text = row.cells[0].clone();
                let mut text_rect = RECT {
                    left: 12,
                    top,
                    right: self.list_width - 12,
                    bottom,
                };
                DrawTextW(
                    hdc,
                    &mut text,
                    &mut text_rect,
                    windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(
                        DT_LEFT.0 | DT_SINGLELINE.0 | DT_VCENTER.0 | DT_END_ELLIPSIS.0,
                    ),
                );
            } else {
                let selected = row
                    .process_key()
                    .is_some_and(|key| self.selected == Some(key));
                let hovered = self.hovered_row == Some(row_index);
                let data = row.data.as_ref().expect("process row");

                let mut x = 0;
                for index in 0..Column::COUNT {
                    let width = self.col_widths[index];
                    let cell = row.cells[index].clone();
                    // Row background / heatmap cell.
                    let cell_bg = RECT {
                        left: x,
                        top,
                        right: x + width,
                        bottom: bottom + 1,
                    };
                    unsafe {
                        if selected {
                            FillRect(hdc, &cell_bg, self.brush_selected);
                        } else if hovered {
                            FillRect(hdc, &cell_bg, self.brush_search);
                        } else if index >= 3 {
                            let fraction = heat_fraction(index, data, self.snapshot.as_ref());
                            let color = blend_color(C_HEAT_BASE, C_HEAT_TOP, fraction);
                            let brush = make_brush(color);
                            FillRect(hdc, &cell_bg, brush);
                            let _ = DeleteObject(HGDIOBJ(brush.0));
                        } else {
                            FillRect(hdc, &cell_bg, self.brush_table);
                        }
                        if index < Column::COUNT - 1 {
                            let line = RECT {
                                left: x + width - 1,
                                top,
                                right: x + width,
                                bottom: bottom + 1,
                            };
                            FillRect(hdc, &line, self.brush_line);
                        }
                    }
                    if index == 0 {
                        let icon_left = x + 28;
                        let icon_top = top + ((bottom - top) - 16) / 2;
                        if data.is_root && data.has_children {
                            let arrow = if data.expanded {
                                "\u{25BE}"
                            } else {
                                "\u{25B8}"
                            };
                            let mut arrow_text = wide!(arrow);
                            let mut arrow_rect = RECT {
                                left: x + 8,
                                top,
                                right: x + 26,
                                bottom,
                            };
                            unsafe {
                                SelectObject(hdc, HGDIOBJ(self.font_cell.0));
                                SetTextColor(hdc, C_MUTED);
                                DrawTextW(
                                    hdc,
                                    &mut arrow_text,
                                    &mut arrow_rect,
                                    windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(
                                        DT_CENTER.0 | DT_SINGLELINE.0 | DT_VCENTER.0,
                                    ),
                                );
                            }
                        }
                        if let Some(icon) = row.icon {
                            unsafe {
                                let _ = DrawIconEx(
                                    hdc, icon_left, icon_top, icon, 16, 16, 0, None, DI_NORMAL,
                                );
                            }
                        }
                    }
                    if cell.len() > 1 {
                        let (font, color, align) = match index {
                            0 => (
                                if data.is_root && data.has_children {
                                    self.font_bold
                                } else {
                                    self.font_cell
                                },
                                C_TEXT,
                                DT_LEFT.0,
                            ),
                            1 => (
                                self.font_cell,
                                if selected { C_TEXT } else { C_GREEN },
                                DT_LEFT.0,
                            ),
                            2 => (
                                self.font_cell,
                                if selected { C_TEXT } else { C_MUTED },
                                DT_LEFT.0,
                            ),
                            _ => {
                                let empty_value = cell.len() == 2 && cell[0] == 0x2014;
                                (
                                    self.font_cell,
                                    if empty_value && !selected {
                                        C_DIM
                                    } else {
                                        C_TEXT
                                    },
                                    DT_RIGHT.0,
                                )
                            }
                        };
                        SelectObject(hdc, HGDIOBJ(font.0));
                        SetTextColor(hdc, color);
                        let mut text = cell;
                        let mut text_rect = RECT {
                            left: x
                                + (if index == 0 {
                                    52
                                } else if index >= 3 {
                                    6
                                } else {
                                    10
                                }),
                            top,
                            right: x + width - (if index >= 3 { 10 } else { 6 }),
                            bottom,
                        };
                        DrawTextW(
                            hdc,
                            &mut text,
                            &mut text_rect,
                            windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(
                                align | DT_SINGLELINE.0 | DT_VCENTER.0 | DT_END_ELLIPSIS.0,
                            ),
                        );
                    }
                    x += width;
                }
            }

            let _ = RestoreDC(hdc, -1);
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
    // SAFETY: The pointer is installed in GWLP_USERDATA for the lifetime of
    // the window.
    let pointer = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut UiState;
    if !pointer.is_null() {
        // SAFETY: See above.
        unsafe { (*pointer).layout(hwnd) };
    }
}

fn make_font(height: i32, weight: i32) -> HFONT {
    make_font_face(height, weight, "Segoe UI")
}

fn make_font_face(height: i32, weight: i32, face: &str) -> HFONT {
    let face = wide!(face);
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            FONT_CHARSET(1),
            FONT_OUTPUT_PRECISION(0),
            FONT_CLIP_PRECISION(0),
            FONT_QUALITY(5),
            0,
            PCWSTR(face.as_ptr()),
        )
    }
}

fn blend_color(a: COLORREF, b: COLORREF, t: f32) -> COLORREF {
    let t = t.clamp(0.0, 1.0);
    let channel = |shift: u32| {
        let ca = ((a.0 >> shift) & 0xFF) as f32;
        let cb = ((b.0 >> shift) & 0xFF) as f32;
        (ca + (cb - ca) * t) as u32
    };
    COLORREF(channel(0) | (channel(8) << 8) | (channel(16) << 16))
}

fn heat_fraction(index: usize, data: &ProcessRowData, snapshot: Option<&Snapshot>) -> f32 {
    let process = &data.process;
    let raw = match index {
        3 => (process.cpu_percent / 100.0).clamp(0.0, 1.0),
        4 => {
            let total = snapshot
                .map(|snapshot| snapshot.system.physical_total_bytes)
                .unwrap_or(0);
            if total == 0 {
                0.0
            } else {
                ((process.private_working_set_bytes as f64 / total as f64) * 4.0).clamp(0.0, 1.0)
                    as f32
            }
        }
        5 => ((process.disk_bytes_per_sec / 1_000_000.0) / 50.0)
            .sqrt()
            .clamp(0.0, 1.0) as f32,
        6 => (process.network_megabits_per_sec.unwrap_or(0.0) / 100.0)
            .sqrt()
            .clamp(0.0, 1.0) as f32,
        7 => (process.gpu_percent.unwrap_or(0.0) / 100.0).clamp(0.0, 1.0),
        _ => 0.0,
    };
    if raw <= 0.0005 {
        0.0
    } else {
        0.18 + 0.82 * raw.sqrt()
    }
}

fn make_brush(color: COLORREF) -> HBRUSH {
    unsafe { CreateSolidBrush(color) }
}

fn make_pen(color: COLORREF) -> HPEN {
    unsafe { CreatePen(PS_SOLID, 1, color) }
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
        "{} (PID {})\r\nPublisher: {}\r\nStatus: {}\r\nCPU: {}%\r\nPrivate working set: {}\r\nWorking set (total): {}\r\nPrivate commit: {}\r\nDisk: {}\r\nNetwork: {}\r\nGPU: {}\r\nPath: {}",
        process.name,
        process.key.pid,
        process.publisher.as_deref().unwrap_or("—"),
        if process.efficiency_mode {
            "Efficiency mode"
        } else {
            "Normal"
        },
        format_percent(process.cpu_percent),
        format_bytes(process.private_working_set_bytes),
        format_bytes(process.working_set_bytes),
        format_bytes(process.private_bytes),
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
