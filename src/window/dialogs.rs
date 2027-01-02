//! The dialogs that are windows of their own, and which document window each is over.
//! A popover or an in-window card is not one.

use super::*;

/// `window`, or the first it is over, that is a document window of `app`.
pub(super) fn document_window_of(
    mut window: Option<gtk::Window>,
    app: &gtk::Application,
) -> Option<ApplicationWindow> {
    while let Some(one) = window {
        window = one.transient_for();
        if let Ok(document) = one.downcast::<ApplicationWindow>() {
            return (document.application().as_ref() == Some(app)).then_some(document);
        }
    }
    None
}

/// Close the newest modal dialog over `window`, as its own close button would: a question
/// is answered as cancelled. Says whether there was one.
///
/// For a command that reaches the document window while a dialog is in front of it, which
/// macOS's menu bar does (TDD 15.2). By modality and not by which window is active, since a
/// modal dialog is in front of its document whichever of the two the desktop calls active.
pub(super) fn close_dialog_over(window: &ApplicationWindow) -> bool {
    let Some(app) = window.application() else {
        return false;
    };
    let toplevels = gtk::Window::toplevels();
    let newest = (0..toplevels.n_items())
        .filter_map(|at| toplevels.item(at).and_downcast::<gtk::Window>())
        .rfind(|one| {
            one.is_visible()
                && one.is_modal()
                && !one.is::<ApplicationWindow>()
                && document_window_of(one.transient_for(), &app).as_ref() == Some(window)
        });
    let Some(dialog) = newest else {
        return false;
    };
    dialog.close();
    true
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;
    use crate::window::testkit::{dialogs_over, test_app_suffixed, Teardown};
    use gtk::gio::prelude::ActionGroupExt;

    fn close_tab(window: &ApplicationWindow) {
        ActionGroupExt::activate_action(window, "close-tab", None);
    }

    /// The one dialog over `window`.
    fn dialog_over(window: &ApplicationWindow) -> gtk::Window {
        let mut dialogs = dialogs_over(window);
        assert_eq!(dialogs.len(), 1, "one dialog is up: {dialogs:?}");
        dialogs.remove(0)
    }

    /// **TDD 15.2** — with a dialog over the window, Close Tab closes the dialog and
    /// nothing else; with none, it closes the tab.
    #[gtktest::test]
    fn close_tab_closes_the_dialog_in_front_and_not_the_tab_behind_it() {
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let _teardown = Teardown::new();
            let app = test_app_suffixed("closetabdialog");
            let window = crate::window::new_window(&app, "IT", "content\n", None);
            crate::window::add_new_document_tab(&window);
            window.present();
            assert_eq!(winstate::tab_count(&window), 2);

            // Keyboard Shortcuts: a window GTK keeps, hidden when closed.
            ActionGroupExt::activate_action(&window, "show-help-overlay", None);
            let help = dialog_over(&window);
            close_tab(&window);
            assert!(!help.is_visible(), "the shortcuts window is closed");
            assert_eq!(winstate::tab_count(&window), 2, "and no tab with it");

            // A form, as Go To Line, Rename, the Insert commands and Save Session As are.
            crate::window::editbar::input_form(
                &window,
                "A form",
                &[("Field", String::new())],
                Default::default(),
                "OK",
                0,
                |_, _| panic!("closing a form is not accepting it"),
            );
            let form = dialog_over(&window);
            close_tab(&window);
            assert!(!form.is_visible(), "the form is closed");
            assert_eq!(winstate::tab_count(&window), 2, "and no tab with it");

            // With no dialog, the command is the tab's again.
            close_tab(&window);
            assert_eq!(winstate::tab_count(&window), 1);

            // On a window's last tab it would close the window.
            crate::window::editbar::input_form(
                &window,
                "A form",
                &[("Field", String::new())],
                Default::default(),
                "OK",
                0,
                |_, _| {},
            );
            close_tab(&window);
            assert!(window.is_visible(), "the window stays");
            assert!(dialogs_over(&window).is_empty(), "the dialog does not");
        });
    }

    /// **TDD 15.2** — a dialog that asks a question is answered as cancelled.
    #[gtktest::test]
    fn close_tab_answers_a_question_in_front_as_cancelled() {
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let _teardown = Teardown::new();
            let app = test_app_suffixed("closetabquestion");
            let window = crate::window::new_window(&app, "IT", "content\n", None);
            crate::window::add_new_document_tab(&window);
            window.present();

            let answers = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
            let heard = std::rc::Rc::clone(&answers);
            crate::window::save::confirm_dialog(
                &window,
                gtk::MessageType::Question,
                "Save changes before closing this tab?",
                "",
                &[
                    ("Cancel", gtk::ResponseType::Cancel),
                    ("Discard", gtk::ResponseType::Reject),
                    ("Save", gtk::ResponseType::Accept),
                ],
                gtk::ResponseType::Accept,
                move |_, response| heard.borrow_mut().push(response),
            );
            close_tab(&window);
            assert!(dialogs_over(&window).is_empty(), "the question is gone");
            let answers = answers.borrow();
            assert!(
                matches!(answers[..], [gtk::ResponseType::DeleteEvent]),
                "answered once, as neither Save nor Discard: {answers:?}"
            );
            assert_eq!(winstate::tab_count(&window), 2, "no tab was closed");
        });
    }
}
