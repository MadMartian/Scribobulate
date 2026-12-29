//! The application's side of what the crates under it may not know: its name, its state
//! folder, its sessions, its limits and the names its log records have always been filed
//! under. Every one is handed in from here.

use crate::instance;
use sessions::SessionName;

/// `(module path, name it is logged under)`. The names are the ones each module had while it
/// was part of the application, so `RUST_LOG=scribobulate=debug` or
/// `scribobulate::fetch=trace` still finds it, and a log reads as it did.
const LOG_TARGETS: &[(&str, &str)] = &[
    ("support", "scribobulate"),
    ("fetch", "scribobulate::fetch"),
    ("fetch::certificate", "scribobulate::certificate"),
    ("updater", "scribobulate::update"),
    ("updater::platform", "scribobulate::platform"),
    ("sessions", "scribobulate::sessions"),
    ("sessions::platform", "scribobulate::platform"),
    // The session bus's warnings were `app::handoff`'s.
    ("sessions::platform::bus", "scribobulate::app::handoff"),
];

/// What logging and crash reports are told.
pub(crate) fn logging() -> support::logging::Host {
    support::logging::Host {
        commit: env!("SCRIB_GIT_COMMIT"),
        gtk_runtime,
        gtk_crate: env!("SCRIB_GTK4_CRATE_VERSION"),
        state_directory: crate::session::state_directory,
        contained_elsewhere: richimg::contained_panic_in_progress,
        log_targets: LOG_TARGETS,
    }
}

/// The GTK that is running. Safe before `gtk::init`: these return compiled-in constants.
fn gtk_runtime() -> String {
    format!(
        "{}.{}.{}",
        gtk::major_version(),
        gtk::minor_version(),
        gtk::micro_version()
    )
}

/// What the updater is told.
pub(crate) fn updater() -> updater::Host {
    updater::Host {
        app_id: crate::APP_ID,
        state_directory: crate::session::state_directory,
        installer_limit: crate::limits::MAX_INSTALLER_BYTES,
        session_switch: instance::SWITCH,
        current_session: || sessions::current().map(SessionName::shown),
        session_name: |raw| {
            SessionName::parse(raw)
                .ok()
                .map(|name| name.shown().to_owned())
        },
    }
}

/// The platform this copy updates itself on.
pub(crate) fn platform() -> updater::platform::update::Platform {
    updater::platform::update::Platform::current(updater())
}

#[cfg(test)]
mod tests {
    use super::*;
    use support::forensics::report::testing::install_panic_hook_fenced_to_this_thread;
    use support::forensics::ring::Ring;

    /// The names a `RUST_LOG` filter and an older log are read by.
    #[test]
    fn each_moved_module_is_logged_under_the_name_it_had() {
        assert_eq!(
            logging().log_targets,
            [
                ("support", "scribobulate"),
                ("fetch", "scribobulate::fetch"),
                ("fetch::certificate", "scribobulate::certificate"),
                ("updater", "scribobulate::update"),
                ("updater::platform", "scribobulate::platform"),
                ("sessions", "scribobulate::sessions"),
                ("sessions::platform", "scribobulate::platform"),
                ("sessions::platform::bus", "scribobulate::app::handoff"),
            ]
        );
    }

    #[test]
    fn the_running_gtk_is_named() {
        let runtime = (logging().gtk_runtime)();
        assert!(
            runtime.starts_with('4'),
            "unexpected GTK runtime {runtime:?}"
        );
    }

    /// TDD 32.15: the installer starts again the session this process is.
    #[test]
    fn the_updater_is_told_which_session_this_is() {
        let current = || (updater().current_session)();
        assert_eq!(current(), None);
        sessions::current::testing::as_session("Work", || assert_eq!(current(), Some("Work")));
    }

    /// The updater puts a name it takes back on a command line, so it takes the
    /// application's rule and no looser one.
    #[test]
    fn the_updater_takes_only_a_name_the_application_takes() {
        let host = updater();
        assert_eq!(
            host.session("Work")
                .as_ref()
                .map(updater::SessionName::shown),
            Some("Work")
        );
        for bad in ["", "--update-failed=x", "a ", "a\"b", "../x"] {
            assert!(host.session(bad).is_none(), "{bad:?}");
        }
    }

    /// The other half of TDD 21.7's new obligation: a panic `richimg` itself catches
    /// and converts to `Error::DecoderPanicked` must write NO crash report, and must
    /// still be logged so the failure is not silent.
    ///
    /// Drives a REAL guarded richimg panic — `richimg/tests/fixtures/crafted_182.webp`,
    /// the fixture richimg's own `webp_errors.rs` proves reliably panics
    /// `image-webp` 0.2.4 and is caught, so `contained_panic_in_progress()` is
    /// genuinely true while this hook runs, not merely asserted to be. The panic hook
    /// fires on EVERY panic regardless of `catch_unwind`, which is the property this
    /// test and the production hook both depend on.
    #[test]
    fn a_contained_decoder_panic_writes_no_crash_report_but_still_logs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("crash-panic.log");
        let ring: &'static Ring = Box::leak(Box::new(Ring::new()));

        let cap = support::testlog::capture();
        let restore = install_panic_hook_fenced_to_this_thread(
            Some(path.clone()),
            "scribobulate test\n".to_owned(),
            ring,
            logging().contained_elsewhere,
        );

        let bytes = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/richimg/tests/fixtures/crafted_182.webp"
        ));
        let limits = richimg::Limits::default();
        let result = richimg::first_frame(bytes, &limits);
        let ours = support::forensics::contain::contained(|| -> u8 { panic!("a dictionary's") });
        let quoting = "\u{202E}\n".repeat(10_000);
        let long = support::forensics::contain::contained(|| -> u8 { panic!("quotes {quoting}") });
        assert_eq!(long, None);

        restore();

        assert_eq!(ours, None);

        assert_eq!(
            result,
            Err(richimg::Error::DecoderPanicked),
            "precondition: the fixture must still trigger the guarded panic this \
             test depends on — richimg/tests/webp_errors.rs proves it does"
        );
        assert!(
            !path.exists(),
            "a contained panic must write NO crash report: {}",
            path.display()
        );
        assert!(
            cap.logged(log::Level::Error, "contained panic: range end")
                && cap.logged(log::Level::Error, "contained panic: a dictionary's"),
            "the contained panic must still be logged, or the failure is silent: {:?}",
            cap.records()
        );
        // Its message may quote what was being read, which is not ours to choose.
        assert!(!cap.logged(log::Level::Error, "\u{202E}"));
        assert!(!cap.logged(log::Level::Error, &"\\u{202e}".repeat(1_000)));
    }
}
