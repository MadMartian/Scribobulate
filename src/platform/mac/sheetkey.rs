//! macOS only. Gives a save, open or folder panel the keyboard back when a sheet of its own
//! closes.
//!
//! ## What the platform does, and why it is a problem here
//!
//! Go to Folder and the question about replacing a file are sheets on the panel. When one
//! closes, AppKit makes the panel the key window again, but not in a process that runs
//! GTK's main loop: there no window is key from then on. The panel looks focused and takes
//! neither typing nor Escape, and the menu bar still gets the shortcuts (`nativekeys.rs`).
//!
//! MEASURED (GTK 4.24.1, macOS 27.3, arm64) with one small program, by the notifications
//! AppKit posts when Escape closes Go to Folder. Without GTK the panel becomes key in the
//! same instant as the sheet stops being so. With a `GtkFileChooserNative`, modal or not,
//! nothing becomes key; the sheet's end is posted 0.26 s later, and making the panel key
//! then gives it the keyboard, so the next Escape closes it. What in GTK stops AppKit is not
//! known, and GTK's tracker had no report of it on 2026-12-26.
//!
//! ## What this supplies
//!
//! That one call, when a sheet has ended on a window that is not GDK's and no window is
//! key. Where AppKit has seen to it already there is a key window, and nothing is done.

use super::nativekeys::{key_window_owner, owner_of, sel, typed, Id, KeyWindow, Sel};
use std::ffi::c_void;

type NotificationCallback =
    extern "C" fn(*const c_void, *mut c_void, *const c_void, *const c_void, *const c_void);

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFNotificationCenterGetLocalCenter() -> *const c_void;
    fn CFNotificationCenterAddObserver(
        center: *const c_void,
        observer: *const c_void,
        callback: NotificationCallback,
        name: *const c_void,
        object: *const c_void,
        suspension_behavior: isize,
    );
}

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {
    /// An `NSString`, which a `CFStringRef` is.
    static NSWindowDidEndSheetNotification: *const c_void;
}

/// Watch for sheets that end, for the life of the process. Later calls do nothing.
pub(crate) fn install() {
    /// `CFNotificationSuspensionBehaviorDeliverImmediately`; a local centre ignores it.
    const DELIVER_IMMEDIATELY: isize = 4;
    static WATCHING: std::sync::Once = std::sync::Once::new();
    // SAFETY: the local centre is the process's singleton, which AppKit posts to; the name
    // is AppKit's own constant, alive for the process; and the callback has the signature
    // CoreFoundation declares. A null observer and object mean no context and any sender.
    WATCHING.call_once(|| unsafe {
        CFNotificationCenterAddObserver(
            CFNotificationCenterGetLocalCenter(),
            std::ptr::null(),
            on_sheet_ended,
            NSWindowDidEndSheetNotification,
            std::ptr::null(),
            DELIVER_IMMEDIATELY,
        );
    });
}

/// `window` is the one the sheet was on.
extern "C" fn on_sheet_ended(
    _center: *const c_void,
    _observer: *mut c_void,
    _name: *const c_void,
    window: *const c_void,
    _user_info: *const c_void,
) {
    // A panic must not cross into AppKit.
    let _ = std::panic::catch_unwind(|| {
        let window: Id = window.cast_mut();
        // SAFETY: AppKit posts this on the main thread with the live window; the
        // signatures are those of `-[NSWindow isVisible]` (→ BOOL) and `-makeKeyWindow`.
        unsafe {
            let visible: extern "C" fn(Id, Sel) -> bool = typed();
            if owner_of(window) == KeyWindow::Native
                && visible(window, sel(c"isVisible"))
                && key_window_owner() == KeyWindow::None
            {
                #[cfg(all(test, feature = "gtk-integration-tests"))]
                gtk_integration_tests::GIVEN.with(|given| given.borrow_mut().push(window));
                let make_key: extern "C" fn(Id, Sel) = typed();
                make_key(window, sel(c"makeKeyWindow"));
            }
        }
    });
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::super::nativekeys::{objc_getClass, stand_in_key_window};
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        /// The windows given the keyboard, in order.
        pub(super) static GIVEN: RefCell<Vec<Id>> = const { RefCell::new(Vec::new()) };
    }

    /// **A native panel is made key when a sheet on it has ended and no window is key**, and
    /// not while another window is key nor once it is off the screen. Through the
    /// application's own wiring and AppKit's own notification. Mutation: without the call to
    /// `install` in `menubar::track_active_window` nothing is given the keyboard; without
    /// either of those two conditions, one panel too many is.
    #[gtktest::test]
    fn a_panel_whose_sheet_ended_gets_the_keyboard_back() {
        let app = crate::window::testkit::test_app_suffixed("sheetkey");
        crate::platform::mac::menubar::track_active_window(&app);
        // SAFETY: main thread (`gtktest`); the signatures are those of `+alloc`, `-init`,
        // `+[NSNotificationCenter defaultCenter]`, `-[NSNotificationCenter
        // postNotificationName:object:]`, `-[NSWindow setReleasedWhenClosed:]`,
        // `-orderFrontRegardless`, `-orderOut:` and `-release`.
        unsafe {
            let id: extern "C" fn(Id, Sel) -> Id = typed();
            let act: extern "C" fn(Id, Sel) = typed();
            let set: extern "C" fn(Id, Sel, bool) = typed();
            let order_out: extern "C" fn(Id, Sel, Id) = typed();
            let post: extern "C" fn(Id, Sel, *const c_void, Id) = typed();
            let centre = id(
                objc_getClass(c"NSNotificationCenter".as_ptr()),
                sel(c"defaultCenter"),
            );
            let nothing: Id = std::ptr::null_mut();
            let given_after_a_sheet_on = |window: Id, key: Id| {
                stand_in_key_window(Some(key));
                post(
                    centre,
                    sel(c"postNotificationName:object:"),
                    NSWindowDidEndSheetNotification,
                    window,
                );
                stand_in_key_window(None);
                GIVEN.with(|given| given.borrow_mut().split_off(0))
            };
            let window = |class: &std::ffi::CStr| {
                let made = id(
                    id(objc_getClass(class.as_ptr()), sel(c"alloc")),
                    sel(c"init"),
                );
                set(made, sel(c"setReleasedWhenClosed:"), false);
                made
            };

            let (panel, other) = (window(c"NSPanel"), window(c"NSWindow"));
            let off_screen = given_after_a_sheet_on(panel, nothing);
            act(panel, sel(c"orderFrontRegardless"));
            let on_screen = given_after_a_sheet_on(panel, nothing);
            let beside_a_key_window = given_after_a_sheet_on(panel, other);
            order_out(panel, sel(c"orderOut:"), nothing);
            act(panel, sel(c"release"));
            act(other, sel(c"release"));

            assert!(off_screen.is_empty(), "a panel off the screen");
            assert_eq!(on_screen, [panel]);
            assert!(beside_a_key_window.is_empty(), "another window is key");
        }
    }
}
