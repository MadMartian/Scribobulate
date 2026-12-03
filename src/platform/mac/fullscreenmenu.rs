//! macOS only. Switches off the "Enter Full Screen" item AppKit adds to an
//! application's View menu by itself, so the View menu holds exactly one full-screen
//! item: the application's own `View ▸ Full Screen` (TDD 7.30).
//!
//! ## What the platform does, and why it is a problem here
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

/// Register `NSFullScreenMenuItemEverywhere = NO`, so AppKit does not add its own
/// "Enter Full Screen" to the View menu. Call once, from `main`, before GTK initialises.
/// A runtime that does not answer leaves AppKit's item in place, which costs a duplicate
/// menu item and nothing else, so failure is logged and ignored.
pub(crate) fn suppress_appkit_full_screen_item() {
    // SAFETY: the class and selector names are NUL-terminated literals, and the runtime
    // interns what it returns. Each `objc_msgSend` is called through a pointer carrying
    // the exact signature of the selector it sends: `+[NSString stringWithUTF8String:]`
    // (const char* → id), `+[NSNumber numberWithBool:]` (BOOL → id; BOOL is `bool` on
    // arm64 and `signed char` on x86_64, and a `false` passes as 0 in a register under
    // both), `+[NSDictionary dictionaryWithObject:forKey:]` (id, id → id),
    // `+[NSUserDefaults standardUserDefaults]` (→ id) and
    // `-[NSUserDefaults registerDefaults:]` (id → void). Every object is autoreleased
    // or shared, and the pool around the exchange frees what is autoreleased;
    // `registerDefaults:` copies what it keeps.
    let registered = unsafe {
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
                FULL_SCREEN_MENU_ITEM_EVERYWHERE.as_ptr(),
            );
            let no = msg_bool(
                number_class,
                sel_registerName(c"numberWithBool:".as_ptr()),
                false,
            );
            let defaults = msg_id(
                defaults_class,
                sel_registerName(c"standardUserDefaults".as_ptr()),
            );
            let done = if key.is_null() || no.is_null() || defaults.is_null() {
                false
            } else {
                let entry = msg_id_id(
                    dictionary_class,
                    sel_registerName(c"dictionaryWithObject:forKey:".as_ptr()),
                    no,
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
    };
    if registered {
        log::debug!("AppKit's own Enter Full Screen menu item switched off");
    } else {
        log::warn!(
            "could not register NSFullScreenMenuItemEverywhere; the View menu may show \
             AppKit's Enter Full Screen beside Full Screen"
        );
    }
}
