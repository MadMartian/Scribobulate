//! Bring a copy of this application to the front.
//!
//! macOS does not let an application bring itself to the front whenever it likes, so a window
//! opened for a launch made elsewhere stayed behind Finder or the terminal. The launch may ask
//! for it for the running copy that took it over: it is what the user has just started.
//!
//! A question an update has another session ask was on top of every window, but the keyboard
//! stayed with the session the update was chosen in (5 of 5). So that copy asks for the front,
//! and the other lets it go (`updater::platform::update`, `pass_front`). They do so at about
//! the same moment, in either order, and one request is not enough: it was granted in 3 of 4
//! questions, and in none of 4 without the letting go. Asked for again for a short while, it
//! came in 8 of 8 (macOS 27.3).

use std::ffi::{c_char, c_ulong, c_void};
use std::time::Duration;

use gtk::glib;

/// How often, and how many times, to ask for the front.
const AGAIN_AFTER: Duration = Duration::from_millis(50);
const TIMES: u32 = 40;

type Id = *mut c_void;
type Sel = *const c_void;

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> Id;
    fn sel_registerName(name: *const c_char) -> Sel;
    /// Untyped on purpose; see `fullscreen.rs`.
    fn objc_msgSend();
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
}

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

/// Ask macOS for the front in place of another copy of this application, until this one has
/// it, for two seconds at most.
pub(crate) fn take_the_front() {
    let mut left = TIMES;
    ask();
    glib::timeout_add_local(AGAIN_AFTER, move || {
        left -= 1;
        if left == 0 || !ask() {
            return glib::ControlFlow::Break;
        }
        glib::ControlFlow::Continue
    });
}

/// `-[NSApplication activate]`, if another copy of this application is in front; whether one
/// is. Not in place of another program, where the reader may be typing: macOS was seen to
/// grant that as well.
fn ask() -> bool {
    let ours = super::frontmost::own_bundle_id();
    if ours.is_none() || super::frontmost::frontmost_bundle_id() != ours || is_active() {
        return false;
    }
    // SAFETY: on the main thread; both selectors take nothing (`NSApplication.h`).
    unsafe {
        let get: extern "C" fn(Id, Sel) -> Id = std::mem::transmute(objc_msgSend as *const ());
        let activate: extern "C" fn(Id, Sel) = std::mem::transmute(objc_msgSend as *const ());
        let application = get(
            objc_getClass(c"NSApplication".as_ptr()),
            sel_registerName(c"sharedApplication".as_ptr()),
        );
        activate(application, sel_registerName(c"activate".as_ptr()));
    }
    true
}

/// `-[NSApplication isActive]`.
fn is_active() -> bool {
    // SAFETY: as in `ask`; `isActive` answers a BOOL.
    unsafe {
        let get: extern "C" fn(Id, Sel) -> Id = std::mem::transmute(objc_msgSend as *const ());
        let active: extern "C" fn(Id, Sel) -> bool = std::mem::transmute(objc_msgSend as *const ());
        let application = get(
            objc_getClass(c"NSApplication".as_ptr()),
            sel_registerName(c"sharedApplication".as_ptr()),
        );
        active(application, sel_registerName(c"isActive".as_ptr()))
    }
}

/// Bring the process `pid` to the front.
pub(crate) fn the_front_to(pid: libc::pid_t) {
    // SAFETY: the class and selector names are NUL-terminated literals. Each `objc_msgSend`
    // is called through a pointer with the exact signature of the selector it sends, on the
    // main thread; the pool frees what AppKit autoreleases.
    unsafe {
        let of_pid: extern "C" fn(Id, Sel, libc::pid_t) -> Id =
            std::mem::transmute(objc_msgSend as *const ());
        let activate: extern "C" fn(Id, Sel, c_ulong) -> bool =
            std::mem::transmute(objc_msgSend as *const ());
        let pool = objc_autoreleasePoolPush();
        let copy = of_pid(
            objc_getClass(c"NSRunningApplication".as_ptr()),
            sel_registerName(c"runningApplicationWithProcessIdentifier:".as_ptr()),
            pid,
        );
        if !copy.is_null() {
            let asked = activate(copy, sel_registerName(c"activateWithOptions:".as_ptr()), 0);
            log::info!("the running copy is to come to the front: {asked}");
        }
        objc_autoreleasePoolPop(pool);
    }
}
