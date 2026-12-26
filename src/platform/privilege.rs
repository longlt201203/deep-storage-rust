//! Elevation state, thread priorities and process I/O counters.

use std::ptr::{null, null_mut};

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Foundation::LUID;
use windows_sys::Win32::Security::{
    AdjustTokenPrivileges, GetTokenInformation, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW,
    SE_BACKUP_NAME, SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES, TOKEN_ELEVATION,
    TOKEN_PRIVILEGES, TOKEN_QUERY, TokenElevation,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, GetProcessIoCounters, IO_COUNTERS, OpenProcessToken,
    SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN, THREAD_MODE_BACKGROUND_END,
    THREAD_PRIORITY_BELOW_NORMAL, THREAD_PRIORITY_NORMAL,
};

use super::Handle;

fn process_token(access: u32) -> Option<Handle> {
    let mut token = null_mut();
    // SAFETY: `token` is a valid out pointer.
    let ok = unsafe { OpenProcessToken(GetCurrentProcess(), access, &mut token) };
    if ok == 0 { None } else { Handle::new(token) }
}

pub fn is_elevated() -> bool {
    let Some(token) = process_token(TOKEN_QUERY) else {
        return false;
    };
    let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
    let mut returned = 0;
    // SAFETY: the buffer is exactly the structure this class returns.
    let ok = unsafe {
        GetTokenInformation(
            token.raw(),
            TokenElevation,
            (&raw mut elevation).cast(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned,
        )
    };
    ok != 0 && elevation.TokenIsElevated != 0
}

/// Lets an elevated process *read* directories whose ACLs exclude
/// administrators (such as `System Volume Information`). The privilege grants
/// read access only. Without elevation this has no effect.
pub fn enable_backup_read() {
    let Some(token) = process_token(TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY) else {
        return;
    };
    let mut luid = LUID { LowPart: 0, HighPart: 0 };
    // SAFETY: all pointers are valid; optional outputs are null.
    unsafe {
        if LookupPrivilegeValueW(null(), SE_BACKUP_NAME, &mut luid) == 0 {
            return;
        }
        let privileges = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: SE_PRIVILEGE_ENABLED }],
        };
        AdjustTokenPrivileges(token.raw(), 0, &privileges, 0, null_mut(), null_mut());
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Priority {
    /// Lowest CPU, disk and memory priority: yields to everything else.
    Background,
    BelowNormal,
    Normal,
}

impl Priority {
    pub const ALL: [Self; 3] = [Self::Background, Self::BelowNormal, Self::Normal];

    pub fn label(self) -> &'static str {
        match self {
            Self::Background => "Background",
            Self::BelowNormal => "Below normal",
            Self::Normal => "Normal",
        }
    }

    /// Applies to the calling thread. `previous` is what it last applied.
    pub fn apply(self, previous: Option<Self>) {
        // SAFETY: the pseudo handle is always valid.
        unsafe {
            let thread = GetCurrentThread();
            if previous == Some(Self::Background) && self != Self::Background {
                SetThreadPriority(thread, THREAD_MODE_BACKGROUND_END);
            }
            let value = match self {
                Self::Background => THREAD_MODE_BACKGROUND_BEGIN,
                Self::BelowNormal => THREAD_PRIORITY_BELOW_NORMAL,
                Self::Normal => THREAD_PRIORITY_NORMAL,
            };
            SetThreadPriority(thread, value);
        }
    }
}

/// Total bytes this process has transferred, including directory metadata.
pub fn io_bytes_total() -> u64 {
    let mut counters = IO_COUNTERS {
        ReadOperationCount: 0,
        WriteOperationCount: 0,
        OtherOperationCount: 0,
        ReadTransferCount: 0,
        WriteTransferCount: 0,
        OtherTransferCount: 0,
    };
    // SAFETY: `counters` is a valid out pointer.
    unsafe { GetProcessIoCounters(GetCurrentProcess(), &mut counters) };
    counters.ReadTransferCount + counters.WriteTransferCount + counters.OtherTransferCount
}
