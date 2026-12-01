//! Keep the toolbar clickable in native full screen, where an invisible AppKit window
//! sits over it.
//!
//! # The fault
//!
//! In native full screen, toolbar clicks were lost, or hit the button next to the one
//! aimed at, and a second click worked. Hover tooltips stopped following the pointer
//! too. Windowed, everything worked. MEASURED, GTK 4.24.1 / macOS 26, with a
//! capture-phase event probe on the window: after the first tooltip showed, no further
//! pointer motion reached the window, while presses and releases still arrived at the
//! right coordinates and the button did not fire. Driven: hover New Document until its
//! tooltip shows, move away, hover Search, click once. The first click was lost 5/5 and
//! the second opened the find bar 5/5. The operator also triggers it by touching the
//! top edge of the screen, which reveals the menu bar.
//!
//! # The cause
//!
//! In full screen AppKit moves the window's title bar into a window of its own, an
//! `NSToolbarFullScreenWindow`: a borderless child of the document window, the full
//! width of the screen and 32pt tall, placed over the top of the content. That is
//! exactly the toolbar row, because GDK keeps the content the full height of the screen
//! (`window:willUseFullScreenContentSize:`, `gdk/macos/GdkMacosWindow.c:674` at 4.24.1).
//! It stays there, invisible, while the title bar is hidden. MEASURED by listing
//! `[NSApp windows]` in full screen: one such window, frame `(0,1052,1728,32)`, a child
//! of the document window and visible. Once it has taken the pointer (after a tooltip
//! maps, or after the menu bar is revealed), the document window gets no motion at all,
//! measured even over the document body, so GTK keeps the pointer where it last saw it.
//! How AppKit hands it the pointer, and why that stops motion everywhere rather than
//! only over the strip, is NOT established: the evidence is the probe above and the
//! correction below, which changes that one window and nothing else.
//!
//! # The correction
//!
//! Tell that window to ignore the mouse (`setIgnoresMouseEvents:YES`), so the pointer
//! passes through to the toolbar beneath it. MEASURED: with only that window changed,
//! the first click opens the find bar 5/5 and tooltips follow the pointer again. The
//! three window buttons it carries are hidden while in full screen, because a click
//! aimed at them would now reach the toolbar under them (New Document sits under the
//! close and minimise buttons); they come back on exit. Leaving full screen is still
//! View ▸ Exit Full Screen and its shortcut.
//!
//! No automated test can reach this: it needs a native full-screen Space. The guard is
//! `tests/MANUAL-TEST.md` 7.29m; the unit test below pins only the deferred edit's
//! state check.
//!
//! The window is found as the one that holds the window's own close button, not by its
//! private class name. Applied from `NSWindowDidEnterFullScreenNotification`, posted to
//! the main queue so GDK's own handler for that notification has already run, on every
//! enter.

use std::ffi::{c_char, c_void, CString};

type Id = *mut c_void;
type Sel = *const c_void;
type CFStringRef = *const c_void;
type CFNotificationCenterRef = *const c_void;
type CFIndex = isize;

#[link(name = "objc")]
unsafe extern "C" {
    fn sel_registerName(name: *const c_char) -> Sel;
    /// Untyped on purpose; see `fullscreen.rs`: on aarch64 it must be called through
    /// a pointer carrying the exact signature of the selector being sent.
    fn objc_msgSend();
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringCreateWithBytes(
        alloc: *const c_void,
        bytes: *const u8,
        num_bytes: CFIndex,
        encoding: u32,
        is_external_representation: u8,
    ) -> CFStringRef;
    /// The same centre as `+[NSNotificationCenter defaultCenter]`, so it carries
    /// `NSWindow`'s notifications, reachable with a plain C callback.
    fn CFNotificationCenterGetLocalCenter() -> CFNotificationCenterRef;
    fn CFNotificationCenterAddObserver(
        center: CFNotificationCenterRef,
        observer: *const c_void,
        callback: NotificationCallback,
        name: CFStringRef,
        object: *const c_void,
        suspension_behavior: CFIndex,
    );
}

