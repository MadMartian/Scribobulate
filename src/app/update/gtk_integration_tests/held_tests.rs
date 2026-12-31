//! What waits behind another notice, and what is heard from a Manager at other times.

use super::*;

/// Put up the notice of a failed update, behind which news waits.
fn tell_of_a_failure(rig: &Rig) {
    let why = "it was in use".to_owned();
    say(&rig.app, Notice::NotUpdated { version: None, why });
}

/// Until all that was told has been dealt with.
fn let_it_be_heard() {
    crate::testpump::drain_for(Clock::Worker, Duration::from_millis(300));
}

fn is_failure(notice: Option<Notice>) -> bool {
    matches!(notice, Some(Notice::NotUpdated { .. }))
}

/// Dismiss the failure, and let what waited behind it come.
fn dismiss_the_failure(rig: &Rig) {
    assert!(is_failure(rig.notice()), "{:?}", rig.notice());
    rig.click_anywhere("Dismiss");
    let_it_be_heard();
}

/// TDD 32.4. Mutation: a held question never released.
#[gtktest::test]
fn a_held_question_follows_the_failure() {
    joined("update.held.question", |rig, manager| {
        manager.tells(Tell::Automatic(Consent::Unasked));
        tell_of_a_failure(rig);
        manager.tells(Tell::Notice(Told::Question));
        let_it_be_heard();
        dismiss_the_failure(rig);
        rig.shows("the question", |n| n == Some(Notice::Question));
    });
}

/// TDD 32.2. Mutation: put although another session has answered it.
#[gtktest::test]
fn a_held_question_answered_elsewhere_is_not_put() {
    joined("update.held.elsewhere", |rig, manager| {
        manager.tells(Tell::Automatic(Consent::Unasked));
        tell_of_a_failure(rig);
        manager.tells(Tell::Notice(Told::Question));
        manager.tells(Tell::Automatic(Consent::On));
        let_it_be_heard();
        dismiss_the_failure(rig);
        assert_eq!(rig.notice(), None);
    });
}

/// TDD 32.2. Mutation: put although answered on the menu.
#[gtktest::test]
fn a_held_question_answered_on_the_menu_is_not_put() {
    joined("update.held.menu", |rig, manager| {
        manager.tells(Tell::Automatic(Consent::Unasked));
        tell_of_a_failure(rig);
        manager.tells(Tell::Notice(Told::Question));
        let_it_be_heard();
        rig.app.activate_action(AUTOMATIC, None);
        dismiss_the_failure(rig);
        assert_eq!(rig.notice(), None);
    });
}

/// TDD 32.6. Mutation: held news shown although withdrawn.
#[gtktest::test]
fn held_news_that_is_withdrawn_is_not_shown() {
    joined("update.held.withdrawn", |rig, manager| {
        tell_of_a_failure(rig);
        manager.tells(Tell::Notice(Told::Available(NEW)));
        let_it_be_heard();
        assert!(BEHIND.with_borrow(|b| b.news.is_some()), "the control");
        manager.tells(Tell::Withdraw(NEW));
        let_it_be_heard();
        dismiss_the_failure(rig);
        assert_eq!(rig.notice(), None);
    });
}

/// TDD 32.4. Mutations: news kept past a no given here; past one given in another session.
#[gtktest::test]
fn turning_checks_off_drops_held_news() {
    joined("update.held.off", |rig, manager| {
        let off_here = || rig.app.activate_action(AUTOMATIC, None);
        let off_elsewhere = || manager.tells(Tell::Automatic(Consent::Off));
        let offs: [&dyn Fn(); 2] = [&off_here, &off_elsewhere];
        for off in offs {
            manager.tells(Tell::Automatic(Consent::On));
            until(Clock::Worker, "the tick", || is_automatic(&rig.app));
            tell_of_a_failure(rig);
            manager.tells(Tell::Notice(Told::Available(NEW)));
            let_it_be_heard();
            assert!(BEHIND.with_borrow(|b| b.news.is_some()), "the control");
            off();
            let_it_be_heard();
            dismiss_the_failure(rig);
            assert_eq!(rig.notice(), None);
        }
    });
}

