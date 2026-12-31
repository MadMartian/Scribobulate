//! Which processes a session has, as each says of itself, and which of them to give the
//! right to come to the front (TDD 8.2).
//!
//! **Who is published.** A copy publishes its pid under one name derived from an ID, for as
//! long as this is true of it. The ID is the session's, or that of its separate copies
//! (`--new-instance`), which no launch joins:
//!
//! | Name | The copy that... | Set by |
//! |---|---|---|
//! | the ID | has the session and is on the bus | [`publish_primary`] |
//! | its off-the-bus name | has the session, and lost the bus or never had one | [`mark_off_the_bus`] |
//! | its guest name | launches reach, the session being another's | [`publish_guest`] |
//!
//! Every other copy is a guest no launch reaches, and publishes nothing. One that loses the
//! bus keeps its first name beside the mark; one that ends withdraws all it has said before
//! it gives up its name on the bus ([`withdraw`]). One that was killed is still named until
//! its process is gone.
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
use std::os::windows::io::{AsHandle, AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};

use crate::name::Beside;
use support::platform::win32::{owner, wide, CloseHandle, GetLastError};

const PAGE_READWRITE: u32 = 0x04;
const FILE_MAP_READ: u32 = 0x0004;
const FILE_MAP_WRITE: u32 = 0x0002;
/// The right to ask whose an object is.
const READ_CONTROL: u32 = 0x0002_0000;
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
    fn VirtualQuery(address: *const c_void, about: *mut Region, bytes: usize) -> usize;
}

/// `MEMORY_BASIC_INFORMATION`.
#[repr(C)]
#[derive(Default)]
struct Region {
    base: usize,
    allocation_base: usize,
    allocation_protect: u32,
    partition: u16,
    size: usize,
    state: u32,
    protect: u32,
    kind: u32,
}

/// `Region::state` of memory that can be used, and not only has an address.
const MEM_COMMIT: u32 = 0x1000;
const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_INVALID_ADDRESS: u32 = 487;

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
    publish_if(owner::is_trusted, app_id, pid)
}

