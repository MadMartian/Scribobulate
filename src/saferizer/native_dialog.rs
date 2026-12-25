//! The external-strong-ref lifecycle for a `GtkNativeDialog`.

use gtk::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

/// Holds the one external, app-owned strong reference a `GtkNativeDialog`
/// (`FileChooserNative` and friends) needs to survive its asynchronous
/// `response` round-trip. A `GtkNativeDialog` has the OPPOSITE liveness of a
/// `GtkWindow`: GTK keeps no reference of its own across the round-trip on every
/// backend, so without an external owner the dialog is finalized the instant the
/// calling function returns — before the user ever sees it (GTK4Rs/AP-41).
///
/// [`NativeDialogHolder::show`] is the only way to obtain that guarantee: it owns
/// the strong ref, shows the dialog, runs `on_response(&dialog, response_type)`
/// when the user answers, and then drops the held ref exactly once so the dialog
/// can finalize normally.
///
/// **Precondition on the callback:** `on_response` receives the dialog by borrow
/// and must NOT capture its own clone of the dialog — the holder's ref is the
/// single one that gets dropped, so a captured clone would be stranded for the
/// process's life (the very leak this type exists to make unrepresentable).
pub(crate) struct NativeDialogHolder;

impl NativeDialogHolder {
    /// Show `dialog`, holding an external strong ref until its `response` fires,
    /// then invoke `on_response(&dialog, response_type)` and drop the ref once.
    pub(crate) fn show<D, F>(dialog: &D, on_response: F)
    where
        D: IsA<gtk::NativeDialog>,
        F: Fn(&D, gtk::ResponseType) + 'static,
    {
        // The sole strong, app-owned reference that outlives the calling
        // function; taken (dropped) exactly once when the response fires.
        let holder = Rc::new(RefCell::new(Some(dialog.clone())));
        // Both ends of the dialog's life are recorded. A native chooser is the
        // plan's second suspect for the `g_file_equal` dangling-`GFile` fault
        // (GTK4Rs/AP-41: inverted liveness), and only a breadcrumb pair can show
        // whether one was live — or had just been dropped — when a crash landed.
        log::info!(
            "native dialog shown: {}",
            dialog.title().unwrap_or_default()
        );
        dialog.connect_response(move |d, resp| {
            log::info!("native dialog responded: {resp:?}");
            on_response(d, resp);
            holder.borrow_mut().take();
        });
        #[cfg(all(test, feature = "gtk-integration-tests"))]
        if testkit::withhold(dialog.upcast_ref()) {
            return;
        }
        dialog.show();
    }
}

/// The path of the file the user chose in `chooser`.
pub(crate) fn chosen_path(chooser: &gtk::FileChooserNative) -> Option<std::path::PathBuf> {
    #[cfg(all(test, feature = "gtk-integration-tests"))]
    if let Some(path) = testkit::chosen() {
        return Some(path);
    }
    chooser.file().and_then(|f| f.path())
}

/// Lets a GTK test answer a native dialog, which on macOS and Windows is the system's own
/// and out of a test's reach once shown: it is kept unshown, and otherwise wired as ever.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) mod testkit {
    use super::*;
    use gtk::glib::translate::IntoGlib;

    thread_local! {
        static WITHHELD: RefCell<Option<Vec<gtk::NativeDialog>>> = const { RefCell::new(None) };
        static CHOSEN: RefCell<Option<std::path::PathBuf>> = const { RefCell::new(None) };
    }

    /// The file a test is answering with: a chooser that was never shown has none to give.
    pub(super) fn chosen() -> Option<std::path::PathBuf> {
        CHOSEN.with_borrow(Clone::clone)
    }

    /// Whether a test is keeping dialogs back, `dialog` now among them.
    pub(super) fn withhold(dialog: &gtk::NativeDialog) -> bool {
        WITHHELD.with_borrow_mut(|held| {
            held.as_mut()
                .map(|dialogs| dialogs.push(dialog.clone()))
                .is_some()
        })
    }

    /// Native dialogs are kept unshown while this is alive.
    pub(crate) struct Withheld(());

    impl Withheld {
        pub(crate) fn new() -> Self {
            WITHHELD.set(Some(Vec::new()));
            Self(())
        }

        /// Answer the one dialog that was asked for: with `file` chosen, or cancelled.
        pub(crate) fn answer(&self, file: Option<&std::path::Path>) {
            let dialogs = WITHHELD.replace(Some(Vec::new())).unwrap_or_default();
            assert_eq!(dialogs.len(), 1, "exactly one native dialog was asked for");
            let response = match file {
                Some(_) => gtk::ResponseType::Accept,
                None => gtk::ResponseType::Cancel,
            };
            CHOSEN.set(file.map(Into::into));
            dialogs[0].emit_by_name::<()>("response", &[&response.into_glib()]);
            CHOSEN.set(None);
        }
    }

    impl Drop for Withheld {
        fn drop(&mut self) {
            WITHHELD.set(None);
        }
    }
}
