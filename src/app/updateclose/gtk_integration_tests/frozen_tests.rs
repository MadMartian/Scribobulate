//! The frozen window of a session that has agreed: what it takes, what it shows, and how it
//! is again once the update is called off.

use super::*;
use std::time::Duration;

/// TDD 32.14: Cancel does not wait for the Manager. Mutations: left to the `go-on`; a `close`
/// that was on its way obeyed.
#[gtktest::test]
fn cancel_takes_effect_with_a_manager_that_does_not_answer() {
    updating("updating.hung", |updating| {
        updating.starts();
        let discarded = updating.window(true);
        updating.asked();
        updating.answers(gtk::ResponseType::Reject);
        updating.is_ready();
        cancel();
        assert!(!is_discarded(&discarded));
        assert!(takes_input(&updating.rig.window) && !is_underway());
        updating.told_to_close();
        updating.is_refused();
        assert!(!PART.with_borrow(|part| matches!(part, Part::Ending(_))) && is_open(&discarded));
    });
}

/// TDD 32.33: the title bar's close does nothing in a waiting session, so that nothing given
/// up for the update goes with a window. Mutation: closed on the strength of the discard.
#[gtktest::test]
fn a_waiting_window_cannot_be_closed_by_its_title_bar() {
    updating("updating.titlebar", |updating| {
        let discarded = updating.window(true);
        updating.asked();
        updating.answers(gtk::ResponseType::Reject);
        updating.is_ready();
        wait_some_polls();
        discarded.close();
        assert!(is_open(&discarded));
        updating.goes_on();
    });
}

/// TDD 32.33: a dialog that is a window of its own does not outlive the answer. Mutation:
/// only document windows held.
#[gtktest::test]
fn a_waiting_session_closes_a_dialog_of_its_own() {
    updating("updating.dialog", |updating| {
        let dialog = gtk::Window::builder()
            .transient_for(&updating.rig.window)
            .modal(true)
            .build();
        dialog.present();
        updating.asked();
        updating.is_ready();
        wait_some_polls();
        assert!(!dialog.is_visible());
        updating.goes_on();
    });
}

/// TDD 32.33: the thaw leaves a notice and a command as their own state then says. Mutations:
/// every notice hidden put back up; every command turned off turned on.
#[gtktest::test]
fn a_thaw_goes_by_the_state_of_each_notice_and_command() {
    updating("updating.thaw", |updating| {
        let window = &updating.rig.window;
        let chrome = crate::winstate::chrome(window).unwrap();
        let tab = crate::winstate::state(window).unwrap();
        tab.editor_buf.set_text("edited\n");
        crate::window::refresh_dirty_status(window);
        let save = window.lookup_action("save").unwrap();
        assert!(save.is_enabled(), "the control");
        chrome.info_toast.widget().set_visible(true);
        updating.asked();
        updating.answers(gtk::ResponseType::Reject);
        updating.is_ready();
        wait_some_polls();
        assert!(!chrome.info_toast.widget().is_mapped());
        // Its time runs out, and the text is as saved again.
        chrome.info_toast.widget().set_visible(false);
        tab.editor_buf.set_text("body\n");
        crate::window::refresh_dirty_status(window);
        updating.goes_on();
        assert!(!chrome.info_toast.widget().is_visible());
        assert!(!save.is_enabled());
    });
}

/// The names of the commands of `window` and the application that can be used.
fn enabled_commands(app: &Application, window: &ApplicationWindow) -> Vec<String> {
    let mut names: Vec<String> = window
        .list_actions()
        .into_iter()
        .filter(|name| window.lookup_action(name).unwrap().is_enabled())
        .map(|name| format!("win.{name}"))
        .chain(
            app.list_actions()
                .into_iter()
                .filter(|name| app.lookup_action(name).unwrap().is_enabled())
                .map(|name| format!("app.{name}")),
        )
        .collect();
    names.sort();
    names
}

