//! macOS only. Whether the file panel that was just asked for is there.
//!
//! macOS shows Open and Save panels from a process of its own, which looks at the bundle the
//! application runs from. When that bundle has been deleted, by hand or by whatever put a
//! later version in its place, a process that has shown no panel yet gets none, and neither
//! AppKit's completion handler nor GTK's `response` ever comes.
//!
//! **No clock is needed to tell that from a slow one.** Asking for a panel is synchronous:
//! the calls that make and begin one return with it visible, or without one for good. With
//! the panel process stopped on purpose they waited, for 10 and for 88 s, and then returned
//! with the panel up; after 60 s without a panel process AppKit gave up, and no panel came
//! later when that process went on (measured on macOS 27.3).

use std::ffi::{c_char, c_void};

// Declared by hand rather than by taking `objc2`, as `fullscreenmenu.rs` does.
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

/// Whether no file panel is up. Call on the main thread, once one has been asked for. A hidden
/// application, whose windows all count as unseen, and a runtime that does not answer give
/// `false`: a panel that may be there must not be taken for cancelled.
pub(crate) fn is_missing() -> bool {
    // SAFETY: every name is a NUL-terminated literal. `objc_msgSend` is called through
    // pointers with the exact signatures of the selectors sent: `sharedApplication`,
    // `windows` and `objectAtIndex:` give objects their owner keeps alive throughout, since
    // nothing here turns the run loop; `count` gives an NSUInteger; the rest give a BOOL,
    // read as the byte it is on both architectures. NSOpenPanel is an NSSavePanel.
    unsafe {
        let get: extern "C" fn(Id, Sel) -> Id = std::mem::transmute(objc_msgSend as *const ());
        let count: extern "C" fn(Id, Sel) -> usize = std::mem::transmute(objc_msgSend as *const ());
        let at: extern "C" fn(Id, Sel, usize) -> Id =
            std::mem::transmute(objc_msgSend as *const ());
        let is: extern "C" fn(Id, Sel) -> u8 = std::mem::transmute(objc_msgSend as *const ());
        let is_a: extern "C" fn(Id, Sel, Id) -> u8 = std::mem::transmute(objc_msgSend as *const ());
        let sel = |name: &std::ffi::CStr| sel_registerName(name.as_ptr());

        let panel_class = objc_getClass(c"NSSavePanel".as_ptr());
        let application_class = objc_getClass(c"NSApplication".as_ptr());
        if panel_class.is_null() || application_class.is_null() {
            return false;
        }
        let application = get(application_class, sel(c"sharedApplication"));
        if application.is_null() || is(application, sel(c"isHidden")) != 0 {
            return false;
        }
        let windows = get(application, sel(c"windows"));
        if windows.is_null() {
            return false;
        }
        !(0..count(windows, sel(c"count"))).any(|n| {
            let window = at(windows, sel(c"objectAtIndex:"), n);
            is_a(window, sel(c"isKindOfClass:"), panel_class) != 0
                && is(window, sel(c"isVisible")) != 0
        })
    }
}
