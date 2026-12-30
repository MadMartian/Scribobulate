//! Bring the running copy that took over this launch to the front.
//!
//! macOS does not let an application bring itself to the front, so a window opened for a
//! launch made elsewhere stayed behind Finder or the terminal. The launch may ask for it:
//! it is what the user has just started.

use std::ffi::{c_char, c_ulong, c_void};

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