pub(super) fn takes_input(window: &ApplicationWindow) -> bool {
    crate::winstate::state(window)
        .unwrap()
        .editor
        .is_sensitive()
}

/// The line a frozen window says why with.
fn says_why(window: &ApplicationWindow) -> bool {
    fn has(widget: &gtk::Widget) -> bool {
        let is_it = widget
            .downcast_ref::<gtk::Label>()
            .is_some_and(|label| label.text().starts_with("Waiting for the other sessions"));
        let mut children = std::iter::successors(widget.first_child(), |w| w.next_sibling());
        is_it || children.any(|child| has(&child))
    }
    has(window.upcast_ref())
}

/// TDD 32.33: a session that has agreed takes no input, in any window, until the update is
/// over, and then all is as it was. Mutations: not frozen; a window opened meanwhile left
/// out; commands left on; not thawed by `go-on`; everything turned on by the thaw.
#[gtktest::test]
fn an_agreed_session_takes_no_input_until_the_update_is_called_off() {
    updating("updating.frozen", |updating| {
        let app = &updating.rig.app;
        let window = updating.window(false);
        let before = enabled_commands(app, &window);
        updating.asked();
        updating.is_ready();
        wait_some_polls();
        for one in [&updating.rig.window, &window] {
            assert!(!takes_input(one) && says_why(one));
            assert!(!crate::winstate::state(one).unwrap().editor.grab_focus());
        }
        let left = enabled_commands(app, &window);
        assert!(left.iter().all(|name| name == "app.quit"), "{left:?}");
        let late = updating.window(false);
        wait_some_polls();
        assert!(!takes_input(&late) && says_why(&late), "opened since");

        updating.goes_on();
        for one in [&updating.rig.window, &window, &late] {
            assert!(takes_input(one) && !says_why(one));
        }
        assert_eq!(enabled_commands(app, &window), before);
    });
}

/// TDD 32.14, 32.33: where the update was chosen, Cancel stays usable while the session is
/// frozen, and thaws it. Mutation: the notice frozen with the rest.
#[gtktest::test]
fn cancel_stays_usable_in_a_frozen_session() {
    updating("updating.frozencancel", |updating| {
        updating.starts();
        updating.asked();
        updating.is_ready();
        wait_some_polls();
        assert!(!takes_input(&updating.rig.window), "the control");
        let notice = updating.rig.toast().widget_for_test().clone();
        let cancel = find_button(notice.upcast_ref(), "Cancel").expect("Cancel");
        assert!(cancel.is_sensitive() && cancel.is_mapped());
        assert!(cancel.grab_focus(), "by keyboard too");
        cancel.emit_clicked();
        updating.manager.hears(Say::Cancel, 1);
        updating.goes_on();
        assert!(takes_input(&updating.rig.window));
    });
}

/// The lines a frozen window says why with, each with whether it can be seen and whether it
/// lets a click through to what is under it.
fn lines(window: &ApplicationWindow) -> Vec<(bool, bool)> {
    let chrome = crate::winstate::chrome(window).unwrap();
    let overlay = chrome.update_toast.widget_for_test().parent().unwrap();
    std::iter::successors(overlay.first_child(), |w| w.next_sibling())
        .filter_map(|child| child.downcast::<gtk::Label>().ok())
        .filter(|label| label.text().starts_with("Waiting for the other sessions"))
        .map(|label| {
            (
                label.get_visible() && label.is_child_visible() && label.is_sensitive(),
                !label.can_target(),
            )
        })
        .collect()
}

