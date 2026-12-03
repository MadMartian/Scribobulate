//! macOS only. Switches off AppKit's automatic window tabbing, so a window this
//! application opens is always its own window and never a native tab of another.
//!
//! ## What the platform does, and why it is a problem here
//!
//! AppKit may merge a newly shown window into an existing one as a native tab. It does
//! so for any window whose `tabbingMode` is automatic, which is the default, when the
//! user's "Prefer tabs when opening documents" setting says so ("In Full Screen" by
//! default, or "Always"). It also adds tab items (Show Tab Bar, Show All Tabs, Merge All
//! Windows…) to the application's menus. GTK never sets a window's tabbing mode, so every
//! GDK toplevel is eligible.
//!
//! GDK knows nothing of native tabs. REPORTED by the operator (GTK 4.24.1, macOS 26): a
//! window opened from a window in full screen became a native tab of it, and after
//! switching between the two tabs the toolbar ignored every click until the window left
//! and re-entered full screen. GIMP hit the same "buttons cannot be clicked" fault with
//! GTK on macOS (GIMP bug 776294) and fixed it this way (GIMP commit 7c35d75); Qt
//! instead sets each window's `tabbingMode` to disallowed (QTBUG-61707).
//!
//! ## What this supplies
//!
//! `+[NSWindow setAllowsAutomaticWindowTabbing:NO]`, once, before the first window is
//! built. It is process-wide and outranks the user's tab preference, so no window
//! becomes a tab, and AppKit adds no tab items to the menus. The application's own
//! document tabs are GTK widgets and are not affected.

use std::ffi::{c_char, c_void};

// Declared by hand rather than by taking `objc2`, as `fullscreenmenu.rs` does.
type Id = *mut c_void;
type Sel = *const c_void;

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> Id;
    fn sel_registerName(name: *const c_char) -> Sel;
    /// Untyped on purpose; see `fullscreen.rs`. Each use transmutes it to the exact
    /// signature of the selector it sends, which aarch64 requires.
    fn objc_msgSend();
}

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

/// Turn AppKit's automatic window tabbing off for the process. Call once, from `main`,
/// before the first window is built. A runtime that does not answer leaves tabbing on,
/// which is logged.
pub(crate) fn disallow_native_window_tabs() {
    // SAFETY: the class and selector names are NUL-terminated literals, and the runtime
    // interns what it returns. `objc_msgSend` is called through pointers carrying the
    // exact signatures of `+[NSWindow setAllowsAutomaticWindowTabbing:]` (BOOL → void)
    // and `+[NSWindow allowsAutomaticWindowTabbing]` (→ BOOL); BOOL is `bool` on arm64
    // and `signed char` on x86_64, and 0/1 pass alike in a register under both.
    let off = unsafe {
        let window_class = objc_getClass(c"NSWindow".as_ptr());
        if window_class.is_null() {
            false
        } else {
            let set: extern "C" fn(Id, Sel, bool) = std::mem::transmute(objc_msgSend as *const ());
            let get: extern "C" fn(Id, Sel) -> bool =
                std::mem::transmute(objc_msgSend as *const ());
            set(
                window_class,
                sel_registerName(c"setAllowsAutomaticWindowTabbing:".as_ptr()),
                false,
            );
            !get(
                window_class,
                sel_registerName(c"allowsAutomaticWindowTabbing".as_ptr()),
            )
        }
    };
    if off {
        log::debug!("AppKit's automatic window tabbing switched off");
    } else {
        log::warn!(
            "could not switch off AppKit's automatic window tabbing; a new window may \
             open as a native tab whose toolbar does not answer clicks"
        );
    }
}
