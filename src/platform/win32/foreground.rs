//! Bringing the running instance's window to the front when a second launch hands it a
//! file (TDD 8.2).
//!
//! Windows lets a process take the foreground only while it holds the right to, and a
//! file opened from Explorer gives that right to the process Explorer STARTED: the
//! second launch, which forwards the file and exits. Nothing in GTK or GIO passes it on
//! (GTK 4.24.1, from source), and `gtk_window_present` on a window already shown calls
//! only `ShowWindow` and `SetFocus`, never `SetForegroundWindow`. So the file loaded
//! into a window that stayed behind Explorer. Two halves repair it:
//!
//! 1. The second launch passes its right to the running instance just before it sends the
//!    file (`app/application.rs`, `add_platform_data`; `sessions::platform::win32`, which
//!    also says how it finds the running instance).
//! 2. The running instance calls [`raise`] once the window to show is known.
//!
//! **Windows stays the judge.** Nothing here forces a window up: with no right passed on
//! (a launch the user did not make, or the user having clicked elsewhere since),
//! `SetForegroundWindow` refuses and at most flashes the taskbar button. The tricks that
//! defeat the rule (attaching to another thread's input, a faked key press, a momentary
//! topmost window) are deliberately absent.

use std::ffi::c_void;

use gtk::glib::translate::ToGlibPtr;
use gtk::prelude::*;

extern "C" {
    /// Public GDK-Win32 API, exported from the gtk-4 library.
    fn gdk_win32_surface_get_handle(surface: *mut gtk::gdk::ffi::GdkSurface) -> *mut c_void;
}

#[link(name = "user32")]
extern "system" {
    fn SetForegroundWindow(hwnd: *mut c_void) -> i32;
}

/// In the running instance: show `window` and ask Windows to bring it to the front.
pub(crate) fn raise(window: &gtk::ApplicationWindow) {
    super::behind::end();
    // Restores a minimized window, and creates the surface of one never shown.
    window.present();
    let Some(surface) = window.surface() else {
        return;
    };
    // SAFETY: `surface` is a live, realized GdkSurface owned by `window`.
    let hwnd = unsafe { gdk_win32_surface_get_handle(surface.to_glib_none().0) };
    if hwnd.is_null() {
        return;
    }
    // SAFETY: `hwnd` is a live top-level window of this process.
    if unsafe { SetForegroundWindow(hwnd) } == 0 {
        log::debug!(
            "Windows kept the window in the background: this launch held no foreground right"
        );
    }
}
