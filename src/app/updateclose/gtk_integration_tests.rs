//! The questions, the quit and the notices of an update, against a stand-in for the session
//! manager. What the Manager decides is tested in its own crate.

use super::super::update::gtk_integration_tests::{find_button, joined, Manager, Rig, NEW};
use super::super::update::{AUTOMATIC, CHECK};
use super::*;
use crate::testpump::{drain_for, until, Clock};
use gtk::ApplicationWindow;
use messages::{Notice as Told, Tell};
use updater::platform::update::testing::StandIn;

/// A test's application, joined to a Manager that updates to [`NEW`].
struct Updating<'a> {
    rig: &'a Rig,
    manager: &'a Manager,
    stand_in: StandIn,
}

fn updating(name: &str, test: impl FnOnce(&Updating)) {
    joined(name, |rig, manager| {
        // Whatever an earlier test left.
        reset_for_test();
        go_on();
        over();
        let stand_in = StandIn::new();
        let _in_force = stand_in.in_force();
        let _ends = EndsWithNothingAsked;
        test(&Updating {
            rig,
            manager,
            stand_in: stand_in.clone(),
        });
    });
}

struct EndsWithNothingAsked;

impl Drop for EndsWithNothingAsked {
    fn drop(&mut self) {
        reset_for_test();
        go_on();
        over();
    }
}

impl Updating<'_> {
    /// Choose Update and Restart where it is offered, and hear the Manager get ready.
    fn starts(&self) {
        self.offers();
        self.rig.click_anywhere("Update and Restart");
        self.manager.hears(Say::Update(NEW), 1);
        self.manager.tells(Tell::Notice(Told::Preparing(NEW)));
        until(Clock::Worker, "the step", || {
            self.shows_step(Step::Preparing)
        });
    }

    fn offers(&self) {
        self.manager.tells(Tell::Notice(Told::Updatable {
            version: NEW,
            size: 1,
        }));
        self.rig.shows("the offer", |notice| {
            matches!(notice, Some(Notice::Updatable { .. }))
        });
    }

    fn shows_step(&self, wanted: Step) -> bool {
        matches!(self.rig.notice(), Some(Notice::Updating { step, .. }) if step == wanted)
    }

    /// `ask-unsaved`, acknowledged at once.
    fn asked(&self) {
        self.manager.tells(Tell::AskUnsaved);
        self.manager.hears(Say::Asking, 1);
    }

    fn is_ready(&self) {
        self.manager.hears(Say::Ready, 1);
    }

    fn told_to_close(&self) {
        self.manager.tells(Tell::Close);
    }

    fn is_refused(&self) {
        self.manager.hears(Say::NotClosing, 1);
    }

    /// The Manager calls it off, as it does once this editor has refused.
    fn goes_on(&self) {
        self.manager.tells(Tell::GoOn);
        until(Clock::Worker, "it to be heard", || {
            PART.with_borrow(|part| !matches!(part, Part::Asked(_) | Part::Closing(_)))
        });
    }

    /// A further window, whose document has unsaved changes if `edited`.
    fn window(&self, edited: bool) -> ApplicationWindow {
        let window = crate::window::new_window(&self.rig.app, "more", "text\n", None);
        if edited {
            let tab = crate::winstate::state(&window).unwrap();
            tab.editor_buf.set_text("edited\n");
        }
        window
    }

    fn answers(&self, answer: gtk::ResponseType) {
        until(Clock::Worker, "a question", || prompt().is_some());
        prompt().unwrap().response(answer);
    }

    /// The application ends for the update, its windows as they are.
    fn ends(&self) {
        until(Clock::Worker, "the end", || {
            PART.with_borrow(|part| matches!(part, Part::Ending(_)))
        });
    }

    fn nothing_said_but(&self, expected: &[Say]) {
        let said = self.manager.heard();
        assert_eq!(said, expected);
    }
}

fn prompt() -> Option<gtk::MessageDialog> {
    gtk::Window::list_toplevels()
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::MessageDialog>().ok())
        .find(WidgetExt::is_visible)
}

fn is_open(window: &ApplicationWindow) -> bool {
    window.application().is_some()
}

fn is_discarded(window: &ApplicationWindow) -> bool {
    crate::winstate::state(window).is_some_and(|tab| tab.text_is_discarded())
}

/// Long enough for a poll that would do the wrong thing to have done it.
fn wait_some_polls() {
    drain_for(Clock::Worker, POLL_INTERVAL * 4);
}

/// TDD 32.14, 32.15. Mutations: the click not passed on; a check that replaces the step;
/// Cancel not passed on.
#[gtktest::test]
fn an_update_under_way_is_shown_where_it_was_asked_for_and_can_be_cancelled() {
    updating("updating.shown", |updating| {
        updating.starts();
        updating.manager.tells(Tell::Notice(Told::Downloading {
            version: NEW,
            received: 1_000_000,
            size: 3_000_000,
        }));
        updating.rig.shows("the download", |notice| {
            notice.is_some_and(|n| n.text().contains("1 of 3 MB"))
        });
        assert!(updating.rig.status().contains("98.0.0"));
        updating.rig.app.activate_action(CHECK, None);
        assert!(
            matches!(updating.rig.notice(), Some(Notice::Updating { .. })),
            "a check asked for meanwhile is answered by it"
        );
        updating.rig.click_anywhere("Cancel");
        updating.manager.hears(Say::Cancel, 1);
        updating.manager.tells(Tell::GoOn);
        updating.offers();
        assert!(!is_underway());
        updating.nothing_said_but(&[Say::Update(NEW), Say::Cancel]);
    });
}

