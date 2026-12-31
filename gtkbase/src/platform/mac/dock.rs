//! Whether this program has a Dock tile, a menu bar and a place in the application switcher.
//!
//! GDK makes every program that opens its display one that has (`TransformProcessType`,
//! `gdkmacosdisplay.c`), and nothing takes that back when its last window closes. The session
//! manager goes on without its window, and is not to be noticed then (TDD 33.19).

use std::ffi::{c_char, c_void};

type Id = *mut c_void;
type Sel = *const c_void;

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> Id;
    fn sel_registerName(name: *const c_char) -> Sel;
    /// Untyped on purpose; see `fullscreen.rs`.
    fn objc_msgSend();
}

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

/// `NSApplicationActivationPolicyRegular` and `…Accessory` (`NSRunningApplication.h`).
const REGULAR: isize = 0;
const ACCESSORY: isize = 1;

/// Be in the Dock, or out of it. On the main thread, once GTK has started.
pub fn show_in_the_dock(is_shown: bool) {
    let policy = if is_shown { REGULAR } else { ACCESSORY };
    // SAFETY: on the main thread. `+[NSApplication sharedApplication]` takes nothing and
    // answers the application; `-setActivationPolicy:` takes an NSInteger and answers a BOOL,
    // and `-activationPolicy` answers an NSInteger.
    // Each is sent through a pointer of exactly that signature.
    let is_done = unsafe {
        let get: extern "C" fn(Id, Sel) -> Id = std::mem::transmute(objc_msgSend as *const ());
        let set: extern "C" fn(Id, Sel, isize) -> bool =
            std::mem::transmute(objc_msgSend as *const ());
        let application = get(
            objc_getClass(c"NSApplication".as_ptr()),
            sel_registerName(c"sharedApplication".as_ptr()),
        );
        let now: extern "C" fn(Id, Sel) -> isize = std::mem::transmute(objc_msgSend as *const ());
        // Setting what already is, as GDK has at the start, is refused.
        now(application, sel_registerName(c"activationPolicy".as_ptr())) == policy
            || set(
                application,
                sel_registerName(c"setActivationPolicy:".as_ptr()),
                policy,
            )
    };
    if !is_done {
        log::warn!("macOS did not change whether this program is in the Dock");
    }
}