/// TDD 32.4. Mutations: held news shown again after the reader has seen and dismissed that
/// version; kept past an answer that there is nothing newer.
#[gtktest::test]
fn held_news_answered_by_a_check_is_not_shown_again() {
    joined("update.held.checked", |rig, manager| {
        tell_of_a_failure(rig);
        manager.tells(Tell::Notice(Told::Available(NEW)));
        let_it_be_heard();
        rig.check();
        manager.tells(Tell::Notice(Told::Available(NEW)));
        rig.shows("the news", is_available);
        rig.click_anywhere("Dismiss");
        let_it_be_heard();
        assert_eq!(rig.notice(), None);

        tell_of_a_failure(rig);
        manager.tells(Tell::Notice(Told::Available(NEW)));
        let_it_be_heard();
        rig.check();
        manager.tells(Tell::Notice(Told::UpToDate(own())));
        rig.says("latest version");
        let_it_be_heard();
        assert_eq!(rig.notice(), None);
    });
}

/// TDD 32.8. Mutation: a held failure of a check never said.
#[gtktest::test]
fn a_held_quiet_failure_is_said_after() {
    joined("update.held.quiet", |rig, manager| {
        manager.tells(Tell::Automatic(Consent::On));
        tell_of_a_failure(rig);
        manager.tells(Tell::CheckFailedQuietly(Reason::GithubError(503)));
        let_it_be_heard();
        crate::winstate::chrome(&rig.window)
            .unwrap()
            .retract_info_notices();
        rig.click_anywhere("Dismiss");
        rig.says("503");
    });
}

/// TDD 32.7. Mutation: the answer to the reader held as news is.
#[gtktest::test]
fn an_answer_the_reader_asked_for_replaces_the_failure() {
    joined("update.held.asked", |rig, manager| {
        tell_of_a_failure(rig);
        rig.check();
        manager.tells(Tell::Notice(Told::Available(NEW)));
        rig.shows("the news", is_available);
    });
}

/// Mutation: nothing released when the failure goes with its window.
#[gtktest::test]
fn the_failure_going_with_its_window_lets_news_through() {
    joined("update.held.window", |rig, manager| {
        let other = crate::window::new_window(&rig.app, "other", "body\n", None);
        let notice = Notice::NotUpdated {
            version: None,
            why: "it was in use".to_owned(),
        };
        // With no watch on its going but the window's.
        crate::window::show_update_notice(&rig.app, &rig.window, notice, |_| {});
        manager.tells(Tell::Notice(Told::Available(NEW)));
        let_it_be_heard();
        rig.window.close();
        until(Clock::Worker, "the news in the other", || {
            let chrome = crate::winstate::chrome(&other).unwrap();
            is_available(chrome.update_toast.notice())
        });
    });
}

/// Mutation: what waits behind released over the notice that replaced the failure.
#[gtktest::test]
fn what_is_held_waits_for_the_next_notice_too() {
    joined("update.held.next", |rig, manager| {
        manager.tells(Tell::Automatic(Consent::Unasked));
        tell_of_a_failure(rig);
        manager.tells(Tell::Notice(Told::Question));
        let_it_be_heard();
        rig.check();
        let failed = Told::CheckFailed(Reason::Unreachable);
        manager.tells(Tell::Notice(failed));
        rig.shows("the answer", |n| matches!(n, Some(Notice::Failed { .. })));
        let_it_be_heard();
        assert!(matches!(rig.notice(), Some(Notice::Failed { .. })));
        rig.click_anywhere("Dismiss");
        rig.shows("the question", |n| n == Some(Notice::Question));
    });
}

/// TDD 32.6, 32.3, 32.14. What happens while the disk is looked at: told directly, so that
/// no turn of the main loop lets the look end first. Mutations: show what was withdrawn
/// meanwhile, or what checks were turned off for; put the news over an update begun; drop
/// the answer a reader waits for.
#[gtktest::test]
fn what_happens_during_the_disk_look_is_heeded() {
    joined("update.looking", |rig, _manager| {
        let news = Tell::Notice(Told::Available(NEW));
        let off = || choose(&rig.app, false);
        let withdrawn = || told(&rig.app, Tell::Withdraw(NEW));
        let off_elsewhere = || {
            told(&rig.app, Tell::Automatic(Consent::On));
            told(&rig.app, Tell::Automatic(Consent::Off));
        };
        let gone: [&dyn Fn(); 3] = [&off, &withdrawn, &off_elsewhere];
        for meanwhile in gone {
            told(&rig.app, news);
            meanwhile();
            let_it_be_heard();
            assert_eq!(rig.notice(), None);
        }

        rig.check();
        told(&rig.app, news);
        withdrawn();
        rig.shows("the answer all the same", is_available);
        rig.click_anywhere("Dismiss");

        told(&rig.app, news);
        told(&rig.app, Tell::Notice(Told::Preparing(NEW)));
        let_it_be_heard();
        assert!(is_updating(rig.notice()), "{:?}", rig.notice());
    });
}

fn is_updating(notice: Option<Notice>) -> bool {
    matches!(notice, Some(Notice::Updating { .. }))
}

