#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use tm_core::{
    ActionResult, AppCommand, DataNeeds, ProcessSort, RateTracker, Snapshot, sort_processes,
};

const DEFAULT_SAMPLE_INTERVAL_MS: u64 = 1000;

fn main() -> ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();

    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--dump") => {
            attach_parent_console();
            match dump_snapshot() {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("Oxet Task Manager: {error}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("--help" | "-h") => {
            attach_parent_console();
            print_help();
            ExitCode::SUCCESS
        }
        Some("--relaunch-elevated") => {
            relaunch_helper(args.get(1).and_then(|value| value.parse::<u32>().ok()))
        }
        Some("--set-task-manager-replacement") => {
            let result = match args.get(1).map(String::as_str) {
                Some("on") => tm_win::set_task_manager_replacement(true),
                Some("off") => tm_win::set_task_manager_replacement(false),
                _ => ActionResult::error("Expected 'on' or 'off'."),
            };
            helper_mode(result)
        }
        Some("--remove-task-manager-replacement") => {
            helper_mode(tm_win::remove_task_manager_replacement_for_current_exe())
        }
        // The installer runs this as the user, for an icon in their color.
        Some("--desktop-shortcut") => {
            if tm_ui::create_desktop_shortcut() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        // An AI tool starts this and talks to it on standard input and output.
        // It opens no window and ends with the tool.
        Some("--mcp") => serve_ai_tool(),
        // Image File Execution Options launches the debugger with the target
        // image path appended. Ignore that path and start the normal UI.
        Some("--replace-task-manager") => run_gui(),
        Some(other) => {
            attach_parent_console();
            eprintln!("Unknown argument: {other}\n");
            print_help();
            ExitCode::FAILURE
        }
        None => run_gui(),
    }
}

#[cfg(all(windows, not(debug_assertions)))]
fn attach_parent_console() {
    use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_MODE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        FILE_TYPE_UNKNOWN, GetFileType, OPEN_EXISTING,
    };
    use windows::Win32::System::Console::{
        AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle,
    };
    use windows::core::PCWSTR;

    // Release builds use the Windows GUI subsystem so launching the app does
    // not allocate a console window. CLI modes attach to the parent terminal
    // when one exists.
    // SAFETY: AttachConsole takes no pointers; failure means there is no
    // parent console, as when launched from Explorer.
    if unsafe { AttachConsole(u32::MAX) }.is_err() {
        return;
    }

    for std_handle in [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // Keep inherited handles for redirected output and pipes.
        // SAFETY: GetStdHandle and GetFileType take no pointers.
        let usable = unsafe { GetStdHandle(std_handle) }
            .is_ok_and(|handle| unsafe { GetFileType(handle) } != FILE_TYPE_UNKNOWN);
        if usable {
            continue;
        }
        let name: Vec<u16> = "CONOUT$\0".encode_utf16().collect();
        // SAFETY: `name` is NUL-terminated; null security attributes and
        // template handle are valid when opening the console output device.
        let Ok(console) = (unsafe {
            CreateFileW(
                PCWSTR(name.as_ptr()),
                GENERIC_READ.0 | GENERIC_WRITE.0,
                FILE_SHARE_MODE(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0),
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
        }) else {
            continue;
        };
        // SAFETY: `console` is a valid handle returned by CreateFileW.
        let _ = unsafe { SetStdHandle(std_handle, console) };
    }
}

#[cfg(not(all(windows, not(debug_assertions))))]
fn attach_parent_console() {}

