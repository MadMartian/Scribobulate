//! The blank tab of a start with no saved session, once a recovered document stands beside
//! it (TDD 22.5a), driven through the application's own `activate`.

use super::tests::{header, seed_swap};
use super::*;
use crate::app::WELCOME;
use crate::swapfile::DocId;

/// A cold start naming no file, against `state_home`, returned once `ready` holds.
fn bare_start(id: &str, ready: impl Fn(&[Rc<TabState>]) -> bool) -> Application {
    let app = Application::new(
        Some(id),
        gtk::gio::ApplicationFlags::HANDLES_OPEN | gtk::gio::ApplicationFlags::NON_UNIQUE,
    );
    crate::app::setup_app(&app);
    app.register(gtk::gio::Cancellable::NONE)
        .expect("register before activating");
    let _cold = crate::app::coldstart::force_for_test(true);
    app.activate();
    assert!(
        crate::docio::settle(|| ready(&open_tabs(&app))),
        "the start never got there: {:?}",
        texts(&app)
    );
    app
}

fn open_tabs(app: &Application) -> Vec<Rc<TabState>> {
    app.windows()
        .iter()
        .filter_map(|w| w.clone().downcast::<ApplicationWindow>().ok())
        .flat_map(|w| winstate::tabs_for_window(&w))
        .collect()
}

fn texts(app: &Application) -> Vec<String> {
    let mut texts: Vec<String> = open_tabs(app).iter().map(|t| t.editor_text()).collect();
    texts.sort();
    texts
}

/// Whether `n` documents have been recovered. The pass counts them and closes the blank tab
/// without giving way to the main loop, so nothing is left to wait for once the last is in.
fn recovered(n: usize) -> impl Fn(&[Rc<TabState>]) -> bool {
    move |tabs| {
        tabs.iter()
            .filter(|t| t.recovered_at.get().is_some())
            .count()
            == n
    }
}

/// The snapshots on disk, not counting one still being written beside the last.
fn swap_files(state_home: &std::path::Path) -> usize {
    let dir = state_home.join("scribobulate").join("swap");
    std::fs::read_dir(dir).map_or(0, |entries| {
        entries
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "swap"))
            .count()
    })
}

/// TDD 22.5a. Mutation: without `close_blank_beside_recovery` the blank tab stays.
#[gtktest::test]
fn a_recovered_document_replaces_the_blank_tab_of_a_bare_start() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        seed_swap(
            dir.path(),
            &header(DocId::generate(), None, b""),
            "neversaved",
        );

        let app = bare_start("com.extollit.scribobulate.it.blank1", recovered(1));

        assert_eq!(texts(&app), ["neversaved"], "the only tab");
        let tab = open_tabs(&app).remove(0);
        assert!(tab.needs_close_prompt(), "still unsaved");
        assert_eq!(swap_files(dir.path()), 1, "and still protected");
        assert_eq!(
            tab.chrome().status.borrow().label_text(),
            "Recovered unsaved changes in 1 document",
            "closing the blank tab is no interaction that retires the message"
        );
        let window = tabs::window_of_content_box(&tab.content_box).expect("its window");
        assert!(!winstate::nav_can(&window, winstate::NavDir::Back));
    });
}

/// TDD 22.5a, with several documents: one never saved, one with a file.
#[gtktest::test]
fn several_recovered_documents_replace_the_one_blank_tab() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let file = dir.path().join("notes.md");
        std::fs::write(&file, "on disk").unwrap();
        seed_swap(dir.path(), &header(DocId::generate(), None, b""), "first");
        seed_swap(
            dir.path(),
            &header(DocId::generate(), Some(&file), b"on disk"),
            "second",
        );

        let app = bare_start("com.extollit.scribobulate.it.blank2", recovered(2));

        assert_eq!(texts(&app), ["first", "second"]);
        assert_eq!(swap_files(dir.path()), 2, "both still protected");
    });
}

/// TDD 22.5a: text typed into the blank tab while the recovery was reading is kept.
/// Mutation: without the `is_blank_welcome` check a question about saving it comes up.
#[gtktest::test]
fn a_blank_tab_typed_into_during_the_recovery_stays() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        // With a file, so the recovery has a read to wait for.
        let file = dir.path().join("notes.md");
        std::fs::write(&file, "on disk").unwrap();
        seed_swap(
            dir.path(),
            &header(DocId::generate(), Some(&file), b"on disk"),
            "recovered",
        );

        let app = bare_start("com.extollit.scribobulate.it.blank3", |tabs| {
            !tabs.is_empty()
        });
        let blank = open_tabs(&app).remove(0);
        assert_eq!(blank.editor_text(), WELCOME, "precondition: the blank tab");
        assert!(
            !recovered(1)(&open_tabs(&app)),
            "precondition: the recovery is still out"
        );
        blank.editor_buf.set_text("typed");
        assert!(crate::docio::settle(|| recovered(1)(&open_tabs(&app))));

        assert_eq!(texts(&app), ["recovered", "typed"]);
        // Over this window only: the list of toplevels is the whole process's, so another
        // test's dialog can still be in it.
        let window = tabs::window_of_content_box(&blank.content_box).expect("its window");
        let asking: Vec<_> = crate::window::toplevels_for_test()
            .into_iter()
            .filter(|w| {
                w.is::<gtk::Dialog>() && w.transient_for().as_ref() == Some(window.upcast_ref())
            })
            .collect();
        assert!(
            asking.is_empty(),
            "and nothing asks whether to save it: {asking:?}"
        );
    });
}

/// TDD 22.5a: a blank tab the saved session held is the user's, and stays.
#[gtktest::test]
fn a_blank_tab_from_the_saved_session_stays() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        crate::session::save(&crate::session::Session {
            windows: vec![crate::session::WindowSession {
                tabs: vec![crate::session::TabSession::default()],
                ..Default::default()
            }],
            ..Default::default()
        });
        seed_swap(
            dir.path(),
            &header(DocId::generate(), None, b""),
            "neversaved",
        );

        let app = bare_start("com.extollit.scribobulate.it.blank4", recovered(1));

        assert_eq!(open_tabs(&app).len(), 2, "{:?}", texts(&app));
    });
}

/// TDD 22.5a: a start with nothing to recover keeps its blank tab.
#[gtktest::test]
fn a_bare_start_with_nothing_to_recover_keeps_its_blank_tab() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = bare_start("com.extollit.scribobulate.it.blank5", |tabs| {
            !tabs.is_empty()
        });
        assert_eq!(texts(&app), [WELCOME]);
    });
}