/// TDD 32.33. Mutations: close on `ask-unsaved`; `ready` before the acknowledgement; the
/// right to come to the front not passed on by every session as it agrees, though it may be in
/// front for having asked, or not as it closes.
#[gtktest::test]
fn a_session_closes_only_when_it_is_told_to() {
    for (name, clicked) in [("updating.whole", true), ("updating.wholeelsewhere", false)] {
        updating(name, |updating| {
            if clicked {
                updating.starts();
            }
            updating.asked();
            updating.is_ready();
            wait_some_polls();
            assert!(
                is_open(&updating.rig.window),
                "asked, and not told to close"
            );
            // As it agrees, for the next one's question.
            assert_eq!(updating.stand_in.fronted(), 1);
            updating.told_to_close();
            updating.ends();
            assert_eq!(crate::session::load().windows.len(), 1, "to come back to");
            assert_eq!(updating.stand_in.fronted(), 2);
            // Its end is the Manager's doing, and no quit of its reader's.
            departed(false);
            wait_some_polls();
            let said = updating.manager.heard();
            assert_eq!(said[said.len() - 2..], [Say::Asking, Say::Ready]);
        });
    }
}

/// TDD 33.11a: a session a separate copy works in is not asked about for a delete, which could
/// not be made; an update asks it as ever. Mutations: asked all the same; an update refused.
#[gtktest::test]
fn a_session_a_separate_copy_works_in_is_not_closed_to_be_deleted() {
    updating("updating.shared", |updating| {
        let folder = crate::session::state_directory().unwrap();
        let lent = sessions::lock::open_lent_lock(&folder).unwrap();
        assert!(sessions::lock::lock_alone(&lent).unwrap(), "precondition");
        updating.window(true);
        updating.manager.tells(Tell::AskToDelete);
        updating.manager.hears(Say::Shared, 1);
        assert!(prompt().is_none() && !has_a_part());
        updating.asked();
        updating.answers(gtk::ResponseType::Cancel);
        updating.is_refused();
        updating.goes_on();
        lent.unlock().unwrap();
        updating.manager.tells(Tell::AskToDelete);
        updating.manager.hears(Say::Asking, 2);
        updating.answers(gtk::ResponseType::Cancel);
        updating.manager.hears(Say::NotClosing, 2);
        updating.goes_on();
    });
}

/// TDD 32.15: one Cancel and everything is as it was. Mutations: quit without asking first;
/// keep the discards of the windows already asked about; a refusal not said.
#[gtktest::test]
fn a_refused_question_leaves_every_window_and_every_change() {
    updating("updating.refused", |updating| {
        let (clean, one, two) = (
            updating.window(false),
            updating.window(true),
            updating.window(true),
        );
        updating.asked();
        updating.answers(gtk::ResponseType::Reject);
        until(Clock::Worker, "the second question", || prompt().is_some());
        assert!(is_discarded(&one) != is_discarded(&two), "the control");
        updating.answers(gtk::ResponseType::Cancel);
        updating.is_refused();
        for window in [&updating.rig.window, &clean, &one, &two] {
            assert!(is_open(window) && !is_discarded(window));
        }
        assert!(prompt().is_none());
        updating.nothing_said_but(&[Say::Asking, Say::NotClosing]);

        // And the windows can be closed as ever.
        updating.goes_on();
        crate::window::quit_all_windows(&updating.rig.app);
        assert!(!is_open(&clean) && is_open(&one) && is_open(&two));
        updating.answers(gtk::ResponseType::Reject);
        updating.answers(gtk::ResponseType::Reject);
        assert!(!is_open(&one) && !is_open(&two));
    });
}

/// TDD 32.15: what the reader gave up is not asked about again, and holds nothing open.
/// Mutation: in the close-request handler, ask about a tab whose text is discarded.
#[gtktest::test]
fn a_discarded_document_does_not_keep_the_application_open() {
    updating("updating.discarded", |updating| {
        updating.window(true);
        updating.asked();
        updating.answers(gtk::ResponseType::Reject);
        updating.is_ready();
        updating.told_to_close();
        updating.ends();
        assert!(prompt().is_none());
    });
}

/// TDD 32.33: nothing to cancel once the sessions close. Mutation: the notice brought up to
/// date where it stands, its button with it.
#[gtktest::test]
fn cancel_is_gone_once_the_sessions_close() {
    updating("updating.leaving", |updating| {
        updating.starts();
        let root = || {
            let chrome = crate::winstate::chrome(&updating.rig.window).unwrap();
            chrome.update_toast.widget_for_test().clone().upcast()
        };
        assert!(find_button(&root(), "Cancel").is_some(), "the control");
        updating.manager.tells(Tell::Notice(Told::Leaving(NEW)));
        until(Clock::Worker, "the step", || {
            updating.shows_step(Step::Leaving)
        });
        assert!(find_button(&root(), "Cancel").is_none());
    });
}

/// TDD 33.22: offered and told as closing, to the same end. Mutations: the Manager's word
/// taken for the restarting kind, at the offer or the last step; the answer not passed on.
#[gtktest::test]
fn an_update_that_starts_nothing_is_offered_and_told_as_that() {
    updating("updating.toclose", |updating| {
        updating.manager.tells(Tell::Notice(Told::UpdatableToClose {
            version: NEW,
            size: 1,
        }));
        updating.rig.shows("the offer", |notice| {
            matches!(notice, Some(Notice::UpdatableToClose { .. }))
        });
        updating.rig.click_anywhere("Update and Close");
        updating.manager.hears(Say::Update(NEW), 1);
        updating.manager.tells(Tell::Notice(Told::Preparing(NEW)));
        updating
            .manager
            .tells(Tell::Notice(Told::LeavingToClose(NEW)));
        until(Clock::Worker, "the step", || {
            updating.shows_step(Step::LeavingToClose)
        });
    });
}

