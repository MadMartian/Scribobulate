//! A Manager that runs as administrator (TDD 33.22–33.24).

use super::*;

/// One whose editor does not run as administrator.
const ORDINARY: u64 = WORK;
const ELEVATED: u64 = 3;

fn elevated_rig(test: impl FnOnce(Rig)) {
    rig(|mut rig| {
        rig.stand_in.be_elevated();
        rig.editors = Editors::under(&rig.stand_in.platform());
        test(rig);
    });
}

/// An editor of an open session, connected.
fn open_as(rig: &mut Rig, id: u64, elevated: bool) -> Fake {
    rig.hold(id);
    let fake = Fake(Rc::default(), elevated);
    rig.editors.join(id, who(id), fake.clone());
    rig.updating.joined(&mut rig.editors, id, &who(id));
    fake
}

/// The everyday session, clicked in, and another, both elevated, with an ordinary one.
fn three_asked(rig: &mut Rig) -> [Fake; 3] {
    let all = [(EVERY, true), (ORDINARY, false), (ELEVATED, true)]
        .map(|(id, elevated)| open_as(rig, id, elevated));
    rig.begin(EVERY);
    rig.reach_asking();
    for id in [EVERY, ORDINARY, ELEVATED] {
        rig.agree(id);
    }
    all
}

fn page() -> Tell {
    Tell::Notice(Notice::Available(NEW))
}

fn offered_to_close() -> Tell {
    Tell::Notice(Notice::UpdatableToClose {
        version: NEW,
        size: INSTALLER.len() as u64,
    })
}

/// Mutations: begun all the same; held back and begun once the other session joins; the
/// refusal said to nobody; an elevated editor refused too.
#[test]
fn an_ordinary_editor_is_refused_before_anything_is_fetched() {
    for is_another_unjoined in [false, true] {
        elevated_rig(|mut rig| {
            let ordinary = open_as(&mut rig, ORDINARY, false);
            if is_another_unjoined {
                rig.hold(EVERY);
            }
            rig.begin(ORDINARY);
            assert!(!rig.updating.is_busy());
            assert_eq!(ordinary.heard(), [page()]);
            rig.later(JOIN_WAIT);
            assert!(rig.stand_in.started().is_none());
        });
    }
    elevated_rig(|mut rig| {
        open_as(&mut rig, EVERY, true);
        rig.begin(EVERY);
        rig.reach_asking();
    });
}

/// Mutations: the clicked session, or an ordinary one, left off the list; the list removed
/// on success; a session started by this Manager; the restart promised; the one the reader
/// has opened again started twice.
#[test]
fn once_installed_every_session_is_listed_and_none_is_started() {
    elevated_rig(|mut rig| {
        let [every, ordinary, _other] = three_asked(&mut rig);
        let leaving = Tell::Notice(Notice::LeavingToClose(NEW));
        assert!(every.heard().contains(&leaving));
        assert!(ordinary.heard().contains(&Tell::Close));
        for id in [EVERY, ORDINARY, ELEVATED] {
            rig.closed(id);
        }
        rig.tick();
        assert!(rig.updating.has_left());
        assert_eq!(rig.stand_in.installer(), Installer::Proceeded);
        assert!(rig.started().is_empty());
        let list = rig.list().expect("the list stays");
        assert!(list.contains("everyday = true"), "{list}");
        assert!(list.contains("work") && list.contains("spare3"), "{list}");

        // The reader opens one, whose start elects the next Manager.
        rig.hold(EVERY);
        rig.updating.resume(rig.now, UNIX_NOW + 1);
        let mut started = rig.started();
        started.sort();
        assert_eq!(
            started,
            [Some("spare3".to_owned()), Some("work".to_owned())]
        );
    });
}

/// Mutations: an ordinary session started again, at once or once it lets go; an elevated
/// one left closed; the reader not told to open what is closed.
#[test]
fn called_off_it_starts_only_the_sessions_that_were_elevated() {
    for ordinary_closes_first in [true, false] {
        elevated_rig(|mut rig| {
            let _all = three_asked(&mut rig);
            rig.closed(EVERY);
            if ordinary_closes_first {
                rig.closed(ORDINARY);
            }
            rig.later(CLOSE_LIMIT);
            assert_eq!(rig.started(), [None]);
            let back = open_as(&mut rig, EVERY, true);
            assert_eq!(back.heard(), [not_updated(Reason::Reopen)]);
            // What was still ending lets go.
            if !ordinary_closes_first {
                rig.closed(ORDINARY);
            }
            rig.closed(ELEVATED);
            rig.tick();
            assert_eq!(rig.started(), [None, Some("spare3".to_owned())]);
            assert!(rig.list().is_none());
        });
    }
}

/// Mutation: the reader told to open sessions when none stays closed.
#[test]
fn with_nothing_left_closed_the_cause_is_told() {
    elevated_rig(|mut rig| {
        let _every = open_as(&mut rig, EVERY, true);
        let _other = open_as(&mut rig, ELEVATED, true);
        rig.begin(EVERY);
        rig.reach_asking();
        rig.agree(EVERY);
        rig.agree(ELEVATED);
        rig.closed(EVERY);
        rig.later(CLOSE_LIMIT);
        let back = open_as(&mut rig, EVERY, true);
        assert_eq!(back.heard(), [not_updated(Reason::DidNotClose)]);
    });
}

/// Mutations: an installer that does not go on starts every session; the one clicked in,
/// refusing at the close, offered the restarting kind, or not told of what stays closed.
#[test]
fn every_way_of_calling_it_off_holds_to_that() {
    elevated_rig(|mut rig| {
        let _all = three_asked(&mut rig);
        rig.stand_in.be_deaf();
        for id in [EVERY, ORDINARY, ELEVATED] {
            rig.closed(id);
        }
        rig.tick();
        assert_eq!(rig.started(), [None, Some("spare3".to_owned())]);
        let back = open_as(&mut rig, EVERY, true);
        assert_eq!(back.heard(), [not_updated(Reason::Reopen)]);
    });
    for ordinary_closes in [true, false] {
        elevated_rig(|mut rig| {
            let [every, ..] = three_asked(&mut rig);
            every.heard();
            rig.say(EVERY, Say::NotClosing);
            if ordinary_closes {
                rig.closed(ORDINARY);
            } else {
                rig.say(ORDINARY, Say::NotClosing);
            }
            rig.closed(ELEVATED);
            rig.tick();
            let told = match ordinary_closes {
                true => not_updated(Reason::Reopen),
                false => offered_to_close(),
            };
            assert_eq!(every.heard(), [Tell::GoOn, told]);
        });
    }
}

/// Mutation: a session taken for elevated because one of its two editors is.
#[test]
fn a_session_with_an_ordinary_editor_is_not_an_elevated_one() {
    elevated_rig(|mut rig| {
        let everyday = None;
        assert!(!is_elevated_session(&rig.editors, &everyday));
        open_as(&mut rig, EVERY, true);
        assert!(is_elevated_session(&rig.editors, &everyday));
        rig.editors.join(9, Who::Everyday, Fake::default());
        assert!(!is_elevated_session(&rig.editors, &everyday));
    });
}
