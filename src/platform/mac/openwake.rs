//! macOS only. Wakes the main loop when macOS hands this application a file to open, asks
//! it to reopen or tells it to quit, so what those requests start runs, or ends, at once.
//!
//! ## What the platform does, and why it is a problem here
//!
//! On the Quartz backend GDK replaces GLib's poll with
//! `-[NSApplication nextEventMatchingMask:untilDate:inMode:dequeue:]`. AppKit dispatches
//! an open-documents Apple event from INSIDE that call and goes on waiting for an event
//! to return. MEASURED (GTK 4.24.1, macOS 27.3, arm64), innermost first:
//!
//! ```text
//! g_application_open
//! -[GtkApplicationQuartzDelegate application:openFiles:]
//! -[NSApplication(NSAppleEventHandling) _handleAEOpenDocumentsForURLs:]
//! _DPSNextEvent
//! -[NSApplication nextEventMatchingMask:untilDate:inMode:dequeue:]
//! poll_func                                      <- GDK
//! g_main_context_iterate_unlocked
//! ```
//!
//! So `GApplication::open` runs in the middle of a poll. Its handler starts the read with
//! `spawn_local`, which attaches a source, and GLib signals a context's wakeup for a new
//! source only when ANOTHER thread owns the context: the owner is assumed to be about to
//! poll, not to be polling already. Nothing ends the poll, and the file waits for whatever
//! next does. When the application was behind another one, its activation supplies that
//! event, so the wait only shows when it is already in front and the request comes from
//! another program (`open -a`): measured 14.7 to 15.0 s, which
//! matches GTK's 15 s session autosave timer, or until any input or focus change.
//!
//! Quitting has the same gap. The Quit Apple event runs the `quit` action from inside the
//! same poll, and the last window goes there. That takes the application's use count to
//! zero, which `g_application_run` looks at only between polls: the windows were gone and
//! the process stayed, for good once the application had been idle for about 30 s.
//!
//! ## What this supplies
//!
//! `g_main_context_wakeup` after the handlers of `open` and `activate`, and whenever a
//! window goes, by whichever route: every one of them ends in `window-removed`. It makes the
//! context's own wakeup descriptor readable, which GDK watches, so the poll returns and
//! the loop dispatches the new source. No timer, and nothing between requests.
//!
//! `activate` is included because GTK 4.24.2 answers a click on the Dock icon of an
//! application with no visible window with `g_application_activate`, delivered the same way.

use gtk::prelude::*;
use gtk::{glib, Application};