fn helper_mode(result: ActionResult) -> ExitCode {
    tm_win::write_integration_result(&result);
    if result.ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn relaunch_helper(previous_pid: Option<u32>) -> ExitCode {
    let Some(previous_pid) = previous_pid else {
        eprintln!("Oxet Task Manager: missing previous process id.");
        return ExitCode::FAILURE;
    };
    tm_win::write_integration_result(&tm_core::ActionResult::success(
        "Oxet is relaunching as administrator.",
    ));
    if !tm_win::wait_for_process_exit(previous_pid, 60_000) {
        return ExitCode::FAILURE;
    }
    run_gui()
}

#[cfg(windows)]
fn serve_ai_tool() -> ExitCode {
    match tm_mcp::run() {
        Ok(()) => ExitCode::SUCCESS,
        // The tool is gone, so there is nobody left to tell.
        Err(_) => ExitCode::FAILURE,
    }
}

#[cfg(not(windows))]
fn serve_ai_tool() -> ExitCode {
    ExitCode::FAILURE
}

fn print_help() {
    println!(
        "Oxet Task Manager {}\n\nUSAGE:\n    oxet-task-manager           Open the native window\n    oxet-task-manager --dump    Print one two-sample reading and exit\n    oxet-task-manager --mcp     Let an AI tool customize Oxet; the tool starts this itself\n    oxet-task-manager --help    Show this help\n\nAdmin helpers are launched by Settings and are not intended for direct use.",
        env!("CARGO_PKG_VERSION")
    );
}

#[cfg(not(windows))]
fn run_gui() -> ExitCode {
    eprintln!("Oxet Task Manager currently supports Windows only.");
    ExitCode::FAILURE
}

#[cfg(windows)]
fn acquire_single_instance() -> bool {
    use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError};
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SW_RESTORE, SetForegroundWindow, ShowWindow,
    };
    use windows::core::PCWSTR;

    let name = if cfg!(debug_assertions) {
        "Local\\OxetTaskManagerDeveloperInstance"
    } else {
        "Local\\OxetTaskManagerSingleInstance"
    };
    let name: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: `name` is a NUL-terminated wide string for the duration of the call.
    let Ok(mutex) = (unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) }) else {
        return true;
    };
    // SAFETY: `GetLastError` reads the calling thread's last error code.
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        let title: Vec<u16> = tm_ui::WINDOW_TITLE
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: `title` is NUL-terminated; failures simply mean no window yet.
        if let Ok(hwnd) = unsafe { FindWindowW(PCWSTR::null(), PCWSTR(title.as_ptr())) }
            && !hwnd.0.is_null()
        {
            unsafe {
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
            }
        }
        unsafe {
            let _ = CloseHandle(mutex);
        }
        return false;
    }
    // Keep the mutex handle open for the process lifetime; Windows releases it
    // automatically when the process exits.
    let _mutex_guard = mutex;
    true
}

#[cfg(windows)]
fn run_gui() -> ExitCode {
    if !acquire_single_instance() {
        return ExitCode::SUCCESS;
    }
    let (sender, receiver) = flume::bounded::<Snapshot>(8);
    let (command_sender, command_receiver) = flume::unbounded::<AppCommand>();
    let (result_sender, result_receiver) = flume::unbounded::<ActionResult>();
    let refresh_interval = Arc::new(AtomicU64::new(DEFAULT_SAMPLE_INTERVAL_MS));
    // The sampler only collects what the active layout shows.
    let data_needs = Arc::new(AtomicU32::new(tm_ui::initial_needs().bits()));
    let shutdown = Arc::new(AtomicBool::new(false));
    let sampler_interval = refresh_interval.clone();
    let sampler_needs = data_needs.clone();
    let sampler_shutdown = shutdown.clone();

    let sampler = match thread::Builder::new()
        .name("tm-sampler".into())
        .spawn(move || sampler_loop(sender, sampler_interval, sampler_needs, sampler_shutdown))
    {
        Ok(handle) => handle,
        Err(error) => {
            eprintln!("Could not start sampler thread: {error}");
            return ExitCode::FAILURE;
        }
    };

    let action_shutdown = shutdown.clone();
    let action_worker = match thread::Builder::new()
        .name("tm-actions".into())
        .spawn(move || action_loop(command_receiver, result_sender, action_shutdown))
    {
        Ok(handle) => handle,
        Err(error) => {
            eprintln!("Could not start action worker thread: {error}");
            return ExitCode::FAILURE;
        }
    };

    tm_ui::run(
        receiver,
        command_sender,
        result_receiver,
        refresh_interval,
        data_needs,
    );
    shutdown.store(true, Ordering::Release);

    let _ = sampler.join();
    let _ = action_worker.join();
    ExitCode::SUCCESS
}

#[cfg(windows)]
fn action_loop(
    commands: flume::Receiver<AppCommand>,
    results: flume::Sender<ActionResult>,
    shutdown: Arc<AtomicBool>,
) {
    while !shutdown.load(Ordering::Acquire) {
        let command = match commands.recv_timeout(Duration::from_millis(100)) {
            Ok(command) => command,
            Err(flume::RecvTimeoutError::Timeout) => continue,
            Err(flume::RecvTimeoutError::Disconnected) => break,
        };
        let result = tm_win::execute(command);
        let relaunching = result.relaunching;
        log::info!("action result: {}", result.message);
        if results.send(result).is_err() {
            break;
        }
        if relaunching {
            break;
        }
    }
}