/// TDD 32.33. Mutations: a line more with each look; the line hidden with the notices, or in
/// the way of Cancel; the commands of a window opened meanwhile left on; Quit turned off.
#[gtktest::test]
fn a_frozen_window_has_one_line_and_no_command_but_quit() {
    updating("updating.frozenline", |updating| {
        let app = &updating.rig.app;
        app.add_action(&gtk::gio::SimpleAction::new("quit", None));
        updating.asked();
        updating.is_ready();
        wait_some_polls();
        assert_eq!(lines(&updating.rig.window), [(true, true)]);
        let late = updating.window(false);
        assert!(enabled_commands(app, &late).len() > 1, "the control");
        wait_some_polls();
        assert_eq!(enabled_commands(app, &late), ["app.quit"]);
        assert_eq!(lines(&late), [(true, true)]);
        updating.goes_on();
        assert!(lines(&late).is_empty() && lines(&updating.rig.window).is_empty());
    });
}

/// TDD 32.33: "then all is as it was". Mutations: a notice about a document, with its
/// buttons, left up in the frozen window, or left away once the update is called off; the
/// keyboard not given back to the document.
#[gtktest::test]
fn a_thawed_window_has_its_notices_and_its_keyboard_back() {
    updating("updating.thawed", |updating| {
        let window = &updating.rig.window;
        let recovery = crate::winstate::chrome(window)
            .unwrap()
            .recovery_toast
            .clone();
        let editor = crate::winstate::state(window).unwrap().editor.clone();
        recovery.set_visible(true);
        editor.grab_focus();
        let focused = || gtk::prelude::GtkWindowExt::focus(window);
        let before = focused();
        assert!(before.is_some(), "the control");
        updating.asked();
        updating.is_ready();
        wait_some_polls();
        assert!(
            !recovery.is_child_visible(),
            "its buttons act on a document"
        );
        assert!(focused() != before);
        updating.goes_on();
        assert!(recovery.is_child_visible() && recovery.get_visible());
        assert!(focused() == before, "{:?}", focused());
    });
}

/// TDD 32.33, 5.4: "File saved." is up as the session agrees, since its reader has just
/// answered Save, and its time runs out while the window is frozen. Mutation: the frozen
/// window's notices hidden with `set_visible` and shown again at the thaw, this one with no
/// timer left to take it down.
#[gtktest::test]
fn a_passing_notice_does_not_come_back_for_good_with_the_thaw() {
    updating("updating.passing", |updating| {
        let toast = crate::winstate::chrome(&updating.rig.window)
            .unwrap()
            .info_toast
            .clone();
        updating.asked();
        toast.show("document-save", "File saved.", Duration::from_millis(600));
        updating.is_ready();
        drain_for(Clock::Worker, Duration::from_millis(1500));
        updating.goes_on();
        updating.manager.tells(Tell::Notice(Told::NotUpdated {
            version: Some(NEW),
            why: Reason::Refused,
        }));
        updating.rig.shows("why it was called off", |n| n.is_some());
        assert!(!toast.widget().get_visible(), "its time was over");
        assert!(updating.rig.toast().widget_for_test().get_visible());
    });
}

/// TDD 32.33: the window opened over the others brings the notice and its Cancel with it.
/// Mutation: the notice left where it was, under the new window.
#[gtktest::test]
fn a_window_opened_in_a_waiting_session_has_the_cancel() {
    updating("updating.newcancel", |updating| {
        updating.starts();
        updating.asked();
        updating.is_ready();
        wait_some_polls();
        let late = updating.window(false);
        let chrome = crate::winstate::chrome(&late).unwrap();
        let toast = chrome.update_toast.widget_for_test();
        until(Clock::Worker, "the notice in it", || toast.get_visible());
        assert!(toast.is_sensitive() && toast.is_child_visible());
    });
}

