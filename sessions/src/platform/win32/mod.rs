//! Which process of a session to give the right to come to the front (TDD 8.2).
//!
//! Windows lets a process take the foreground only while it holds the right to, and a
//! file opened from Explorer gives that right to the process Explorer STARTED: the second
//! launch, which forwards the file and exits. So the second launch calls
//! [`hand_over_to_primary`] just before it sends the file, and the running instance brings
//! its window forward (the application's `platform::win32::foreground`).
//!
//! **The right goes to one process, not to all.** `AllowSetForegroundWindow` also takes
//! `ASFW_ANY`, which would let any program on the desktop come to the front. The session
//! bus cannot name the primary's pid (GIO's Windows bus answers "not supported"), so the
//! primary publishes it: four bytes of shared memory named after the application ID,
//! which Windows removes with the last handle to it.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};

use support::platform::win32::{wide, CloseHandle, GetLastError};

const PAGE_READWRITE: u32 = 0x04;
const FILE_MAP_READ: u32 = 0x0004;
const FILE_MAP_WRITE: u32 = 0x0002;
const PID_BYTES: usize = std::mem::size_of::<AtomicU32>();
/// Ask for memory backed by the page file rather than by a file on disk.
const NO_FILE: *mut c_void = usize::MAX as *mut c_void;

#[link(name = "kernel32")]
extern "system" {
    fn CreateFileMappingW(
        file: *mut c_void,
        security: *const c_void,
        protect: u32,
        size_high: u32,
        size_low: u32,
        name: *const u16,
    ) -> *mut c_void;
    fn OpenFileMappingW(access: u32, inherit: i32, name: *const u16) -> *mut c_void;
    fn MapViewOfFile(
        mapping: *mut c_void,
        access: u32,
        offset_high: u32,
        offset_low: u32,
        bytes: usize,
    ) -> *mut c_void;
    fn UnmapViewOfFile(view: *const c_void) -> i32;
}

#[link(name = "user32")]
extern "system" {
    fn AllowSetForegroundWindow(pid: u32) -> i32;
}

/// The shared memory's name. `Local\` keeps it to this logon session, as the bus is.
fn mapping_name(app_id: &str) -> Vec<u16> {
    wide(&format!("Local\\{app_id}.primary-pid"))
}

/// A pid published under one application ID, withdrawn when dropped. Another process
/// looking it up at that instant can keep it findable a moment longer.
#[derive(Debug)]
pub struct Published(*mut c_void);

// SAFETY: a mapping handle may be used and closed from any thread.
unsafe impl Send for Published {}

impl Drop for Published {
    fn drop(&mut self) {
        // SAFETY: the handle this value owns, closed once.
        unsafe { CloseHandle(self.0) };
    }
}

/// The pid published for the ID this process answers to.
static PRIMARY: Mutex<Option<Published>> = Mutex::new(None);

/// Say that this process is the running instance of `app_id`, until the value returned is
/// dropped; the error code of the call that failed when it cannot be said.
pub(crate) fn publish(app_id: &str) -> Result<Published, u32> {
    publish_pid(app_id, std::process::id())
}

fn publish_pid(app_id: &str, pid: u32) -> Result<Published, u32> {
    let name = mapping_name(app_id);
    // SAFETY: `name` is NUL-terminated and outlives the call; the other arguments ask for
    // default security and `PID_BYTES` of zeroed memory.
    let mapping = unsafe {
        CreateFileMappingW(
            NO_FILE,
            std::ptr::null(),
            PAGE_READWRITE,
            0,
            PID_BYTES as u32,
            name.as_ptr(),
        )
    };
    // SAFETY: reads this thread's error code, straight after the call that set it.
    let failed = || unsafe { GetLastError() };
    if mapping.is_null() {
        return Err(failed());
    }
    let published = Published(mapping);
    with_pid_cell(mapping, FILE_MAP_WRITE, |cell| {
        cell.store(pid, Ordering::Release);
    })
    .ok_or_else(failed)?;
    Ok(published)
}

/// Keep `published` for as long as this process answers to its ID, withdrawing what was
/// kept before.
pub(crate) fn keep(published: Result<Published, u32>) {
    if let Err(error) = &published {
        log::warn!("cannot publish the running instance's pid (error {error}); a file opened from Explorer may leave its window behind");
    }
    *PRIMARY.lock().unwrap_or_else(PoisonError::into_inner) = published.ok();
}