#[cfg(windows)]
fn sampler_loop(
    sender: flume::Sender<Snapshot>,
    refresh_interval: Arc<AtomicU64>,
    data_needs: Arc<AtomicU32>,
    shutdown: Arc<AtomicBool>,
) {
    let mut tracker = RateTracker::new();
    let requested = || DataNeeds::from_bits(data_needs.load(Ordering::Relaxed));
    let mut collector = tm_win::WindowsCollector::new(requested());
    let mut last_sample_at: Option<std::time::Instant> = None;

    while !shutdown.load(Ordering::Acquire) {
        let sample_at = std::time::Instant::now();
        let elapsed_seconds = last_sample_at
            .map(|previous| sample_at.duration_since(previous).as_secs_f64())
            .unwrap_or(0.0);

        match collector.collect(requested()) {
            Ok(collection) => {
                last_sample_at = Some(sample_at);
                let snapshot = tracker.ingest(
                    collection.system,
                    collection.processes,
                    elapsed_seconds,
                    collection.collected,
                );
                if sender.send(snapshot).is_err() {
                    break;
                }
            }
            Err(error) => {
                log::warn!("snapshot collection failed: {error}");
            }
        }

        let interval_ms = refresh_interval.load(Ordering::Relaxed).clamp(1000, 5000);
        let mut remaining = interval_ms;
        while remaining > 0 && !shutdown.load(Ordering::Acquire) {
            let slice = remaining.min(100);
            thread::sleep(Duration::from_millis(slice));
            remaining -= slice;
        }
    }
    // Dropping the collector stops the real-time ETW session cleanly.
    drop(collector);
}

#[cfg(windows)]
fn dump_snapshot() -> Result<(), String> {
    use tm_core::{
        format_bytes, format_disk_rate, format_gpu_percent, format_network_rate, format_percent,
        format_percent_header,
    };

    let mut tracker = RateTracker::new();
    // The network service is only for people who switched it on in the app.
    let needs = DataNeeds::ALL.without(DataNeeds::PROCESS_NETWORK);
    let mut collector = tm_win::WindowsCollector::new(needs);

    let first = collector
        .collect(needs)
        .map_err(|error| error.to_string())?;
    let _baseline = tracker.ingest(first.system, first.processes, 0.0, first.collected);

    let interval = Duration::from_millis(750);
    thread::sleep(interval);

    let second = collector
        .collect(needs)
        .map_err(|error| error.to_string())?;
    let snapshot = tracker.ingest(
        second.system,
        second.processes,
        interval.as_secs_f64(),
        second.collected,
    );

    let mut processes = snapshot.processes;
    sort_processes(&mut processes, ProcessSort::default());
    let system = &snapshot.system;

    println!("Oxet Task Manager — collector check");
    println!(
        "{} CPU | {} RAM | {} Disk | {} Network | {} GPU",
        format_percent_header(Some(system.cpu_percent)),
        format_percent_header(Some(system.memory_used_percent())),
        format_percent_header(system.disk_busy_percent),
        format_percent_header(system.network_percent),
        format_percent_header(system.gpu_percent),
    );
    println!(
        "CPU: {}% across {} logical processors | RAM: {} used of {} ({}%) | Commit: {} of {}",
        format_percent(system.cpu_percent),
        system.logical_processor_count,
        format_bytes(system.physical_used_bytes),
        format_bytes(system.physical_total_bytes),
        format_percent(system.memory_used_percent()),
        format_bytes(system.commit_used_bytes),
        format_bytes(system.commit_limit_bytes),
    );
    println!(
        "Processes: {} | Threads: {} | Handles: {}",
        system.process_count, system.thread_count, system.handle_count
    );
    println!("\nTop processes by CPU:");

    println!(
        "{:<30} {:<22} {:<16} {:>7} {:>11} {:>11} {:>11} {:>8}",
        "Name", "Publisher", "Status", "CPU %", "RAM", "Disk", "Network", "GPU"
    );
    for process in processes.iter().take(20) {
        println!(
            "{:<30} {:<22} {:<16} {:>7} {:>11} {:>11} {:>11} {:>8}",
            truncate_for_terminal(&process.display_name(), 30),
            truncate_for_terminal(process.publisher.as_deref().unwrap_or("—"), 22),
            if process.efficiency_mode {
                "Efficiency mode"
            } else {
                ""
            },
            format_percent(process.cpu_percent),
            process
                .private_working_set_bytes
                .map_or_else(|| "—".to_string(), format_bytes),
            format_disk_rate(process.disk_bytes_per_sec),
            format_network_rate(process.network_megabits_per_sec),
            format_gpu_percent(process.gpu_percent),
        );
    }

    Ok(())
}

#[cfg(windows)]
fn truncate_for_terminal(value: &str, max_chars: usize) -> String {
    if value.chars().count() <= max_chars {
        return value.to_string();
    }
    let mut result: String = value.chars().take(max_chars.saturating_sub(1)).collect();
    result.push('…');
    result
}
