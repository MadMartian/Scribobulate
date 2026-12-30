//! Whole updates against a server on this machine and a stand-in for the platform.

use super::super::update::gtk_integration_tests::{agreed, rig, Rig};
use super::super::update::{notices_for_test, CHECK};
use super::*;
use crate::testpump::{drain_for, until, Clock};
use gtk::prelude::*;
use gtk::ApplicationWindow;
use sessions::messages::{Address, Request};
use std::cell::Cell;
use std::sync::{Arc, Mutex};
use updater::platform::update::testing::{Installer, StandIn, REFUSED_APPROVAL};
use updater::platform::update::State;

const NEW: &str = "98.0.0";
const INSTALLER: &[u8] = b"the installer the project signed";

/// A test's application, told of [`NEW`], on a platform that can install it.
struct Updating<'a> {
    rig: &'a Rig,
    stand_in: StandIn,
}

fn offered(name: &str, test: impl FnOnce(&Updating)) {
    offered_on(name, StandIn::new(), test);
}

fn offered_on(name: &str, stand_in: StandIn, test: impl FnOnce(&Updating)) {
    rig(name, agreed(), |rig| {
        // Whatever an earlier test left; its timer ends by itself.
        drop(JOB.take());
        let _in_force = stand_in.in_force();
        rig.server
            .answers(200, rig.signer.manifest_with(NEW, INSTALLER));
        rig.server.has_installer(INSTALLER);
        rig.checked(|| rig.app.activate_action(CHECK, None));
        let _ends = EndsTheJob;
        test(&Updating {
            rig,
            stand_in: stand_in.clone(),
        });
    });
}

struct EndsTheJob;

impl Drop for EndsTheJob {
    fn drop(&mut self) {
        drop(JOB.take());
    }
}

