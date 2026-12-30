//! macOS only. Switches off two things AppKit does by itself, each by a user default it
//! reads: the "Enter Full Screen" item it adds to an application's View menu, so that the
//! View menu holds exactly one full-screen item, the application's own
//! `View ▸ Full Screen` (TDD 7.30); and its question about windows after a crash.
//!
//! ## The question after a crash
//!
//! AppKit keeps the state of an application's windows, per bundle identifier, to open them
//! again. When it finds that the last launches died early, it asks in an alert of its own
//! whether to open them, and the launch stands still until somebody answers: no window, no
//! session. After an update whose new version died, every session of the previous one was
//! stopped by it, in some of the runs (measured; so was each later launch of any build).
//! `ApplePersistenceIgnoreState` makes AppKit ignore that state, and the question with it
//! (measured; GTK4Rs/AP-441). Nothing is lost: the application restores its windows itself.
//!
//! ## The menu item
//!
//! AppKit adds an "Enter Full Screen" item, with ⌃⌘F, to the menu bar's View menu of
//! any application whose windows can go full screen. GDK's Quartz backend makes every
//! toplevel such a window (it tags each one `NSWindowCollectionBehaviorFullScreenPrimary`;
//! see `fullscreen.rs`), and this application's menu bar has a View menu. The
//! application also offers its own `View ▸ Full Screen`, one `win.fullscreen` action on
//! every platform, because on Windows a window restored full screen had no other way
//! out. Left alone, the macOS View menu would list both, under two names, on one key.
//!
//! ## What this supplies
//!
//! AppKit reads the user default `NSFullScreenMenuItemEverywhere` before it adds the
//! item, and does not add it when that default is `NO`. This registers `NO` in the
//! process's registration domain (`-[NSUserDefaults registerDefaults:]`): it is not
//! written to the application's preferences file, and a value the user sets with
//! `defaults write` still takes precedence over it. It has to be in place before AppKit
//! builds the menu, so it runs from `main`, before GTK initialises and creates the
//! `NSApplication`.
//!
//! Nothing here is application behaviour: the command, its menu item, its check mark
//! and its key are the shared `win.fullscreen` and the macOS keymap's line for it. This
//! only takes away the platform's duplicate.
//!
//! UNVERIFIED on a Mac when written: that AppKit's item is absent from the View menu
//! with this default registered, and present without it, is MANUAL-TEST 7.30.

use std::ffi::{c_char, c_void};

// Declared by hand rather than by taking `objc2`, as `frontmost.rs` does: a few public,
// ABI-stable symbols.
type Id = *mut c_void;
type Sel = *const c_void;

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> Id;
    fn sel_registerName(name: *const c_char) -> Sel;
    /// Untyped on purpose; see `fullscreen.rs`. Each use transmutes it to the exact
    /// signature of the selector it sends, which aarch64 requires.
    fn objc_msgSend();
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
}

#[link(name = "Foundation", kind = "framework")]
unsafe extern "C" {}

/// The user default AppKit consults before adding its own full-screen menu item.
const FULL_SCREEN_MENU_ITEM_EVERYWHERE: &std::ffi::CStr = c"NSFullScreenMenuItemEverywhere";

/// The user default that makes AppKit ignore the window state it keeps.
const IGNORE_KEPT_WINDOWS: &std::ffi::CStr = c"ApplePersistenceIgnoreState";

/// Register both defaults, so that AppKit adds no "Enter Full Screen" to the View menu and
/// asks nothing after a crash. Call once, from `main`, before GTK initialises. A runtime
/// that does not answer leaves AppKit as it is, which is no reason not to start, so failure
/// is logged and ignored.
pub(crate) fn switch_off_what_we_do_ourselves() {
    for (default, value) in [
        (FULL_SCREEN_MENU_ITEM_EVERYWHERE, false),
        (IGNORE_KEPT_WINDOWS, true),
    ] {
        if register(default, value) {
            log::debug!("AppKit default registered: {default:?} = {value}");
        } else {
            log::warn!("could not register the AppKit default {default:?}");
        }
    }
}