/// TDD 32.33: called off by another session while this one's reader is asked. Mutation:
/// leave the question up, whose answer would then count.
#[gtktest::test]
fn an_update_called_off_elsewhere_takes_the_question_down() {
    updating("updating.elsewhere", |updating| {
        let edited = updating.window(true);
        updating.asked();
        until(Clock::Worker, "a question", || prompt().is_some());
        updating.goes_on();
        assert!(prompt().is_none());
        assert!(is_open(&edited) && is_open(&updating.rig.window));
        updating.nothing_said_but(&[Say::Asking]);
        edited.close();
        updating.answers(gtk::ResponseType::Reject);
        assert!(!is_open(&edited), "it can be closed as ever");
    });
}

/// What each recovery copy on disk holds, sorted.
fn recovery_texts() -> Vec<String> {
    let directory = crate::swapfile::swap_directory().unwrap();
    let mut texts: Vec<String> = std::fs::read_dir(directory)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|file| file.extension().is_some_and(|e| e == "swap"))
        .map(|file| {
            crate::swapfile::decode(&std::fs::read(file).unwrap())
                .unwrap()
                .1
        })
        .collect();
    texts.sort();
    texts
}

fn updates_are_on(updating: &Updating) -> bool {
    let app = &updating.rig.app;
    app.is_action_enabled(CHECK) || app.is_action_enabled(AUTOMATIC)
}

/// The Manager's connection ends, and the editor goes on without one.
fn loses_the_manager(updating: &Updating) {
    updating.manager.drops_the_connection();
    heard_the_loss(updating);
}

/// The commands alone do not say: a frozen session has them off already.
fn heard_the_loss(updating: &Updating) {
    until(Clock::Worker, "the loss", managerlink::is_over);
    // Queued behind the word of it, and as low.
    let is_past = std::rc::Rc::new(Cell::new(false));
    let was = std::rc::Rc::clone(&is_past);
    glib::idle_add_local_once(move || was.set(true));
    until(Clock::Worker, "it to be acted on", || is_past.get());
    assert!(!updates_are_on(updating));
}

/// TDD 33.18, 32.15: the Manager gone while an update is under way thaws the session and gives
/// back what was discarded; no window closes and nothing is asked. Mutations: the editor
/// ended; the session left frozen; the discards left standing; the actions turned off ahead
/// of the thaw, which turns them on again.
#[gtktest::test]
fn a_manager_that_goes_mid_update_gives_the_session_back() {
    updating("updating.lost", |updating| {
        updating.starts();
        let given_up = updating.window(true);
        updating.asked();
        updating.answers(gtk::ResponseType::Reject);
        updating.is_ready();
        assert!(is_discarded(&given_up), "the control");
        assert!(!takes_input(&updating.rig.window), "the control");
        loses_the_manager(updating);
        assert!(takes_input(&updating.rig.window) && takes_input(&given_up));
        assert!(is_open(&updating.rig.window) && is_open(&given_up));
        assert!(!is_discarded(&given_up) && prompt().is_none());
        assert!(!is_underway() && PART.with_borrow(|part| matches!(part, Part::Idle)));
        let notices = super::super::update::notices_for_test(&updating.rig.app);
        assert!(
            matches!(notices[..], [Notice::NotUpdated { .. }]),
            "{notices:?}"
        );

        // And the reader's own quit asks as ever.
        crate::window::quit_all_windows(&updating.rig.app);
        updating.answers(gtk::ResponseType::Cancel);
        assert!(is_open(&given_up));
    });
}

/// TDD 33.18: the reader waits for the answer to "Update and Restart". Mutation: told nothing.
#[gtktest::test]
fn an_update_just_chosen_is_said_not_to_be_made_when_the_manager_goes() {
    updating("updating.lostclick", |updating| {
        updating.offers();
        updating.rig.click_anywhere("Update and Restart");
        updating.manager.hears(Say::Update(NEW), 1);
        loses_the_manager(updating);
        updating.rig.shows("that it was not made", |notice| {
            matches!(notice, Some(Notice::NotUpdated { .. }))
        });
    });
}

/// TDD 33.18: a question of the update up, and its refusal: neither stays, and no `go-on` is
/// waited for. Mutations: the question left up; the session left refused.
#[gtktest::test]
fn a_manager_that_goes_leaves_no_question_and_no_refusal() {
    updating("updating.lostasking", |updating| {
        let edited = updating.window(true);
        updating.asked();
        until(Clock::Worker, "a question", || prompt().is_some());
        loses_the_manager(updating);
        assert!(prompt().is_none() && is_open(&edited));
    });
    updating("updating.lostrefused", |updating| {
        updating.starts();
        updating.window(true);
        updating.asked();
        updating.answers(gtk::ResponseType::Cancel);
        updating.is_refused();
        loses_the_manager(updating);
        assert!(PART.with_borrow(|part| matches!(part, Part::Idle)) && !is_underway());
        let notices = super::super::update::notices_for_test(&updating.rig.app);
        assert!(
            matches!(notices[..], [Notice::NotUpdated { .. }]),
            "{notices:?}"
        );
    });
}