/// TDD 32.33: a quit takes back what was given up for the update, and asks. Mutations: the
/// quit taken with the Discard still held, which loses the text; the cancelled quit not told
/// to the Manager, which then closes the session all the same.
#[gtktest::test]
fn a_quit_in_a_waiting_session_asks_about_what_was_given_up() {
    updating("updating.quitfrozen", |updating| {
        let edited = updating.window(true);
        updating.asked();
        updating.answers(gtk::ResponseType::Reject);
        updating.is_ready();
        wait_some_polls();
        crate::window::quit_all_windows(&updating.rig.app);
        until(Clock::Worker, "a question", || prompt().is_some());
        assert!(!is_discarded(&edited));
        assert!(takes_input(&updating.rig.window));
        updating.answers(gtk::ResponseType::Cancel);
        updating.is_refused();
        assert!(is_open(&edited));
    });
}

/// TDD 32.33: the same while the update's own question is up. Mutation: the quit ignored
/// there, or ended without a word to a Manager that waits for this session's answer.
#[gtktest::test]
fn a_quit_while_an_update_asks_is_the_readers_own() {
    updating("updating.quitasked", |updating| {
        let edited = updating.window(true);
        updating.asked();
        until(Clock::Worker, "a question", || prompt().is_some());
        crate::window::quit_all_windows(&updating.rig.app);
        updating.answers(gtk::ResponseType::Reject);
        until(Clock::Worker, "the windows to close", || {
            !is_open(&edited) && !is_open(&updating.rig.window)
        });
        departed(false);
        updating.manager.hears(Say::Quitting, 1);
        // `not-closing` here would call off the update for the other sessions.
        updating.nothing_said_but(&[Say::Asking, Say::Asking, Say::Quitting]);
    });
}

/// TDD 32.14: what the Manager had said before it read the Cancel is passed over, and the
/// next update asks as any other. Mutations: a step, or the questions, of the cancelled
/// update put all the same; the Cancel remembered past the `go-on`.
#[gtktest::test]
fn what_was_on_its_way_as_the_reader_cancelled_is_passed_over() {
    updating("updating.crossed", |updating| {
        updating.starts();
        updating.window(true);
        updating.rig.click_anywhere("Cancel");
        updating.manager.tells(Tell::Notice(Told::Checking(NEW)));
        updating.manager.tells(Tell::AskUnsaved);
        wait_some_polls();
        assert!(!is_underway() && prompt().is_none());
        updating.nothing_said_but(&[Say::Update(NEW), Say::Cancel]);
        updating.manager.tells(Tell::GoOn);
        updating.asked();
        updating.answers(gtk::ResponseType::Cancel);
        updating.is_refused();
    });
}

/// TDD 32.33: the `close` that was on its way as the reader quit does not end the session
/// under the quit's question, and one word tells the Manager so. Mutations: ended all the
/// same, which gives up what the quit is asking about; said again as the quit is cancelled.
#[gtktest::test]
fn a_close_that_comes_while_a_quit_asks_closes_nothing() {
    updating("updating.quitclose", |updating| {
        let edited = updating.window(true);
        updating.asked();
        updating.answers(gtk::ResponseType::Reject);
        updating.is_ready();
        crate::window::quit_all_windows(&updating.rig.app);
        until(Clock::Worker, "a question", || prompt().is_some());
        updating.told_to_close();
        updating.is_refused();
        wait_some_polls();
        assert!(!PART.with_borrow(|part| matches!(part, Part::Ending(_))) && prompt().is_some());
        updating.answers(gtk::ResponseType::Cancel);
        wait_some_polls();
        assert!(is_open(&edited));
        updating.nothing_said_but(&[Say::Asking, Say::Ready, Say::Asking, Say::NotClosing]);
    });
}

