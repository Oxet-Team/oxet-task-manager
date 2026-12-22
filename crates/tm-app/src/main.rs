use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use tm_core::{ActionResult, AppCommand, ProcessSort, RateTracker, Snapshot, sort_processes};

const SAMPLE_INTERVAL: Duration = Duration::from_secs(1);

fn main() -> ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();

    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--dump") => match dump_snapshot() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("Oxet Task Manager: {error}");
                ExitCode::FAILURE
            }
        },
        Some("--help" | "-h") => {
            print_help();
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("Unknown argument: {other}\n");
            print_help();
            ExitCode::FAILURE
        }
        None => run_gui(),
    }
}

fn print_help() {
    println!(
        "Oxet Task Manager {}\n\nUSAGE:\n    oxet-task-manager           Open the native window\n    oxet-task-manager --dump    Print one two-sample reading and exit\n    oxet-task-manager --help    Show this help",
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
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE,
    };

    let name: Vec<u16> = "Local\\OxetTaskManagerSingleInstance"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: `name` is a NUL-terminated wide string for the duration of the call.
    let Ok(mutex) = (unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) }) else {
        return true;
    };
    // SAFETY: `GetLastError` reads the calling thread's last error code.
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        let title: Vec<u16> = "Oxet Task Manager"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: `title` is NUL-terminated; failures simply mean no window yet.
        if let Ok(hwnd) = unsafe { FindWindowW(PCWSTR::null(), PCWSTR(title.as_ptr())) } {
            if !hwnd.0.is_null() {
                unsafe {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                    let _ = SetForegroundWindow(hwnd);
                }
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

    let sampler = match thread::Builder::new()
        .name("tm-sampler".into())
        .spawn(move || sampler_loop(sender))
    {
        Ok(handle) => handle,
        Err(error) => {
            eprintln!("Could not start sampler thread: {error}");
            return ExitCode::FAILURE;
        }
    };

    let action_worker = match thread::Builder::new()
        .name("tm-actions".into())
        .spawn(move || action_loop(command_receiver, result_sender))
    {
        Ok(handle) => handle,
        Err(error) => {
            eprintln!("Could not start action worker thread: {error}");
            return ExitCode::FAILURE;
        }
    };

    tm_ui::run(receiver, command_sender, result_receiver);

    // The UI owns the snapshot and result receivers and the command sender.
    // Dropping them lets both background workers finish cleanly.
    let _ = sampler.join();
    let _ = action_worker.join();
    ExitCode::SUCCESS
}

#[cfg(windows)]
fn action_loop(commands: flume::Receiver<AppCommand>, results: flume::Sender<ActionResult>) {
    while let Ok(command) = commands.recv() {
        let result = tm_win::execute(command);
        log::info!("action result: {}", result.message);
        if results.send(result).is_err() {
            break;
        }
    }
}

#[cfg(windows)]
fn sampler_loop(sender: flume::Sender<Snapshot>) {
    let mut tracker = RateTracker::new();
    let mut collector = tm_win::WindowsCollector::new();
    let mut last_sample_at: Option<std::time::Instant> = None;

    loop {
        let sample_at = std::time::Instant::now();
        let elapsed_seconds = last_sample_at
            .map(|previous| sample_at.duration_since(previous).as_secs_f64())
            .unwrap_or(0.0);

        match collector.collect() {
            Ok(collection) => {
                last_sample_at = Some(sample_at);
                let snapshot =
                    tracker.ingest(collection.system, collection.processes, elapsed_seconds);
                if sender.send(snapshot).is_err() {
                    // The UI closed; stop collecting immediately.
                    break;
                }
            }
            Err(error) => {
                log::warn!("snapshot collection failed: {error}");
            }
        }

        thread::sleep(SAMPLE_INTERVAL);
    }
}

#[cfg(windows)]
fn dump_snapshot() -> Result<(), String> {
    use tm_core::{
        format_bytes, format_disk_rate, format_gpu_percent, format_network_rate, format_percent,
        format_percent_header,
    };

    let mut tracker = RateTracker::new();
    let mut collector = tm_win::WindowsCollector::new();

    let first = collector.collect().map_err(|error| error.to_string())?;
    let _baseline = tracker.ingest(first.system, first.processes, 0.0);

    let interval = Duration::from_millis(750);
    thread::sleep(interval);

    let second = collector.collect().map_err(|error| error.to_string())?;
    let snapshot = tracker.ingest(second.system, second.processes, interval.as_secs_f64());

    let mut processes = snapshot.processes;
    sort_processes(&mut processes, ProcessSort::default());
    let system = &snapshot.system;

    println!("Oxet Task Manager — collector check");
    println!(
        "{} CPU | {} Memory | {} Disk | {} Network | {} GPU",
        format_percent_header(Some(system.cpu_percent)),
        format_percent_header(Some(system.memory_used_percent())),
        format_percent_header(system.disk_busy_percent),
        format_percent_header(system.network_percent),
        format_percent_header(system.gpu_percent),
    );
    println!(
        "CPU: {}% across {} logical processors | Memory: {} used of {} ({}%) | Commit: {} of {}",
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
        "Name", "Publisher", "Status", "CPU %", "Memory", "Disk", "Network", "GPU"
    );
    for process in processes.iter().take(20) {
        println!(
            "{:<30} {:<22} {:<16} {:>7} {:>11} {:>11} {:>11} {:>8}",
            truncate_for_terminal(&process.name, 30),
            truncate_for_terminal(process.publisher.as_deref().unwrap_or("—"), 22),
            if process.efficiency_mode {
                "Efficiency mode"
            } else {
                ""
            },
            format_percent(process.cpu_percent),
            format_bytes(process.private_working_set_bytes),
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
