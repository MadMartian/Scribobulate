//! What arrives late, out of turn or too often.

use super::*;

/// Told more often, a slow reader's connection has no room and ends. Mutations: every
/// change told; a change of kind held back.
#[test]
fn a_download_step_is_told_at_most_once_a_second() {
    let got = |received| Notice::Downloading {
        version: NEW,
        received,
        size: 10,
    };
    let now = Instant::now();
    let told = (Some(got(1)), Some(now));
    assert!(is_to_be_told((None, None), &got(1), now));
    assert!(!is_to_be_told(told, &got(2), now + TELL_EVERY / 2));
    assert!(is_to_be_told(told, &got(2), now + TELL_EVERY));
    assert!(!is_to_be_told(told, &got(1), now + TELL_EVERY));
    assert!(is_to_be_told(told, &Notice::Checking(NEW), now));
}

/// TDD 32.34. A session still to be started for an earlier update, which went on instead,
/// is this update's to start. Mutation: left to be started once it closes, under the
/// installer, which calls this update off.
#[test]
fn a_session_awaited_from_an_earlier_update_is_not_started_during_the_next_close() {
    rig(|mut rig| {
        let _every = rig.open(EVERY);
        let _work = rig.open(WORK);
        rig.updating.await_for_test(session_of(&who(WORK)).unwrap());
        rig.begin(EVERY);
        rig.reach_asking();
        rig.agree(EVERY);
        rig.agree(WORK);
        rig.closed(WORK);
        rig.tick();
        assert_eq!(rig.started(), []);
        assert!(!rig.is_over(), "called off");
    });
}

/// TDD 32.16, 32.33. Another copy's installer finished while the sessions closed. Mutation:
/// taken as before the close, which leaves those that closed for this update closed.
#[test]
fn a_version_installed_during_the_close_leaves_no_session_closed() {
    rig(|mut rig| {
        let (every, _work) = two_closing(&mut rig);
        rig.closed(WORK);
        rig.stand_in.install("9.9.9");
        rig.stand_in.set(State::Ended(1));
        let is_failing = |rig: &Rig| {
            let running = rig.updating.running.as_ref();
            running.is_none_or(|running| {
                matches!(&running.phase, Phase::Closing(closing) if closing.failed.is_some())
            })
        };
        rig.until("the installer's end noticed", is_failing);
        rig.say(EVERY, Say::NotClosing);
        rig.until("over", Rig::is_over);
        assert_eq!(rig.started(), [Some("work".to_owned())]);
        assert!(rig.list().is_none());
        assert!(every.heard().contains(&Tell::GoOn));
    });
}

/// TDD 32.17, 32.34. The session clicked in was held up as the update was called off, and
/// closes after all. Mutations: brought back behind the others; its reader, told as it was
/// closing, not told again.
#[test]
fn the_session_clicked_in_that_closes_late_comes_back_in_front_and_says_why() {
    rig(|mut rig| {
        let (every, _work) = two_closing(&mut rig);
        rig.later(CLOSE_LIMIT);
        assert!(rig.is_over());
        let why = not_updated(Reason::DidNotClose);
        assert_eq!(every.heard(), [Tell::GoOn, why.clone()]);
        rig.closed(EVERY);
        rig.closed(WORK);
        rig.tick();
        assert_eq!(rig.started(), [None, Some("work".to_owned())]);
        assert_eq!(*rig.started_behind.borrow(), [false, true]);
        assert_eq!(rig.open(EVERY).heard(), [why]);
    });
}

/// TDD 32.34. Mutation: one that was still ending as the next Manager looked opened in
/// front of the session the reader is in.
#[test]
fn a_listed_session_that_lets_go_late_opens_behind() {
    rig(|mut rig| {
        let names = [SessionName::parse("work").ok()];
        restart::save(rig.dir.path(), &names, UNIX_NOW).unwrap();
        rig.hold(WORK);
        rig.updating.resume(rig.now, UNIX_NOW);
        rig.held.remove(&WORK);
        rig.tick();
        assert_eq!(*rig.started_behind.borrow(), [true]);
    });
}

/// TDD 32.33. Mutations: a session whose turn has not come taken for one being asked, which
/// then is never asked; the update called off by a separate copy, which is asked nothing.
#[test]
fn a_word_from_one_that_was_not_asked_changes_nothing() {
    rig(|mut rig| {
        let (every, work) = two_asked(&mut rig);
        rig.editors.join(9, Who::Separate, Fake::default());
        rig.updating.joined(&mut rig.editors, 9, &Who::Separate);
        rig.say(9, Say::NotClosing);
        assert!(!rig.is_over());
        rig.say(WORK, Say::Asking);
        rig.agree(EVERY);
        assert_eq!(every.heard(), []);
        assert_eq!(work.heard(), [Tell::AskUnsaved]);
    });
}

