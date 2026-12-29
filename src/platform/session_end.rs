//! How a unix system says that the application is to end, beyond what GTK passes on
//! (TDD 22.21).

use gtk::glib;
use gtk::prelude::*;

/// At `startup`, which only the process holding the windows gets, hear `SIGTERM`. `end`
/// writes down what is unsaved and quits.
pub(crate) fn wire(app: &gtk::Application, end: fn(&gtk::Application)) {
    app.connect_startup(move |app| {
        quit_on_sigterm(app, end);
    });
}

/// Plasma signs out with SIGTERM and no `query-end`. `end` writes from here, not from
/// `shutdown`, which a nested main loop would hold back. The source stays for a second
/// signal and does not keep the application running.
fn quit_on_sigterm(app: &gtk::Application, end: fn(&gtk::Application)) -> glib::SourceId {
    let app = app.downgrade();
    glib::unix_signal_add_local(libc::SIGTERM, move || {
        if let Some(app) = app.upgrade() {
            log::info!("SIGTERM received");
            end(&app);
        }
        glib::ControlFlow::Continue
    })
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod tests {
    use super::*;
    use crate::window::testkit::{test_app, Teardown};

    fn sigterm_is_caught() -> bool {
        // SAFETY: a null new action only reads the current one into `old`.
        unsafe {
            let mut old: libc::sigaction = std::mem::zeroed();
            libc::sigaction(libc::SIGTERM, std::ptr::null(), &mut old);
            old.sa_sigaction != libc::SIG_DFL && old.sa_sigaction != libc::SIG_IGN
        }
    }

    /// Send this process the signal and turn the loop until it has been dealt with.
    fn terminate(seen: &std::rc::Rc<std::cell::Cell<u32>>) {
        // Checked first: with the default action this would end the whole suite.
        assert!(
            sigterm_is_caught(),
            "SIGTERM must be caught before raising it"
        );
        let before = seen.get();
        // SAFETY: raises a signal that is caught, as just checked.
        unsafe { libc::raise(libc::SIGTERM) };
        assert!(crate::testpump::until_or_for(
            crate::testpump::Clock::Worker,
            std::time::Duration::from_secs(2),
            || seen.get() > before,
        ));
    }

    thread_local! {
        static ENDS: std::rc::Rc<std::cell::Cell<u32>> = Default::default();
    }

    fn counted_end(app: &gtk::Application) {
        crate::window::close_for_the_system(app);
        ENDS.with(|n| n.set(n.get() + 1));
    }

    /// `SIGTERM` writes the unsaved text from the signal's own callback, with no
    /// `shutdown`, leaves the user's file alone, and may come before any window, twice,
    /// or during a restore (TDD 22.21).
    /// Mutation: without the call to `end` in the callback nothing is written.
    #[gtktest::test]
    fn sigterm_puts_unsaved_text_on_disk_without_asking() {
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let _teardown = Teardown::new();
            let app = test_app("com.extollit.scribobulate.it.sigterm");
            let seen = ENDS.with(Clone::clone);
            let source = quit_on_sigterm(&app, counted_end);
            let session = dir.path().join("scribobulate").join("session.toml");

            terminate(&seen);
            assert!(!session.exists(), "no window yet, nothing to save");

            let doc = dir.path().join("mine.md");
            std::fs::write(&doc, "as saved").unwrap();
            let win = crate::window::new_window(&app, "IT", "as saved", Some(&doc));
            let tab = crate::winstate::state(&win).expect("the window has a tab");
            tab.editor_buf.set_text("just typed");

            let restoring = crate::window::Restoring::new();
            terminate(&seen);
            drop(restoring);
            assert!(!session.exists(), "a half-restored session is not saved");
            terminate(&seen);

            assert!(session.exists());
            let swaps = std::fs::read_dir(dir.path().join("scribobulate").join("swap"))
                .unwrap()
                .map(|f| std::fs::read(f.unwrap().path()).unwrap())
                .map(|bytes| crate::swapfile::decode(&bytes).unwrap().1)
                .collect::<Vec<_>>();
            assert_eq!(swaps, ["just typed"]);
            assert_eq!(std::fs::read(&doc).unwrap(), b"as saved");
            assert!(tab.is_dirty());

            source.remove();
            crate::window::discard_tab_swap(&tab);
        });
    }
}