/// TDD 32.33: a quit that is cancelled is the Manager's business only where it took back an
/// answer; anywhere else the word would call off an update that is asking other sessions.
/// Mutations: said of every quit; said again of the next one; said although a `go-on` had
/// come meanwhile.
#[gtktest::test]
fn a_cancelled_quit_is_told_only_where_it_took_back_an_answer() {
    updating("updating.quitcancel", |updating| {
        updating.window(true);
        let quits_and_cancels = || {
            crate::window::quit_all_windows(&updating.rig.app);
            updating.answers(gtk::ResponseType::Cancel);
            wait_some_polls();
        };
        quits_and_cancels();
        updating.nothing_said_but(&[]);
        updating.asked();
        updating.answers(gtk::ResponseType::Reject);
        updating.is_ready();
        quits_and_cancels();
        updating.is_refused();
        quits_and_cancels();
        let first = [Say::Asking, Say::Ready, Say::Asking, Say::NotClosing];
        updating.nothing_said_but(&first);

        updating.goes_on();
        updating.manager.tells(Tell::AskUnsaved);
        updating.manager.hears(Say::Asking, 3);
        updating.answers(gtk::ResponseType::Reject);
        updating.manager.hears(Say::Ready, 2);
        crate::window::quit_all_windows(&updating.rig.app);
        until(Clock::Worker, "a question", || prompt().is_some());
        updating.manager.tells(Tell::GoOn);
        wait_some_polls();
        updating.answers(gtk::ResponseType::Cancel);
        wait_some_polls();
        let both = [&first[..], &[Say::Asking, Say::Ready, Say::Asking]].concat();
        updating.nothing_said_but(&both);
    });
}

/// TDD 32.14, 32.33: a notice that had the corner as the session froze is off the screen,
/// and must not go on covering Cancel; with the thaw the corner is its own again. Mutations:
/// the corner taken for occupied; not looked at again by the freeze, or by the thaw.
#[gtktest::test]
fn a_notice_kept_off_the_screen_leaves_the_corner_to_cancel() {
    updating("updating.corner", |updating| {
        updating.starts();
        let chrome = crate::winstate::chrome(&updating.rig.window).unwrap();
        let (other, ours) = (
            chrome.info_toast.widget(),
            chrome.update_toast.widget_for_test(),
        );
        other.set_visible(true);
        assert!(!ours.get_visible(), "the control");
        updating.asked();
        updating.is_ready();
        wait_some_polls();
        assert!(ours.get_visible() && ours.is_child_visible());
        updating.goes_on();
        assert!(other.get_visible() && other.is_child_visible());
        assert!(!ours.get_visible());
        other.set_visible(false);
    });
}

/// TDD 32.33: a dialog over a dialog answers into the document too. Mutation: only what is
/// directly over a document window closed.
#[gtktest::test]
fn a_waiting_session_closes_a_dialog_over_a_dialog() {
    updating("updating.dialogs", |updating| {
        let over = |parent: &gtk::Window| {
            let dialog = gtk::Window::builder().transient_for(parent).build();
            dialog.present();
            dialog
        };
        let one = over(updating.rig.window.upcast_ref());
        let two = over(&one);
        updating.asked();
        updating.is_ready();
        wait_some_polls();
        assert!(!one.is_visible() && !two.is_visible());
        updating.goes_on();
    });
}

/// TDD 32.33: "then all is as it was" holds for the title bar's close too. Mutation: the
/// session taken for frozen for good, so that no window can be closed.
#[gtktest::test]
fn a_thawed_window_can_be_closed_by_its_title_bar() {
    updating("updating.closes", |updating| {
        let clean = updating.window(false);
        updating.asked();
        updating.is_ready();
        wait_some_polls();
        clean.close();
        assert!(is_open(&clean), "the control");
        updating.goes_on();
        clean.close();
        assert!(!is_open(&clean));
    });
}

/// TDD 32.14: the step stays as it is while the session waits, so that a click on Cancel
/// never lands on a new button. Mutations: put up anew by the freeze itself; by every look.
#[gtktest::test]
fn the_freeze_leaves_the_notice_and_its_button_as_they_are() {
    updating("updating.samebutton", |updating| {
        updating.starts();
        let notice = updating.rig.toast().widget_for_test().clone();
        let cancel = || find_button(notice.upcast_ref(), "Cancel").expect("Cancel");
        let before = cancel();
        updating.asked();
        updating.is_ready();
        assert!(cancel() == before, "by the freeze");
        wait_some_polls();
        assert!(cancel() == before, "by a look");
        updating.goes_on();
    });
}