/// Put `value` in the process's registration domain as `default`.
fn register(default: &std::ffi::CStr, value: bool) -> bool {
    // SAFETY: the class and selector names are NUL-terminated literals, and the runtime
    // interns what it returns. Each `objc_msgSend` is called through a pointer carrying
    // the exact signature of the selector it sends: `+[NSString stringWithUTF8String:]`
    // (const char* → id), `+[NSNumber numberWithBool:]` (BOOL → id; BOOL is `bool` on
    // arm64 and `signed char` on x86_64, and a `bool` passes as 0 or 1 in a register
    // under both), `+[NSDictionary dictionaryWithObject:forKey:]` (id, id → id),
    // `+[NSUserDefaults standardUserDefaults]` (→ id) and
    // `-[NSUserDefaults registerDefaults:]` (id → void). Every object is autoreleased
    // or shared, and the pool around the exchange frees what is autoreleased;
    // `registerDefaults:` copies what it keeps.
    unsafe {
        let string_class = objc_getClass(c"NSString".as_ptr());
        let number_class = objc_getClass(c"NSNumber".as_ptr());
        let dictionary_class = objc_getClass(c"NSDictionary".as_ptr());
        let defaults_class = objc_getClass(c"NSUserDefaults".as_ptr());
        if [string_class, number_class, dictionary_class, defaults_class]
            .iter()
            .any(|c| c.is_null())
        {
            false
        } else {
            let msg_str: extern "C" fn(Id, Sel, *const c_char) -> Id =
                std::mem::transmute(objc_msgSend as *const ());
            let msg_bool: extern "C" fn(Id, Sel, bool) -> Id =
                std::mem::transmute(objc_msgSend as *const ());
            let msg_id_id: extern "C" fn(Id, Sel, Id, Id) -> Id =
                std::mem::transmute(objc_msgSend as *const ());
            let msg_id: extern "C" fn(Id, Sel) -> Id =
                std::mem::transmute(objc_msgSend as *const ());
            let msg_void_id: extern "C" fn(Id, Sel, Id) =
                std::mem::transmute(objc_msgSend as *const ());

            let pool = objc_autoreleasePoolPush();
            let key = msg_str(
                string_class,
                sel_registerName(c"stringWithUTF8String:".as_ptr()),
                default.as_ptr(),
            );
            let number = msg_bool(
                number_class,
                sel_registerName(c"numberWithBool:".as_ptr()),
                value,
            );
            let defaults = msg_id(
                defaults_class,
                sel_registerName(c"standardUserDefaults".as_ptr()),
            );
            let done = if key.is_null() || number.is_null() || defaults.is_null() {
                false
            } else {
                let entry = msg_id_id(
                    dictionary_class,
                    sel_registerName(c"dictionaryWithObject:forKey:".as_ptr()),
                    number,
                    key,
                );
                if entry.is_null() {
                    false
                } else {
                    msg_void_id(
                        defaults,
                        sel_registerName(c"registerDefaults:".as_ptr()),
                        entry,
                    );
                    true
                }
            };
            objc_autoreleasePoolPop(pool);
            done
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What this process reads as the user default `name`.
    fn read(name: &std::ffi::CStr) -> bool {
        // SAFETY: as in `register`; `-[NSUserDefaults boolForKey:]` is (id → BOOL).
        unsafe {
            let msg_str: extern "C" fn(Id, Sel, *const c_char) -> Id =
                std::mem::transmute(objc_msgSend as *const ());
            let msg_id: extern "C" fn(Id, Sel) -> Id =
                std::mem::transmute(objc_msgSend as *const ());
            let msg_bool_id: extern "C" fn(Id, Sel, Id) -> bool =
                std::mem::transmute(objc_msgSend as *const ());
            let pool = objc_autoreleasePoolPush();
            let key = msg_str(
                objc_getClass(c"NSString".as_ptr()),
                sel_registerName(c"stringWithUTF8String:".as_ptr()),
                name.as_ptr(),
            );
            let defaults = msg_id(
                objc_getClass(c"NSUserDefaults".as_ptr()),
                sel_registerName(c"standardUserDefaults".as_ptr()),
            );
            let value = msg_bool_id(defaults, sel_registerName(c"boolForKey:".as_ptr()), key);
            objc_autoreleasePoolPop(pool);
            value
        }
    }

    /// Mutations: either left out; the value turned round. That AppKit then does as told is
    /// for the running application to show.
    #[test]
    fn appkit_reads_what_is_registered() {
        register(FULL_SCREEN_MENU_ITEM_EVERYWHERE, true);
        assert!(read(FULL_SCREEN_MENU_ITEM_EVERYWHERE), "the control");
        assert!(!read(IGNORE_KEPT_WINDOWS), "the control");
        switch_off_what_we_do_ourselves();
        assert!(!read(FULL_SCREEN_MENU_ITEM_EVERYWHERE));
        assert!(read(IGNORE_KEPT_WINDOWS));
    }
}