/// TDD 33.18: the reader's quit goes on asking, and its Cancel leaves a thawed session.
/// Mutations: its question taken down; the session left as one quitting for an update.
#[gtktest::test]
fn a_quit_under_way_goes_on_asking_when_the_manager_goes() {
    updating("updating.lostquit", |updating| {
        let edited = updating.window(true);
        updating.asked();
        updating.answers(gtk::ResponseType::Reject);
        updating.is_ready();
        crate::window::quit_all_windows(&updating.rig.app);
        until(Clock::Worker, "its question", || prompt().is_some());
        loses_the_manager(updating);
        assert!(prompt().is_some());
        assert!(PART.with_borrow(|part| matches!(part, Part::Idle)));
        updating.answers(gtk::ResponseType::Cancel);
        assert!(is_open(&edited) && takes_input(&edited) && !is_discarded(&edited));
    });
}

/// TDD 33.18: told to close and not yet ended, the session does not end for a Manager that
/// has gone. Mutation: that state passed over.
#[gtktest::test]
fn a_close_not_yet_acted_on_is_called_off_when_the_manager_goes() {
    updating("updating.lostclosing", |updating| {
        let edited = updating.window(true);
        updating.asked();
        updating.answers(gtk::ResponseType::Reject);
        updating.is_ready();
        // In one turn, ahead of the poll that would end it.
        close();
        assert!(
            PART.with_borrow(|part| matches!(part, Part::Closing(_))),
            "the control"
        );
        manager_gone();
        wait_some_polls();
        assert!(is_open(&edited) && takes_input(&edited) && !is_discarded(&edited));
    });
}

/// TDD 32.17: chosen while no Manager can be reached. Mutations: nothing said; the session
/// left as one whose update is under way.
#[gtktest::test]
fn an_update_chosen_with_no_manager_there_is_said_not_to_be_made() {
    updating("updating.unreached", |updating| {
        updating.offers();
        managerlink::reset_for_test();
        updating.rig.click_anywhere("Update and Restart");
        updating.rig.shows("that it was not made", |notice| {
            matches!(notice, Some(Notice::NotUpdated { .. }))
        });
        assert!(!is_underway() && !CLICKED.get());
        updating.nothing_said_but(&[]);
    });
}

/// TDD 32.16, 32.17. Mutations: the end of an update not said, or the session left as one
/// whose update is under way, which answers every check with its last step.
#[gtktest::test]
fn how_an_update_ended_is_said_where_it_was_chosen_and_ends_it_there() {
    type Said = fn(&Notice) -> bool;
    let ends: [(&str, Told, Said); 2] = [
        (
            "updating.saidwhy",
            Told::NotUpdated {
                version: Some(NEW),
                why: Reason::Refused,
            },
            |n| matches!(n, Notice::NotUpdated { version: Some(_), why } if *why == reason_text(Reason::Refused)),
        ),
        ("updating.saidinstalled", Told::Installed(NEW), |n| {
            matches!(n, Notice::AlreadyInstalled { .. })
        }),
    ];
    for (name, told, is_it) in ends {
        updating(name, |updating| {
            updating.starts();
            assert!(is_underway(), "the control");
            updating.manager.tells(Tell::Notice(told));
            updating
                .rig
                .shows(name, |notice| notice.as_ref().is_some_and(is_it));
            assert!(!is_underway() && !CLICKED.get());
        });
    }
}

/// TDD 32.33: a session its reader quits while others are still asked is simply closed. The
/// quit takes its `ready` back first, so that none closes while it asks.
/// Mutations: the quit ignored until every session has answered; `asking` not said again.
#[gtktest::test]
fn a_session_that_is_ready_can_be_quit() {
    updating("updating.quitready", |updating| {
        updating.asked();
        updating.is_ready();
        crate::window::quit_all_windows(&updating.rig.app);
        until(Clock::Worker, "the window to close", || {
            !is_open(&updating.rig.window)
        });
        departed(false);
        updating.manager.hears(Say::Quitting, 1);
        let said = [Say::Asking, Say::Ready, Say::Asking, Say::Quitting];
        updating.nothing_said_but(&said);
    });
}

/// TDD 22.21, 32.15: a sign-out that is only announced may be called off, and the update the
/// reader then answers for goes on. Mutation: `not-closing` said at `query-end`.
#[gtktest::test]
fn a_sign_out_only_announced_leaves_the_update_to_go_on() {
    updating("updating.calledoff", |updating| {
        crate::window::wire_system_close(&updating.rig.app);
        updating.window(true);
        updating.asked();
        until(Clock::Worker, "a question", || prompt().is_some());
        updating.rig.app.emit_by_name::<()>("query-end", &[]);
        updating.answers(gtk::ResponseType::Reject);
        updating.is_ready();
        updating.nothing_said_but(&[Say::Asking, Say::Ready]);
        updating.told_to_close();
        updating.ends();
    });
}

/// TDD 32.17. The save goes through, and asks nothing further of a reader who is no longer
/// leaving. Mutation: `confirm_next_tab` without its look at `is_off`.
#[gtktest::test]
fn an_update_called_off_during_a_save_leads_to_no_further_question() {
    updating("updating.saving", |updating| {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("titled.md");
        std::fs::write(&file, "text\n").unwrap();
        let window = updating.window(true);
        let tab = crate::window::create_tab_in_window(&window, "text\n", Some(&file), false, true)
            .and_then(crate::winstate::tab_by_id)
            .expect("a second tab, asked about first");
        tab.editor_buf.set_text("saved\n");
        updating.asked();
        until(Clock::Worker, "a question", || prompt().is_some());
        let slow = crate::docio::slow_io(Duration::from_millis(500));
        updating.answers(gtk::ResponseType::Accept);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "text\n");
        updating.goes_on();
        until(Clock::Worker, "the save", || {
            std::fs::read_to_string(&file).is_ok_and(|text| text == "saved\n") && !tab.is_dirty()
        });
        drop(slow);
        wait_some_polls();
        assert!(prompt().is_none(), "about the other tab");
        assert!(is_open(&window));
    });
}

