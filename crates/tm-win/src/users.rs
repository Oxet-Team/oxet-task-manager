//! Native Windows Terminal Services (WTS) session enumeration and control
//! for the Users tab.

use std::time::{Duration, Instant};

use tm_core::{ActionResult, SessionState, UserSessionAction, UserSessionSnapshot};
use windows::Win32::Foundation::ERROR_ACCESS_DENIED;
use windows::Win32::System::RemoteDesktop::{
    ProcessIdToSessionId, WTS_CONNECTSTATE_CLASS, WTS_CURRENT_SERVER_HANDLE, WTS_SESSION_INFOW,
    WTSActive, WTSClientName, WTSConnected, WTSDisconnectSession, WTSDisconnected, WTSDomainName,
    WTSEnumerateSessionsW, WTSFreeMemory, WTSIdle, WTSLogoffSession, WTSQuerySessionInformationW,
    WTSUserName,
};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::core::PWSTR;

/// Cached list of signed-in Windows user sessions, refreshed periodically.
pub struct UserCatalog {
    users: Vec<UserSessionSnapshot>,
    last_refresh: Option<Instant>,
}

impl Default for UserCatalog {
    fn default() -> Self {
        Self::new()
    }
}

impl UserCatalog {
    pub fn new() -> Self {
        Self {
            users: Vec::new(),
            last_refresh: None,
        }
    }

    pub fn snapshot(&mut self) -> Vec<UserSessionSnapshot> {
        let due = self
            .last_refresh
            .map(|last| last.elapsed() >= Duration::from_secs(2))
            .unwrap_or(true);
        if due {
            self.users = enumerate_user_sessions();
            self.last_refresh = Some(Instant::now());
        }
        self.users.clone()
    }
}

/// Disconnect or sign out a Windows user session.
pub fn control_user_session(
    session_id: u32,
    user_name: &str,
    action: UserSessionAction,
) -> ActionResult {
    let label = if user_name.is_empty() {
        format!("Session {session_id}")
    } else {
        user_name.to_string()
    };
    let result = match action {
        // SAFETY: `WTS_CURRENT_SERVER_HANDLE` targets the local machine;
        // `bWait = false` returns without blocking the action worker.
        UserSessionAction::Disconnect => unsafe {
            WTSDisconnectSession(Some(WTS_CURRENT_SERVER_HANDLE), session_id, false)
        },
        UserSessionAction::SignOut => unsafe {
            WTSLogoffSession(Some(WTS_CURRENT_SERVER_HANDLE), session_id, false)
        },
    };
    match result {
        Ok(()) => ActionResult::success(match action {
            UserSessionAction::Disconnect => format!("Disconnecting {label}."),
            UserSessionAction::SignOut => format!("Signing out {label}."),
        }),
        Err(error) => {
            let code = error.code().0 as u32 & 0xFFFF;
            if code == ERROR_ACCESS_DENIED.0 {
                ActionResult::error(format!(
                    "Access denied for {label}. Run Oxet Task Manager as administrator to manage other user sessions."
                ))
            } else {
                ActionResult::error(format!(
                    "Could not {} {label}: {error}",
                    match action {
                        UserSessionAction::Disconnect => "disconnect",
                        UserSessionAction::SignOut => "sign out",
                    }
                ))
            }
        }
    }
}