/// TDD 32.15, 32.33: a session that is ready is asked nothing more, whatever becomes
/// unsaved: its window takes no answer. Mutation: the documents looked at again.
#[gtktest::test]
fn a_session_that_is_ready_is_asked_nothing_more() {
    updating("updating.askedonce", |updating| {
        updating.asked();
        updating.is_ready();
        let tab = crate::winstate::state(&updating.rig.window).unwrap();
        tab.backing_loss
            .set(Some(crate::winstate::BackingLoss::Deleted));
        wait_some_polls();
        assert!(prompt().is_none());
        updating.nothing_said_but(&[Say::Asking, Say::Ready]);
        updating.goes_on();
        tab.backing_loss.set(None);
    });
}

/// TDD 32.15, 32.33: the application ends for the update with its windows open, so its
/// `shutdown` comes here as a sign-out's does, and a `go-on` or a quit may still be read.
/// Mutations: `not-closing` said by the shutdown, which calls the update off for every
/// session; the windows thawed, or the discards taken back, by any of them or at the end.
#[gtktest::test]
fn nothing_takes_back_the_end_for_an_update() {
    type Happens = fn(&Application);
    updating("updating.ending", |updating| {
        let app = &updating.rig.app;
        crate::window::wire_system_close(app);
        crate::window::testkit::keep_gtk_from_shutting_down(app);
        let discarded = updating.window(true);
        updating.asked();
        updating.answers(gtk::ResponseType::Reject);
        updating.is_ready();
        updating.told_to_close();
        updating.ends();
        let later: [(&str, Happens); 4] = [
            ("go-on", |_| go_on()),
            ("a quit", |_| reader_quits()),
            ("shutdown", |app| app.emit_by_name::<()>("shutdown", &[])),
            ("the end", |_| departed(false)),
        ];
        for (what, happens) in later {
            happens(app);
            assert!(is_discarded(&discarded), "{what}");
            assert!(!takes_input(&discarded), "{what}");
        }
        wait_some_polls();
        updating.nothing_said_but(&[Say::Asking, Say::Ready]);
    });
}

/// TDD 33.18: the notice that no Manager was to be had promises a question about a text that
/// cannot be kept. Mutation: ended all the same.
#[gtktest::test]
fn an_editor_without_a_manager_asks_about_a_text_that_cannot_be_kept() {
    updating("updating.unkeptatstart", |updating| {
        cannot_keep(&updating.rig.window);
        crate::window::end_without_a_manager(&updating.rig.app);
        let notice = prompt().expect("why it ends");
        notice.response(gtk::ResponseType::Close);
        until(Clock::Worker, "a question", || prompt().is_some());
        updating.answers(gtk::ResponseType::Cancel);
        assert!(is_open(&updating.rig.window));
    });
}

/// TDD 32.15: a window answered with Discard does not close by its title bar while others
/// are still asked: called off, the text comes back. Mutation: the discard taken as answered.
#[gtktest::test]
fn a_window_answered_for_the_update_keeps_its_text_until_the_update_is_over() {
    updating("updating.answered", |updating| {
        let (one, two) = (updating.window(true), updating.window(true));
        updating.asked();
        updating.answers(gtk::ResponseType::Reject);
        until(Clock::Worker, "the second question", || prompt().is_some());
        let answered = if is_discarded(&one) { one } else { two };
        answered.close();
        assert!(is_open(&answered) && is_discarded(&answered));
        updating.goes_on();
        assert!(!is_discarded(&answered));
    });
}