/// [`publish_pid`], where `trusted` says whether an object is one of ours.
fn publish_if(
    trusted: impl Fn(BorrowedHandle<'_>) -> bool,
    app_id: &str,
    pid: u32,
) -> Result<Published, u32> {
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
    // It may have been there already, made by another user's program in this logon session.
    // SAFETY: open for as long as `published` lives.
    if !trusted(unsafe { BorrowedHandle::borrow_raw(mapping) }) {
        return Err(ERROR_ACCESS_DENIED);
    }
    with_pid_cell(mapping, FILE_MAP_WRITE, |cell| {
        cell.store(pid, Ordering::Release);
    })?;
    Ok(published)
}

/// Keep `published` for as long as this process answers to its ID, withdrawing what was
/// kept before.
pub(crate) fn keep(published: Result<Published, u32>) {
    if let Err(error) = &published {
        log::warn!("cannot publish the running instance's pid (error {error}); a file opened from Explorer may leave its window behind");
    }
    *PRIMARY.lock().unwrap_or_else(PoisonError::into_inner) = published.ok();
    // Neither a guest of the ID it answered to before nor out of reach under it.
    for before in [&GUEST, &OFF_THE_BUS] {
        *before.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

/// Say that this process has the session of `app_id` and is on the bus.
pub fn publish_primary(app_id: &str) {
    keep(publish(app_id));
}

/// The guest's pid, published by the guest.
static GUEST: Mutex<Option<Published>> = Mutex::new(None);

/// What a guest that owns `app_id` on the bus is published under. Never under the ID
/// itself: there stands the copy that has the session, and [`primary_pid`] must go on
/// naming that one when the guest has ended.
const GUEST_ID: Beside = Beside::new("guest-copy");

/// Say that launches of `app_id` reach this process, and that another copy has the session.
pub fn publish_guest(app_id: &str) {
    let published = publish(&GUEST_ID.of(app_id))
        .inspect_err(|e| log::warn!("cannot publish the guest's pid (error {e})"));
    *GUEST.lock().unwrap_or_else(PoisonError::into_inner) = published.ok();
}

/// Withdraw all that this process has published. When it ends, before it gives up its
/// name: a launch would take a pid still published for a copy that lost the bus, and leave
/// the session to one that is going.
pub fn withdraw() {
    for published in [&PRIMARY, &GUEST, &OFF_THE_BUS] {
        *published.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

/// The pid of the process a launch of `app_id` reaches: a guest, or else the running copy.
pub fn owner_pid(app_id: &str) -> Option<u32> {
    primary_pid(&GUEST_ID.of(app_id)).or_else(|| primary_pid(app_id))
}

/// The pid published under `app_id` itself, or `None` when there is none to believe.
pub fn primary_pid(app_id: &str) -> Option<u32> {
    pid_if(owner::is_trusted, app_id)
}

/// [`primary_pid`], where `trusted` says whether an object is one of ours.
fn pid_if(trusted: impl Fn(BorrowedHandle<'_>) -> bool, app_id: &str) -> Option<u32> {
    let name = mapping_name(app_id);
    // SAFETY: `name` is NUL-terminated and outlives the call.
    let mapping = unsafe { OpenFileMappingW(FILE_MAP_READ | READ_CONTROL, 0, name.as_ptr()) };
    if mapping.is_null() {
        return None;
    }
    // SAFETY: a new handle that nothing else closes.
    let mapping = unsafe { OwnedHandle::from_raw_handle(mapping) };
    // Another user's program in this logon session can take the name first.
    if !trusted(mapping.as_handle()) {
        return None;
    }
    with_pid_cell(mapping.as_raw_handle(), FILE_MAP_READ, |cell| {
        cell.load(Ordering::Acquire)
    })
    .ok()
    .filter(|&pid| pid != 0)
}

/// This process's mark that it has a session and no bus.
static OFF_THE_BUS: Mutex<Option<Published>> = Mutex::new(None);

/// What a process that has a session and no bus is marked under.
const OFF_THE_BUS_ID: Beside = Beside::new("off-the-bus");

/// Say that this process has the session of `app_id` and is not on the bus.
pub fn mark_off_the_bus(app_id: &str) {
    let mark = publish(&OFF_THE_BUS_ID.of(app_id))
        .inspect_err(|e| log::warn!("cannot say that this copy has lost the bus (error {e})"));
    *OFF_THE_BUS.lock().unwrap_or_else(PoisonError::into_inner) = mark.ok();
}

/// The pid of the copy that has the session of `app_id` and is not on the bus. Windows takes the mark away with the
/// last thread of its process, so one that is ending may still be named.
pub fn off_the_bus_pid(app_id: &str) -> Option<u32> {
    primary_pid(&OFF_THE_BUS_ID.of(app_id))
}

/// Run `f` on the pid held in `mapping`, viewed with `access`; the error code if it
/// cannot be.
fn with_pid_cell<T>(
    mapping: *mut c_void,
    access: u32,
    f: impl FnOnce(&AtomicU32) -> T,
) -> Result<T, u32> {
    // SAFETY: `mapping` is a live file mapping of at least `PID_BYTES`.
    let view = unsafe { MapViewOfFile(mapping, access, 0, 0, PID_BYTES) };
    if view.is_null() {
        // SAFETY: reads this thread's error code, straight after the call that set it.
        return Err(unsafe { GetLastError() });
    }
    // Memory that another program only reserved (`SEC_RESERVE`) can be mapped, and ends
    // whoever touches it. Once committed it stays so while it is mapped.
    let mut region = Region::default();
    // SAFETY: `region` is a `MEMORY_BASIC_INFORMATION` of the size given.
    let known = unsafe { VirtualQuery(view, &mut region, std::mem::size_of::<Region>()) } != 0;
    if !known || region.state != MEM_COMMIT {
        // SAFETY: `view` came from `MapViewOfFile` and is not used again.
        unsafe { UnmapViewOfFile(view) };
        return Err(ERROR_INVALID_ADDRESS);
    }
    // SAFETY: a view is page-aligned and at least `PID_BYTES` long, its memory is there (just
    // asked), and it stays mapped until the unmap below. Every process touches these bytes only as an `AtomicU32`; a caller
    // asking for `FILE_MAP_READ` only loads.
    let answer = f(unsafe { &*view.cast::<AtomicU32>() });
    // SAFETY: `view` came from `MapViewOfFile` and `f`'s borrow has ended.
    unsafe { UnmapViewOfFile(view) };
    Ok(answer)
}

/// In a second launch: pass this process's right to take the foreground, if it has one,
/// to the running instance of `app_id`. Must run before the file is sent, or the running
/// instance could act before it holds the right.
pub fn hand_over_to_primary(app_id: &str) {
    let Some(pid) = owner_pid(app_id) else {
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

    /// Keep the mark that a copy of `app_id` is off the bus there after that copy's end, as
    /// anybody reading it at that instant does.
    pub fn hold_mark(app_id: &str) -> super::Published {
        hold_primary(&super::OFF_THE_BUS_ID.of(app_id))
    }

    /// The same for the pid published as the running copy's.
    pub fn hold_primary(app_id: &str) -> super::Published {
        let name = super::mapping_name(app_id);
        // SAFETY: `name` is NUL-terminated and outlives the call; the handle is the value's.
        let mapping = unsafe { super::OpenFileMappingW(super::FILE_MAP_READ, 0, name.as_ptr()) };
        assert!(!mapping.is_null(), "published");
        super::Published(mapping)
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

    /// What this process publishes is one per process, and so is a test at a time.
    static PUBLISHING: Mutex<()> = Mutex::new(());

    /// TDD 33.4, 33.19a. Mutation: the mark of the ID it had before left standing.
    #[test]
    fn a_copy_that_takes_another_name_is_not_marked_under_the_old_one() {
        let _alone = PUBLISHING.lock().unwrap_or_else(PoisonError::into_inner);
        let (old, new) = (test_id("markedold"), test_id("markednew"));
        mark_off_the_bus(&old);
        assert_eq!(
            off_the_bus_pid(&old),
            Some(std::process::id()),
            "the control"
        );
        keep(publish(&new));
        assert_eq!(off_the_bus_pid(&old), None);
        assert_eq!(primary_pid(&new), Some(std::process::id()));
        withdraw();
    }

    /// A guest is reached by launches, and never stands in for the copy that has the
    /// session. Mutation: `publish_guest` under the ID itself.
    #[test]
    fn a_guest_is_reached_and_is_not_the_running_copy() {
        let _alone = PUBLISHING.lock().unwrap_or_else(PoisonError::into_inner);
        let id = test_id("guest");
        let copy = publish_pid(&id, 1).expect("published");
        assert_eq!(owner_pid(&id), Some(1));
        publish_guest(&id);
        assert_eq!(owner_pid(&id), Some(std::process::id()));
        assert_eq!(primary_pid(&id), Some(1));
        withdraw();
        assert_eq!(owner_pid(&id), Some(1), "the guest's alone");
        drop(copy);
        assert_eq!(owner_pid(&id), None);
    }

    /// TDD 8.2. A session may be called "guest". Mutation: a guest published under a name
    /// that is a session's.
    #[test]
    fn a_guest_is_not_the_session_of_that_name() {
        let id = test_id("named");
        let _guest = publish_pid(&GUEST_ID.of(&id), 1).expect("published");
        assert_eq!(owner_pid(&id), Some(1));
        for name in ["guest", "guest copy", "guest-copy", "guest_copy"] {
            let session = crate::SessionName::parse(name).unwrap();
            let theirs = crate::name::app_id_for(&id, Some(&session));
            assert_eq!(owner_pid(&theirs), None, "{name}");
        }
    }

    /// A program that took the name first, with memory it only reserved, neither ends us nor
    /// is believed. Mutation: the memory not asked about, which ends this process.
    #[test]
    fn memory_that_is_not_there_is_not_touched() {
        const SEC_RESERVE: u32 = 0x0400_0000;
        let id = test_id("reserved");
        let name = mapping_name(&id);
        // SAFETY: as in `publish_pid`.
        let mapping = unsafe {
            CreateFileMappingW(
                NO_FILE,
                std::ptr::null(),
                PAGE_READWRITE | SEC_RESERVE,
                0,
                1 << 16,
                name.as_ptr(),
            )
        };
        assert!(!mapping.is_null());
        let _taken = Published(mapping);
        assert_eq!(primary_pid(&id), None);
        assert_eq!(publish(&id).unwrap_err(), ERROR_INVALID_ADDRESS);
    }

    /// What another user's program made first is neither written to nor believed. Mutation:
    /// either question left out.
    #[test]
    fn what_is_not_ours_is_neither_written_nor_read() {
        let id = test_id("theirs");
        let _theirs = publish_pid(&id, 1).expect("published");
        assert_eq!(
            publish_if(|_| false, &id, 2).unwrap_err(),
            ERROR_ACCESS_DENIED
        );
        assert_eq!(primary_pid(&id), Some(1), "written");
        assert_eq!(pid_if(|_| false, &id), None);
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
        })
        .unwrap();
        assert_eq!(primary_pid(&id), Some(1), "precondition: a stale pid");
        let _second = publish(&id).expect("published");
        assert_eq!(primary_pid(&id), Some(std::process::id()));
        // SAFETY: opened above and not used again.
        unsafe { CloseHandle(mapping) };
    }
}
