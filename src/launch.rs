//! Handing something to another application: the one call that does it, and opening a file
//! this application wrote.
//!
//! **Nothing here judges what it is given.** An address from a document reaches this only
//! through `links::open_url`, which admits the few schemes a document may open and never
//! `file:`. [`open_file`] takes a path, not an address, so no text out of a document can
//! arrive there as one.

use gtk::gio;
use gtk::prelude::*;
use std::path::{Path, PathBuf};

/// Why a file was not opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NotOpened {
    /// It is not there any more.
    Gone,
    /// No application is set up to open its type. Reported on Linux alone: macOS and
    /// Windows put up a dialog of their own and the launch counts as a success.
    NoApplication,
    /// Anything else, in the system's words.
    Other(String),
}

impl NotOpened {
    fn from_launch(e: &gtk::glib::Error) -> Self {
        match e.kind::<gio::IOErrorEnum>() {
            Some(gio::IOErrorEnum::NotSupported) => Self::NoApplication,
            Some(gio::IOErrorEnum::NotFound) => Self::Gone,
            _ => Self::Other(e.message().to_owned()),
        }
    }

    /// What the reader is told about the file called `name`.
    pub(crate) fn text(&self, name: &str) -> String {
        match self {
            Self::Gone => format!("Could not open {name}: it is no longer there."),
            Self::NoApplication => {
                format!("Could not open {name}: no application is set up to open it.")
            }
            Self::Other(why) => {
                format!("Could not open {name}: {}.", why.trim_end_matches('.'))
            }
        }
    }
}

/// Open `path` in the system's default application for its type, and tell `failed` if that
/// could not be done.
///
/// It is looked for first, off the main thread: a file that has gone is otherwise handed
/// over successfully, and it is the other application that complains, or does not.
pub(crate) fn open_file(path: PathBuf, failed: impl FnOnce(NotOpened) + 'static) {
    gtk::glib::MainContext::default().spawn_local(async move {
        if let Err(e) = crate::docio::file_stamp(path.clone()).await {
            if e.kind() == std::io::ErrorKind::NotFound {
                log::warn!("not opening {}: it is gone", path.display());
                failed(NotOpened::Gone);
                return;
            }
        }
        log::info!("opening {} in its default application", path.display());
        show(&address_of(&path), move |result| {
            if let Err(e) = result {
                log::warn!("failed to open {}: {e}", path.display());
                failed(NotOpened::from_launch(&e));
            }
        });
    });
}

/// `path` as a `file:` address, with every character that means something in an address
/// escaped.
fn address_of(path: &Path) -> String {
    gio::File::for_path(path).uri().to_string()
}

/// Hand `address` to the application the system opens it with, and say how that went.
///
/// Goes through `gtk_show_uri_full` rather than `g_app_info_launch_default_for_uri`
/// **because only the former supplies a `GdkAppLaunchContext`** — and it is that
/// context's `get_startup_notify_id` vfunc that emits `DESKTOP_STARTUP_ID`. Called
/// with a NULL context (as this did), GIO delivers the URI perfectly but with **no
/// activation token**, so a window manager's focus-stealing prevention has nothing to
/// justify raising an already-running browser: the tab opens silently *behind* us.
/// Researcher-confirmed against GTK 4.6.9 (`gtkshow.c:120-121`,
/// `gdkapplaunchcontext-x11.c:362-368`) and measured — the same call with a context
/// yields a real `..._TIME<n>` token where the bare GIO call yields none.
///
/// **`timestamp` 0 is deliberate and correct — do NOT "fix" it by threading the click's
/// event time through.** On the *launch* path GDK substitutes 0 (`GDK_CURRENT_TIME`)
/// with `gdk_x11_display_get_user_time()` — the last **user-interaction** time, which
/// the click that got us here already seeded via `XI_ButtonPress`
/// (`gdkapplaunchcontext-x11.c:346-348`). This is the opposite of GTK4Rs/AP-54,
/// whose *focus* path (`gdksurface-x11.c:2220`) passes the timestamp **raw** with no
/// substitution — hence 0 failing there. Different code paths; GTK4Rs/AP-54 does not apply here.
///
/// **Parent is deliberately `None`.** It is not needed for the token (the launch
/// context comes from `gdk_display_get_default()` when parent is NULL —
/// `gtkshow.c:118`), and passing one would call `gtk_window_export_handle`, whose
/// unexport half has no X11 branch on 4.6 — logging
/// `Couldn't unexport handle for GdkX11Toplevel surface` on **every link click**, on
/// real X11, not just headless (fixed upstream in GTK 4.8.0 by a1d03e69a4, never
/// backported to 4.6). The only thing a parent buys is `PARENT_WINDOW_ID`, which
/// parents a *portal* chooser dialog — and no chooser appears when a default handler
/// is set, which is the case a link click is.
///
/// `show_uri_full` (not the simpler `show_uri`) because `show_uri` swallows failure
/// into its own "Could not show link" modal; here the caller hears of it. It is NOT
/// deprecated on our target — the deprecation is `v4_10`-gated and we do not enable that
/// feature (GTK4Rs/AP-114's version trap).
#[cfg(not(test))]
pub(crate) fn show(address: &str, done: impl FnOnce(Result<(), gtk::glib::Error>) + 'static) {
    #[cfg(windows)]
    opener::<fn(&str, _)>(
        support::privatedir::outranks_the_user(),
        by_the_shell,
        by_the_toolkit,
    )(address, done);
    #[cfg(not(windows))]
    by_the_toolkit(address, done);
}

