//! File ▸ Import: the GTK edge of reading another format into a new Markdown document.
//! What the file becomes is `crate::htmlimport`'s; this file owns the `win.import` action,
//! the chooser, the new tab and the notice when there is none.

use super::{dialog_dir_for, remember_dialog_dir};
use crate::htmlimport;
use crate::winstate::{self, WindowChrome};
use gtk::gio;
use gtk::prelude::*;
use gtk::{ApplicationWindow, FileChooserAction, FileChooserNative, ResponseType};
use std::io::ErrorKind;
use std::path::PathBuf;
use std::rc::Rc;

/// The one target `win.import` has. The action takes it as a parameter, as `win.export`
/// does, so that a second format is a menu row and not a second command.
pub(crate) const HTML: &str = "html";

/// Register `win.import`. Available whenever there is a window: it changes no open document.
pub(crate) fn register_import_action(window: &ApplicationWindow) {
    let action = super::actions::nested_submenu_action(
        window,
        "import",
        Some(&gtk::glib::VariantType::new("s").unwrap()),
        |w, param| {
            if param.and_then(|v| v.str()) == Some(HTML) {
                choose_html(w);
            }
        },
    );
    window.add_action(&action);
}

fn choose_html(window: &ApplicationWindow) {
    let chooser = FileChooserNative::new(
        Some("Import HTML"),
        Some(window),
        FileChooserAction::Open,
        Some("Import"),
        Some("Cancel"),
    );
    let filter = gtk::FileFilter::new();
    filter.set_name(Some("HTML files"));
    // Both cases, because a pattern is matched as written where filenames are.
    for pattern in ["*.html", "*.htm", "*.xhtml", "*.HTML", "*.HTM", "*.XHTML"] {
        filter.add_pattern(pattern);
    }
    chooser.add_filter(&filter);
    if let Some(dir) = dialog_dir_for(Some(window)) {
        let _ = chooser.set_current_folder(Some(&gio::File::for_path(&dir)));
    }
    let win_weak = window.downgrade();
    crate::saferizer::native_dialog::NativeDialogHolder::show(&chooser, move |ch, resp| {
        let chosen = (resp == ResponseType::Accept)
            .then(|| ch.file().and_then(|f| f.path()))
            .flatten();
        ch.destroy();
        let (Some(window), Some(path)) = (win_weak.upgrade(), chosen) else {
            return;
        };
        // Also where the first Save As then starts, which is where the page's relative
        // links and images resolve.
        remember_dialog_dir(&path);
        import_html(&window, path);
    });
}

/// Read and convert off the main thread, then open the result in `window`.
fn import_html(window: &ApplicationWindow, path: PathBuf) {
    let Some(chrome) = winstate::chrome(window) else {
        return;
    };
    let win_weak = window.downgrade();
    let busy = winstate::BusyNotice::arm(&chrome, "Importing…");
    gtk::glib::MainContext::default().spawn_local(async move {
        let result = crate::docio::import_html(path.clone()).await;
        drop(busy);
        // Closed while the file was being read: there is nowhere left to show it.
        let Some(window) = win_weak.upgrade().filter(|w| winstate::chrome(w).is_some()) else {
            return;
        };
        let refusal = match result {
            Ok(Ok(markdown)) => {
                log::info!("imported {} ({} bytes)", path.display(), markdown.len());
                open_imported(&window, &markdown, htmlimport::suggested_name(&path));
                return;
            }
            Ok(Err(refusal)) => refusal.to_string(),
            Err(e) => match e.kind() {
                ErrorKind::NotFound => "that file no longer exists.".into(),
                ErrorKind::PermissionDenied => "the file may not be read.".into(),
                _ => e.to_string(),
            },
        };
        log::warn!("import of {} failed: {refusal}", path.display());
        report_failure(&chrome, &refusal);
    });
}

fn report_failure(chrome: &Rc<WindowChrome>, why: &str) {
    super::toast::show_export_toast(chrome, &format!("Import failed — {why}"));
}

/// Show `markdown` as a new document with unsaved changes: it exists nowhere else, so
/// closing it must ask and a crash must not lose it.
fn open_imported(window: &ApplicationWindow, markdown: &str, name: Option<String>) {
    // No consent to unsafe images, whatever the tab in front has: this page is not its.
    let tab = super::create_tab_in_window(window, markdown, None, false, false)
        .and_then(winstate::tab_by_id);
    let Some(tab) = tab else { return };
    tab.suggested_name.replace(name);
    tab.adopt_baseline(String::new());
    super::refresh_dirty_status(window);
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;
    use crate::testpump::{until_for, Clock};
    use crate::window::testkit;
    use std::time::Duration;

    fn pump(what: &str, mut done: impl FnMut() -> bool) {
        until_for(Clock::Idle, Duration::from_secs(20), what, &mut done);
    }

    /// TDD 30.1, 30.2, 30.3: driven from what the chooser calls with the path it returned.
    #[gtktest::test]
    fn an_imported_page_is_a_new_unsaved_document_and_its_file_is_untouched() {
        let _teardown = testkit::Teardown::new();
        let app = testkit::test_app_suffixed("importhtml");
        let window = crate::window::new_window(&app, "IT", "# Open already\n", None);
        window.present();
        let before = winstate::state(&window).expect("a tab");
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("page.html");
        let html = "<html><body><h1>Title</h1><p>An <em>imported</em> page</p></body></html>";
        std::fs::write(&path, html).expect("write the page");

        import_html(&window, path.clone());
        pump("the imported document in front", || {
            winstate::state(&window).is_some_and(|tab| tab.id != before.id)
        });

        let tab = winstate::state(&window).expect("a tab");
        assert_eq!(tab.editor_text().trim(), "# Title\n\nAn *imported* page");
        assert!(tab.path.borrow().is_none(), "it has no file yet");
        assert!(tab.needs_close_prompt(), "closing it must ask");
        assert_eq!(tab.suggested_name.borrow().as_deref(), Some("page.md"));
        assert_eq!(before.editor_text(), "# Open already\n");
        assert!(!before.is_dirty());
        assert_eq!(std::fs::read_to_string(&path).expect("read"), html);
        let save = window.lookup_action("save").expect("win.save");
        assert!(save.is_enabled(), "it can be saved at once");
    }

    /// TDD 30.5. The missing file is the read's failure and the empty page the content's.
    #[gtktest::test]
    fn a_failed_import_says_so_and_opens_nothing() {
        let _teardown = testkit::Teardown::new();
        let app = testkit::test_app_suffixed("importfails");
        let window = crate::window::new_window(&app, "IT", "text\n", None);
        window.present();
        let tab = winstate::state(&window).expect("a tab");
        let shown = || tab.chrome().status.borrow().label_text();
        let dir = tempfile::tempdir().expect("temp dir");
        let empty = dir.path().join("empty.html");
        std::fs::write(&empty, "<html></html>").expect("write the page");
        for (path, why) in [
            (empty, "Import failed — it holds nothing"),
            (dir.path().join("gone.html"), "Import failed — that file"),
        ] {
            import_html(&window, path);
            pump(why, || shown().starts_with(why));
            assert_eq!(winstate::tabs_for_window(&window).len(), 1);
        }
    }
}
