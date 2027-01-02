//! [`super::group_windows_under`] on X11 and on Wayland.

use gtk::glib;
use gtk::prelude::*;
use std::cell::RefCell;

mod wayland;
pub(super) mod x11;

/// What the windows of `app` are counted to.
struct Group {
    app: glib::WeakRef<gtk::Application>,
    program: String,
    app_id: String,
}

thread_local! {
    static PRESENT: RefCell<Option<Group>> = const { RefCell::new(None) };
}

pub(super) fn group_windows_under(app: &gtk::Application, program: &str, app_id: &str) {
    let before = PRESENT.replace(Some(Group {
        app: app.downgrade(),
        program: program.to_owned(),
        app_id: app_id.to_owned(),
    }));
    if before.and_then(|before| before.app.upgrade()).as_ref() != Some(app) {
        app.connect_window_added(|_, window| {
            // GTK writes its own on X11 as it realizes a window, and on Wayland each time it
            // maps one. These run after it, and on X11 before the window manager looks.
            window.connect_realize(count);
            window.connect_map(count);
        });
    }
    for window in app.windows() {
        count(&window);
    }
}

fn count(window: &gtk::Window) {
    PRESENT.with_borrow(|group| {
        if let (Some(group), Some(surface)) = (group, window.surface()) {
            x11::count(&surface, &group.program, &group.app_id);
            wayland::count(&surface, &group.app_id);
        }
    });
}
