//! File ▸ Export — the GTK edge of the export feature (TDD §25).
//!
//! Everything decidable without a display lives in [`crate::export`]; this file owns
//! only what needs GTK: the `win.export` action, the destination chooser, dispatching
//! the write, and the outcome notice. The split is the same one `sourcemap` and
//! `affordance` make, and it is what puts the export's correctness inside the
//! coverage gate rather than resting on a human opening the file.
//!
//! # The default filename is a guarantee, not a convention
//!
//! The chooser is seeded with the document's **stem** plus the target extension —
//! never its filename. On Windows a native save chooser appends the filter's extension
//! only when the seeded name carries no dot-suffix at all, and does not enforce the
//! filter's type, so a name derived from `notes.md` comes back as `notes.md` and the
//! export writes PDF bytes over the reader's Markdown source. macOS replaces the
//! extension and is safe — which is the worst possible distribution, because the
//! dangerous derivation survives review by anyone testing on a Mac. Hence
//! [`default_export_name`] is a pure function with its own tests, asserted on every
//! platform (TDD 25.10).
//!
//! # Validation direction
//!
//! The name this application **proposes** is validated, through `docio::rename`'s
//! rules; the name the chooser **returns** is not. The platform agrees with those
//! rules on reserved device names and forbidden characters and disagrees on trailing
//! dots and spaces, so gating the return would reject a name the platform had already
//! accepted and rewritten. Once the chooser is open, naming the file is the reader's
//! responsibility (TDD 25.11).

use super::{dialog_dir_for, remember_dialog_dir};
use crate::export::{self, default_export_name, ExportTarget};
use crate::winstate::{self, state, TabState};
use gtk::gio;
use gtk::prelude::*;
use gtk::{ApplicationWindow, FileChooserAction, FileChooserNative, ResponseType};
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// Register `win.export`. One action, parameter `s`, targeting `html` and `pdf` —
/// the `win.change-case` shape, so every surface drives its behaviour *and* its
/// sensitivity from this one action (POLICY's single-source-of-truth rule; ScrAP-9).
pub(crate) fn register_export_action(window: &ApplicationWindow) {
    // File ▸ Export is a nested submenu, so activation goes through the same
    // constructor every other nested-submenu action uses — otherwise GTK 4.6–4.12
    // leaves the parent "File" menu popped open behind the chooser (GTK4Rs/AP-108).
    let action = super::actions::nested_submenu_action(
        window,
        "export",
        Some(&gtk::glib::VariantType::new("s").unwrap()),
        |w, param| {
            let Some(target) = param
                .and_then(|v| v.str())
                .and_then(ExportTarget::from_target)
            else {
                return;
            };
            // The subject is resolved ONCE, when the reader acts, and carried across
            // the chooser and the write — the main loop runs during both, so a
            // re-ask after either would answer about whatever tab is active then
            // (GEP-43; Deferred-operation CAM).
            let Some(st) = state(w) else { return };
            choose_destination(w, st, target);
        },
    );
    window.add_action(&action);
}

// THERE IS NO `win.export-cancel` COMMAND. A user cannot stop an export once it starts;
// the only cancel left is the implicit one in `cancel_export_then`, when a close arrives
// mid-export. Both the action and the status bar button it drove were built, tested and
// then withdrawn by operator ruling — the button did not read as a button and could not
// be clicked by hand, and with no surface left to reach it the action was latent code
// rather than a command. Re-adding it is a UI question first (what does the user click?),
// not a plumbing one; `GtkPrintOperation::cancel` is the easy half.

/// Whether Export can act: whenever the tab holds a document, **including untitled
/// and unsaved ones**. An export reads the buffer and never the disk file, so having
/// never been saved is no impediment — that is TDD-visible behaviour (25.5) rather
/// than an implementation detail.
pub(crate) fn export_is_available(window: &ApplicationWindow) -> bool {
    // Not while an export runs: `run(Export)` iterates the main loop, so the command is
    // reachable mid-export and a second one would nest inside the first.
    let exporting = crate::winstate::chrome(window).is_some_and(|c| c.export_op.borrow().is_some());
    state(window).is_some() && !exporting
}

