//! Linux: which application the desktop counts a window to, so that the taskbar puts it with
//! the others of its session and under that session's launcher (TDD 8.24).
//!
//! GTK writes that into a window as it makes it, from the program name and the application ID
//! the process started with, for windows made later too. A program that takes another name
//! while it runs says so here. The program name itself is left alone: GLib 2.72 frees the old
//! one, which another thread may be reading.
//!
//! The taskbars of macOS and Windows go by neither.

/// Count every window of `app`, those opened later included, to the application `app_id`,
/// whose program is `program`.
pub fn group_windows_under(app: &gtk::Application, program: &str, app_id: &str) {
    #[cfg(all(unix, not(target_os = "macos")))]
    linux::group_windows_under(app, program, app_id);
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    let _ = (app, program, app_id);
}

/// The program and the application ID `window` is counted to, or `None` where the desktop is
/// not X11 or it has none.
#[cfg(feature = "test-support")]
pub fn group_of(window: &impl gtk::glib::object::IsA<gtk::Window>) -> Option<(String, String)> {
    #[cfg(all(unix, not(target_os = "macos")))]
    return linux::x11::group_of(window.as_ref());
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    {
        let _ = window;
        None
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod linux;