/// Say that this process is the running instance of `app_id`, for as long as it answers
/// to it. Only the primary may call it, and never a `--new-instance` process: it shares the
/// application ID but is handed no files.
pub fn publish_primary(app_id: &str) {
    keep(publish(app_id));
}

/// The pid of `app_id`'s running instance, or `None` when none has published one. Public
/// for the tests of a move.
#[doc(hidden)]
pub fn primary_pid(app_id: &str) -> Option<u32> {
    let name = mapping_name(app_id);
    // SAFETY: `name` is NUL-terminated and outlives the call.
    let mapping = unsafe { OpenFileMappingW(FILE_MAP_READ, 0, name.as_ptr()) };
    if mapping.is_null() {
        return None;
    }
    let pid = with_pid_cell(mapping, FILE_MAP_READ, |cell| cell.load(Ordering::Acquire));
    // SAFETY: `mapping` was opened above and is not used again.
    unsafe { CloseHandle(mapping) };
    pid.filter(|&pid| pid != 0)
}

/// Run `f` on the pid held in `mapping`, viewed with `access`; `None` if it cannot be.
fn with_pid_cell<T>(
    mapping: *mut c_void,
    access: u32,
    f: impl FnOnce(&AtomicU32) -> T,
) -> Option<T> {
    // SAFETY: `mapping` is a live file mapping of at least `PID_BYTES`.
    let view = unsafe { MapViewOfFile(mapping, access, 0, 0, PID_BYTES) };
    if view.is_null() {
        return None;
    }
    // SAFETY: a view is page-aligned and at least `PID_BYTES` long, and stays mapped until
    // the unmap below. Every process touches these bytes only as an `AtomicU32`; a caller
    // asking for `FILE_MAP_READ` only loads.
    let answer = f(unsafe { &*view.cast::<AtomicU32>() });
    // SAFETY: `view` came from `MapViewOfFile` and `f`'s borrow has ended.
    unsafe { UnmapViewOfFile(view) };
    Some(answer)
}

/// In a second launch: pass this process's right to take the foreground, if it has one,
/// to the running instance of `app_id`. Must run before the file is sent, or the running
/// instance could act before it holds the right.
pub fn hand_over_to_primary(app_id: &str) {
    let Some(pid) = primary_pid(app_id) else {
        return;
    };
    // SAFETY: takes a plain integer. Windows refuses when this process has no right to
    // give, which is the correct outcome for a launch the user did not make.
    if unsafe { AllowSetForegroundWindow(pid) } == 0 {
        log::debug!("no foreground right to pass to the running instance (pid {pid})");
    }
}

#[cfg(any(test, feature = "test-support"))]
pub mod testing {
    /// Publish `pid` as the running instance of `app_id`, until the value is dropped.
    pub fn publish_as(app_id: &str, pid: u32) -> super::Published {
        super::publish_pid(app_id, pid).expect("published")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Unique per test process, so parallel suites cannot answer for each other.
    fn test_id(case: &str) -> String {
        format!(
            "com.extollit.scribobulate.unittest.{case}{}",
            std::process::id()
        )
    }

    #[test]
    fn a_published_primary_is_found_by_its_own_id_only() {
        let id = test_id("published");
        assert_eq!(primary_pid(&id), None, "nothing is published yet");
        let published = publish(&id).expect("published");
        assert_eq!(primary_pid(&id), Some(std::process::id()));
        assert_eq!(primary_pid(&format!("{id}.work")), None);
        drop(published);
        assert_eq!(primary_pid(&id), None, "withdrawn");
    }

    /// A later primary under the same ID replaces the pid, even while the old memory is
    /// still held open.
    #[test]
    fn publishing_again_replaces_what_was_there() {
        let id = test_id("replaced");
        let _first = publish(&id).expect("published");
        let name = mapping_name(&id);
        // SAFETY: as in `primary_pid`.
        let mapping = unsafe { OpenFileMappingW(FILE_MAP_WRITE, 0, name.as_ptr()) };
        assert!(!mapping.is_null());
        with_pid_cell(mapping, FILE_MAP_WRITE, |cell| {
            cell.store(1, Ordering::Release)
        });
        assert_eq!(primary_pid(&id), Some(1), "precondition: a stale pid");
        let _second = publish(&id).expect("published");
        assert_eq!(primary_pid(&id), Some(std::process::id()));
        // SAFETY: opened above and not used again.
        unsafe { CloseHandle(mapping) };
    }
}
