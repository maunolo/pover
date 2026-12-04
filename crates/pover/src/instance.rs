//! Single instance: a second launch only asks the running one to show its window, then exits.

use std::thread;

use futures::channel::mpsc::UnboundedSender;
use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent, WaitForSingleObject,
};
use windows::core::w;

use crate::state::AppEvent;

/// Held for the whole run; dropping it frees the name.
pub struct InstanceGuard(HANDLE);

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// Debug builds with their own `POVER_HOME` (tests, screenshots) run beside the Pover in use, without
/// taking its single-instance lock or its "show" signal.
pub fn separate() -> bool {
    cfg!(debug_assertions) && std::env::var_os("POVER_HOME").is_some()
}

/// `None` when another Pover is already running.
pub fn acquire() -> Option<InstanceGuard> {
    unsafe {
        let mutex = CreateMutexW(None, true, w!("Local\\pover-single-instance")).ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(mutex);
            return None;
        }
        Some(InstanceGuard(mutex))
    }
}

/// Asks the running instance to show its main window.
pub fn signal_existing() {
    unsafe {
        if let Ok(event) = OpenEventW(EVENT_MODIFY_STATE, false, w!("Local\\pover-show")) {
            let _ = SetEvent(event);
            let _ = CloseHandle(event);
        }
    }
}

/// Waits for later launches and turns each into [`AppEvent::ShowMain`].
pub fn listen(tx: UnboundedSender<AppEvent>) {
    let Ok(event) = (unsafe { CreateEventW(None, false, false, w!("Local\\pover-show")) }) else {
        return;
    };
    let raw = event.0 as isize;
    thread::Builder::new()
        .name("instance".into())
        .spawn(move || {
            let event = HANDLE(raw as *mut _);
            while unsafe { WaitForSingleObject(event, INFINITE) } == WAIT_OBJECT_0 {
                if tx.unbounded_send(AppEvent::ShowMain).is_err() {
                    break;
                }
            }
        })
        .expect("instance thread");
}
