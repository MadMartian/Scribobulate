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
//!
//! A session asked to come forward with its window on another Space came forward with a window
//! on the current one instead (2 of 2, GTK 4.24.1, macOS 26.7): `present` does not change
//! Space, and the activation keyed what AppKit had on screen. [`bring_back`] makes the chosen
//! window key once the application is active, which takes the reader to its Space (TDD 33.40).
//! By then the window may have a question up, and the keyboard is the question's: made key
//! itself, the window took it back 24 ms later (measured, GTK 4.24.1, macOS 27.3).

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

unsafe extern "C" {
    fn gdk_macos_surface_get_native_window(surface: *mut c_void) -> Id;
}

/// Ask macOS for the front in place of another copy of this application, until this one has
/// it, for two seconds at most.
pub fn take_the_front() {
    if let Some(ours) = super::frontmost::own_bundle_id() {
        take_the_front_from(ours);
    }
}

/// [`take_the_front`], in place of the application `bundle_id`, which lets it go
/// ([`give_way_to`]).
pub fn take_the_front_from(bundle_id: String) {
    let mut left = TIMES;
    ask(&bundle_id);
    glib::timeout_add_local(AGAIN_AFTER, move || {
        left -= 1;
        if left == 0 || !ask(&bundle_id) {
            return glib::ControlFlow::Break;
        }
        glib::ControlFlow::Continue
    });
}

/// `-[NSApplication activate]`, if another copy of the application `bundle_id` is in front;
/// whether one is. Not in place of another program, where the reader may be typing: macOS was seen to
/// grant that as well.
fn ask(bundle_id: &str) -> bool {
    if super::frontmost::frontmost_bundle_id().as_deref() != Some(bundle_id) || is_active() {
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

/// Let the application `bundle_id` take the front from this one when it asks
/// ([`take_the_front_from`]). It changes nothing by itself.
pub fn give_way_to(bundle_id: &std::ffi::CStr) {
    // SAFETY: on the main thread; the names are NUL-terminated and so is `bundle_id`. The
    // signatures are those of `NSString.h` and `NSApplication.h`; the method is macOS 14's,
    // and the bundle requires a later one. The pool frees the string.
    unsafe {
        let get: extern "C" fn(Id, Sel) -> Id = std::mem::transmute(objc_msgSend as *const ());
        let text: extern "C" fn(Id, Sel, *const c_char) -> Id =
            std::mem::transmute(objc_msgSend as *const ());
        let give: extern "C" fn(Id, Sel, Id) = std::mem::transmute(objc_msgSend as *const ());
        let pool = objc_autoreleasePoolPush();
        let identifier = text(
            objc_getClass(c"NSString".as_ptr()),
            sel_registerName(c"stringWithUTF8String:".as_ptr()),
            bundle_id.as_ptr(),
        );
        let application = get(
            objc_getClass(c"NSApplication".as_ptr()),
            sel_registerName(c"sharedApplication".as_ptr()),
        );
        if !identifier.is_null() {
            give(
                application,
                sel_registerName(c"yieldActivationToApplicationWithBundleIdentifier:".as_ptr()),
                identifier,
            );
        }
        objc_autoreleasePoolPop(pool);
    }
}

/// Bring the process `pid` to the front.
pub fn the_front_to(pid: libc::pid_t) {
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

/// Show `window` again where it was asked for and make it the key window once this
/// application is active (TDD 33.40): on another Space the activation keys a window on the
/// current one (measured, GTK 4.24.1). Unhiding and un-minimising are for what `present` may
/// not do; it did both in every run here, so they are belt and braces. Nothing here activates
/// the application, so a reader working elsewhere keeps the keyboard.
pub fn bring_back(window: &gtk::Window) {
    use gtk::prelude::*;
    let Some(native) = native_window(window) else {
        return;
    };
    // SAFETY: on the main thread; `native` is the live NSWindow of a realized surface, and
    // each selector is sent through its exact signature (`NSApplication.h`, `NSWindow.h`).
    unsafe {
        let get: extern "C" fn(Id, Sel) -> Id = std::mem::transmute(objc_msgSend as *const ());
        let send: extern "C" fn(Id, Sel) = std::mem::transmute(objc_msgSend as *const ());
        let ask: extern "C" fn(Id, Sel) -> bool = std::mem::transmute(objc_msgSend as *const ());
        let with: extern "C" fn(Id, Sel, Id) = std::mem::transmute(objc_msgSend as *const ());
        let application = get(
            objc_getClass(c"NSApplication".as_ptr()),
            sel_registerName(c"sharedApplication".as_ptr()),
        );
        send(
            application,
            sel_registerName(c"unhideWithoutActivation".as_ptr()),
        );
        if ask(native, sel_registerName(c"isMiniaturized".as_ptr())) {
            with(
                native,
                sel_registerName(c"deminiaturize:".as_ptr()),
                std::ptr::null_mut(),
            );
        }
    }
    let window = window.downgrade();
    let mut left = TIMES;
    let make_key = move || {
        let Some(native) = window
            .upgrade()
            .and_then(|window| native_window(&question_over(&window)))
        else {
            return true;
        };
        if !is_active() {
            return false;
        }
        // SAFETY: as above; `makeKeyAndOrderFront:` takes a sender, which may be nil.
        unsafe {
            let with: extern "C" fn(Id, Sel, Id) = std::mem::transmute(objc_msgSend as *const ());
            with(
                native,
                sel_registerName(c"makeKeyAndOrderFront:".as_ptr()),
                std::ptr::null_mut(),
            );
        }
        true
    };
    if make_key() {
        return;
    }
    glib::timeout_add_local(AGAIN_AFTER, move || {
        left -= 1;
        if left == 0 || make_key() {
            return glib::ControlFlow::Break;
        }
        glib::ControlFlow::Continue
    });
}

/// The question `window` is waiting on, or the one that waits on, or `window` itself: which of
/// them the keyboard belongs to now.
pub fn question_over(window: &gtk::Window) -> gtk::Window {
    use gtk::prelude::*;
    let toplevels = gtk::Window::toplevels();
    let mut asking = window.clone();
    // Each step is to another window, so there are no more steps than windows.
    for _ in 0..toplevels.n_items() {
        let over = (0..toplevels.n_items())
            .filter_map(|at| toplevels.item(at).and_downcast::<gtk::Window>())
            .rfind(|one| {
                one.is_visible() && one.is_modal() && one.transient_for().as_ref() == Some(&asking)
            });
        match over {
            Some(over) => asking = over,
            None => break,
        }
    }
    asking
}

/// The NSWindow of `window`'s surface, once it has one.
fn native_window(window: &gtk::Window) -> Option<Id> {
    use gtk::glib::translate::ToGlibPtr;
    use gtk::prelude::*;
    let surface = window.surface()?;
    let surface: *mut gtk::gdk::ffi::GdkSurface = surface.to_glib_none().0;
    // SAFETY: a live surface of the macOS backend, the only one on this platform.
    let native = unsafe { gdk_macos_surface_get_native_window(surface.cast()) };
    (!native.is_null()).then_some(native)
}
