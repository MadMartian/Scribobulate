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

thread_local! {
    /// Those shown and not yet answered: no other list names them, a native dialog being
    /// no GTK window.
    static UNANSWERED: RefCell<Vec<gtk::glib::WeakRef<gtk::NativeDialog>>> =
        const { RefCell::new(Vec::new()) };
}

/// Take down every dialog still unanswered, each answered as cancelled. Returns the windows
/// they were over.
pub(crate) fn take_down_all() -> Vec<gtk::Window> {
    // Taken first: an answer may show another.
    let up = UNANSWERED.take();
    up.iter()
        .filter_map(gtk::glib::WeakRef::upgrade)
        .filter_map(|dialog| {
            let over = dialog.transient_for();
            // Hiding answers nothing by itself.
            dialog.hide();
            answer_cancelled(&dialog);
            over
        })
        .collect()
}

fn answer_cancelled(dialog: &gtk::NativeDialog) {
    use gtk::glib::translate::IntoGlib;
    let cancelled = gtk::ResponseType::Cancel.into_glib();
    dialog.emit_by_name::<()>("response", &[&cancelled]);
}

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
        UNANSWERED.with_borrow_mut(|up| up.push(dialog.upcast_ref().downgrade()));
        dialog.connect_response(move |d, resp| {
            log::info!("native dialog responded: {resp:?}");
            let this: &gtk::NativeDialog = d.upcast_ref();
            UNANSWERED.with_borrow_mut(|up| {
                up.retain(|one| one.upgrade().is_some_and(|one| one != *this));
            });
            on_response(d, resp);
            holder.borrow_mut().take();
        });
        #[cfg(all(test, feature = "gtk-integration-tests"))]
        if testkit::withhold(dialog.upcast_ref()) {
            return;
        }
        #[cfg(all(test, feature = "gtk-integration-tests"))]
        let is_shown = !testkit::fails();
        #[cfg(not(all(test, feature = "gtk-integration-tests")))]
        let is_shown = true;
        if is_shown {
            dialog.show();
        }
        #[cfg(target_os = "macos")]
        cancel_if_missing(dialog.upcast_ref());
    }
}

/// A panel macOS could not show gives no answer, and whoever asked would wait for it for
/// good: a quit begun by a question would never end, and refuse every later one. It counts
/// as cancelled, and the reader is told. Call it once `dialog` has been shown, which returns
/// with the panel up or not at all (`platform::mac::filepanel`).
#[cfg(target_os = "macos")]
fn cancel_if_missing(dialog: &gtk::NativeDialog) {
    // GTK shows a chooser of its own for what it cannot express in a panel.
    let is_gtk_chooser_up = gtk::Window::list_toplevels()
        .iter()
        .any(|w| w.is::<gtk::FileChooserDialog>() && w.is_visible());
    if is_gtk_chooser_up || !crate::platform::mac::filepanel::is_missing() {
        return;
    }
    log::error!("native dialog did not appear; taken as cancelled");
    // Answered from the main loop, as every dialog is, and not from inside the request.
    let dialog = dialog.clone();
    gtk::glib::idle_add_local_once(move || {
        let parent = dialog.transient_for();
        answer_cancelled(&dialog);
        if let Some(window) = parent.and_downcast::<gtk::ApplicationWindow>() {
            crate::window::say_no_file_dialog(&window);
        }
    });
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
        static FAILS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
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

    pub(super) fn fails() -> bool {
        FAILS.get()
    }

    /// Native dialogs do not appear while this is alive, and nothing says so.
    #[cfg(target_os = "macos")]
    pub(crate) struct Failing(());

    #[cfg(target_os = "macos")]
    impl Failing {
        pub(crate) fn new() -> Self {
            FAILS.set(true);
            Self(())
        }
    }

    #[cfg(target_os = "macos")]
    impl Drop for Failing {
        fn drop(&mut self) {
            FAILS.set(false);
        }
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