unsafe extern "C" {
    /// `dispatch_get_main_queue()` is a macro over this symbol (libSystem).
    static _dispatch_main_q: c_void;
    fn dispatch_async_f(
        queue: *const c_void,
        context: *mut c_void,
        work: extern "C" fn(*mut c_void),
    );
}

type NotificationCallback = extern "C" fn(
    center: CFNotificationCenterRef,
    observer: *mut c_void,
    name: CFStringRef,
    object: *const c_void,
    user_info: *const c_void,
);

const UTF8: u32 = 0x0800_0100;
/// Ignored by the local centre; named for the reader.
const DELIVER_IMMEDIATELY: CFIndex = 4;

const DID_ENTER: &str = "NSWindowDidEnterFullScreenNotification";
const DID_EXIT: &str = "NSWindowDidExitFullScreenNotification";

/// `NSWindowStyleMaskFullScreen`, `AppKit.framework/Headers/NSWindow.h`.
const STYLE_FULLSCREEN: usize = 1 << 14;
/// `NSWindowCloseButton`, `NSWindowMiniaturizeButton`, `NSWindowZoomButton`.
const STANDARD_BUTTONS: [isize; 3] = [0, 1, 2];

/// Which way a window is going.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Transition {
    Entered,
    Exited,
}

/// Watch every window entering and leaving native full screen. Call once, from
/// `startup`. Never removed: it lives as long as the process.
pub(crate) fn keep_toolbar_clear_of_title_bar_reveal() {
    for (name, callback) in [
        (DID_ENTER, on_did_enter as NotificationCallback),
        (DID_EXIT, on_did_exit as NotificationCallback),
    ] {
        // SAFETY: `name` is a live Rust string of its true byte length.
        let cf_name = unsafe {
            CFStringCreateWithBytes(
                std::ptr::null(),
                name.as_ptr(),
                name.len() as CFIndex,
                UTF8,
                0,
            )
        };
        if cf_name.is_null() {
            log::warn!("macOS full screen: cannot build {name}; toolbar reveal fix disabled");
            continue;
        }
        // SAFETY: the centre is a process singleton, the callback has the signature
        // CF expects, and a null observer/object means "no context, any window".
        // `cf_name` is deliberately never released, matching an observer that is
        // never removed (the reasoning in `appearance.rs`, `track_system_dark_mode`).
        unsafe {
            CFNotificationCenterAddObserver(
                CFNotificationCenterGetLocalCenter(),
                std::ptr::null(),
                callback,
                cf_name,
                std::ptr::null(),
                DELIVER_IMMEDIATELY,
            );
        }
    }
}

extern "C" fn on_did_enter(
    _c: CFNotificationCenterRef,
    _o: *mut c_void,
    _n: CFStringRef,
    object: *const c_void,
    _u: *const c_void,
) {
    post(object, Transition::Entered);
}

extern "C" fn on_did_exit(
    _c: CFNotificationCenterRef,
    _o: *mut c_void,
    _n: CFStringRef,
    object: *const c_void,
    _u: *const c_void,
) {
    post(object, Transition::Exited);
}

/// A window and what happened to it, carried across the main-queue hop.
struct Pending {
    window: Id,
    transition: Transition,
}

/// Defer the edit to the next main-queue turn, after every observer of this
/// notification (GDK's delegate among them) has run.
fn post(window: *const c_void, transition: Transition) {
    let _ = std::panic::catch_unwind(|| {
        let window = window as Id;
        if window.is_null() {
            return;
        }
        // Retained for the hop, released in `run`, so a window closed in between is
        // still a valid object when the edit reaches it.
        // SAFETY: `window` is the notification's object, a live `NSWindow`.
        unsafe { send_id(window, "retain") };
        let pending = Box::into_raw(Box::new(Pending { window, transition }));
        // SAFETY: the main queue is a process singleton, and `run` takes back the
        // box it is given exactly once.
        unsafe { dispatch_async_f(&raw const _dispatch_main_q, pending.cast(), run) };
    });
}

