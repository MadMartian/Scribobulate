//! How a unix system says that the application is to end, beyond what GTK passes on
//! (TDD 22.21), and the one such word that it does not heed (TDD 33.17a).

use gtk::glib;
use gtk::prelude::*;

/// At `startup`, which only the process holding the windows gets, hear `SIGTERM`. `end`
/// writes down what is unsaved and quits.
pub(crate) fn wire(app: &gtk::Application, end: fn(&gtk::Application)) {
    app.connect_startup(move |app| {
        quit_on_sigterm(app, end);
    });
}

/// Go on when the terminal that started this process is closed, which ends by `SIGHUP`
/// whatever was started there. Called before anything can be lost to it.
///
/// A handler that does nothing, where `SIG_IGN` would do as much here: a signal ignored stays
/// ignored in every program started from this one, and a handler does not. Whoever had it
/// ignored already (`nohup`) means it for those programs too, and is left alone.
pub(crate) fn outlive_the_terminal() {
    extern "C" fn stay(_: libc::c_int) {}
    // SAFETY: both structures are plain data, valid when zeroed, and outlive the calls; the
    // handler does nothing, so it is safe at whatever moment it runs.
    unsafe {
        let mut now: libc::sigaction = std::mem::zeroed();
        if libc::sigaction(libc::SIGHUP, std::ptr::null(), &mut now) == 0
            && now.sa_sigaction != libc::SIG_DFL
        {
            return;
        }
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = stay as *const () as libc::sighandler_t;
        // No call under way fails for it.
        action.sa_flags = libc::SA_RESTART;
        libc::sigemptyset(&mut action.sa_mask);
        // Refused only for a signal that does not exist or cannot be caught.
        libc::sigaction(libc::SIGHUP, &action, std::ptr::null_mut());
    }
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

#[cfg(test)]
mod hangup_tests {
    use super::outlive_the_terminal;
    use std::os::unix::process::ExitStatusExt;

    /// Puts back what this process did at `SIGHUP`.
    struct Before(libc::sigaction);
    impl Before {
        fn now() -> Self {
            // SAFETY: a null new action only reads the current one into `now`.
            unsafe {
                let mut now: libc::sigaction = std::mem::zeroed();
                libc::sigaction(libc::SIGHUP, std::ptr::null(), &mut now);
                Self(now)
            }
        }
    }
    impl Drop for Before {
        fn drop(&mut self) {
            // SAFETY: an action read from the system, unchanged.
            unsafe { libc::sigaction(libc::SIGHUP, &self.0, std::ptr::null_mut()) };
        }
    }

    /// Whether a program started now is ended by a hangup.
    fn a_hangup_ends_a_program() -> bool {
        let status = std::process::Command::new("/bin/sh")
            .args(["-c", "kill -HUP $$"])
            .status()
            .unwrap();
        status.signal() == Some(libc::SIGHUP)
    }

    /// TDD 33.17a. Mutations: `SIG_IGN` for the handler, which the program started then has
    /// too; `nohup`'s choice replaced, which that program then has not.
    #[test]
    fn a_hangup_ends_neither_this_process_nor_spares_what_it_starts() {
        let _before = Before::now();
        // SAFETY: takes plain values.
        unsafe { libc::signal(libc::SIGHUP, libc::SIG_DFL) };
        outlive_the_terminal();
        let caught = Before::now().0.sa_sigaction;
        assert!(caught != libc::SIG_DFL && caught != libc::SIG_IGN);
        // SAFETY: raises a signal that is caught, as just checked.
        unsafe { libc::raise(libc::SIGHUP) };
        assert!(a_hangup_ends_a_program());

        // SAFETY: takes plain values.
        unsafe { libc::signal(libc::SIGHUP, libc::SIG_IGN) };
        outlive_the_terminal();
        assert!(!a_hangup_ends_a_program());
    }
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
