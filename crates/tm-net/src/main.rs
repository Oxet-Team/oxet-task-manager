//! The service that counts bytes per process for Oxet. Windows starts it with
//! `--service`; setup uses `--install` and `--uninstall`.

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod service;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    use std::process::ExitCode;
    let result = match std::env::args().nth(1).as_deref() {
        Some("--service") => service::run(),
        Some("--install") => tm_net::setup::install(),
        Some("--uninstall") => tm_net::setup::uninstall(),
        // ERROR_INVALID_PARAMETER
        _ => Err(87),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        // Oxet and the installer read the Windows error from the exit code.
        Err(code) => std::process::exit(code.max(1) as i32),
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("The Oxet network helper runs on Windows only.");
}
