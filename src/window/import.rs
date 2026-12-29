//! File ▸ Import: the GTK edge of reading an HTML file, or the page at a web address, into
//! a new Markdown document. What it becomes is `crate::docimport`'s; this file owns the
//! `win.import` action, the chooser and the address prompt, the new tab and the notice
//! when there is none.

use super::editbar::{input_form, FieldExtras, LiveValidate};
use super::{dialog_dir_for, remember_dialog_dir};
use crate::docimport;
use crate::winstate::{self, WindowChrome};
use gtk::gio;
use gtk::prelude::*;
use gtk::{ApplicationWindow, FileChooserAction, FileChooserNative, ResponseType};
use std::cell::Cell;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::rc::Rc;

/// The targets of `win.import`, which takes one as a parameter, as `win.export` does.
pub(crate) const HTML: &str = "html";
pub(crate) const ADDRESS: &str = "url";

thread_local! {
    /// Whether a download is out, in any window. One at a time, because it holds a document
    /// I/O slot for as long as the site takes, and saves need those.
    static DOWNLOADING: Cell<bool> = const { Cell::new(false) };
}

/// The one download, held by the future that runs it, so that however it ends the next can
/// begin.
struct Download;

impl Download {
    /// `None` while another is out.
    fn begin() -> Option<Self> {
        (!DOWNLOADING.replace(true)).then_some(Self)
    }
}

impl Drop for Download {
    fn drop(&mut self) {
        DOWNLOADING.set(false);
    }
}

/// Register `win.import`. Available whenever there is a window: it changes no open document.
pub(crate) fn register_import_action(window: &ApplicationWindow) {
    let action = super::actions::nested_submenu_action(
        window,
        "import",
        Some(&gtk::glib::VariantType::new("s").unwrap()),
        |w, param| match param.and_then(|v| v.str()) {
            Some(HTML) => choose_html(w),
            Some(ADDRESS) => ask_for_address(w),
            _ => {}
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
                open_imported(&window, &markdown, docimport::suggested_name(&path));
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

fn ask_for_address(window: &ApplicationWindow) {
    input_form(
        window,
        "Import from URL",
        &[("URL", String::new())],
        FieldExtras {
            validate: Some(LiveValidate {
                field: 0,
                check: Box::new(|typed| docimport::address_of(typed).map(|_| ())),
            }),
            ..Default::default()
        },
        "Import",
        0,
        |w, values| {
            if let Some(Ok(address)) = values.first().map(|typed| docimport::address_of(typed)) {
                import_address(w, address);
            }
        },
    );
}

/// Download and convert off the main thread, then open the result in `window`.
fn import_address(window: &ApplicationWindow, address: String) {
    let Some(chrome) = winstate::chrome(window) else {
        return;
    };
    let Some(download) = Download::begin() else {
        report_failure(&chrome, "another page is still being downloaded.");
        return;
    };
    let win_weak = window.downgrade();
    let busy = winstate::BusyNotice::arm(&chrome, "Importing…");
    gtk::glib::MainContext::default().spawn_local(async move {
        let host = support::quoted::logged(docimport::host_of(&address));
        log::info!("importing a document from {host}");
        let result = crate::docio::import_address(address).await;
        drop(download);
        drop(busy);
        let Some(window) = win_weak.upgrade().filter(|w| winstate::chrome(w).is_some()) else {
            return;
        };
        match result {
            Ok((markdown, name)) => {
                log::info!("imported {} bytes from {host}", markdown.len());
                open_imported(&window, &markdown, name);
            }
            Err(why) => report_failure(&chrome, &why),
        }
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

    /// Answer `requests` requests with `body`, and return the server's address.
    fn serve(content_type: &'static str, body: &'static str, requests: usize) -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let address = format!("http://{}", listener.local_addr().expect("an address"));
        std::thread::spawn(move || {
            for _ in 0..requests {
                let (mut stream, _) = listener.accept().expect("a request");
                let _ = stream.read(&mut [0; 2048]).expect("read the request");
                let length = body.len();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\n\
                     Content-Length: {length}\r\nConnection: close\r\n\r\n{body}"
                )
                .expect("answer");
            }
        });
        address
    }

    /// TDD 30.7, 30.8: both kinds, through a real request.
    #[gtktest::test]
    fn a_web_address_opens_as_a_new_unsaved_document() {
        let _teardown = testkit::Teardown::new();
        let app = testkit::test_app_suffixed("importurl");
        let window = crate::window::new_window(&app, "IT", "text\n", None);
        window.present();
        let html = serve("text/html", "<p><a href=\"b\">A</a></p>", 1);
        let markdown = serve("text/plain", "# A\n\n[b](b)\n", 1);
        for (address, text, name) in [
            (
                format!("{html}/docs/a.html"),
                format!("[A]({html}/docs/b)\n"),
                "a.md",
            ),
            (
                format!("{markdown}/README.md"),
                format!("# A\n\n[b]({markdown}/b)\n"),
                "README.md",
            ),
        ] {
            let before = winstate::state(&window).expect("a tab").id;
            import_address(&window, address);
            pump("the imported document in front", || {
                winstate::state(&window).is_some_and(|tab| tab.id != before)
            });
            let tab = winstate::state(&window).expect("a tab");
            assert_eq!(tab.editor_text(), text);
            assert!(tab.path.borrow().is_none() && tab.needs_close_prompt());
            assert_eq!(tab.suggested_name.borrow().as_deref(), Some(name));
        }
    }

    /// TDD 30.5, and that a failure leaves the next import free to run.
    #[gtktest::test]
    fn a_failed_download_says_so_and_a_second_waits_its_turn() {
        let _teardown = testkit::Teardown::new();
        let app = testkit::test_app_suffixed("importurlfails");
        let window = crate::window::new_window(&app, "IT", "text\n", None);
        window.present();
        let tab = winstate::state(&window).expect("a tab");
        let shown = || tab.chrome().status.borrow().label_text();
        let image = serve("image/png", "x", 2);
        for _ in 0..2 {
            import_address(&window, format!("{image}/a"));
            import_address(&window, format!("{image}/b"));
            assert!(shown().contains("still being downloaded"), "{}", shown());
            pump("the refusal", || shown().contains("neither Markdown nor"));
            assert!(!DOWNLOADING.get());
        }
        assert_eq!(winstate::tabs_for_window(&window).len(), 1);
    }

    /// Mutation: clear the flag after the await.
    #[gtktest::test]
    fn a_download_that_ends_in_a_panic_leaves_the_next_one_free() {
        let ended = std::panic::catch_unwind(|| {
            let _download = Download::begin().expect("none is out");
            assert!(Download::begin().is_none(), "one at a time");
            panic!("on purpose");
        });
        assert!(ended.is_err());
        assert!(Download::begin().is_some());
    }
}