/// What a window with several unsaved documents is asked, answered in turn.
const MIXED: [gtk::ResponseType; 4] = [
    gtk::ResponseType::Reject,
    gtk::ResponseType::Accept,
    gtk::ResponseType::Reject,
    gtk::ResponseType::Accept,
];

/// Two windows, each with two edited files. The files, each with the text it was saved with.
fn four_edited_files(
    updating: &Updating,
    dir: &std::path::Path,
) -> (Vec<ApplicationWindow>, Vec<std::path::PathBuf>) {
    let mut files = Vec::new();
    let mut windows = Vec::new();
    for w in 0..2 {
        let window = updating.window(false);
        for t in 0..2 {
            let file = dir.join(format!("{w}{t}.md"));
            std::fs::write(&file, "as saved\n").unwrap();
            let tab = crate::window::create_tab_in_window(
                &window,
                "as saved\n",
                Some(&file),
                false,
                true,
            )
            .and_then(crate::winstate::tab_by_id)
            .unwrap();
            tab.editor_buf.set_text("edited\n");
            files.push(file);
        }
        windows.push(window);
    }
    (windows, files)
}

fn edited_files(files: &[std::path::PathBuf]) -> usize {
    let is_edited = |f: &&std::path::PathBuf| std::fs::read_to_string(f).unwrap() == "edited\n";
    files.iter().filter(is_edited).count()
}

/// Close `window` and expect the question. It is left answered with Cancel.
fn is_asked_about(updating: &Updating, window: &ApplicationWindow) {
    window.close();
    assert!(is_open(window), "closed without a question");
    assert!(prompt().is_some(), "no question");
    updating.answers(gtk::ResponseType::Cancel);
    assert!(is_open(window) && prompt().is_none());
}

/// TDD 32.15. Every answer that lets the application go leads to its end, whatever the
/// order. Mutation: look for unsaved text at the close, given up or not.
#[gtktest::test]
fn an_update_leaves_whatever_mixture_of_answers_it_was_given() {
    for (name, answers) in [
        ("updating.rejects", [gtk::ResponseType::Reject; 4]),
        ("updating.accepts", [gtk::ResponseType::Accept; 4]),
        ("updating.mixed", MIXED),
    ] {
        updating(name, |updating| {
            let dir = tempfile::tempdir().unwrap();
            let (windows, files) = four_edited_files(updating, dir.path());
            updating.asked();
            for answer in answers {
                updating.answers(answer);
            }
            updating.is_ready();
            assert!(windows.iter().all(is_open), "nothing closed yet");
            updating.told_to_close();
            updating.ends();
            assert!(prompt().is_none());
            assert!(!crate::session::is_frozen(), "a quit is still asking");
            let saved = answers.iter().filter(|a| **a == gtk::ResponseType::Accept);
            assert_eq!(edited_files(&files), saved.count());
        });
    }
}

/// TDD 32.15, 32.17. However an update is called off once answers were given, text that is
/// still unsaved is asked about again, by a close and by a quit. Mutations: keep a discard;
/// keep a mark on the window that it was answered for.
#[gtktest::test]
fn an_update_called_off_after_answers_forgets_them() {
    type Ends = fn(&Updating);
    let endings: [(&str, Ends); 2] = [
        ("updating.forgets.refused", |u| {
            u.answers(gtk::ResponseType::Cancel);
            u.is_refused();
        }),
        ("updating.forgets.goon", |u| u.goes_on()),
    ];
    for (name, ends) in endings {
        updating(name, |updating| {
            let dir = tempfile::tempdir().unwrap();
            let (windows, files) = four_edited_files(updating, dir.path());
            updating.asked();
            for _ in 0..3 {
                updating.answers(gtk::ResponseType::Reject);
            }
            until(Clock::Worker, "the last question", || prompt().is_some());
            ends(updating);
            assert!(prompt().is_none(), "{name}");
            assert!(!crate::session::is_frozen(), "{name}");
            for window in &windows {
                is_asked_about(updating, window);
            }
            crate::window::quit_all_windows(&updating.rig.app);
            assert!(windows.iter().all(is_open), "{name}: a quit closed one");
            for _ in 0..4 {
                updating.answers(gtk::ResponseType::Reject);
            }
            assert!(!windows.iter().any(is_open), "{name}");
            assert!(!crate::session::is_frozen(), "{name}");
            assert_eq!(edited_files(&files), 0);
        });
    }
}

/// TDD 32.15: at the close nothing is asked. What was discarded stays discarded, and what has
/// come to be unsaved since, a file another program deleted included, is kept. Mutations:
/// asked about at the close; the windows closed one by one; said to be the reader's quit;
/// the discards taken back by a `go-on` read after the end.
#[gtktest::test]
fn what_comes_to_be_unsaved_after_ready_is_kept_and_nothing_is_asked() {
    updating("updating.changed", |updating| {
        crate::window::testkit::keep_gtk_from_shutting_down(&updating.rig.app);
        let discarded = updating.window(true);
        updating.asked();
        updating.answers(gtk::ResponseType::Reject);
        updating.is_ready();
        let tab = crate::winstate::state(&updating.rig.window).unwrap();
        tab.backing_loss
            .set(Some(crate::winstate::BackingLoss::Deleted));
        updating.told_to_close();
        until(Clock::Worker, "the end", || {
            PART.with_borrow(|part| matches!(part, Part::Ending(_)))
        });
        assert!(prompt().is_none());
        assert_eq!(recovery_texts(), ["body\n"]);
        assert_eq!(crate::session::load().windows.len(), 2);
        // As read by an application already on its way out.
        go_on();
        assert!(is_discarded(&discarded));
        departed(false);
        updating.nothing_said_but(&[Say::Asking, Say::Ready]);
    });
}

