//! What Oxet's helper services have in common: setup, the life of a service,
//! and the pipe Oxet talks to it through.

#![cfg(windows)]

pub mod account;
pub mod pipe;
pub mod run;
pub mod setup;

pub(crate) fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The Windows error in a `windows` crate error.
pub fn code(error: windows::core::Error) -> u32 {
    error.code().0 as u32 & 0xFFFF
}