/// Wake the main loop after every `open` and `activate`, and after every window that goes.
/// Call once, after the application's own handlers for the first two are connected:
/// handlers run in connection order, and the source to dispatch has to exist by the time
/// the poll ends.
pub(crate) fn install(app: &Application) {
    app.connect_open(|_, _, _| glib::MainContext::default().wakeup());
    app.connect_activate(|_| glib::MainContext::default().wakeup());
    app.connect_window_removed(|_, _| glib::MainContext::default().wakeup());
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;
    use glib::ffi::{GMainContext, GPollFD, GPollFunc};
    use std::cell::{Cell, RefCell};

    thread_local! {
        /// What the probe poll does in the middle of a poll, taken by its first call.
        static DURING: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
        /// Whether a poll with those descriptors would have returned (before, after) it.
        static READY: Cell<Option<(bool, bool)>> = const { Cell::new(None) };
    }

    /// Whether any of `fds` is ready now, without waiting.
    ///
    /// # Safety
    /// `fds` must point to `n` live `GPollFD`s.
    unsafe fn any_ready(fds: *mut GPollFD, n: u32) -> bool {
        // SAFETY: `GPollFD` has the layout of `struct pollfd` on Unix, by GLib's contract.
        unsafe { libc::poll(fds.cast(), n, 0) > 0 }
    }

    /// Stands in for GDK's poll with a request arriving during it.
    unsafe extern "C" fn probe_poll(fds: *mut GPollFD, n: u32, _timeout: i32) -> i32 {
        if let Some(during) = DURING.with(|d| d.borrow_mut().take()) {
            // SAFETY: GLib passes its own array and its length.
            let before = unsafe { any_ready(fds, n) };
            during();
            // SAFETY: as above.
            let after = unsafe { any_ready(fds, n) };
            READY.with(|r| r.set(Some((before, after))));
        }
        0
    }

    /// Run `during` inside one poll of the default context; whether the poll would have
    /// ended (before, after) it.
    fn ready_around(during: impl FnOnce() + 'static) -> (bool, bool) {
        let ctx = glib::MainContext::default();
        while ctx.iteration(false) {}
        DURING.with(|d| *d.borrow_mut() = Some(Box::new(during)));
        let raw: *mut GMainContext = glib::translate::ToGlibPtr::to_glib_none(&ctx).0;
        // SAFETY: the context is live, this is its owner thread, and the previous poll
        // function is put back before anything else can iterate it.
        unsafe {
            let previous: GPollFunc = glib::ffi::g_main_context_get_poll_func(raw);
            glib::ffi::g_main_context_set_poll_func(raw, Some(probe_poll));
            ctx.iteration(false);
            glib::ffi::g_main_context_set_poll_func(raw, previous);
        }
        while ctx.iteration(false) {}
        READY
            .with(Cell::take)
            .expect("the probe poll must have run")
    }

    /// **A file request that arrives while the loop is waiting ends the wait.**
    /// The first half is the control: a source attached mid-poll by the loop's own thread
    /// does not end the poll, which is the platform gap this module closes. If it ever
    /// fails, GLib has changed and this module can go. Mutation: without the wakeup in
    /// `install`, the `open` and `activate` halves fail.
    #[gtktest::test]
    fn a_request_arriving_during_the_poll_ends_it() {
        assert_eq!(
            ready_around(|| {
                glib::idle_add_local_once(|| {});
            }),
            (false, false),
            "control: a source attached during the poll does not end it"
        );

        let app = app_that_opens("openwake");
        app.connect_open(|_, _, _| {
            glib::idle_add_local_once(|| {});
        });
        app.connect_activate(|_| {
            glib::idle_add_local_once(|| {});
        });
        install(&app);

        let opened = app.clone();
        assert_eq!(
            ready_around(move || opened.open(&[gtk::gio::File::for_path("/nowhere/a.md")], "")),
            (false, true),
            "an open request must end the poll it arrives in"
        );
        assert_eq!(
            ready_around(move || app.activate()),
            (false, true),
            "a reopen request must end the poll it arrives in"
        );
    }

    /// **A last window that goes while the loop is waiting ends the wait**, so that
    /// `g_application_run` sees there is nothing left to run for. Through the
    /// application's own wiring. Mutation: without the `window-removed` handler in
    /// `install`, the poll is not ended.
    #[gtktest::test]
    fn the_last_window_going_during_the_poll_ends_it() {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = app_that_opens("openwakequit");
        crate::app::setup_app(&app);
        let window = gtk::ApplicationWindow::new(&app);
        assert_eq!(app.windows().len(), 1);
        assert_eq!(
            ready_around(move || window.destroy()),
            (false, true),
            "the last window going must end the poll it goes in"
        );
        assert!(app.windows().is_empty());
    }

    /// **The application's own wiring does it, and the file then opens.** Mutation:
    /// without `setup_app`'s call to `install`, the poll is not ended.
    #[gtktest::test]
    fn the_application_wakes_for_a_file_and_opens_it() {
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let doc = dir.path().join("asked.md");
            std::fs::write(&doc, "asked\n").unwrap();
            let app = app_that_opens("openwakewired");
            crate::app::setup_app(&app);
            let (opened, file) = (app.clone(), gtk::gio::File::for_path(&doc));
            assert_eq!(
                ready_around(move || opened.open(&[file], "")),
                (false, true),
                "an open request must end the poll it arrives in"
            );
            assert!(
                crate::docio::settle(|| app.active_window().is_some()),
                "the file must open"
            );
            for w in app.windows() {
                w.destroy();
            }
        });
    }

    /// A registered application that accepts files, as the real one does.
    fn app_that_opens(suffix: &str) -> Application {
        let app = Application::builder()
            .application_id(format!(
                "com.extollit.scribobulate.integrationtest.{suffix}"
            ))
            .flags(
                gtk::gio::ApplicationFlags::HANDLES_OPEN | gtk::gio::ApplicationFlags::NON_UNIQUE,
            )
            .build();
        app.register(gtk::gio::Cancellable::NONE).unwrap();
        app
    }
}