extern "C" fn run(context: *mut c_void) {
    // SAFETY: `context` is the box `post` leaked, handed over exactly once.
    let pending = unsafe { Box::from_raw(context.cast::<Pending>()) };
    let _ = std::panic::catch_unwind(|| {
        // SAFETY: retained by `post`, so still a live `NSWindow`.
        unsafe { apply(pending.window, pending.transition) };
    });
    // SAFETY: balances the `retain` in `post`.
    unsafe { send_id(pending.window, "release") };
}

/// What to do to a window, given where it is going and where it now is. `None` when
/// the state moved on before the deferred edit ran (out of full screen before the
/// enter edit, or back in before the exit edit).
fn decide(transition: Transition, style_mask: usize) -> Option<bool> {
    let in_fullscreen = style_mask & STYLE_FULLSCREEN != 0;
    match transition {
        Transition::Entered if in_fullscreen => Some(true),
        Transition::Exited if !in_fullscreen => Some(false),
        _ => None,
    }
}

/// In full screen, let the pointer through the title bar window and hide its buttons
/// (`clear`); on exit, give the buttons back.
///
/// # Safety
/// `window` must be a live `NSWindow`.
unsafe fn apply(window: Id, transition: Transition) {
    // SAFETY (whole body): every send below goes through a pointer typed to the exact
    // signature of an `NSWindow`/`NSView` selector, as aarch64 requires, and `window` is
    // live per the contract.
    unsafe {
        let style_mask: usize =
            typed::<extern "C" fn(Id, Sel) -> usize>()(window, sel("styleMask"));
        let Some(clear) = decide(transition, style_mask) else {
            return;
        };
        let button_of = typed::<extern "C" fn(Id, Sel, isize) -> Id>();
        let window_of = typed::<extern "C" fn(Id, Sel) -> Id>();
        let set_bool = typed::<extern "C" fn(Id, Sel, bool)>();
        let mut title_bar_window: Id = std::ptr::null_mut();
        for kind in STANDARD_BUTTONS {
            let button = button_of(window, sel("standardWindowButton:"), kind);
            if button.is_null() {
                continue;
            }
            if kind == STANDARD_BUTTONS[0] {
                title_bar_window = window_of(button, sel("window"));
            }
            set_bool(button, sel("setHidden:"), clear);
        }
        // Only a window other than the document window itself: windowed, the buttons
        // live in the document window, which must keep its mouse.
        if clear && !title_bar_window.is_null() && title_bar_window != window {
            set_bool(title_bar_window, sel("setIgnoresMouseEvents:"), true);
            log::debug!("macOS full screen: the title bar window lets the pointer through");
        }
    }
}

/// `objc_msgSend` as a pointer of type `F`.
///
/// # Safety
/// `F` must be an `extern "C" fn` type matching the selector it will be used with.
unsafe fn typed<F: Copy>() -> F {
    // SAFETY: per the contract; function pointers are all one size.
    unsafe { std::mem::transmute_copy(&(objc_msgSend as *const ())) }
}

/// Send a no-argument, object-returning message (`retain`, `release`).
///
/// # Safety
/// `receiver` must be a live object that answers `name`.
unsafe fn send_id(receiver: Id, name: &str) {
    // SAFETY: per the contract.
    unsafe { typed::<extern "C" fn(Id, Sel) -> Id>()(receiver, sel(name)) };
}

fn sel(name: &str) -> Sel {
    let name = CString::new(name).expect("selector literals carry no NUL");
    // SAFETY: a live NUL-terminated string; selectors are interned for the process.
    unsafe { sel_registerName(name.as_ptr()) }
}

#[cfg(test)]
mod tests {
    use super::{decide, Transition, STYLE_FULLSCREEN};

    /// The deferred edit must act only on the state it was posted for, or a fast
    /// enter-then-exit would leave a windowed window with its buttons hidden.
    #[test]
    fn the_deferred_edit_acts_only_if_the_window_is_still_where_it_went() {
        assert_eq!(decide(Transition::Entered, STYLE_FULLSCREEN), Some(true));
        assert_eq!(decide(Transition::Entered, 0), None);
        assert_eq!(decide(Transition::Exited, 0), Some(false));
        assert_eq!(decide(Transition::Exited, STYLE_FULLSCREEN), None);
    }
}