/// TDD 32.15: an unsaved text that cannot be kept calls the update off. Mutations: ended all
/// the same; the discards left standing.
#[gtktest::test]
fn a_copy_that_cannot_be_written_at_the_close_is_a_refusal() {
    updating("updating.unkept", |updating| {
        let discarded = updating.window(true);
        updating.asked();
        updating.answers(gtk::ResponseType::Reject);
        updating.is_ready();
        cannot_keep(&updating.rig.window);
        updating.told_to_close();
        updating.is_refused();
        assert!(!PART.with_borrow(|part| matches!(part, Part::Ending(_))));
        assert!(is_open(&updating.rig.window) && !is_discarded(&discarded));
        assert!(takes_input(&updating.rig.window));
    });
}

/// TDD 32.15, 32.34: a session the system ends is not one its reader quit. Mutation: said.
#[gtktest::test]
fn an_end_for_the_system_is_not_said_to_be_a_quit() {
    updating("updating.sigterm", |updating| {
        crate::window::testkit::keep_gtk_from_shutting_down(&updating.rig.app);
        crate::window::close_for_the_system(&updating.rig.app);
        departed(false);
        wait_some_polls();
        updating.nothing_said_but(&[]);
    });
}

/// TDD 32.2: the question does not take the place of the update's notice. Mutation: held
/// back behind a failure only.
#[gtktest::test]
fn the_question_waits_while_an_update_is_under_way() {
    updating("updating.question", |updating| {
        updating.starts();
        updating.manager.tells(Tell::Notice(Told::Question));
        wait_some_polls();
        assert!(updating.shows_step(Step::Preparing));
        assert!(!updating.manager.heard().contains(&Say::QuestionSeen));
    });
}

/// Make the unsaved text of `window` one that no recovery copy can be written of.
fn cannot_keep(window: &ApplicationWindow) {
    let directory = crate::swapfile::swap_directory().unwrap();
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(directory.parent().unwrap()).unwrap();
    std::fs::write(&directory, "").unwrap();
    let tab = crate::winstate::state(window).unwrap();
    tab.editor_buf.set_text("cannot be kept\n");
}

/// TDD 7.4a, 32.15: a save that does not happen is a refusal, and the texts given up before
/// it are unsaved again.
#[gtktest::test]
fn a_failed_save_is_a_refusal() {
    updating("updating.unsaved", |updating| {
        let dir = tempfile::tempdir().unwrap();
        let (windows, files) = four_edited_files(updating, dir.path());
        updating.asked();
        updating.answers(gtk::ResponseType::Reject);
        until(Clock::Worker, "the next question", || prompt().is_some());
        // A folder where each file was cannot be written over.
        for file in &files {
            std::fs::remove_file(file).unwrap();
            std::fs::create_dir(file).unwrap();
        }
        updating.answers(gtk::ResponseType::Accept);
        updating.is_refused();
        assert!(!crate::session::is_frozen());
        assert!(windows.iter().all(is_open));
        if let Some(prompt) = prompt() {
            prompt.destroy();
        }
        for window in &windows {
            is_asked_about(updating, window);
        }
    });
}

/// TDD 7.4: the same answers to an ordinary quit, which shares the questions.
#[gtktest::test]
fn an_ordinary_quit_leaves_whatever_mixture_of_answers_it_was_given() {
    updating("updating.ordinary", |updating| {
        let dir = tempfile::tempdir().unwrap();
        let (windows, files) = four_edited_files(updating, dir.path());
        crate::window::quit_all_windows(&updating.rig.app);
        for answer in MIXED {
            updating.answers(answer);
        }
        until(Clock::Worker, "every window to close", || {
            !windows.iter().any(is_open)
        });
        assert!(!crate::session::is_frozen());
        assert!((1..4).contains(&edited_files(&files)));
    });
}

/// TDD 32.15: a PDF being written is finished first. Mutation: `ready` without looking.
#[gtktest::test]
fn an_update_waits_for_a_running_export() {
    updating("updating.export", |updating| {
        let chrome = crate::winstate::chrome(&updating.rig.window).unwrap();
        let tab = crate::winstate::state(&updating.rig.window).unwrap().id;
        chrome
            .export_op
            .replace(Some((tab, gtk::PrintOperation::new())));
        updating.asked();
        wait_some_polls();
        assert!(chrome.after_export.borrow().is_empty(), "nothing cancelled");
        updating.nothing_said_but(&[Say::Asking]);
        chrome.export_op.replace(None);
        updating.is_ready();
        updating.told_to_close();
        updating.ends();
    });
}

/// TDD 22.21: the system ending the application is no update. Mutation: nothing said by
/// `shutdown`, or by the close for the system.
#[gtktest::test]
fn a_system_that_closes_the_application_calls_the_update_off() {
    type System = fn(&Application);
    let systems: [(&str, System); 2] = [
        ("updating.shutdown", |app| {
            app.emit_by_name::<()>("shutdown", &[])
        }),
        ("updating.systemclose", crate::window::close_for_the_system),
    ];
    for (name, system) in systems {
        updating(name, |updating| {
            crate::window::wire_system_close(&updating.rig.app);
            crate::window::testkit::keep_gtk_from_shutting_down(&updating.rig.app);
            let edited = updating.window(true);
            updating.asked();
            until(Clock::Worker, "a question", || prompt().is_some());
            system(&updating.rig.app);
            updating.is_refused();
            assert!(prompt().is_none(), "{name}");
            assert!(is_open(&edited) && !is_discarded(&edited), "{name}");
        });
    }
}

