use super::*;
use gtk::glib;
use gtk::prelude::*;
use std::rc::Rc;

/// **A version has started once its windows are built, not once the main loop turns** (TDD
/// 32.22): what a session restore waits for lies between the two. Mutations: run `then` from
/// an idle of its own; run it from `window-added` itself, before the next window is built.
#[gtktest::test]
fn a_version_has_started_once_its_windows_are_built() {
    let app = gtk::Application::new(
        Some("com.extollit.scribobulate.it.startedonce"),
        gtk::gio::ApplicationFlags::NON_UNIQUE,
    );
    app.register(gtk::gio::Cancellable::NONE).unwrap();
    let windows = Rc::new(Cell::new(None));
    let seen = Rc::clone(&windows);
    let weak = app.downgrade();
    once_a_window_is_built(&app, move || {
        let count = weak.upgrade().map(|app| app.windows().len());
        assert_eq!(seen.replace(count), None, "once");
    });
    let turn = || while glib::MainContext::default().iteration(false) {};

    turn();
    assert_eq!(
        windows.get(),
        None,
        "the loop has turned, and no window is there"
    );
    let first = gtk::ApplicationWindow::new(&app);
    let second = gtk::ApplicationWindow::new(&app);
    turn();
    assert_eq!(windows.get(), Some(2), "both windows of one turn are there");
    let third = gtk::ApplicationWindow::new(&app);
    turn();
    assert_eq!(windows.get(), Some(2));
    for window in [first, second, third] {
        window.destroy();
    }
}

/// TDD 32.22. A window that another launch opens while the saved documents are still read says
/// nothing of whether this version can restore them. Mutation: do not ask
/// `is_restoring_session`.
#[gtktest::test]
fn a_version_has_not_started_while_its_session_is_restored() {
    let app = gtk::Application::new(
        Some("com.extollit.scribobulate.it.startedrestoring"),
        gtk::gio::ApplicationFlags::NON_UNIQUE,
    );
    app.register(gtk::gio::Cancellable::NONE).unwrap();
    let started = Rc::new(Cell::new(false));
    let seen = Rc::clone(&started);
    once_a_window_is_built(&app, move || seen.set(true));

    let restoring = crate::window::Restoring::new();
    let window = gtk::ApplicationWindow::new(&app);
    let since = std::time::Instant::now();
    while since.elapsed() < LOOK_WHILE_RESTORING * 3 {
        glib::MainContext::default().iteration(false);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!started.get(), "the restore is not over");

    drop(restoring);
    let since = std::time::Instant::now();
    while !started.get() && since.elapsed() < Duration::from_secs(10) {
        glib::MainContext::default().iteration(false);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(started.get(), "the restore is over");
    window.destroy();
}