/// Drive the sensitivity of `win.export` from the one gate above.
pub(crate) fn update_export_action_state(window: &ApplicationWindow) {
    if let Some(action) = window.lookup_action("export") {
        if let Some(simple) = action.downcast_ref::<gio::SimpleAction>() {
            simple.set_enabled(export_is_available(window));
        }
    }
}

fn choose_destination(window: &ApplicationWindow, st: Rc<TabState>, target: ExportTarget) {
    let chooser = FileChooserNative::new(
        Some(&format!("Export as {}", target.label())),
        Some(window),
        FileChooserAction::Save,
        Some("Export"),
        Some("Cancel"),
    );
    let filter = gtk::FileFilter::new();
    filter.set_name(Some(&format!("{} files", target.label())));
    filter.add_pattern(&format!("*.{}", target.extension()));
    chooser.add_filter(&filter);
    chooser.set_current_name(&default_export_name(st.path.borrow().as_deref(), target));
    // Best-effort, and its failure is unobservable: on Windows the setter returns
    // `Ok(())` and `current_folder()` reads back `None` whether or not the folder was
    // honoured, so nothing downstream may assume the dialog opened where it was asked.
    if let Some(dir) = dialog_dir_for(Some(window)) {
        let _ = chooser.set_current_folder(Some(&gio::File::for_path(&dir)));
    }
    let win_weak = window.downgrade();
    // A `NativeDialog` needs ONE external strong reference for its lifetime — the one
    // dialog type whose liveness rule is the opposite of a `GtkWindow`'s (GTK4Rs/AP-41).
    crate::saferizer::native_dialog::NativeDialogHolder::show(&chooser, move |ch, resp| {
        let chosen = (resp == ResponseType::Accept)
            .then(|| ch.file().and_then(|f| f.path()))
            .flatten();
        // Destroyed before the write, exactly as Save As does: the chooser's teardown
        // must not wait on a filesystem that may be slow to answer.
        ch.destroy();
        let Some(window) = win_weak.upgrade() else {
            return;
        };
        // Cancelled: no file, no notice, no I/O at all (TDD 25.6).
        let Some(path) = chosen else {
            log::info!("tab {}: export to {} cancelled", st.id, target.target());
            return;
        };
        remember_dialog_dir(&path);
        run_export(&window, Rc::clone(&st), target, path);
    });
}

/// Render and write, then report. The subject `st` was resolved before the chooser
/// opened and is carried here rather than re-asked.
fn run_export(window: &ApplicationWindow, st: Rc<TabState>, target: ExportTarget, path: PathBuf) {
    log::info!(
        "tab {}: exporting to {} at {}",
        st.id,
        target.target(),
        path.display()
    );
    match target {
        ExportTarget::Html => export_html(window, st, path),
        ExportTarget::Pdf => start_pdf_export(window, st, path),
    }
}

/// Start the PDF render on a turn of the main loop of its own, never in the caller's.
///
/// The render runs a nested main loop, and the caller is the chooser's response. On
/// macOS that response arrives in a native callback, inside GDK's poll function; a loop
/// nested there makes that poll return its internal "still waiting" value (-1), which
/// GLib logs as `poll(2) failed` with whatever `errno` was left over. One export, one
/// false error. From a source of its own the loop nests outside the poll.
///
/// `HIGH_IDLE`, so a long document still being laid out does not hold it back, and a
/// wake-up, because a source added inside that native callback does not end the wait.
fn start_pdf_export(window: &ApplicationWindow, st: Rc<TabState>, path: PathBuf) {
    let win_weak = window.downgrade();
    let mut job = Some((st, path));
    gtk::glib::idle_add_local_full(gtk::glib::Priority::HIGH_IDLE, move || {
        if let Some((st, path)) = job.take() {
            match win_weak.upgrade() {
                Some(window) => super::export_pdf::export_pdf(&window, st, path),
                None => log::warn!("export to {}: its window is gone", path.display()),
            }
        }
        gtk::glib::ControlFlow::Break
    });
    gtk::glib::MainContext::default().wakeup();
}

