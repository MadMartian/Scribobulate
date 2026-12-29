//! When a copy that was just installed has started well enough to say so. The rest of the
//! macOS half of updating is the `updater` crate's; this asks about windows.

use std::cell::Cell;
use std::time::Duration;

/// How often a restore that windows must wait for is looked at.
const LOOK_WHILE_RESTORING: Duration = Duration::from_millis(250);

/// Run `then` once `app` has built its first windows and drawn them, those of a saved session
/// included.
///
/// Not when the main loop first turns: the documents of a saved session are read off the
/// main thread before any window is built, and a version that cannot restore them has not
/// started (TDD 32.22). Nor at a window of another launch that came in while they are read.
/// The windows of one session are built in one turn of the loop, and an idle runs after that
/// turn and after what it left to be drawn.
pub(crate) fn once_a_window_is_built(app: &gtk::Application, then: impl FnOnce() + 'static) {
    let then = Cell::new(Some(then));
    gtk::prelude::GtkApplicationExt::connect_window_added(app, move |_, _| {
        let Some(then) = then.take() else { return };
        gtk::glib::spawn_future_local(async move {
            while crate::window::is_restoring_session() {
                gtk::glib::timeout_future(LOOK_WHILE_RESTORING).await;
            }
            gtk::glib::idle_add_local_once(then);
        });
    });
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests;
