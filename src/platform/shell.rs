//! Hand-offs to the Windows shell. None of these touch the target item.

use std::os::windows::process::CommandExt;
use std::process::Command;
use std::ptr::{null, null_mut};

use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use super::wide;

pub const TAKE_OVER_FLAG: &str = "--take-over";

/// Opens File Explorer with the item highlighted.
pub fn reveal(path: &str) {
    // Windows file names cannot contain quotes, so this cannot be escaped from.
    let argument = format!("/select,\"{path}\"");
    let _ = Command::new("explorer.exe").raw_arg(argument).spawn();
}

/// Starts an elevated copy that waits for this one to exit.
/// Returns false if the user declined the prompt.
pub fn relaunch_elevated() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let verb = wide("runas");
    let file = wide(&exe.to_string_lossy());
    let arguments = wide(TAKE_OVER_FLAG);
    // SAFETY: every string is NUL-terminated and outlives the call.
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            arguments.as_ptr(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    result as usize > 32
}