fn enumerate_user_sessions() -> Vec<UserSessionSnapshot> {
    let current_session = current_session_id();
    let mut ptr: *mut WTS_SESSION_INFOW = std::ptr::null_mut();
    let mut count = 0u32;
    // SAFETY: `ptr` and `count` are valid out-pointers; `ptr` is freed with
    // `WTSFreeMemory` before returning.
    let ok = unsafe {
        WTSEnumerateSessionsW(Some(WTS_CURRENT_SERVER_HANDLE), 0, 1, &mut ptr, &mut count)
    };
    if ok.is_err() || ptr.is_null() {
        return Vec::new();
    }

    let mut users = Vec::new();
    // SAFETY: `ptr` points to `count` valid WTS_SESSION_INFOW structs owned by WTS.
    let sessions = unsafe { std::slice::from_raw_parts(ptr, count as usize) };
    for session in sessions {
        let session_id = session.SessionId;
        let user_name = query_session_string(session_id, WTSUserName);
        if user_name.is_empty() {
            // Skip Session 0 (Services) and non-user listener sessions.
            continue;
        }
        let domain = query_session_string(session_id, WTSDomainName);
        let client = query_session_string(session_id, WTSClientName);
        let station = pwstr_to_string(session.pWinStationName);
        let client_name = if !client.is_empty() {
            client
        } else if !station.is_empty() {
            station
        } else {
            "Console".to_string()
        };
        users.push(UserSessionSnapshot {
            session_id,
            user_name,
            domain,
            client_name,
            state: map_session_state(session.State),
            is_current: current_session == Some(session_id),
        });
    }

    // SAFETY: `ptr` was allocated by `WTSEnumerateSessionsW`.
    unsafe { WTSFreeMemory(ptr.cast()) };

    users.sort_by(|a, b| {
        b.is_current
            .cmp(&a.is_current)
            .then_with(|| {
                a.user_name
                    .to_ascii_lowercase()
                    .cmp(&b.user_name.to_ascii_lowercase())
            })
            .then_with(|| a.session_id.cmp(&b.session_id))
    });
    users
}

fn current_session_id() -> Option<u32> {
    // SAFETY: `GetCurrentProcessId` has no preconditions.
    let pid = unsafe { GetCurrentProcessId() };
    let mut session_id = 0u32;
    // SAFETY: `session_id` is a valid writable out-pointer.
    unsafe { ProcessIdToSessionId(pid, &mut session_id) }
        .ok()
        .map(|()| session_id)
}

fn query_session_string(
    session_id: u32,
    info_class: windows::Win32::System::RemoteDesktop::WTS_INFO_CLASS,
) -> String {
    let mut buf = PWSTR::null();
    let mut bytes = 0u32;
    // SAFETY: `buf` and `bytes` are valid out-pointers; `buf` is freed with WTSFreeMemory.
    let ok = unsafe {
        WTSQuerySessionInformationW(
            Some(WTS_CURRENT_SERVER_HANDLE),
            session_id,
            info_class,
            &mut buf,
            &mut bytes,
        )
    };
    if ok.is_err() || buf.0.is_null() {
        return String::new();
    }
    let text = pwstr_to_string(buf);
    // SAFETY: `buf` was allocated by `WTSQuerySessionInformationW`.
    unsafe { WTSFreeMemory(buf.0.cast()) };
    text
}

fn map_session_state(state: WTS_CONNECTSTATE_CLASS) -> SessionState {
    if state == WTSActive {
        SessionState::Active
    } else if state == WTSConnected {
        SessionState::Connected
    } else if state == WTSDisconnected {
        SessionState::Disconnected
    } else if state == WTSIdle {
        SessionState::Idle
    } else {
        SessionState::Other
    }
}

fn pwstr_to_string(pointer: PWSTR) -> String {
    if pointer.0.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    // SAFETY: WTS returns nul-terminated UTF-16 strings.
    while unsafe { *pointer.0.add(len) } != 0 {
        len += 1;
    }
    // SAFETY: `len` UTF-16 units precede the nul terminator.
    let slice = unsafe { std::slice::from_raw_parts(pointer.0, len) };
    String::from_utf16_lossy(slice)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_wts_states() {
        assert_eq!(map_session_state(WTSActive), SessionState::Active);
        assert_eq!(map_session_state(WTSConnected), SessionState::Connected);
        assert_eq!(
            map_session_state(WTSDisconnected),
            SessionState::Disconnected
        );
        assert_eq!(map_session_state(WTSIdle), SessionState::Idle);
        assert!(SessionState::Active.is_active());
        assert!(!SessionState::Disconnected.is_active());
    }

    #[test]
    fn enumerates_sessions_without_panicking() {
        let mut catalog = UserCatalog::new();
        let users = catalog.snapshot();
        for user in &users {
            assert!(!user.user_name.is_empty());
        }
    }
}
