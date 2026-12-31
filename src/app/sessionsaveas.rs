//! Sessions ▸ Save As as the reader meets it (TDD 33.4–33.8): the action, the name asked for
//! and what is said when it cannot be done. The steps themselves are `rebind`'s.
//!
//! A separate copy (`--new-instance`) does not offer it: it holds no session, or one only on
//! loan, answers no launch and has no session manager to tell.

use super::rebind::{self, Refused};
use gtk::gio::SimpleAction;
use gtk::glib;
use gtk::prelude::*;
use gtk::Application;
use sessions::SessionName;

/// The action every surface names, as `app.session-save-as`.
pub(super) const SAVE_AS: &str = "session-save-as";

pub(super) fn add_action(app: &Application) {
    let action = SimpleAction::new(SAVE_AS, None);
    let is_a_separate_copy = super::managerlink::is_a_separate_copy()
        || crate::session::is_held_elsewhere()
        || crate::session::lent::is_ours();
    action.set_enabled(!is_a_separate_copy);
    action.connect_activate(glib::clone!(
        #[weak]
        app,
        move |_, _| ask(&app)
    ));
    app.add_action(&action);
}

fn ask(app: &Application) {
    let Some(window) = super::setup::front_window(app) else {
        return;
    };
    let current = sessions::current().map_or("", SessionName::shown);
    let app = app.downgrade();
    crate::window::ask_session_name(
        &window,
        current,
        |text| name_of(text).map(|_| ()),
        move |text| {
            if let (Some(app), Ok(name)) = (app.upgrade(), name_of(text)) {
                glib::MainContext::default().spawn_local(save_as(app, name));
            }
        },
    );
}

/// The name `text` is, or why this session cannot take it.
fn name_of(text: &str) -> Result<SessionName, String> {
    let name =
        SessionName::parse(text).map_err(|why| format!("The name cannot be used: {why}."))?;
    if rebind::is_the_present_session(&name) {
        return Err("This session has that name already.".to_owned());
    }
    Ok(name)
}

async fn save_as(app: Application, name: SessionName) {
    let may_replace = async |unsaved| match super::setup::front_window(&app) {
        Some(window) => crate::window::ask_to_replace_session(&window, name.shown(), unsaved).await,
        None => false,
    };
    let refused = match rebind::become_session(&app, name.clone(), may_replace).await {
        Ok(()) | Err(Refused::Declined) => return,
        Err(refused) => refused,
    };
    log::warn!("the session is not saved under another name: {refused}");
    if let Some(window) = super::setup::front_window(&app) {
        crate::window::say_session_not_saved(&window, name.shown(), &refused.to_string());
    }
}

#[cfg(test)]
mod name_tests {
    use super::*;

    /// TDD 33.4: a name is refused with the reason, this session's own in any capitals
    /// included, and what becomes of an attempt is said in words. Mutations: the present name
    /// compared as typed; the reason left out.
    #[test]
    fn a_name_that_cannot_be_taken_says_why() {
        // The lock whoever changes this process's session holds.
        let state = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(state.path(), || {
            sessions::current::testing::as_session("Vet notes", || {
                assert_eq!(name_of("Second").unwrap().shown(), "Second");
                let own = name_of("vet NOTES").unwrap_err();
                assert!(own.contains("already"), "{own}");
                let empty = name_of("").unwrap_err();
                assert!(empty.contains("it is empty"), "{empty}");
            });
            assert!(
                name_of("Vet notes").is_ok(),
                "the everyday session is not it"
            );
        });
        for (refused, says) in [
            (Refused::NotNow("Not now."), "Not now."),
            (Refused::Open, "is open"),
            (Refused::Declined, "is kept"),
            (
                Refused::Failed("The disk is full".into()),
                "The disk is full. This session is as it was.",
            ),
        ] {
            assert!(refused.to_string().contains(says), "{refused:?}");
        }
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
#[path = "sessionsaveas/tests.rs"]
mod tests;