fn export_html(window: &ApplicationWindow, st: Rc<TabState>, path: PathBuf) {
    // Resolved on the main thread, where GTK is: the palette's link-3 fallback probes
    // the desktop through a style context. Everything downstream of this is pure.
    let theme = crate::theme::active();
    let palette = crate::palette::Palette::for_theme(&theme);
    let Some(doc) = export::doc::build_bounded(
        &st.editor_text(),
        &export::RenderOptions {
            doc_dir: st.doc_dir(),
            allow_unsafe_images: st.allow_unsafe_images.get(),
        },
    ) else {
        let refusal = export::too_deep_to_export();
        log::error!("export to {} refused: {refusal}", path.display());
        report(&st.chrome(), Some(window), &path, Err(refusal));
        return;
    };
    let html = export::html::render(&doc, &palette, &theme);
    let bytes = html.len();

    let win_weak = window.downgrade();
    // Armed, not shown: nothing appears unless the write outlives the busy delay, so
    // a fast export never blinks (Status-notice CAM row 6).
    let busy = winstate::BusyNotice::arm(&st.chrome(), "Exporting…");
    // The notice's stack is captured HERE, at the push, never re-resolved when the
    // write lands — the tab can be closed or moved to another window while the write
    // is out, and a retraction that re-derives its own destination is the general
    // shape of the bug (Status-notice CAM columns B and C).
    let chrome = st.chrome();
    gtk::glib::MainContext::default().spawn_local(async move {
        // The same off-main-thread atomic write every document write uses: a
        // co-located temp renamed into place, so an interruption leaves no partial
        // file at the destination (TDD 25.7). Reused rather than duplicated — POLICY
        // § Architecture rules prefers extending an existing path to adding a
        // parallel one, and this IS that operation.
        let result = crate::docio::write_document(path.clone(), html).await;
        drop(busy);
        match &result {
            Ok(()) => log::info!("exported {} ({bytes} bytes)", path.display()),
            Err(e) => log::error!("export to {} failed: {e}", path.display()),
        }
        // Reported on success AND failure: a silent export is indistinguishable from
        // a broken one, and the file it wrote is somewhere the reader was not
        // watching (TDD 25.14). Against the captured chrome, so it lands in the
        // window the export was started from even if the tab has since moved or the
        // window that owns it now is a different one.
        report(&chrome, win_weak.upgrade().as_ref(), &path, result);
    });
}

/// Raise the outcome notice for a finished export.
pub(super) fn report(
    chrome: &Rc<crate::winstate::WindowChrome>,
    window: Option<&ApplicationWindow>,
    path: &Path,
    result: std::io::Result<()>,
) {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    match result {
        Ok(()) => {
            super::toast::show_export_toast(chrome, &format!("Exported {name}"));
        }
        Err(e) => {
            // Named, not generic: on Windows the ordinary failure is a destination the
            // reader still has open in a viewer, whose remedy is theirs to apply, and
            // "write failed" describes neither the cause nor it (TDD 25.24).
            let message = describe_export_error(&e);
            super::toast::show_export_toast(chrome, &format!("Export failed — {message}"));
            if let Some(window) = window {
                log::warn!("export error surfaced to the reader: {message}");
                let _ = window;
            }
        }
    }
}

