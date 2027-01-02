//! Opening this copy's windows behind the program in front.
//!
//! An update opens every session again, and only the one it was chosen in belongs in front
//! (TDD 32.34). The session manager starts the others with `open -g`, which would do it, but
//! GDK undoes it: opening the display, it sends `-[NSApplication activateIgnoringOtherApps:]`
//! (GTK 4.24.1, `gdkmacosdisplay.c`). MEASURED (macOS 27.3): in 6 of 6 starts and after 9 of 9
//! updates such a copy covered the window in front and took the keyboard.
//!
//! So a copy told to stay behind ignores that one message. macOS then keeps each window it
//! opens behind the program in front, until the reader chooses it (measured).

use std::ffi::{c_void, CStr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use sessions::manager::BEHIND;

use super::nativekeys::{objc_getClass, sel, Id, Sel};

type Method = *mut c_void;

#[link(name = "objc")]
unsafe extern "C" {
    fn class_getInstanceMethod(class: Id, name: Sel) -> Method;
    fn method_setImplementation(method: Method, imp: *const c_void) -> *const c_void;
    fn method_getNumberOfArguments(method: Method) -> u32;
}

/// `-[NSApplication activateIgnoringOtherApps:]`. `C-unwind` as in `nativekeys.rs`.
type ActivateImp = extern "C-unwind" fn(Id, Sel, bool);

const ACTIVATE: &CStr = c"activateIgnoringOtherApps:";

/// The method as it was, as an address.
static ORIGINAL: OnceLock<usize> = OnceLock::new();

static TOLD: AtomicBool = AtomicBool::new(false);

/// Whether the session manager started this copy to open again a session that an update
/// closed: a launch nobody asked for, and not the one the update was chosen in.
pub(crate) fn was_told() -> bool {
    TOLD.load(Ordering::Relaxed)
}

/// Stay behind if this copy was started to. Before GTK opens the display.
pub(crate) fn stay_if_told() {
    if std::env::var_os(BEHIND).is_none() {
        return;
    }
    // Not for what this copy starts.
    std::env::remove_var(BEHIND);
    TOLD.store(true, Ordering::Relaxed);
    if !ignore_the_next_activation() {
        log::warn!("this copy may open in front: AppKit is not as expected");
    }
}

/// False if AppKit has no such method.
fn ignore_the_next_activation() -> bool {
    // SAFETY: the names are NUL-terminated literals, and the runtime returns null for a class
    // or method it does not have. The method takes one BOOL besides self and _cmd
    // (`NSApplication.h`), its count checked here. On the main thread, where it is sent.
    unsafe {
        let class = objc_getClass(c"NSApplication".as_ptr());
        let method = class_getInstanceMethod(class, sel(ACTIVATE));
        if method.is_null() || method_getNumberOfArguments(method) != 3 {
            return false;
        }
        let original =
            method_setImplementation(method, ignore_once as ActivateImp as *const c_void);
        ORIGINAL.set(original as usize).is_ok()
    }
}

/// Ignores the message, and puts the method back.
extern "C-unwind" fn ignore_once(_this: Id, _cmd: Sel, _others: bool) {
    let Some(&original) = ORIGINAL.get() else {
        return;
    };
    // SAFETY: as in `ignore_the_next_activation`; `original` is what it found there.
    unsafe {
        let class = objc_getClass(c"NSApplication".as_ptr());
        let method = class_getInstanceMethod(class, sel(ACTIVATE));
        method_setImplementation(method, original as *const c_void);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Mutations: the method left as it was; never put back.
    #[test]
    fn one_activation_is_ignored_and_the_method_put_back() {
        unsafe extern "C" {
            fn method_getImplementation(method: Method) -> *const c_void;
        }
        // SAFETY: as in `ignore_the_next_activation`; `ignore_once` uses none of its arguments.
        unsafe {
            let class = objc_getClass(c"NSApplication".as_ptr());
            let now = || method_getImplementation(class_getInstanceMethod(class, sel(ACTIVATE)));
            let ours = ignore_once as ActivateImp as *const c_void;
            let original = now();
            assert!(!original.is_null() && original != ours);
            assert!(ignore_the_next_activation());
            assert_eq!(now(), ours);
            ignore_once(std::ptr::null_mut(), sel(ACTIVATE), true);
            assert_eq!(now(), original);
        }
    }
}