/// TDD 32.7, 32.14. An answer that comes after an update has begun leaves its notice, which
/// has the Cancel button. Mutations: take it down with older notices; put a failure in its
/// place.
#[gtktest::test]
fn no_answer_to_a_check_takes_the_place_of_an_update_under_way() {
    joined("update.underway", |rig, manager| {
        TEST_LIMIT.set(Some(Duration::from_secs(2)));
        let begun = || {
            rig.check();
            manager.tells(Tell::Notice(Told::Preparing(NEW)));
            rig.shows("the update", is_updating);
            let chrome = crate::winstate::chrome(&rig.window).unwrap();
            chrome.retract_info_notices();
        };
        let failed = Told::CheckFailed(Reason::GithubError(503));
        let answers = [
            (Some(Told::UpToDate(own())), "latest version"),
            (Some(Told::NoneKnown(None)), "No version newer"),
            (Some(failed), "503"),
            (None, "did not answer"),
        ];
        for (answer, words) in answers {
            begun();
            if let Some(answer) = answer {
                manager.tells(Tell::Notice(answer));
            }
            rig.says(words);
            assert!(is_updating(rig.notice()), "{words}: {:?}", rig.notice());
            updateclose::over();
        }
    });
}

/// Mutation: the greeting's rule kept for a later answer.
#[gtktest::test]
fn a_later_answer_of_another_session_moves_the_menu() {
    joined("update.later", |rig, manager| {
        manager.tells(Tell::Automatic(Consent::On));
        until(Clock::Worker, "the tick", || is_automatic(&rig.app));
        rig.app.activate_action(AUTOMATIC, None);
        assert!(!is_automatic(&rig.app));
        manager.tells(Tell::Automatic(Consent::On));
        until(Clock::Worker, "the tick again", || is_automatic(&rig.app));
    });
}

/// Mutations: a separate copy's skip let go by another version's withdrawal, or its
/// connection ended by the join itself; kept past the Manager going.
#[gtktest::test]
fn a_skip_waits_for_its_own_version_and_ends_with_the_manager() {
    let flags = gtk::gio::ApplicationFlags::NON_UNIQUE;
    launched("update.skip.separate", flags, |rig| {
        managerlink::this_is_a_separate_copy();
        begin(&rig.app);
        let manager = Manager::listening();
        tell_manager(Say::Skip(NEW));
        manager.hears(Say::Skip(NEW), 1);
        manager.tells(Tell::Withdraw(messages::Version { patch: 1, ..NEW }));
        let_it_be_heard();
        assert!(managerlink::is_skipping_for_test());
        manager.drops_the_connection();
        until(Clock::Worker, "it to be let go", || {
            !managerlink::is_skipping_for_test()
        });
    });
}

/// Mutation: news shown with the reader's wait left pending.
#[gtktest::test]
fn news_nobody_waited_for_ends_the_wait() {
    joined("update.waitover", |rig, manager| {
        rig.check();
        manager.tells(Tell::Notice(Told::Available(NEW)));
        rig.shows("the news", is_available);
        assert!(!is_waiting());
    });
}

/// TDD 32.7. Mutation: a check asked for before a Manager was joined never passed on, so
/// that its reader waits out the limit for nothing.
#[gtktest::test]
fn a_check_asked_for_before_the_join_is_made_at_it() {
    rig("update.checkfirst", |rig| {
        begin(&rig.app);
        rig.check();
        assert!(is_waiting() && !managerlink::is_joined(), "the control");
        let manager = Manager::listening();
        manager.hears(Say::Check, 1);
    });
}

/// TDD 33.18: the 30 seconds are for joining a Manager. One that was joined, said nothing
/// (it was held up) and went after a minute is followed by another. Mutation: the limit of the
/// first join left standing, so that the editor gives up at the first try after it.
#[gtktest::test]
fn a_manager_that_goes_after_a_long_silence_is_joined_again() {
    joined("update.longsilence", |_rig, manager| {
        // As if the limit of the join that worked had passed since.
        managerlink::give_up_for_test();
        manager.drops_the_connection();
        crate::testpump::drain_for(Clock::Worker, Duration::from_secs(2));
        let gave_up = gtk::Window::list_toplevels()
            .into_iter()
            .filter_map(|window| window.downcast::<gtk::MessageDialog>().ok())
            .find(WidgetExt::is_visible);
        if let Some(dialog) = &gave_up {
            dialog.destroy();
        }
        assert!(gave_up.is_none(), "it gave up without trying for another");
        assert_eq!(manager.joined().len(), 2);
    });
}