/// TDD 32.33. Mutation: a quit said while the installer was getting ready forgotten, so
/// that the session, gone after the questions began, is taken for one that crashed.
#[test]
fn a_quit_said_before_the_questions_is_no_crash() {
    rig(|mut rig| {
        let _every = rig.open(EVERY);
        let _work = rig.open(WORK);
        rig.begin(EVERY);
        rig.editors.hear(WORK, FromEditor::Said(Say::Quitting));
        rig.say(WORK, Say::Quitting);
        rig.reach_asking();
        rig.closed(WORK);
        rig.tick();
        assert!(rig.is_asking());
    });
}

/// TDD 32.33. Mutation: the lock of the new copy taken for the old one still ending.
#[test]
fn a_session_quit_while_asked_and_opened_again_is_no_crash() {
    rig(|mut rig| {
        let (_every, _work) = two_asked(&mut rig);
        rig.quit(WORK);
        rig.hold(WORK);
        rig.editors.join(7, who(WORK), Fake::default());
        rig.updating.joined(&mut rig.editors, 7, &who(WORK));
        rig.tick();
        rig.later(GONE_GRACE * 2);
        assert!(rig.is_asking());
    });
}

/// A server whose installer stops half way, for as long as the test runs.
fn serve_half() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/m", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let mut held = Vec::new();
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let _ = stream.read(&mut [0; 2048]);
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                INSTALLER.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&INSTALLER[..HALF]);
            held.push(stream);
        }
    });
    address
}

const HALF: usize = INSTALLER.len() / 2;

/// TDD 32.14. The rule above as the loop keeps it. Mutations: the rule not asked; the time a
/// step was told at not noted.
#[test]
fn the_loop_holds_the_progress_of_a_download_back_for_a_second() {
    rig_at(&serve_half(), |mut rig| {
        let every = rig.open(EVERY);
        rig.begin(EVERY);
        let got = |received| Notice::Downloading {
            version: NEW,
            received,
            size: INSTALLER.len() as u64,
        };
        let half = Tell::Notice(got(HALF as u64));
        // The clock moves on, or the half would be held back too.
        let started = Instant::now();
        while every.0.borrow().last() != Some(&half) {
            assert!(started.elapsed() < Duration::from_secs(20), "never half");
            rig.later(TELL_EVERY);
            std::thread::sleep(Duration::from_millis(5));
        }
        let told = every.0.borrow().len();
        // As if less had been there when it was last told.
        rig.updating.running.as_mut().unwrap().told = Some(got(1));
        rig.later(TELL_EVERY / 2);
        assert_eq!(every.0.borrow().len(), told, "told again too soon");
        rig.later(TELL_EVERY / 2);
        assert_eq!(every.0.borrow().len(), told + 1);
        assert_eq!(every.0.borrow().last(), Some(&half));
    });
}

/// TDD 32.34. What an earlier update has still to start is on this one's list, once.
/// Mutations: forgotten where its lock is already free; listed and started twice where it is
/// not.
#[test]
fn a_session_awaited_from_an_earlier_update_is_started_once() {
    for lets_go_first in [true, false] {
        rig(|mut rig| {
            let _every = rig.open(EVERY);
            let _work = rig.open(WORK);
            rig.updating.await_for_test(session_of(&who(WORK)).unwrap());
            rig.begin(EVERY);
            rig.reach_asking();
            rig.agree(EVERY);
            if lets_go_first {
                // Its editor is still connected, which keeps it from being started yet.
                rig.held.remove(&WORK);
            }
            rig.agree(WORK);
            let list = rig.list().expect("a list");
            assert_eq!(list.matches("\"work\"").count(), 1, "{list}");
            rig.closed(WORK);
            rig.say(EVERY, Say::NotClosing);
            rig.until("over", Rig::is_over);
            rig.tick();
            assert_eq!(rig.started(), [Some("work".to_owned())]);
        });
    }
}

/// TDD 32.33. A session that crashed was asked, and what its reader answered is lost.
/// Mutation: passed over because its next editor has joined.
#[test]
fn a_session_that_crashed_and_is_back_calls_the_update_off() {
    rig(|mut rig| {
        let (every, _work) = two_asked(&mut rig);
        rig.closed(WORK);
        rig.hold(WORK);
        rig.editors.join(7, who(WORK), Fake::default());
        rig.updating.joined(&mut rig.editors, 7, &who(WORK));
        rig.tick();
        assert!(rig.is_over());
        assert_eq!(
            every.heard(),
            [Tell::GoOn, not_updated(Reason::NotConnected)]
        );
    });
}
