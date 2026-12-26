//! One running instance per session. A second launch activates the first.

use std::ptr::null;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{
    CreateEventW, INFINITE, SetEvent, WaitForSingleObject,
};

use super::{Handle, wide};

const EVENT_NAME: &str = r"Local\DeepStorage.Activate";

pub struct Instance {
    event: Handle,
}

pub enum Claim {
    Primary(Instance),
    AlreadyRunning,
}

/// With `take_over`, waits for a previous instance that is on its way out,
/// which is how the app restarts itself elevated.
pub fn claim(take_over: bool) -> Claim {
    let name = wide(EVENT_NAME);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        // SAFETY: the name is NUL-terminated; default security is requested.
        let (event, error) = unsafe {
            let raw = CreateEventW(null(), 0, 0, name.as_ptr());
            (Handle::new(raw), GetLastError())
        };
        match event {
            Some(event) if error != ERROR_ALREADY_EXISTS => {
                return Claim::Primary(Instance { event });
            }
            Some(event) if !take_over => {
                // SAFETY: valid event handle.
                unsafe { SetEvent(event.raw()) };
                return Claim::AlreadyRunning;
            }
            // `None` means an elevated instance owns the event.
            None if !take_over => return Claim::AlreadyRunning,
            // Let go, so that only the old instance keeps the event alive.
            other => drop(other),
        }
        if Instant::now() > deadline {
            return Claim::AlreadyRunning;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

impl Instance {
    /// Calls `activate` whenever another launch asks this instance to appear.
    pub fn listen(self, activate: impl Fn() + Send + 'static) {
        let spawned = std::thread::Builder::new()
            .name("activation".into())
            .stack_size(64 * 1024)
            .spawn(move || {
                // Captured whole so the event lives as long as the process.
                let instance = self;
                // SAFETY: valid event handle.
                while unsafe { WaitForSingleObject(instance.event.raw(), INFINITE) }
                    == WAIT_OBJECT_0
                {
                    activate();
                }
            });
        // Without the listener the app still works; it just cannot be re-activated.
        drop(spawned);
    }
}