/// A reader-facing description of an export failure.
///
/// `PermissionDenied` on a *destination the reader chose* is overwhelmingly a file
/// another process holds open — on Windows `MoveFileExW` cannot replace a destination
/// whose existing handles did not grant `FILE_SHARE_DELETE`, and the ordinary case is
/// exporting over a PDF still open in a viewer. Naming that is the difference between
/// a message the reader can act on and one they cannot.
pub(crate) fn describe_export_error(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::PermissionDenied => {
            "the destination is open in another program, or is not writable. \
             Close the file and try again."
                .to_string()
        }
        std::io::ErrorKind::NotFound => "that folder no longer exists.".to_string(),
        std::io::ErrorKind::StorageFull => "there is no space left on the disk.".to_string(),
        _ => e.to_string(),
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod device_name_tests {
    use super::run_export;
    use crate::export::ExportTarget;
    use crate::winstate::state;
    use gtk::prelude::*;

    /// **An export to a Windows device name fails by name, through the export's own
    /// entry point and notice (TDD 1.4a, 25.7, 25.14).** Driven from `run_export` —
    /// what the chooser calls with the path it returned — for both sinks, so the
    /// refusal is shown the way any other export write failure is: "Export failed —"
    /// with the reason, and nothing left in the folder. The PDF sink staged through
    /// `atomic_io::stage_publish` directly and was never screened; mutation: with
    /// `atomic_io`'s staging screen removed, `nul.pdf` reports no device name.
    ///
    /// `nulbyte.*` is the positive control on every host: a name that merely starts
    /// with a device's letters exports normally, so the refusal is the device check's
    /// and not the export failing for some other reason. Where the filesystem makes a
    /// file of `nul.*` — off Windows, and reportedly on Windows 11 — it exports too.
    #[gtktest::test]
    fn an_export_to_a_windows_device_name_fails_by_name_and_leaves_nothing() {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = gtk::Application::new(
            Some("com.extollit.scribobulate.integrationtest.exportdevicename"),
            gtk::gio::ApplicationFlags::NON_UNIQUE,
        );
        app.register(gtk::gio::Cancellable::NONE)
            .expect("register before building a window");
        let window = crate::window::new_window(&app, "IT", "# Device\n\ntext\n", None);
        window.present();
        let pump = |what: &str, done: &mut dyn FnMut() -> bool| {
            crate::testpump::until_for(
                crate::testpump::Clock::Idle,
                std::time::Duration::from_secs(20),
                what,
                done,
            )
        };
        pump("toplevel to map", &mut || window.is_mapped());
        let st = state(&window).expect("state after new_window");
        let shown = || st.chrome().status.borrow().label_text();

        for target in [ExportTarget::Html, ExportTarget::Pdf] {
            let ext = target.extension();
            for stem in ["nul", "nulbyte"] {
                let name = format!("{stem}.{ext}");
                // Refused exactly where the filesystem makes no file of the name
                // (a device on Windows 10, a file off Windows and
                // reportedly on Windows 11).
                let probe = tempfile::tempdir().expect("temp dir");
                let refused = !crate::docio::content::host_makes_a_file_of(
                    &probe.path().join(&name),
                    "probe",
                );
                let dir = tempfile::tempdir().expect("temp dir");
                let path = dir.path().join(&name);
                run_export(&window, std::rc::Rc::clone(&st), target, path.clone());
                let expected = if refused {
                    "Export failed — NUL is a Windows device name".to_string()
                } else {
                    format!("Exported {name}")
                };
                pump(&format!("the outcome notice for {name}"), &mut || {
                    shown().starts_with(&expected)
                });
                let left: Vec<_> = std::fs::read_dir(dir.path())
                    .expect("read dir")
                    .filter_map(|e| e.ok().map(|e| e.file_name()))
                    .collect();
                if refused {
                    assert!(left.is_empty(), "{name}: the refusal left {left:?}");
                } else {
                    assert_eq!(left.len(), 1, "{name}: {left:?}");
                    assert!(path.is_file(), "{name} was written");
                }
            }
        }
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod pdf_start_tests {
    use super::run_export;
    use crate::export::ExportTarget;
    use crate::winstate::state;
    use gtk::prelude::*;

    /// **The PDF render never runs inside the chooser's response**, which on macOS is
    /// inside GDK's poll (see [`super::start_pdf_export`]). `run_export` is what the
    /// response calls, so nothing may be written when it returns, and the file must
    /// follow once the loop turns. Mutation: call `export_pdf` directly, and the file
    /// is already there on return.
    #[gtktest::test]
    fn a_pdf_export_starts_after_the_choosers_response_has_returned() {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = gtk::Application::new(
            Some("com.extollit.scribobulate.integrationtest.pdfstart"),
            gtk::gio::ApplicationFlags::NON_UNIQUE,
        );
        app.register(gtk::gio::Cancellable::NONE)
            .expect("register before building a window");
        let window = crate::window::new_window(&app, "IT", "# Start\n\ntext\n", None);
        window.present();
        let pump = |what: &str, done: &mut dyn FnMut() -> bool| {
            crate::testpump::until_for(
                crate::testpump::Clock::Idle,
                std::time::Duration::from_secs(20),
                what,
                done,
            )
        };
        pump("toplevel to map", &mut || window.is_mapped());
        let st = state(&window).expect("state after new_window");
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("start.pdf");

        run_export(&window, st, ExportTarget::Pdf, path.clone());
        assert!(!path.exists(), "the render ran inside the response");
        pump("the exported file", &mut || path.is_file());
    }
}

#[cfg(test)]
mod export_error_tests {
    use super::describe_export_error;
    use std::io::{Error, ErrorKind};

    /// TDD 25.24 turns on this string being NAMED rather than generic, and until this
    /// existed the mapping was pinned by nothing automated — one production caller, no
    /// test, so the rubric rested on a human having driven it once on one platform.
    ///
    /// POSIX cannot *produce* the held-open failure (only Windows refuses the rename),
    /// but it can assert the mapping, so this puts 25.24's named-ness inside the gate
    /// on every platform. The failure it guards is silent: a refactor that let
    /// `PermissionDenied` fall through to `e.to_string()` would surface "Access is
    /// denied. (os error 5)" — true, generic, and useless to a reader whose remedy is
    /// to close the file.
    #[test]
    fn a_held_open_destination_is_named_not_generic() {
        let msg = describe_export_error(&Error::from(ErrorKind::PermissionDenied));
        assert!(
            msg.contains("open in another program"),
            "the reader must be told what to do about it, got: {msg}"
        );
        assert!(
            msg.contains("Close the file and try again"),
            "the remedy is the point of the message, got: {msg}"
        );
        // The generic form is what this exists to avoid; assert it is NOT that.
        assert_ne!(msg, Error::from(ErrorKind::PermissionDenied).to_string());
    }

    #[test]
    fn a_missing_folder_and_a_full_disk_each_get_their_own_cause() {
        let gone = describe_export_error(&Error::from(ErrorKind::NotFound));
        let full = describe_export_error(&Error::from(ErrorKind::StorageFull));
        assert!(gone.contains("no longer exists"), "got: {gone}");
        assert!(full.contains("no space left"), "got: {full}");
        // Distinct causes must not collapse to one message.
        assert_ne!(gone, full);
    }

    /// Anything unrecognised falls through to the OS text rather than to a wrong
    /// guess — naming a cause we have not identified would be worse than generic.
    #[test]
    fn an_unrecognised_error_falls_through_to_the_os_text() {
        let e = Error::other("some novel failure");
        assert_eq!(describe_export_error(&e), e.to_string());
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod nesting_tests {
    use super::run_export;
    use crate::export::ExportTarget;
    use crate::winstate::state;
    use gtk::prelude::*;

    /// TDD 25.28: both sinks refuse through the export's own notice, and the file at the
    /// destination stays as it was. Mutation: either sink builds without a limit.
    #[gtktest::test]
    fn an_export_of_a_document_nested_too_deeply_says_so_and_writes_nothing() {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = gtk::Application::new(
            Some("com.extollit.scribobulate.integrationtest.exportnesting"),
            gtk::gio::ApplicationFlags::NON_UNIQUE,
        );
        app.register(gtk::gio::Cancellable::NONE)
            .expect("register before building a window");
        let source = "> ".repeat(crate::limits::MAX_NEST_DEPTH + 1) + "deep\n";
        let window = crate::window::new_window(&app, "IT", &source, None);
        window.present();
        let pump = |what: &str, done: &mut dyn FnMut() -> bool| {
            crate::testpump::until_for(
                crate::testpump::Clock::Idle,
                std::time::Duration::from_secs(20),
                what,
                done,
            )
        };
        pump("toplevel to map", &mut || window.is_mapped());
        let st = state(&window).expect("state after new_window");
        let shown = || st.chrome().status.borrow().label_text();
        let dir = tempfile::tempdir().expect("temp dir");

        for target in [ExportTarget::Html, ExportTarget::Pdf] {
            let path = dir.path().join(format!("out.{}", target.extension()));
            std::fs::write(&path, "before").expect("seed the destination");
            run_export(&window, std::rc::Rc::clone(&st), target, path.clone());
            pump("the refusal", &mut || {
                shown().starts_with("Export failed") && shown().contains("nested too deeply")
            });
            assert_eq!(std::fs::read_to_string(&path).expect("kept"), "before");
        }
    }
}
