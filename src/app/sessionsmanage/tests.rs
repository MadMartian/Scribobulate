use super::*;
use crate::app::rebind::tests::elected;
use crate::app::sessionsmenu::{add_actions, refresh};
use crate::app::update::gtk_integration_tests::{joined, Manager, Rig};
use crate::testpump::{drain_for, until, Clock};
use sessions::messages::Tell;

/// Run `body` as an editor joined to a stand-in Manager, whose session commands are on.
fn with_commands(case: &str, body: impl FnOnce(&Rig, &Manager)) {
    joined(case, |rig, manager| {
        add_actions(&rig.app);
        refresh(&rig.app);
        until(Clock::Worker, "the commands", || {
            rig.app.is_action_enabled(MANAGE)
        });
        TEST_LIMIT.set(ANSWER_LIMIT);
        forget_the_wait();
        body(rig, manager);
        forget_the_wait();
    });
}

fn asked(manager: &Manager) -> usize {
    let heard = manager.heard();
    heard
        .iter()
        .filter(|said| matches!(said, Say::Manage(_)))
        .count()
}

const NO_ANSWER: &str = "window did not open";

/// TDD 33.10. Mutations: asked once only; the answer not waited for; a wait that goes on
/// after the answer; a window that cannot be shown passed over in silence.
#[gtktest::test]
fn manage_asks_the_manager_for_its_window_each_time() {
    with_commands("manage.asks", |rig, manager| {
        for times in 1..=2 {
            rig.app.activate_action(MANAGE, None);
            until(Clock::Worker, "the request", || asked(manager) == times);
            manager.tells(Tell::Window(true));
            until(Clock::Worker, "the answer", || {
                ASKED.with_borrow(Option::is_none)
            });
        }
        rig.app.activate_action(MANAGE, None);
        manager.tells(Tell::Window(false));
        until(Clock::Worker, "it to be said", || {
            rig.status_holds("window could not be opened")
        });
        assert!(!rig.status_holds(NO_ANSWER));
    });
}

/// TDD 33.10: a Manager from before it had a window drops the request. Mutation: waited for
/// for ever.
#[gtktest::test]
fn a_manager_that_does_not_answer_is_said() {
    with_commands("manage.silent", |rig, manager| {
        TEST_LIMIT.set(Duration::from_millis(200));
        rig.app.activate_action(MANAGE, None);
        until(Clock::Worker, "it to be said", || {
            rig.status_holds(NO_ANSWER)
        });
        assert_eq!(asked(manager), 1);
    });
}

/// TDD 33.10. Mutation: left on where the other session commands are off.
#[gtktest::test]
fn an_editor_without_its_manager_cannot_manage() {
    with_commands("manage.gone", |rig, manager| {
        manager.tells(Tell::Window(true));
        drain_for(Clock::Worker, Duration::from_millis(50));
        manager.drops_the_connection();
        until(Clock::Worker, "the Manager to be given up", || {
            !rig.app.is_action_enabled(MANAGE)
        });
    });
}

/// TDD 33.11: the Manager's request reaches `rebind::rename_session`, and a refusal reaches
/// the Manager. Mutations: the request dropped; the refusal kept to the log.
#[gtktest::test]
fn a_rename_that_is_refused_is_told_to_the_manager() {
    with_commands("manage.rename", |rig, manager| {
        elected(&rig.app);
        // This is the everyday session, which has no name to change.
        manager.tells(Tell::Rename {
            before: Moment::now().plus(Duration::from_secs(60)),
            to: SessionName::parse("Pets").unwrap(),
        });
        until(Clock::Worker, "the refusal", || {
            let heard = manager.heard();
            heard.iter().any(|said| matches!(said, Say::NotRenamed(_)))
        });
    });
}