impl Updating<'_> {
    /// Choose Update and Restart and wait for the installer to run.
    fn starts(&self) {
        self.rig.click_anywhere("Update and Restart");
        until(Clock::Worker, "the installer to run", || {
            self.stand_in.installer() == Installer::Running(State::Waiting)
        });
        self.says("that it is getting ready", |notice| {
            matches!(
                notice,
                Notice::Updating {
                    step: Step::Preparing,
                    ..
                }
            )
        });
    }

    /// Wait for a notice, in any window.
    fn says(&self, what: &str, is_it: impl Fn(&Notice) -> bool) {
        until(Clock::Worker, what, || {
            notices_for_test(&self.rig.app).iter().any(&is_it)
        });
    }

    fn offers_again(&self) {
        self.says("the offer again", |notice| {
            matches!(notice, Notice::Updatable { .. })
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

    fn closes(&self) {
        until(Clock::Worker, "the window to close", || {
            !is_open(&self.rig.window)
        });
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

/// What is asked of the session manager of this test's state folder, which this stands
/// in for.
fn asked_of_the_manager() -> Arc<Mutex<Vec<Request>>> {
    let state = sessions::statehome::app_state_directory().expect("a state folder");
    std::fs::create_dir_all(&state).unwrap();
    let listener = Address::of(&state).unwrap().elect().unwrap().unwrap();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let heard = asked.clone();
    listener
        .serve(move |request| {
            heard.lock().unwrap().push(request);
            true
        })
        .unwrap();
    asked
}

/// TDD 32.15, 33.18. Mutations: leave while the installer is not ready; call `proceed` for
/// an application that did not leave; the session manager not asked to make way.
#[gtktest::test]
fn an_update_closes_the_application_once_it_is_ready_and_then_goes_on() {
    offered("updating.whole", |updating| {
        updating.starts();
        assert_eq!(updating.stand_in.started().unwrap().content, INSTALLER);
        wait_some_polls();
        assert!(is_open(&updating.rig.window), "not before it is ready");
        updating.stand_in.set(State::Ready);
        updating.closes();
        assert_eq!(
            updating.stand_in.installer(),
            Installer::Running(State::Ready),
            "nor told to go on while the application still runs"
        );
        assert_eq!(crate::session::load().windows.len(), 1, "to come back to");
        let asked = asked_of_the_manager();
        proceed_if_left(glib::ExitCode::SUCCESS);
        assert_eq!(updating.stand_in.installer(), Installer::Proceeded);
        assert_eq!(*asked.lock().unwrap(), [Request::Leave]);
    });
}

/// TDD 32.15. An application that failed is not replaced as if it had been left.
#[gtktest::test]
fn an_application_that_ends_in_failure_does_not_go_on() {
    offered("updating.code", |updating| {
        updating.starts();
        updating.stand_in.set(State::Ready);
        updating.closes();
        proceed_if_left(glib::ExitCode::FAILURE);
        assert_eq!(updating.stand_in.installer(), Installer::Cancelled);
    });
}

/// TDD 32.15: an ordinary quit is not an update, however far that one had come.
#[gtktest::test]
fn a_quit_the_reader_asks_for_cancels_the_update() {
    offered("updating.quit", |updating| {
        updating.starts();
        updating.stand_in.set(State::Ready);
        crate::window::quit_all_windows(&updating.rig.app);
        assert!(!is_open(&updating.rig.window));
        proceed_if_left(glib::ExitCode::SUCCESS);
        assert_eq!(updating.stand_in.installer(), Installer::Cancelled);
    });
}

/// Put a question up for an update that is ready, let `system` happen, answer it, and say
/// what became of the installer.
fn answered_after(name: &str, system: fn(&Application)) -> Installer {
    let mut became = None;
    offered(name, |updating| {
        crate::window::wire_system_close(&updating.rig.app);
        crate::window::testkit::keep_gtk_from_shutting_down(&updating.rig.app);
        let edited = updating.window(true);
        updating.starts();
        updating.stand_in.set(State::Ready);
        until(Clock::Worker, "a question", || prompt().is_some());
        system(&updating.rig.app);
        updating.answers(gtk::ResponseType::Reject);
        updating.closes();
        until(Clock::Worker, "the edited window to close", || {
            !is_open(&edited)
        });
        proceed_if_left(glib::ExitCode::SUCCESS);
        became = Some(updating.stand_in.installer());
    });
    became.expect("the test ran")
}

/// TDD 22.21, 32.15: a sign-out only announced may be called off, and the update the reader
/// then answers for goes on. Mutation: hold the update back from `query-end`.
#[gtktest::test]
fn a_sign_out_called_off_at_a_question_leaves_the_update_to_go_on() {
    let became = answered_after("updating.calledoff", |app| {
        app.emit_by_name::<()>("query-end", &[]);
    });
    assert_eq!(became, Installer::Proceeded);
}

/// TDD 22.21: no installer is to start on a machine shutting down. Mutation: nothing told to
/// the departure by `shutdown`.
#[gtktest::test]
fn an_application_shut_down_with_its_windows_open_does_not_go_on() {
    let became = answered_after("updating.shutdown", |app| {
        app.emit_by_name::<()>("shutdown", &[]);
    });
    assert_eq!(became, Installer::Cancelled);
}

/// TDD 22.21, the same for a system that says so by a quit or `SIGTERM`. Mutation: nothing
/// told to the departure by `close_for_the_system`.
#[gtktest::test]
fn an_application_closed_for_the_system_does_not_go_on() {
    let became = answered_after("updating.systemclose", crate::window::close_for_the_system);
    assert_eq!(became, Installer::Cancelled);
}

/// TDD 32.15: one Cancel and everything is as it was: the window with nothing unsaved, and
/// the document whose changes had been given up. Mutations: quit without asking first; keep
/// the discards of the windows already asked about.
#[gtktest::test]
fn a_refused_question_leaves_every_window_and_every_change() {
    offered("updating.refused", |updating| {
        let (clean, one, two) = (
            updating.window(false),
            updating.window(true),
            updating.window(true),
        );
        updating.starts();
        updating.stand_in.set(State::Ready);
        updating.answers(gtk::ResponseType::Reject);
        until(Clock::Worker, "the second question", || prompt().is_some());
        assert!(is_discarded(&one) != is_discarded(&two), "the control");
        // Not while the update asks: it would close the windows it has asked about.
        crate::window::quit_all_windows(&updating.rig.app);
        assert!(is_open(&clean), "a quit in between is ignored");

        updating.answers(gtk::ResponseType::Cancel);
        updating.offers_again();
        assert_eq!(updating.stand_in.installer(), Installer::Cancelled);
        for window in [&updating.rig.window, &clean, &one, &two] {
            assert!(is_open(window) && !is_discarded(window));
        }
        assert!(prompt().is_none());
        proceed_if_left(glib::ExitCode::SUCCESS);
        assert_eq!(updating.stand_in.installer(), Installer::Cancelled);

        // And the windows can be closed as ever.
        crate::window::quit_all_windows(&updating.rig.app);
        assert!(!is_open(&clean) && is_open(&one) && is_open(&two));
        updating.answers(gtk::ResponseType::Reject);
        updating.answers(gtk::ResponseType::Reject);
        assert!(!is_open(&one) && !is_open(&two));
    });
}

/// TDD 32.15: what the reader gave up is not asked about again, and holds nothing open.
/// Mutation: in the close-request handler, ask about a tab whose text is discarded: there is
/// no question left to put, and GTK ignores a `close` made while it handles one.
#[gtktest::test]
fn a_discarded_document_does_not_keep_the_application_open() {
    offered("updating.discarded", |updating| {
        let edited = updating.window(true);
        updating.starts();
        updating.stand_in.set(State::Ready);
        updating.answers(gtk::ResponseType::Reject);
        updating.closes();
        until(Clock::Worker, "the edited window to close", || {
            !is_open(&edited)
        });
        assert!(prompt().is_none());
        proceed_if_left(glib::ExitCode::SUCCESS);
        assert_eq!(updating.stand_in.installer(), Installer::Proceeded);
    });
}

/// TDD 32.15, 32.17: nothing to leave for any more. Mutation: leave the question up, whose
/// answer would then close the window.
#[gtktest::test]
fn an_installer_that_ends_during_a_question_takes_the_question_down() {
    offered("updating.ended", |updating| {
        let edited = updating.window(true);
        updating.starts();
        updating.stand_in.set(State::Ready);
        until(Clock::Worker, "a question", || prompt().is_some());
        updating.stand_in.set(State::Ended(REFUSED_APPROVAL));
        updating.says("the reason", |notice| match notice {
            Notice::NotUpdated { why, version } => why.contains("approval") && version.is_some(),
            _ => false,
        });
        assert!(prompt().is_none());
        assert!(is_open(&edited) && is_open(&updating.rig.window));
        assert!(!is_underway());
        edited.close();
        updating.answers(gtk::ResponseType::Reject);
        assert!(!is_open(&edited), "it can be closed as ever");
    });
}

/// TDD 32.14, 32.17: a prompt for approval can stay unanswered for as long as it likes.
#[gtktest::test]
fn an_update_can_be_cancelled_while_the_installer_gets_ready() {
    offered("updating.cancel", |updating| {
        updating.starts();
        assert!(updating.rig.status().contains(NEW));
        updating.rig.app.activate_action(CHECK, None);
        assert!(
            matches!(updating.rig.notice(), Some(Notice::Updating { .. })),
            "a check asked for meanwhile is answered by it"
        );
        updating.rig.click_anywhere("Cancel");
        assert_eq!(updating.stand_in.installer(), Installer::Cancelled);
        updating.offers_again();
        wait_some_polls();
        assert!(is_open(&updating.rig.window));
        updating.starts();
    });
}

/// TDD 32.16. Mutation: treat it as a failure, or close the windows for it.
#[gtktest::test]
fn an_update_already_installed_is_said_to_be() {
    offered("updating.already", |updating| {
        updating.stand_in.install("98.0.1");
        let asked = updating.rig.server.requests();
        updating.rig.click_anywhere("Update and Restart");
        let version = "98.0.1".parse().unwrap();
        updating.says("that it is installed", |notice| {
            *notice == Notice::AlreadyInstalled { version }
        });
        assert_eq!(updating.rig.server.requests(), asked, "nothing downloaded");
        assert!(is_open(&updating.rig.window));
    });
}

/// TDD 32.19: asked of the platform, whatever the manifest offers.
#[gtktest::test]
fn a_copy_that_cannot_replace_itself_is_sent_to_the_release() {
    offered_on("updating.unable", StandIn::unable(), |updating| {
        assert!(matches!(
            updating.rig.notice(),
            Some(Notice::Available { .. })
        ));
    });
}

/// TDD 32.18: on a cold start ahead of the first-time question, and from a launch that
/// joined this copy. Mutation: show what the switch held.
#[gtktest::test]
fn a_failed_update_is_told_by_the_copy_that_has_the_windows() {
    let second_launch = crate::session::UpdateSession {
        launched: true,
        ..Default::default()
    };
    rig("updating.told", second_launch, |rig| {
        let told = || match rig.notice() {
            Some(Notice::NotUpdated { version: None, why }) => why,
            other => panic!("expected a failed update, got {other:?}"),
        };
        let argv = ["scribobulate", "--update-failed=in-use"].map(str::to_owned);
        crate::app::remember_failed_update(crate::app::update_failed_argv(argv.into()).0);
        super::super::update::begin(&rig.app);
        assert!(told().contains("in use"));
        assert!(!crate::session::load().updates.asked, "asked another time");

        super::super::updatefailed::add_action(&rig.app);
        let odd = "<b>odd</b>".to_variant();
        rig.app.activate_action("update-failed", Some(&odd));
        assert_eq!(told(), "the installer failed");
    });
}

/// TDD 32.17. The save goes through, and asks nothing further of a reader who is no longer
/// leaving. Mutation: `confirm_next_tab` without its look at `is_off`.
#[gtktest::test]
fn an_installer_that_ends_during_a_save_leads_to_no_further_question() {
    offered("updating.saving", |updating| {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("titled.md");
        std::fs::write(&file, "text\n").unwrap();
        let window = updating.window(true);
        let tab = crate::window::create_tab_in_window(&window, "text\n", Some(&file), false, true)
            .and_then(crate::winstate::tab_by_id)
            .expect("a second tab, asked about first");
        tab.editor_buf.set_text("saved\n");
        updating.starts();
        updating.stand_in.set(State::Ready);
        until(Clock::Worker, "a question", || prompt().is_some());
        let slow = crate::docio::slow_io(Duration::from_millis(500));
        updating.answers(gtk::ResponseType::Accept);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "text\n");
        updating.stand_in.set(State::Ended(REFUSED_APPROVAL));
        updating.says("the reason", |notice| {
            matches!(notice, Notice::NotUpdated { .. })
        });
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
/// order. Mutation: look for unsaved text at the close, given up or not, as it once did:
/// the window then waited for a question that had been answered.
#[gtktest::test]
fn an_update_leaves_whatever_mixture_of_answers_it_was_given() {
    for (name, answers) in [
        ("updating.rejects", [gtk::ResponseType::Reject; 4]),
        ("updating.accepts", [gtk::ResponseType::Accept; 4]),
        ("updating.mixed", MIXED),
    ] {
        offered(name, |updating| {
            let dir = tempfile::tempdir().unwrap();
            let (windows, files) = four_edited_files(updating, dir.path());
            updating.starts();
            updating.stand_in.set(State::Ready);
            for answer in answers {
                updating.answers(answer);
            }
            updating.closes();
            until(Clock::Worker, "every window to close", || {
                windows.iter().all(|window| !is_open(window))
            });
            assert!(prompt().is_none());
            assert!(!crate::session::is_frozen(), "a quit is still asking");
            let saved = answers.iter().filter(|a| **a == gtk::ResponseType::Accept);
            assert_eq!(edited_files(&files), saved.count());
            proceed_if_left(glib::ExitCode::SUCCESS);
            assert_eq!(updating.stand_in.installer(), Installer::Proceeded);
        });
    }
}

/// TDD 32.15, 32.17. However an update is called off once answers were given, text that is
/// still unsaved is asked about again, by a close and by a quit. Mutations: keep a discard;
/// keep a mark on the window that it was answered for.
#[gtktest::test]
fn an_update_called_off_after_answers_forgets_them() {
    type Ends = fn(&Updating);
    let endings: [(&str, Ends); 4] = [
        ("updating.forgets.refused", |u| {
            u.answers(gtk::ResponseType::Cancel)
        }),
        ("updating.forgets.cancelled", |u| cancel(&u.rig.app)),
        ("updating.forgets.ended", |u| {
            u.stand_in.set(State::Ended(REFUSED_APPROVAL))
        }),
        ("updating.forgets.quit", |u| {
            crate::window::quit_all_windows(&u.rig.app);
            cancel(&u.rig.app);
        }),
    ];
    for (name, ends) in endings {
        offered(name, |updating| {
            let dir = tempfile::tempdir().unwrap();
            let (windows, files) = four_edited_files(updating, dir.path());
            updating.starts();
            updating.stand_in.set(State::Ready);
            for _ in 0..3 {
                updating.answers(gtk::ResponseType::Reject);
            }
            until(Clock::Worker, "the last question", || prompt().is_some());
            ends(updating);
            until(Clock::Worker, name, || !is_underway());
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

/// TDD 32.15. The quit has begun and a document is edited: it is asked about, and Cancel
/// there gives back what was discarded before.
#[gtktest::test]
fn text_typed_after_the_answer_is_asked_about_too() {
    offered("updating.typed", |updating| {
        let window = updating.window(true);
        updating.starts();
        updating.stand_in.set(State::Ready);
        updating.answers(gtk::ResponseType::Reject);
        let tab = crate::winstate::state(&window).unwrap();
        tab.editor_buf.set_text("typed since\n");
        until(Clock::Worker, "a second question", || prompt().is_some());
        updating.answers(gtk::ResponseType::Cancel);
        updating.offers_again();
        assert!(!is_discarded(&window));
        is_asked_about(updating, &window);
    });
}

/// TDD 7.4a, 32.15: a save that does not happen calls the update off, and the texts given
/// up before it are unsaved again.
#[gtktest::test]
fn a_failed_save_calls_the_update_off() {
    offered("updating.unsaved", |updating| {
        let dir = tempfile::tempdir().unwrap();
        let (windows, files) = four_edited_files(updating, dir.path());
        updating.starts();
        updating.stand_in.set(State::Ready);
        updating.answers(gtk::ResponseType::Reject);
        until(Clock::Worker, "the next question", || prompt().is_some());
        // A folder where each file was cannot be written over.
        for file in &files {
            std::fs::remove_file(file).unwrap();
            std::fs::create_dir(file).unwrap();
        }
        updating.answers(gtk::ResponseType::Accept);
        updating.offers_again();
        assert_eq!(updating.stand_in.installer(), Installer::Cancelled);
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

/// The poll of an update that is over is not the poll of the next one: an application that
/// starts an update straight after another's ended still hears where it is. Mutation: keep
/// one timer, latched on, across jobs.
#[gtktest::test]
fn an_update_started_after_another_ended_is_polled_for_its_own_application() {
    offered("updating.earlier", |updating| {
        updating.starts();
        let offer = JOB.with_borrow(|job| job.as_ref().unwrap().update.offer());
        cancel(&updating.rig.app);
        // No turn of the main loop from here to the start, so the first one's timer, if
        // it outlives its job, is still armed.
        let later = crate::window::testkit::test_app_suffixed("updating.later");
        let window = crate::window::new_window(&later, "later", "text\n", None);
        updating.stand_in.set(State::Waiting);
        start(&later, offer);
        until(Clock::Worker, "the later application to hear of it", || {
            notices_for_test(&later).iter().any(|notice| {
                matches!(
                    notice,
                    Notice::Updating {
                        step: Step::Preparing,
                        ..
                    }
                )
            })
        });
        drop(window);
    });
}

/// TDD 7.4: the same answers to an ordinary quit, which shares the questions.
#[gtktest::test]
fn an_ordinary_quit_leaves_whatever_mixture_of_answers_it_was_given() {
    offered("updating.ordinary", |updating| {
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

/// TDD 32.15: a PDF being written is finished first. The quit would cancel it and close its
/// window some time later, by then perhaps for an update that is no more. Mutation: begin
/// the quit without looking.
#[gtktest::test]
fn an_update_waits_for_a_running_export() {
    offered("updating.export", |updating| {
        let chrome = crate::winstate::chrome(&updating.rig.window).unwrap();
        let tab = crate::winstate::state(&updating.rig.window).unwrap().id;
        chrome
            .export_op
            .replace(Some((tab, gtk::PrintOperation::new())));
        updating.starts();
        updating.stand_in.set(State::Ready);
        wait_some_polls();
        assert!(chrome.after_export.borrow().is_empty(), "nothing cancelled");
        assert!(!crate::session::is_frozen(), "no quit has begun");
        chrome.export_op.replace(None);
        updating.closes();
        proceed_if_left(glib::ExitCode::SUCCESS);
        assert_eq!(updating.stand_in.installer(), Installer::Proceeded);
    });
}

/// TDD 32.16: found out before it is offered. Mutation: offer whatever the manifest has.
#[gtktest::test]
fn a_version_already_on_disk_is_not_offered() {
    let stand_in = StandIn::new();
    stand_in.install(NEW);
    offered_on("updating.ondisk", stand_in, |updating| {
        let version = NEW.parse().unwrap();
        let notice = updating.rig.notice();
        assert_eq!(notice, Some(Notice::AlreadyInstalled { version }));
        assert_eq!(updating.stand_in.installer(), Installer::NotStarted);
    });
}

/// TDD 32.10: what is kept is what the project signed for. The version on disk can be any,
/// and kept it would make every genuine release look old. Mutation: keep that one.
#[gtktest::test]
fn a_version_found_on_disk_is_not_taken_for_an_announced_one() {
    let stand_in = StandIn::new();
    stand_in.install("99.0.0");
    offered_on("updating.newerondisk", stand_in, |updating| {
        let version = "99.0.0".parse().unwrap();
        let notice = updating.rig.notice();
        assert_eq!(notice, Some(Notice::AlreadyInstalled { version }));
        let newest = crate::session::load().updates.newest;
        assert_eq!(newest.as_deref(), Some(NEW));
    });
}

/// TDD 32.18: the windows are gone and no installer is left to bring them back. Controls:
/// the update that goes on, and the application that ended by itself. Mutation: only log it.
#[gtktest::test]
fn an_installer_that_will_not_go_on_leaves_the_application_started_again() {
    for (name, state, starts_again) in [
        ("updating.gone", State::Ended(1), true),
        ("updating.goes", State::Ready, false),
    ] {
        offered(name, |updating| {
            updating.starts();
            updating.stand_in.set(State::Ready);
            updating.closes();
            updating.stand_in.set(state);
            proceed_if_left(glib::ExitCode::SUCCESS);
            let told = starts_again.then(|| vec!["--update-failed=failed".to_owned()]);
            assert_eq!(updating.stand_in.started_again(), told, "{name}");
        });
    }
    offered("updating.quits", |updating| {
        updating.starts();
        crate::window::quit_all_windows(&updating.rig.app);
        proceed_if_left(glib::ExitCode::SUCCESS);
        assert_eq!(updating.stand_in.started_again(), None);
    });
}

/// TDD 32.18: the copy started again is the same instance, and does not find this one, which
/// it would join. Mutations: no `let_go`; no instance name; drop what `proceed` returned.
#[gtktest::test]
fn the_copy_started_again_is_the_same_instance_and_finds_nobody_to_join() {
    // A name that no session open on this machine is likely to have: the ID is held for real.
    #[cfg(any(windows, target_os = "linux"))]
    use crate::app::handoff::gtk_integration_tests::{hold, is_held};
    offered("updating.again", |updating| {
        updating.starts();
        updating.stand_in.be_deaf();
        updating.closes();
        #[cfg(target_os = "macos")]
        println!("SKIPPED [32.18 registration]: `run()` lets go of it here, by its guard");
        #[cfg(any(windows, target_os = "linux"))]
        let _bus = {
            let id = format!("{}.startedagain", crate::APP_ID);
            let bus = hold(&id);
            updating.stand_in.when_started_again(move || {
                assert!(!is_held(&id), "it would join this process");
            });
            bus
        };
        sessions::current::testing::as_session("Startedagain", || {
            proceed_if_left(glib::ExitCode::SUCCESS);
        });
        let told = ["--update-failed=failed", "--instance=Startedagain"].map(str::to_owned);
        assert_eq!(updating.stand_in.started_again(), Some(told.to_vec()));
    });
}

/// TDD 32.15: the question comes up by itself, perhaps under a reader who is typing, and an
/// Enter meant for the document must decide nothing. Mutation: Save as for any other close.
#[gtktest::test]
fn enter_answers_an_updates_question_with_cancel_and_a_closes_with_save() {
    offered("updating.enter", |updating| {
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
        drop(JOB.take());

        let again = updating.window(true);
        updating
            .rig
            .checked(|| updating.rig.app.activate_action(CHECK, None));
        updating.starts();
        updating.stand_in.set(State::Ready);
        assert_eq!(chosen(), [true, false], "an update's question");
        prompt().unwrap().default_widget().unwrap().activate();
        updating.offers_again();
        assert!(is_open(&again), "an Enter closes nothing");
    });
}

/// TDD 32.15: a document edited while the windows already close is asked about by the close
/// itself, which is still the update's. Mutation: Save, because it is a close that asks.
#[gtktest::test]
fn enter_answers_the_last_question_of_an_update_with_cancel_too() {
    offered("updating.enterlast", |updating| {
        let pair = [updating.window(false), updating.window(false)];
        let is_edited = std::rc::Rc::new(Cell::new(false));
        for (closes, edited) in [(0, 1), (1, 0)] {
            let tab = crate::winstate::state(&pair[edited]).unwrap();
            let is_edited = std::rc::Rc::clone(&is_edited);
            pair[closes].connect_close_request(move |_| {
                if !is_edited.replace(true) {
                    tab.editor_buf.set_text("typed since\n");
                }
                glib::Propagation::Proceed
            });
        }
        updating.starts();
        updating.stand_in.set(State::Ready);
        until(Clock::Worker, "a question", || prompt().is_some());
        assert!(crate::session::is_frozen(), "the control: the quit asks");
        prompt().unwrap().default_widget().unwrap().activate();
        updating.offers_again();
        assert_eq!(pair.iter().filter(|window| is_open(window)).count(), 1);
        assert_eq!(updating.stand_in.installer(), Installer::Cancelled);
    });
}

/// TDD 32.15: a window that comes after the last answer stays, and with it the application.
/// Mutation: without the look for one, closing it later updates the application.
#[gtktest::test]
fn a_window_opened_after_the_last_answer_calls_the_update_off() {
    offered("updating.late", |updating| {
        updating.window(true);
        updating.starts();
        updating.stand_in.set(State::Ready);
        updating.answers(gtk::ResponseType::Reject);
        updating.closes();
        let late = updating.window(false);
        updating.offers_again();
        assert_eq!(updating.stand_in.installer(), Installer::Cancelled);
        late.close();
        assert!(!is_open(&late));
        proceed_if_left(glib::ExitCode::SUCCESS);
        assert_eq!(updating.stand_in.installer(), Installer::Cancelled);
    });
}

/// TDD 7.4: an ordinary close, answered, waits for a PDF export to stop, and by then a
/// document has been edited. Cancel at that second question takes back the first answer
/// too. Mutation: let each close remember only its own discards.
#[gtktest::test]
fn a_cancel_takes_back_what_an_earlier_close_was_told_to_discard() {
    offered("updating.twice", |updating| {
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

/// TDD 32.14: what cannot be removed at once, as on Windows while the installer that was
/// cancelled still has its file open, is removed soon after. Mutation: try only once.
#[gtktest::test]
fn a_download_still_in_use_is_removed_soon_after_a_cancel() {
    offered("updating.busy", |updating| {
        updating.starts();
        let root = crate::session::state_directory().unwrap().join("updates");
        let entries = || std::fs::read_dir(&root).unwrap().flatten();
        let folder = entries().next().expect("the download").path();
        let usual = std::fs::metadata(&folder).unwrap().permissions();
        let mut fixed = usual.clone();
        fixed.set_readonly(true);
        std::fs::set_permissions(&folder, fixed).unwrap();
        cancel(&updating.rig.app);
        if !folder.exists() {
            println!("SKIPPED [32.14 removal]: this system empties a read-only folder");
            return;
        }
        std::fs::set_permissions(&folder, usual).unwrap();
        until(Clock::Worker, "it to be removed", || entries().count() == 0);
    });
}