/// TDD 22.21, 32.15: the update does not happen, so what was given up for it is unsaved
/// work again, and is written down as the system closes the application. Mutation: the
/// discards left standing.
#[gtktest::test]
fn a_system_that_closes_a_waiting_session_gives_its_discards_back() {
    updating("updating.signout", |updating| {
        crate::window::testkit::keep_gtk_from_shutting_down(&updating.rig.app);
        let edited = updating.window(true);
        updating.asked();
        updating.answers(gtk::ResponseType::Reject);
        updating.is_ready();
        assert!(is_discarded(&edited), "the control");
        crate::window::close_for_the_system(&updating.rig.app);
        assert!(!is_discarded(&edited));
        updating.is_refused();
    });
}

/// TDD 32.33: a `go-on` queued behind the `close`, as after this process was held up, calls
/// it off before anything has closed. Mutation: the quit begun as `close` is read.
#[gtktest::test]
fn a_close_with_a_go_on_behind_it_closes_nothing() {
    updating("updating.stale", |updating| {
        updating.asked();
        updating.is_ready();
        close();
        go_on();
        wait_some_polls();
        assert!(is_open(&updating.rig.window));
    });
}

/// TDD 32.33, 33.18: a Manager that cannot be told of the answers carries nothing out,
/// and is gone: the discards are unsaved text again. Mutations: the departure kept, its
/// discards with it; the editor ended.
#[gtktest::test]
fn a_ready_that_cannot_be_said_gives_the_discards_back() {
    updating("updating.unsaid", |updating| {
        let edited = updating.window(true);
        updating.asked();
        until(Clock::Worker, "a question", || prompt().is_some());
        updating.manager.drops_the_connection();
        // Before the main loop has seen it go: the next word finds out.
        std::thread::sleep(Duration::from_millis(200));
        prompt().unwrap().response(gtk::ResponseType::Reject);
        tick(&updating.rig.app);
        assert!(PART.with_borrow(|part| !matches!(part, Part::Asked(_) | Part::Closing(_))));
        assert!(!is_discarded(&edited));
        heard_the_loss(updating);
        assert!(is_open(&edited) && takes_input(&edited));
    });
}

/// TDD 32.33: an application that ends with a failing exit code was not quit by its reader.
/// Mutation: said all the same.
#[gtktest::test]
fn an_end_in_failure_is_not_said_to_be_a_quit() {
    updating("updating.failed", |updating| {
        updating.asked();
        updating.is_ready();
        departed(true);
        wait_some_polls();
        updating.nothing_said_but(&[Say::Asking, Say::Ready]);
    });
}

/// TDD 32.14: the step goes with its reader where the window that had it closes. Mutation:
/// left to the next word from the Manager.
#[gtktest::test]
fn the_step_shown_moves_on_when_its_window_closes() {
    updating("updating.moves", |updating| {
        updating.starts();
        updating.window(false);
        updating.rig.window.close();
        until(Clock::Worker, "the step", || {
            super::super::update::notices_for_test(&updating.rig.app)
                .iter()
                .any(|notice| matches!(notice, Notice::Updating { .. }))
        });
    });
}

/// TDD 32.33: while the sessions are asked, the one clicked in says so, with Cancel.
#[gtktest::test]
fn the_sessions_being_asked_is_a_step_of_its_own() {
    updating("updating.asking", |updating| {
        updating.starts();
        updating.manager.tells(Tell::Notice(Told::AskingAll(NEW)));
        until(Clock::Worker, "the step", || {
            updating.shows_step(Step::Asking)
        });
        updating.rig.click_anywhere("Cancel");
        updating.manager.hears(Say::Cancel, 1);
    });
}

/// TDD 32.17: a click answered by the news of a check is answered as a check is. Mutation:
/// dropped, as no check was asked for.
#[gtktest::test]
fn a_click_that_turns_into_a_check_is_answered() {
    type Says = fn(&Notice) -> bool;
    let answers: [(&str, Told, Says); 3] = [
        (
            "updating.checkfailed",
            Told::CheckFailed(Reason::Unreachable),
            |n| matches!(n, Notice::Failed { .. }),
        ),
        ("updating.nothingnewer", Told::NoneKnown(None), |n| {
            matches!(n, Notice::Failed { .. } | Notice::AlreadyInstalled { .. })
        }),
        (
            "updating.uptodate",
            Told::UpToDate(messages::Version {
                major: 0,
                minor: 0,
                patch: 1,
            }),
            |_| true,
        ),
    ];
    for (name, told, says) in answers {
        updating(name, |updating| {
            updating.offers();
            updating.rig.click_anywhere("Update and Restart");
            updating.manager.hears(Say::Update(NEW), 1);
            updating.manager.tells(Tell::Notice(told));
            until(Clock::Worker, name, || {
                let status = updating.rig.status();
                let shown = updating.rig.notice().is_some_and(|n| says(&n));
                shown || status.contains("latest") || status.contains("newer")
            });
            assert!(!CLICKED.get(), "{name}");
        });
    }
}

/// TDD 32.14: news that reaches the session while it is being updated ends nothing.
/// Mutation: an offer taken for the end of the update.
#[gtktest::test]
fn news_does_not_end_the_update_under_way() {
    updating("updating.news", |updating| {
        updating.starts();
        updating.manager.tells(Tell::Notice(Told::Updatable {
            version: NEW,
            size: 1,
        }));
        updating.manager.tells(Tell::Notice(Told::Checking(NEW)));
        updating.manager.tells(Tell::Notice(Told::Updatable {
            version: NEW,
            size: 1,
        }));
        until(Clock::Worker, "the step", || {
            updating.shows_step(Step::Checking)
        });
        wait_some_polls();
        assert!(is_underway() && CLICKED.get());
    });
}

