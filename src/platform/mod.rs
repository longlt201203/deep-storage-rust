//! Everything that talks to Windows directly. No other module calls Win32.
//!
//! Read-only guarantee: the only access right ever requested on a scanned
//! path is `FILE_LIST_DIRECTORY`. Files themselves are never opened.

pub mod enumerate;
pub mod instance;
pub mod privilege;
pub mod shell;
pub mod volumes;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};

/// Owned kernel handle, closed on drop.
pub(crate) struct Handle(HANDLE);

// SAFETY: kernel handles are process-wide and may be used from any thread.
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

impl Handle {
    /// Returns `None` for both of the values Win32 uses to signal failure.
    pub(crate) fn new(raw: HANDLE) -> Option<Self> {
        (!raw.is_null() && raw != INVALID_HANDLE_VALUE).then_some(Self(raw))
    }

    pub(crate) fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: we own the handle and it is closed exactly once.
        unsafe { CloseHandle(self.0) };
    }
}

/// NUL-terminated UTF-16.
pub(crate) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}
