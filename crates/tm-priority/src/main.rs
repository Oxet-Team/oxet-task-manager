//! The service that keeps priorities for Oxet. Windows starts it with
//! `--service`; setup uses the other arguments.

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod service;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    use std::process::ExitCode;
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let result = match arguments[..] {
        ["--service"] => service::run(),
        ["--install", account] => tm_priority::setup::install(account),
        ["--uninstall"] => tm_priority::setup::uninstall(),
        ["--after-update"] => tm_priority::setup::after_update(),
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
    eprintln!("The Oxet priority helper runs on Windows only.");
}
