//! Joining the running instance on Windows, and what a launch does when it cannot
//! (TDD 8.1, 8.7).
//!
//! GLib registers the application by itself, and two of its failures reach nobody
//! (GLib 2.90.1, from source; both MEASURED on the `windows` seat):
//!
//! - **No session bus.** On Windows the bus is a helper process that ends about three
//!   seconds after its last client leaves. A launch landing in the instant it ends gets
//!   no connection, and GLib then carries on as a primary that nothing can reach, with no
//!   error: every later launch starts a process of its own.
//! - **A running instance that does not answer.** Registration gives up after 25 seconds
//!   and the launch ends with exit status 1, printing to a console nobody sees. The file
//!   it was given is never opened.
//!
//! So [`register`] does the registering first, and retries a missing bus. `app::handoff` has
//! the decision, shared with Linux, and why GLib's 25 seconds are kept.

use gtk::gio::{self, prelude::*, Cancellable};
use gtk::glib;

fn attempt(app: &gio::Application) -> Result<(), glib::Error> {
    // Asked for here because `g_application_register` reports a missing bus as success.
    // GLib shares one connection per process, so held until registration has taken it up,
    // this one costs a normal launch nothing.
    let bus = gio::bus_get_sync(gio::BusType::Session, Cancellable::NONE)?;
    // GLib ends the process when a session-bus connection closes. Not while a closed one
    // is still something to retry.
    bus.set_exit_on_close(false);
    app.register(Cancellable::NONE)?;
    bus.set_exit_on_close(true);
    Ok(())
}

/// Let go of a connection that closed. GLib hands the same one out for as long as anything
/// holds it, and its own notice of the closing does, queued on a main loop that is not
/// running yet; without this every retry got the dead connection back.
fn drop_closed_connection() {
    let context = glib::MainContext::default();
    while context.pending() {
        context.iteration(false);
    }
}

/// Register `app` ahead of GLib's own attempt; when it cannot be joined to a running
/// instance, go on in a process of its own, as for a `--new-instance` launch.
pub(crate) fn register(app: &gio::Application) {
    crate::app::handoff::register(app, attempt, drop_closed_connection);
}