/// TDD 32.15: a window being closed by its reader when the update asks closes on their
/// Discard, which is no answer to the update. Mutation: held for any discard in the window.
#[gtktest::test]
fn a_window_its_reader_was_closing_already_closes_on_their_discard() {
    updating("updating.ownclose", |updating| {
        let own = updating.window(true);
        own.close();
        until(Clock::Worker, "its own question", || prompt().is_some());
        updating.asked();
        updating.answers(gtk::ResponseType::Reject);
        until(Clock::Worker, "it to close", || !is_open(&own));
        updating.is_ready();
        assert!(is_open(&updating.rig.window));
    });
}

/// TDD 32.33: a native file dialog is no window, and is taken down all the same; the reader
/// is told. Mutations: only GTK windows closed; nothing said.
#[gtktest::test]
fn a_waiting_session_closes_a_native_file_dialog_and_says_so() {
    updating("updating.native", |updating| {
        let _withheld = crate::saferizer::native_dialog::testkit::Withheld::new();
        let chooser = gtk::FileChooserNative::new(
            Some("Save As"),
            Some(&updating.rig.window),
            gtk::FileChooserAction::Save,
            None,
            None,
        );
        let answered = std::rc::Rc::new(std::cell::Cell::new(None));
        let heard = std::rc::Rc::clone(&answered);
        crate::saferizer::native_dialog::NativeDialogHolder::show(&chooser, move |_, resp| {
            heard.set(Some(resp));
        });
        updating.asked();
        updating.is_ready();
        wait_some_polls();
        assert_eq!(answered.get(), Some(gtk::ResponseType::Cancel));
        assert!(updating.rig.status().contains("file dialog was closed"));
        updating.goes_on();
        assert!(updating.rig.status().contains("file dialog was closed"));
    });
}

/// TDD 32.15, 4.12a: a file chosen for a document since given up is not written, and that is
/// said. Mutation: only logged.
#[gtktest::test]
fn a_save_as_for_a_document_given_up_is_said_not_to_be_made() {
    updating("updating.givenup", |updating| {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("chosen.md");
        let withheld = crate::saferizer::native_dialog::testkit::Withheld::new();
        let window = &updating.rig.window;
        let tab = crate::winstate::state(window).unwrap();
        tab.editor_buf.set_text("edited\n");
        WidgetExt::activate_action(window, "win.save-as", None).unwrap();
        tab.discard_text();

        withheld.answer(Some(&file));

        assert!(!file.exists());
        assert!(updating.rig.status().contains("Not saved"));
    });
}

/// TDD 32.33: the `close` that crosses the word of a cancelled quit finds a reader who has
/// just refused, as one that crosses a Cancel does. Mutation: obeyed, so that the session
/// ends under its reader.
#[gtktest::test]
fn a_close_that_crosses_a_cancelled_quit_closes_nothing() {
    updating("updating.crossedquit", |updating| {
        let edited = updating.window(true);
        updating.asked();
        updating.answers(gtk::ResponseType::Reject);
        updating.is_ready();
        crate::window::quit_all_windows(&updating.rig.app);
        updating.answers(gtk::ResponseType::Cancel);
        updating.is_refused();
        updating.told_to_close();
        wait_some_polls();
        assert!(
            !PART.with_borrow(|part| matches!(part, Part::Ending(_))),
            "it ends though its reader refused"
        );
        assert!(is_open(&edited));
    });
}

/// TDD 32.14: a Cancel that crosses the end of the update has no `go-on` to come. Mutation:
/// remembered all the same, so that this session never answers the next update's question,
/// which another session asked for and which then fails.
#[gtktest::test]
fn a_cancel_that_crosses_the_end_of_an_update_is_forgotten() {
    updating("updating.crossedend", |updating| {
        updating.starts();
        updating.rig.click_anywhere("Cancel");
        updating.manager.hears(Say::Cancel, 1);
        updating.manager.tells(Tell::Notice(Told::Installed(NEW)));
        updating.manager.tells(Tell::AskUnsaved);
        updating.manager.hears(Say::Asking, 1);
    });
}
