//! Which Windows account something runs as.

use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::PWSTR;

use crate::code;

/// The account of a process handle, in the form `S-1-5-21-…`.
pub fn of_process(process: HANDLE) -> Result<String, u32> {
    let mut token = HANDLE::default();
    // SAFETY: `token` is writable; it is closed once below.
    unsafe {
        OpenProcessToken(process, TOKEN_QUERY, &mut token).map_err(code)?;
        let account = of_token(token);
        let _ = CloseHandle(token);
        account
    }
}

pub fn own() -> Result<String, u32> {
    // SAFETY: Returns a handle that needs no closing.
    of_process(unsafe { GetCurrentProcess() })
}

pub(crate) fn of_token(token: HANDLE) -> Result<String, u32> {
    // Enough for any account, and aligned for the structure at its start.
    let mut buffer = [0u64; 32];
    let mut needed = 0u32;
    // SAFETY: The buffer is writable with the size given. On success it starts
    // with a TOKEN_USER whose account is inside the buffer.
    unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            Some(buffer.as_mut_ptr().cast()),
            size_of_val(&buffer) as u32,
            &mut needed,
        )
        .map_err(code)?;
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
        let mut text = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut text).map_err(code)?;
        let account = text.to_string().map_err(|_| 1u32);
        LocalFree(Some(HLOCAL(text.0.cast())));
        account
    }
}

/// Whether this is the account of a person, and safe to put in a rule about
/// who has access.
pub fn is_person(account: &str) -> bool {
    let numbers = account
        .strip_prefix("S-1-5-21-")
        .or_else(|| account.strip_prefix("S-1-12-1-"));
    numbers.is_some_and(|numbers| {
        let parts: Vec<&str> = numbers.split('-').collect();
        parts.len() == 4
            && parts.iter().all(|part| {
                !part.is_empty() && part.len() <= 10 && part.bytes().all(|b| b.is_ascii_digit())
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_account_of_a_person_counts() {
        assert!(is_person("S-1-5-21-1-22-333-1001"));
        assert!(is_person("S-1-12-1-1-22-333-4000000000"));
        for other in [
            "",
            "S-1-5-18",
            "S-1-1-0",
            "S-1-5-32-545",
            "S-1-5-21-1-22-333",
            "S-1-5-21-1-22-333-1001)(A;;GA;;;WD",
            "S-1-5-21-1-22-333-",
        ] {
            assert!(!is_person(other), "{other}");
        }
    }

    #[test]
    fn the_own_account_is_known() {
        assert!(own().unwrap().starts_with("S-1-"));
    }
}