/// TDD 32.15: the question comes up by itself, perhaps under a reader who is typing, and an
/// Enter meant for the document must decide nothing. Mutation: Save as for any other close.
#[gtktest::test]
fn enter_answers_an_updates_question_with_cancel_and_a_closes_with_save() {
    updating("updating.enter", |updating| {
        let window = updating.window(true);
        let chosen = || {
            until(Clock::Worker, "a question", || prompt().is_some());
            let prompt = prompt().unwrap();
            let is = |answer| prompt.widget_for_response(answer) == prompt.default_widget();
            [gtk::ResponseType::Cancel, gtk::ResponseType::Accept].map(is)
        };
        window.close();
        assert_eq!(chosen(), [false, true], "an ordinary close");
        updating.answers(gtk::ResponseType::Cancel);
        crate::window::quit_all_windows(&updating.rig.app);
        assert_eq!(chosen(), [false, true], "an ordinary quit");
        updating.answers(gtk::ResponseType::Cancel);

        let again = updating.window(true);
        updating.asked();
        assert_eq!(chosen(), [true, false], "an update's question");
        prompt().unwrap().default_widget().unwrap().activate();
        updating.is_refused();
        assert!(is_open(&again), "an Enter closes nothing");
    });
}

/// TDD 7.4: an ordinary close, answered, waits for a PDF export to stop, and by then a
/// document has been edited. Cancel at that second question takes back the first answer
/// too. Mutation: let each close remember only its own discards.
#[gtktest::test]
fn a_cancel_takes_back_what_an_earlier_close_was_told_to_discard() {
    updating("updating.twice", |updating| {
        let dir = tempfile::tempdir().unwrap();
        let (windows, _) = four_edited_files(updating, dir.path());
        let window = &windows[0];
        let chrome = crate::winstate::chrome(window).unwrap();
        let [.., one, two] = &crate::winstate::tabs_for_window(window)[..] else {
            panic!("two edited tabs");
        };
        window.close();
        updating.answers(gtk::ResponseType::Reject);
        until(Clock::Worker, "the second question", || prompt().is_some());
        chrome
            .export_op
            .replace(Some((one.id, gtk::PrintOperation::new())));
        updating.answers(gtk::ResponseType::Reject);
        assert!(is_open(window), "it waits for the export");
        assert!(one.text_is_discarded() && two.text_is_discarded());
        two.editor_buf.set_text("typed since\n");
        chrome.export_op.replace(None);
        chrome.after_export.take();
        window.close();
        updating.answers(gtk::ResponseType::Cancel);
        assert!(!one.text_is_discarded(), "lost by the next close");
        is_asked_about(updating, window);
    });
}

/// TDD 32.33: the reader may close a frozen session from outside, and the timer that holds
/// it runs on for a moment after the application has ended. Mutation: asked for its commands
/// all the same, which is a critical.
#[gtktest::test]
fn an_application_that_has_ended_is_not_frozen() {
    let app = Application::new(None::<&str>, gtk::gio::ApplicationFlags::NON_UNIQUE);
    Freeze::default().hold(&app);
}

mod frozen_tests;
mod orders_tests;
use frozen_tests::takes_input;

#[gtktest::test]
fn a_close_with_the_managers_end_behind_it_closes_nothing() {
    updating("updating.staleloss", |updating| {
        let edited = updating.window(true);
        updating.asked();
        updating.answers(gtk::ResponseType::Reject);
        updating.is_ready();
        updating.manager.tells(Tell::Close);
        until(Clock::Worker, "the close", || {
            PART.with_borrow(|p| matches!(p, Part::Closing(_)))
        });
        updating.manager.drops_the_connection();
        // Held up: both are there, and the poll is overdue.
        std::thread::sleep(Duration::from_millis(300));
        heard_the_loss(updating);
        wait_some_polls();
        assert!(is_open(&edited) && takes_input(&edited) && !is_discarded(&edited));
    });
}

use crate::app::sessionsmenu;
/// TDD 32.33, 33.26. Mutation: New is given up after the quit has begun.
#[gtktest::test]
fn a_quit_that_gives_up_new_does_not_refuse_the_update() {
    updating("updating.quitnew", |updating| {
        let app = &updating.rig.app;
        sessionsmenu::add_actions(app);
        let _edited = updating.window(true);
        app.activate_action(sessionsmenu::NEW, None);
        until(Clock::Worker, "New's question", || prompt().is_some());
        updating.asked();
        crate::window::quit_all_windows(app);
        until(Clock::Worker, "the quit's question", || prompt().is_some());
        wait_some_polls();
        assert!(!updating.manager.heard().contains(&Say::NotClosing));
        updating.answers(gtk::ResponseType::Cancel);
    });
}
/// TDD 33.2, 32.33. Mutation: New goes on asking beside the update.
#[gtktest::test]
fn an_update_that_asks_gives_up_new() {
    updating("updating.overnew", |updating| {
        let app = &updating.rig.app;
        sessionsmenu::add_actions(app);
        let (one, two) = (updating.window(true), updating.window(true));
        app.activate_action(sessionsmenu::NEW, None);
        until(Clock::Worker, "New's question", || prompt().is_some());
        updating.asked();
        updating.answers(gtk::ResponseType::Reject);
        tick(app); // The update's poll comes before New's.
        updating.answers(gtk::ResponseType::Reject);
        wait_some_polls();
        assert!(
            is_open(&one) && is_open(&two),
            "New closed what the update asked about"
        );
    });
}
