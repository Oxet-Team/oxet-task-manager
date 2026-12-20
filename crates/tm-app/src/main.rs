use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use tm_core::{ProcessSort, RateTracker, Snapshot, format_bytes, format_percent, sort_processes};

const SAMPLE_INTERVAL: Duration = Duration::from_secs(1);

fn main() -> ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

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
fn run_gui() -> ExitCode {
    let (sender, receiver) = flume::bounded::<Snapshot>(8);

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

    tm_ui::run(receiver);

    // The UI owns the receiver. Once it exits, the sender's next send fails
    // and the sampler thread finishes its current interval.
    let _ = sampler.join();
    ExitCode::SUCCESS
}

#[cfg(windows)]
fn sampler_loop(sender: flume::Sender<Snapshot>) {
    let mut tracker = RateTracker::new();

    loop {
        match tm_win::collect() {
            Ok(collection) => {
                let snapshot = tracker.ingest(collection.system, collection.processes);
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
    let mut tracker = RateTracker::new();

    let first = tm_win::collect().map_err(|error| error.to_string())?;
    let _baseline = tracker.ingest(first.system, first.processes);

    thread::sleep(Duration::from_millis(500));

    let second = tm_win::collect().map_err(|error| error.to_string())?;
    let snapshot = tracker.ingest(second.system, second.processes);

    let mut processes = snapshot.processes;
    sort_processes(&mut processes, ProcessSort::default());

    println!("Oxet Task Manager — collector check");
    println!(
        "CPU: {}% across {} logical processors",
        format_percent(snapshot.system.cpu_percent),
        snapshot.system.logical_processor_count
    );
    println!(
        "Memory: {} used of {} ({}%)",
        format_bytes(snapshot.system.physical_used_bytes),
        format_bytes(snapshot.system.physical_total_bytes),
        format_percent(snapshot.system.memory_used_percent())
    );
    println!(
        "Commit: {} of {}",
        format_bytes(snapshot.system.commit_used_bytes),
        format_bytes(snapshot.system.commit_limit_bytes)
    );
    println!(
        "Processes: {} | Threads: {} | Handles: {}",
        snapshot.system.process_count, snapshot.system.thread_count, snapshot.system.handle_count
    );
    println!("\nTop processes by CPU:");
    println!(
        "{:<36} {:>8} {:>8} {:>14} {:>14}",
        "Name", "PID", "CPU %", "Working set", "Private commit"
    );
    for process in processes.iter().take(15) {
        println!(
            "{:<36} {:>8} {:>8} {:>14} {:>14}",
            truncate_for_terminal(&process.name, 36),
            process.key.pid,
            format_percent(process.cpu_percent),
            format_bytes(process.working_set_bytes),
            format_bytes(process.private_bytes)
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
