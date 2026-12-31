//! Sessions ▸ Save As from its action to its last dialog.

use super::*;
use crate::app::rebind::tests::Reset;
use crate::testpump::{until, Clock};
use crate::window::testkit::{test_app_suffixed, Teardown};

fn rig(case: &str, body: impl FnOnce(&Application)) {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = Teardown::new();
        let _reset = Reset;
        crate::session::hold_open_lock();
        let app = test_app_suffixed(case);
        add_action(&app);
        rebind::tests::elected(&app);
        crate::window::new_window(&app, "IT", "text", None);
        body(&app);
    });
}

fn dialog() -> Option<gtk::Window> {
    gtk::Window::list_toplevels()
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::Window>().ok())
        .find(|w| w.is_visible() && w.transient_for().is_some())
}

fn all<T: IsA<gtk::Widget>>(root: &gtk::Widget) -> Vec<T> {
    let mut found: Vec<T> = root.clone().downcast().into_iter().collect();
    let mut child = root.first_child();
    while let Some(c) = child {
        found.extend(all(&c));
        child = c.next_sibling();
    }
    found
}

fn button(dialog: &gtk::Window, label: &str) -> gtk::Button {
    all::<gtk::Button>(dialog.upcast_ref())
        .into_iter()
        .find(|b| b.label().is_some_and(|l| l.replace('_', "") == label))
        .unwrap_or_else(|| panic!("no {label}"))
}

fn says(dialog: &gtk::Window, text: &str) -> bool {
    all::<gtk::Label>(dialog.upcast_ref())
        .iter()
        .any(|l| l.is_visible() && l.text().contains(text))
}

/// Ask for `name` through the action, as far as pressing Save.
fn save_as_named(app: &Application, name: &str) {
    app.activate_action(SAVE_AS, None);
    let asked = dialog().expect("the name is asked for");
    let field = all::<gtk::Entry>(asked.upcast_ref()).remove(0);
    let save = button(&asked, "Save");
    for (bad, why) in [
        ("", "it is empty"),
        ("a/b", "it contains"),
        ("work ", "ends"),
    ] {
        field.set_text(bad);
        assert!(!save.is_sensitive() && says(&asked, why), "{bad:?}");
    }
    field.set_text(name);
    assert!(save.is_sensitive());
    save.emit_clicked();
}

/// TDD 33.4–33.6. Mutations: a name refused only after Save; an answer of Cancel taken for
/// one of Replace; a failure not said.
#[gtktest::test]
fn the_name_the_question_and_the_error_are_shown() {
    rig("saveas.dialogs", |app| {
        let state = sessions::statehome::app_state_directory().unwrap();
        let folder =
            |name: &str| sessions::store::folder(&state, &SessionName::parse(name).unwrap());
        std::fs::create_dir_all(folder("closed").join("swap")).unwrap();
        std::fs::write(folder("closed").join("swap/a.swap"), "damaged").unwrap();
        let open = sessions::lock::SessionLock::claim(&folder("open")).unwrap();

        save_as_named(app, "Open");
        until(Clock::Worker, "the error", || {
            dialog().is_some_and(|d| says(&d, "is open"))
        });
        button(&dialog().unwrap(), "Close").emit_clicked();
        drop(open);

        for (answer, becomes) in [("Cancel", None), ("Replace", Some("Closed"))] {
            save_as_named(app, "Closed");
            until(Clock::Worker, "the question", || {
                dialog().is_some_and(|d| says(&d, "unsaved work in one document"))
            });
            button(&dialog().unwrap(), answer).emit_clicked();
            until(Clock::Worker, answer, || {
                dialog().is_none() && !rebind::is_under_way_for_test()
            });
            assert_eq!(sessions::current().map(SessionName::shown), becomes);
        }
        app.activate_action(SAVE_AS, None);
        let asked = dialog().unwrap();
        assert!(says(&asked, "has that name already"));
        asked.close();
    });
}

/// A question whose window goes is answered with no, and never waits for good. Mutation:
/// only a press of a button answers.
#[gtktest::test]
fn a_question_that_goes_unanswered_is_a_no() {
    rig("saveas.unanswered", |app| {
        let window = crate::app::setup::front_window(app).unwrap();
        let answer = std::rc::Rc::new(std::cell::Cell::new(None));
        let (given, question) = (
            std::rc::Rc::clone(&answer),
            crate::window::ask_to_replace_session(&window, "x", 2),
        );
        glib::MainContext::default().spawn_local(async move { given.set(Some(question.await)) });
        let asked = dialog().unwrap();
        assert!(says(&asked, "in 2 documents"));
        asked.destroy();
        drop(asked);
        until(Clock::Worker, "an answer", || answer.get().is_some());
        assert_eq!(answer.get(), Some(false));
    });
}

/// A question goes with the window it is over, and is then answered with no, while another
/// window keeps the application open. Mutation: a dialog not destroyed with its parent.
#[gtktest::test]
fn a_question_goes_with_its_window() {
    rig("saveas.windowgone", |app| {
        let window = crate::window::new_window(app, "IT", "another", None);
        let answer = std::rc::Rc::new(std::cell::Cell::new(None));
        let (given, question) = (
            std::rc::Rc::clone(&answer),
            crate::window::ask_to_replace_session(&window, "x", 0),
        );
        glib::MainContext::default().spawn_local(async move { given.set(Some(question.await)) });
        assert!(dialog().is_some(), "the control: it is asked");
        window.destroy();
        drop(window);
        until(Clock::Worker, "an answer", || answer.get().is_some());
        assert_eq!(answer.get(), Some(false));
        assert!(dialog().is_none());
        assert!(crate::app::setup::front_window(app).is_some());
    });
}

/// TDD 33.4: a separate copy does not offer it. Mutation: always on.
#[gtktest::test]
fn a_separate_copy_does_not_offer_it() {
    let _teardown = Teardown::new();
    let app = test_app_suffixed("saveas.separate");
    add_action(&app);
    assert!(app.is_action_enabled(SAVE_AS), "the control");
    let _beside = crate::session::HeldElsewhereGuard::set();
    add_action(&app);
    assert!(!app.is_action_enabled(SAVE_AS));
}