/// Which of the two opens an address. Any program of the user's can say what that starts:
/// a process with rights those programs lack has the desktop do it, with its own.
#[cfg(windows)]
fn opener<F>(outranks_the_user: bool, by_the_shell: F, by_the_toolkit: F) -> F {
    if outranks_the_user {
        by_the_shell
    } else {
        by_the_toolkit
    }
}

#[cfg(all(windows, not(test)))]
fn by_the_shell(address: &str, done: impl FnOnce(Result<(), gtk::glib::Error>) + 'static) {
    use support::platform::win32::spawn;
    let file = address.starts_with("file:");
    let opened = match gio::File::for_uri(address).path().filter(|_| file) {
        Some(path) => spawn::open_file_from_the_shell(&path),
        None => spawn::open_from_the_shell(address),
    };
    done(opened.map_err(|e| gtk::glib::Error::new(gio::IOErrorEnum::Failed, &e.to_string())));
}

#[cfg(not(test))]
#[expect(clippy::disallowed_methods)] // this module IS the sanctioned route
fn by_the_toolkit(address: &str, done: impl FnOnce(Result<(), gtk::glib::Error>) + 'static) {
    gtk::show_uri_full(
        None::<&gtk::Window>,
        address,
        0,
        None::<&gio::Cancellable>,
        done,
    );
}

/// In a test nothing leaves the process: a suite must not open the browser of whoever runs
/// it. The address is recorded, and the answer is the one [`desktop::answering`] set.
#[cfg(test)]
pub(crate) fn show(address: &str, done: impl FnOnce(Result<(), gtk::glib::Error>) + 'static) {
    done(desktop::receive(address));
}

/// The desktop a test sees.
#[cfg(test)]
pub(crate) mod desktop {
    use gtk::{gio, glib};
    use std::cell::RefCell;

    thread_local! {
        static SHOWN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
        static REFUSAL: RefCell<Option<glib::Error>> = const { RefCell::new(None) };
    }

    pub(super) fn receive(address: &str) -> Result<(), glib::Error> {
        SHOWN.with_borrow_mut(|shown| shown.push(address.to_owned()));
        REFUSAL.with_borrow(|refusal| refusal.clone().map_or(Ok(()), Err))
    }

    /// How many addresses the test's desktop has been handed.
    #[cfg(feature = "gtk-integration-tests")]
    pub(crate) fn received() -> usize {
        SHOWN.with_borrow(Vec::len)
    }

    /// Run `body` against a desktop that opens everything, or fails everything with
    /// `refusal`, and return the addresses it was handed.
    pub(crate) fn answering(refusal: Option<gio::IOErrorEnum>, body: impl FnOnce()) -> Vec<String> {
        struct Restore;
        impl Drop for Restore {
            fn drop(&mut self) {
                REFUSAL.set(None);
            }
        }
        SHOWN.take();
        REFUSAL.set(refusal.map(|kind| glib::Error::new(kind, "refused by the test")));
        let _restore = Restore;
        body();
        SHOWN.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gtk::glib;

    /// Mutation: the toolkit asked by a process with rights the user's programs lack.
    #[cfg(windows)]
    #[test]
    fn with_more_rights_than_the_user_the_desktop_opens_an_address() {
        assert_eq!(opener(true, "the shell", "the toolkit"), "the shell");
        assert_eq!(opener(false, "the shell", "the toolkit"), "the toolkit");
    }

    /// TDD 25.32: an address in which any of these stood for itself would name another file.
    #[test]
    fn a_files_address_leads_back_to_that_file_whatever_it_is_called() {
        let dir = std::env::temp_dir();
        for name in [
            "plain.pdf",
            "two words.pdf",
            "C# notes #2.html",
            "100%.html",
            "%41.html",
            "what?.html",
            "Überblick – 日本語 🎉.pdf",
        ] {
            let path = dir.join(name);
            let address = address_of(&path);
            assert!(address.starts_with("file:///"), "{address}");
            assert!(
                address.is_ascii() && !address.contains(['#', '?', ' ']),
                "{address}"
            );
            assert_eq!(gio::File::for_uri(&address).path(), Some(path));
        }
    }

    /// TDD 25.32: opening an exported file gives a document's links no way to open a file.
    #[test]
    fn a_link_in_a_document_still_opens_no_file() {
        let opened = desktop::answering(None, || {
            crate::links::open_url("file:///etc/hostname");
            crate::links::open_url("FILE:///etc/hostname");
            crate::links::open_url("https://example.com/");
        });
        assert_eq!(opened, ["https://example.com/"]);
    }

    #[test]
    fn each_failure_is_named() {
        let of = |kind| NotOpened::from_launch(&glib::Error::new(kind, "The system's words."));
        assert_eq!(
            of(gio::IOErrorEnum::NotSupported).text("a.pdf"),
            "Could not open a.pdf: no application is set up to open it."
        );
        assert_eq!(
            of(gio::IOErrorEnum::NotFound).text("a.pdf"),
            "Could not open a.pdf: it is no longer there."
        );
        assert_eq!(
            of(gio::IOErrorEnum::Failed).text("a.pdf"),
            "Could not open a.pdf: The system's words."
        );
    }
}
