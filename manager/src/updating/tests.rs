use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Write};
use std::rc::Rc;

use sessions::messages::FromEditor;
use tempfile::TempDir;
use updater::platform::update::testing::{Installer, StandIn};
use updater::platform::update::State;
use updater::testing::{downloads, host, with_state_directory, InForce, Signer};

use super::*;

const INSTALLER: &[u8] = b"the installer the project signed";
const NEW: Version = Version {
    major: 9,
    minor: 9,
    patch: 9,
};
const EVERY: u64 = 1;
const WORK: u64 = 2;
/// Its name is not its key.
const SPACED: u64 = 4;
const UNIX_NOW: i64 = 1_000_000;

#[derive(Clone, Default)]
struct Fake(Rc<RefCell<Vec<Tell>>>, bool);

impl Told for Fake {
    fn tell(&self, tell: &Tell) -> io::Result<()> {
        self.0.borrow_mut().push(tell.clone());
        Ok(())
    }

    fn is_elevated(&self) -> bool {
        self.1
    }
}

impl Fake {
    /// What it was told since the last look, the download's steps left out.
    fn heard(&self) -> Vec<Tell> {
        let mut all = std::mem::take(&mut *self.0.borrow_mut());
        all.retain(|tell| {
            !matches!(
                tell,
                Tell::Notice(
                    Notice::Downloading { .. } | Notice::Checking(_) | Notice::Preparing(_)
                )
            )
        });
        all
    }
}

/// The installer's bytes for every address but the manifest's.
fn serve(installer: Vec<u8>) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/m", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let _ = stream.read(&mut [0; 2048]);
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                installer.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&installer);
        }
    });
    address
}

struct Rig {
    dir: TempDir,
    offer: Offer,
    stand_in: StandIn,
    updating: Updating,
    editors: Editors<Fake>,
    started: Rc<RefCell<Vec<Option<String>>>>,
    /// Whether the list was on disk when each session was started.
    listed_at_start: Rc<RefCell<Vec<bool>>>,
    started_behind: Rc<RefCell<Vec<bool>>>,
    held: BTreeMap<u64, File>,
    now: Instant,
}

/// A Manager that can update to [`NEW`], in a state folder of its own, its server sending
/// `served`.
fn rig_serving(served: &[u8], test: impl FnOnce(Rig)) {
    rig_at(&serve(served.to_vec()), test);
}

/// The same with the server at `address`.
fn rig_at(address: &str, test: impl FnOnce(Rig)) {
    let dir = tempfile::tempdir().unwrap();
    with_state_directory(dir.path().join("downloads"), || {
        let signer = Signer::new();
        let _source = InForce::new(address, &signer.public_key());
        let started: Rc<RefCell<Vec<Option<String>>>> = Rc::default();
        let listed_at_start: Rc<RefCell<Vec<bool>>> = Rc::default();
        let (record, listed) = (Rc::clone(&started), Rc::clone(&listed_at_start));
        let started_behind: Rc<RefCell<Vec<bool>>> = Rc::default();
        let behind_record = Rc::clone(&started_behind);
        let list = dir.path().join("restart.toml");
        let start: Start = Box::new(move |session, behind| {
            record
                .borrow_mut()
                .push(session.as_ref().map(|name| name.key().to_owned()));
            listed.borrow_mut().push(list.exists());
            behind_record.borrow_mut().push(behind);
            Ok(())
        });
        let updating = Updating::new(dir.path(), host(), start);
        test(Rig {
            offer: signer.offer("9.9.9", INSTALLER),
            stand_in: StandIn::new(),
            updating,
            editors: Editors::new(),
            started,
            listed_at_start,
            started_behind,
            held: BTreeMap::new(),
            now: Instant::now(),
            dir,
        });
    });
}

fn rig(test: impl FnOnce(Rig)) {
    rig_serving(INSTALLER, test);
}

fn who(id: u64) -> Who {
    match id {
        EVERY => Who::Everyday,
        _ => Who::Named(SessionName::parse(&name_of(id)).unwrap()),
    }
}

fn name_of(id: u64) -> String {
    match id {
        WORK => "work".to_owned(),
        SPACED => "Vet Notes".to_owned(),
        _ => format!("spare{id}"),
    }
}

impl Rig {
    /// Take the session's lock, as its editor does.
    fn hold(&mut self, id: u64) {
        let session = session_of(&who(id)).unwrap();
        let folder = folder(self.dir.path(), &session);
        std::fs::create_dir_all(&folder).unwrap();
        let file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(folder.join("open.lock"))
            .unwrap();
        file.lock().unwrap();
        self.held.insert(id, file);
    }

    /// An editor of an open session, connected.
    fn open(&mut self, id: u64) -> Fake {
        self.hold(id);
        self.connect(id)
    }

    fn connect(&mut self, id: u64) -> Fake {
        let fake = Fake::default();
        self.editors.join(id, who(id), fake.clone());
        self.updating.joined(&mut self.editors, id, &who(id));
        fake
    }

    fn gone(&mut self, id: u64) {
        self.editors.hear(id, FromEditor::Gone);
    }

    /// The editor ends as told to: it says nothing of it.
    fn closed(&mut self, id: u64) {
        self.held.remove(&id);
        self.gone(id);
    }

    /// The editor ends as its reader's Quit ends it.
    fn quit(&mut self, id: u64) {
        self.say(id, Say::Quitting);
        self.closed(id);
    }

    fn begin(&mut self, id: u64) {
        let source = Source::current().unwrap();
        let platform = self.stand_in.platform();
        self.updating
            .begin(&mut self.editors, id, self.offer, source, platform, NEW);
    }

    fn say(&mut self, id: u64, say: Say) {
        self.updating.said(&mut self.editors, id, say);
    }

    fn tick(&mut self) {
        self.updating.tick(&mut self.editors, self.now, UNIX_NOW);
    }

    fn later(&mut self, span: Duration) {
        self.now += span;
        self.tick();
    }

    fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let started = Instant::now();
        while !done(self) {
            assert!(started.elapsed() < Duration::from_secs(20), "never {what}");
            self.tick();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn is_asking(&self) -> bool {
        matches!(
            self.updating.running,
            Some(Running {
                phase: Phase::Asking(_),
                ..
            })
        )
    }

    /// Run the download, have the installer be ready, and reach the questions.
    fn reach_asking(&mut self) {
        self.until("started", |rig| rig.stand_in.started().is_some());
        self.stand_in.set(State::Ready);
        self.until("asking", Self::is_asking);
    }

    fn agree(&mut self, id: u64) {
        self.say(id, Say::Asking);
        self.say(id, Say::Ready);
        self.tick();
    }

    fn is_over(&self) -> bool {
        self.updating.running.is_none()
    }

    fn list(&self) -> Option<String> {
        std::fs::read_to_string(self.dir.path().join("restart.toml")).ok()
    }

    fn started(&self) -> Vec<Option<String>> {
        self.started.borrow().clone()
    }
}

fn not_updated(why: Reason) -> Tell {
    Tell::Notice(Notice::NotUpdated {
        version: Some(NEW),
        why,
    })
}

fn offered_again() -> Tell {
    Tell::Notice(Notice::Updatable {
        version: NEW,
        size: INSTALLER.len() as u64,
    })
}

/// Two sessions, the everyday one clicked in, both asked.
fn two_asked(rig: &mut Rig) -> (Fake, Fake) {
    let every = rig.open(EVERY);
    let work = rig.open(WORK);
    rig.begin(EVERY);
    rig.reach_asking();
    let asking = Tell::Notice(Notice::AskingAll(NEW));
    assert_eq!(every.heard(), [asking, Tell::AskUnsaved]);
    assert_eq!(work.heard(), [], "one question at a time");
    (every, work)
}

/// TDD 32.33. Mutations: all asked at once; the clicked session not asked first; the time
/// to answer counted from the first question; a session asked after one has refused.
#[test]
fn the_sessions_are_asked_one_at_a_time_the_one_clicked_in_first() {
    rig(|mut rig| {
        let every = rig.open(EVERY);
        let work = rig.open(WORK);
        rig.begin(WORK);
        rig.reach_asking();
        let asking = Tell::Notice(Notice::AskingAll(NEW));
        assert_eq!(work.heard(), [asking, Tell::AskUnsaved]);
        assert_eq!(every.heard(), []);
        let spaced = rig.open(SPACED);
        // However long the first reader takes, the next has the whole time to answer.
        rig.say(WORK, Say::Asking);
        rig.later(ACKNOWLEDGE_LIMIT * 3);
        rig.say(WORK, Say::Ready);
        rig.tick();
        assert_eq!(every.heard(), [Tell::AskUnsaved]);
        assert_eq!(spaced.heard(), [], "one that joined meanwhile is last");
        rig.later(ACKNOWLEDGE_LIMIT - Duration::from_secs(1));
        assert!(rig.is_asking());
        rig.say(EVERY, Say::NotClosing);
        assert_eq!(spaced.heard(), [Tell::GoOn], "nobody is asked for nothing");
        assert!(rig.is_over());
    });
}

/// TDD 32.33. Mutations: closing on the first `ready`; the progress told to every session;
/// the installer told to go on while a lock is held or an editor connected.
#[test]
fn nothing_closes_until_all_agree_and_the_installer_goes_on_when_all_have_ended() {
    rig(|mut rig| {
        let (every, work) = two_asked(&mut rig);
        rig.agree(EVERY);
        assert_eq!(every.heard(), []);
        assert_eq!(work.heard(), [Tell::AskUnsaved]);
        rig.agree(WORK);
        assert_eq!(
            every.heard(),
            [Tell::Notice(Notice::Leaving(NEW)), Tell::Close]
        );
        assert_eq!(work.heard(), [Tell::Close]);
        rig.closed(EVERY);
        // Its lock is let go of and its editor is still there.
        rig.held.remove(&WORK);
        rig.later(Duration::from_secs(1));
        assert!(!rig.updating.has_left(), "an editor has not ended");
        // Its editor's connection has ended and its lock has not.
        rig.gone(WORK);
        rig.hold(WORK);
        rig.later(Duration::from_secs(1));
        assert_eq!(rig.stand_in.installer(), Installer::Running(State::Ready));
        assert!(!rig.updating.has_left());
        rig.held.remove(&WORK);
        rig.tick();
        assert!(rig.updating.has_left());
        assert_eq!(rig.stand_in.installer(), Installer::Proceeded);
        // The clicked one is the installer's to start.
        assert_eq!(rig.stand_in.started().unwrap().instance, None);
        let list = rig.list().unwrap();
        assert!(list.contains("\"work\"") && list.contains("everyday = true"));
        assert_eq!(rig.started(), []);
    });
}

/// TDD 32.33, 32.34. The installer starts the clicked session under its name.
#[test]
fn the_installer_is_told_the_session_clicked_in_and_the_list_holds_every_one() {
    rig(|mut rig| {
        let _every = rig.open(EVERY);
        let _work = rig.open(WORK);
        rig.begin(WORK);
        rig.reach_asking();
        assert_eq!(
            rig.stand_in.started().unwrap().instance.as_deref(),
            Some("work")
        );
        rig.agree(EVERY);
        rig.agree(WORK);
        rig.closed(EVERY);
        rig.closed(WORK);
        rig.tick();
        assert!(rig.updating.has_left());
        let list = rig.list().unwrap();
        assert!(list.contains("everyday = true") && list.contains("\"work\""));
    });
}

/// TDD 32.33. Mutations: one refusal left to the rest; an unanswering editor waited on for
/// ever; a reader's long answer cut off.
#[test]
fn a_refusal_or_an_editor_that_does_not_answer_calls_it_off_for_all() {
    rig(|mut rig| {
        let (every, work) = two_asked(&mut rig);
        rig.agree(EVERY);
        rig.say(WORK, Say::Asking);
        rig.say(WORK, Say::NotClosing);
        assert!(rig.is_over());
        assert_eq!(every.heard(), [Tell::GoOn, not_updated(Reason::Refused)]);
        assert_eq!(work.heard(), [Tell::AskUnsaved, Tell::GoOn]);
        assert_eq!(rig.stand_in.installer(), Installer::Cancelled);
    });
    rig(|mut rig| {
        let (every, work) = two_asked(&mut rig);
        rig.later(ACKNOWLEDGE_LIMIT - Duration::from_millis(1));
        assert!(!rig.is_over());
        rig.later(Duration::from_millis(1));
        assert!(rig.is_over());
        assert_eq!(every.heard(), [Tell::GoOn, not_updated(Reason::NoAnswer)]);
        assert_eq!(work.heard(), [Tell::GoOn]);
    });
    rig(|mut rig| {
        let (every, _work) = two_asked(&mut rig);
        rig.say(EVERY, Say::Asking);
        rig.later(Duration::from_secs(24 * 60 * 60));
        assert!(!rig.is_over());
        assert_eq!(every.heard(), []);
    });
}

/// TDD 32.33. The reader who refused in the session clicked in needs no telling why.
#[test]
fn refusing_or_cancelling_where_it_was_asked_for_offers_the_version_again() {
    for say in [Say::NotClosing, Say::Cancel] {
        rig(|mut rig| {
            let (every, work) = two_asked(&mut rig);
            // Only the session clicked in can cancel.
            rig.say(WORK, Say::Cancel);
            assert!(!rig.is_over());
            rig.say(EVERY, say.clone());
            assert!(rig.is_over(), "{say:?}");
            assert_eq!(every.heard(), [Tell::GoOn, offered_again()]);
            assert_eq!(work.heard(), [Tell::GoOn]);
            assert_eq!(rig.stand_in.installer(), Installer::Cancelled);
        });
    }
}

/// TDD 32.33, 33.18: a session held by an editor with no Manager, as after the last one
/// was lost, stops an update before anything is downloaded. Mutations: an unconnected open
/// session passed over before the download; called off at once; waited for without end; the wait
/// told as one for answers.
#[test]
fn an_open_session_that_never_joins_stops_it_before_the_download() {
    rig(|mut rig| {
        let every = rig.open(EVERY);
        rig.hold(WORK);
        rig.begin(EVERY);
        assert_eq!(every.heard(), [Tell::Notice(Notice::Awaiting(NEW))]);
        rig.later(JOIN_WAIT - Duration::from_secs(1));
        assert!(rig.updating.is_busy() && every.heard().is_empty());
        rig.later(Duration::from_secs(2));
        assert!(!rig.updating.is_busy());
        assert!(rig.stand_in.started().is_none());
        assert_eq!(
            every.heard(),
            [Tell::GoOn, not_updated(Reason::NotConnected)]
        );
    });
}

/// TDD 32.33: an editor just started holds its session before it has joined. Mutations: the
/// update called off under it; not begun once it has joined.
#[test]
fn a_session_that_joins_late_holds_the_download_only_until_then() {
    rig(|mut rig| {
        let every = rig.open(EVERY);
        rig.hold(WORK);
        rig.begin(EVERY);
        rig.tick();
        assert!(rig.updating.running.is_none(), "the control");
        rig.connect(WORK);
        rig.until("started", |rig| rig.stand_in.started().is_some());
        assert!(!every.heard().contains(&Tell::GoOn));
    });
}

/// TDD 32.33. Mutation: a Cancel unheard while the download waits.
#[test]
fn an_update_that_waits_for_a_session_can_be_cancelled() {
    rig(|mut rig| {
        let every = rig.open(EVERY);
        rig.hold(WORK);
        rig.begin(EVERY);
        every.heard();
        rig.say(EVERY, Say::Cancel);
        assert!(!rig.updating.is_busy());
        assert_eq!(every.heard(), [Tell::GoOn, offered_again()]);
    });
}

/// TDD 32.33. Mutation: an unconnected open session passed over before closing.
#[test]
fn an_open_session_that_is_not_connected_calls_it_off() {
    rig(|mut rig| {
        let every = rig.open(EVERY);
        rig.begin(EVERY);
        rig.reach_asking();
        every.heard();
        rig.hold(WORK);
        rig.agree(EVERY);
        assert!(rig.is_over());
        assert_eq!(
            every.heard(),
            [Tell::GoOn, not_updated(Reason::NotConnected)]
        );
    });
}

/// TDD 32.33. A session killed while it is asked has gone: there is none to close and open
/// again. Its connection can end before its lock is free. Mutations: told as a session that
/// runs and cannot be reached, at once or after the moment it has to let go.
#[test]
fn a_session_killed_while_asked_is_told_as_one_that_did_not_answer() {
    rig(|mut rig| {
        let (every, _work) = two_asked(&mut rig);
        rig.say(WORK, Say::Ready);
        rig.gone(WORK);
        rig.agree(EVERY);
        rig.tick();
        assert!(!rig.is_over(), "it may still run");
        assert_eq!(every.heard(), [], "nothing closes meanwhile");
        rig.held.remove(&WORK);
        rig.tick();
        assert!(rig.is_over());
        assert_eq!(every.heard(), [Tell::GoOn, not_updated(Reason::NoAnswer)]);
    });
}

/// TDD 32.33. Mutations: an editor that has gone taken as ready; one whose session its
/// reader has closed waited for; a crash, which frees the lock, taken for a quit.
#[test]
fn an_editor_that_goes_while_asked_calls_it_off_unless_its_session_closed() {
    rig(|mut rig| {
        let (every, _work) = two_asked(&mut rig);
        rig.say(WORK, Say::Asking);
        rig.say(WORK, Say::Ready);
        rig.gone(WORK);
        rig.tick();
        rig.later(GONE_GRACE);
        assert!(rig.is_over());
        assert_eq!(
            every.heard(),
            [Tell::GoOn, not_updated(Reason::NotConnected)]
        );
    });
    rig(|mut rig| {
        let (every, _work) = two_asked(&mut rig);
        // Killed: its lock is free and it said nothing.
        rig.say(WORK, Say::Asking);
        rig.held.remove(&WORK);
        rig.gone(WORK);
        rig.tick();
        assert!(rig.is_over(), "at once");
        assert_eq!(every.heard(), [Tell::GoOn, not_updated(Reason::NoAnswer)]);
    });
    rig(|mut rig| {
        let (every, _work) = two_asked(&mut rig);
        rig.quit(WORK);
        rig.later(GONE_GRACE);
        assert!(!rig.is_over());
        rig.agree(EVERY);
        assert_eq!(
            every.heard(),
            [Tell::Notice(Notice::Leaving(NEW)), Tell::Close]
        );
    });
}

/// TDD 32.33. Mutation: a session opened during the questions not asked.
#[test]
fn a_session_opened_while_the_others_are_asked_is_asked_too() {
    rig(|mut rig| {
        let every = rig.open(EVERY);
        rig.begin(EVERY);
        rig.reach_asking();
        every.heard();
        let work = rig.open(WORK);
        assert_eq!(work.heard(), []);
        rig.agree(EVERY);
        assert_eq!(every.heard(), []);
        assert_eq!(work.heard(), [Tell::AskUnsaved]);
    });
}

/// TDD 32.33. Mutations: the sessions that closed left closed; those still ending not
/// waited for; the reason told to nobody.
#[test]
fn one_that_does_not_end_calls_it_off_and_the_closed_ones_come_back() {
    for refuses in [true, false] {
        rig(|mut rig| {
            let (every, work) = two_asked(&mut rig);
            let third = rig.open(3);
            rig.agree(3);
            rig.agree(EVERY);
            rig.agree(WORK);
            for one in [&every, &work, &third] {
                one.heard();
            }
            rig.closed(EVERY);
            let why = if refuses {
                // A document changed after `ready`, and its reader keeps it.
                rig.say(WORK, Say::NotClosing);
                rig.tick();
                assert!(!rig.is_over(), "the third is still ending");
                rig.closed(3);
                rig.tick();
                Reason::Refused
            } else {
                rig.later(CLOSE_LIMIT - Duration::from_secs(1));
                assert!(!rig.is_over());
                rig.later(Duration::from_secs(1));
                Reason::DidNotClose
            };
            assert!(rig.is_over());
            assert_eq!(work.heard(), [Tell::GoOn]);
            let expected: &[Option<String>] = if refuses {
                &[None, Some("spare3".to_owned())]
            } else {
                &[None]
            };
            assert_eq!(rig.started(), expected);
            assert!(rig.list().is_none());
            assert_eq!(rig.stand_in.installer(), Installer::Cancelled);
            // The session clicked in says why, once it is back.
            assert!(rig.updating.is_busy());
            let back = rig.open(EVERY);
            assert_eq!(back.heard(), [not_updated(why)]);
            // The watch on those still open ends.
            rig.later(CLOSE_LIMIT);
            assert!(!rig.updating.is_busy());
        });
    }
}

/// TDD 32.33. Mutations: the list left behind; the sessions not started; the one clicked
/// in started behind the others.
#[test]
fn an_installer_that_cannot_be_told_to_go_on_has_every_session_started_again() {
    rig(|mut rig| {
        let (_every, _work) = two_asked(&mut rig);
        rig.agree(EVERY);
        rig.agree(WORK);
        rig.stand_in.be_deaf();
        rig.closed(EVERY);
        rig.closed(WORK);
        rig.tick();
        assert!(!rig.updating.has_left());
        assert_eq!(rig.started(), [None, Some("work".to_owned())]);
        assert_eq!(*rig.started_behind.borrow(), [false, true]);
        assert!(rig.list().is_none());
        let back = rig.open(EVERY);
        assert_eq!(back.heard(), [not_updated(Reason::InstallerFailed)]);
    });
}

/// TDD 32.33. Mutation: an installer that ended during the questions not noticed.
#[test]
fn an_installer_that_ends_while_the_reader_is_asked_calls_it_off() {
    rig(|mut rig| {
        let (every, work) = two_asked(&mut rig);
        rig.say(EVERY, Say::Asking);
        rig.say(WORK, Say::Asking);
        rig.stand_in.set(State::Ended(1));
        rig.until("over", Rig::is_over);
        assert_eq!(
            every.heard(),
            [Tell::GoOn, not_updated(Reason::InstallerFailed)]
        );
        assert_eq!(work.heard(), [Tell::GoOn]);
    });
}

/// TDD 32.33. Mutation: a second update begun beside the first; a separate copy's taken.
#[test]
fn there_is_one_update_at_a_time_and_only_a_session_asks_for_it() {
    rig(|mut rig| {
        let every = rig.open(EVERY);
        let work = rig.open(WORK);
        let separate = Fake::default();
        rig.editors.join(9, Who::Separate, separate.clone());
        rig.begin(9);
        assert!(rig.is_over());
        rig.begin(EVERY);
        rig.begin(WORK);
        assert_eq!(work.heard(), [not_updated(Reason::AnotherUpdate)]);
        rig.reach_asking();
        assert_eq!(rig.stand_in.started().unwrap().instance, None);
        every.heard();
        // A separate copy holds no session and is asked nothing.
        assert_eq!(separate.heard(), []);
    });
}

/// TDD 32.15. Mutation: progress told to another session.
#[test]
fn the_steps_are_told_to_the_session_clicked_in_alone() {
    rig(|mut rig| {
        let every = rig.open(EVERY);
        let work = rig.open(WORK);
        rig.begin(EVERY);
        rig.until("started", |rig| rig.stand_in.started().is_some());
        rig.tick();
        let told = every.0.borrow().clone();
        assert!(
            told.contains(&Tell::Notice(Notice::Preparing(NEW))),
            "{told:?}"
        );
        assert_eq!(work.0.borrow().len(), 0);
    });
}

/// TDD 32.14. Mutation: an installer started from bytes that were not signed.
#[test]
fn a_download_that_is_not_what_was_signed_is_never_started() {
    rig_serving(b"something else, of the same size", |mut rig| {
        let every = rig.open(EVERY);
        rig.begin(EVERY);
        rig.until("over", Rig::is_over);
        assert_eq!(
            every.heard(),
            [Tell::GoOn, not_updated(Reason::NotWhatWasSigned)]
        );
        assert!(rig.stand_in.started().is_none());
    });
}

/// TDD 32.15, 32.33.
#[test]
fn an_update_ends_when_the_session_that_asked_goes() {
    rig(|mut rig| {
        let (_every, work) = two_asked(&mut rig);
        rig.quit(EVERY);
        rig.tick();
        assert!(rig.is_over());
        assert_eq!(work.heard(), [Tell::GoOn]);
    });
}

/// TDD 32.34. Mutations: a session open already started twice; the list removed only
/// after the starts; one started in front.
#[test]
fn a_new_manager_starts_the_listed_sessions_that_are_not_open() {
    rig(|mut rig| {
        let names = [
            None,
            SessionName::parse("work").ok(),
            SessionName::parse("spare3").ok(),
        ];
        restart::save(rig.dir.path(), &names, UNIX_NOW).unwrap();
        rig.hold(WORK);
        rig.updating.resume(rig.now, UNIX_NOW + 1);
        assert_eq!(rig.started(), [None, Some("spare3".to_owned())]);
        assert_eq!(*rig.listed_at_start.borrow(), [false, false]);
        assert_eq!(*rig.started_behind.borrow(), [true, true]);
        rig.updating.resume(rig.now, UNIX_NOW + 2);
        assert_eq!(rig.started().len(), 2);
    });
}

/// TDD 32.16. Mutation: download it, or call it a failure.
#[test]
fn a_version_already_installed_is_said_to_be_and_nothing_is_started() {
    rig(|mut rig| {
        let every = rig.open(EVERY);
        rig.stand_in.install("9.9.10");
        rig.begin(EVERY);
        rig.until("over", Rig::is_over);
        let installed = Version { patch: 10, ..NEW };
        assert_eq!(every.heard(), [Tell::Notice(Notice::Installed(installed))]);
        assert!(rig.stand_in.started().is_none());
    });
}

/// TDD 32.14. Mutations: cancel heard only once the sessions are asked; the download left,
/// or its removal tried only once.
#[test]
fn cancelling_while_the_installer_gets_ready_offers_it_again_and_removes_the_download() {
    rig(|mut rig| {
        let every = rig.open(EVERY);
        rig.begin(EVERY);
        rig.until("started", |rig| rig.stand_in.started().is_some());
        // Where it was really put: an administrator's is not under this state folder.
        let [folder] = &downloads()[..] else {
            panic!("one download: {:?}", downloads());
        };
        let usual = std::fs::metadata(folder).unwrap().permissions();
        let mut fixed = usual.clone();
        fixed.set_readonly(true);
        std::fs::set_permissions(folder, fixed).unwrap();
        rig.say(EVERY, Say::Cancel);
        assert!(rig.is_over());
        // Until the first try to remove it has failed: one that comes later is no retry.
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(every.heard(), [Tell::GoOn, offered_again()]);
        assert_eq!(rig.stand_in.installer(), Installer::Cancelled);
        if !folder.exists() {
            println!("SKIPPED [32.14 removal]: this system empties a read-only folder");
            return;
        }
        std::fs::set_permissions(folder, usual).unwrap();
        rig.until("removed", |_| !folder.exists());
    });
}

/// Both agreed and told to close, their words read.
fn two_closing(rig: &mut Rig) -> (Fake, Fake) {
    let (every, work) = two_asked(rig);
    rig.agree(EVERY);
    rig.agree(WORK);
    every.heard();
    work.heard();
    (every, work)
}

/// TDD 32.33. Mutation: closed on the `ready` of one that has since gone.
#[test]
fn one_that_has_gone_since_it_was_ready_holds_the_close() {
    rig(|mut rig| {
        let (every, work) = two_asked(&mut rig);
        rig.say(WORK, Say::Ready);
        rig.say(WORK, Say::Quitting);
        rig.gone(WORK);
        rig.agree(EVERY);
        assert_eq!(every.heard(), [], "it still holds its session");
        rig.later(GONE_GRACE);
        assert!(rig.is_over());
        assert_eq!(
            every.heard(),
            [Tell::GoOn, not_updated(Reason::NotConnected)]
        );
        assert_eq!(work.heard(), []);
    });
}

/// TDD 32.34. Mutation: a refusal ends the wait for those still ending.
#[test]
fn a_call_off_waits_for_the_sessions_still_ending() {
    rig(|mut rig| {
        two_closing(&mut rig);
        rig.say(EVERY, Say::NotClosing);
        rig.tick();
        assert!(!rig.is_over(), "one is still ending");
        rig.closed(WORK);
        rig.tick();
        assert!(rig.is_over());
        assert_eq!(rig.started(), [Some("work".to_owned())]);
    });
}

/// TDD 32.33, 32.34. Mutations: the list written once they have closed; closing with none.
#[test]
fn every_session_is_listed_before_any_is_told_to_close() {
    rig(|mut rig| {
        two_closing(&mut rig);
        let list = rig.list().expect("written at the close");
        assert!(list.contains("everyday = true") && list.contains("\"work\""));
    });
    rig(|mut rig| {
        let (every, work) = two_asked(&mut rig);
        // A folder where the list goes cannot be written over.
        std::fs::create_dir(rig.dir.path().join("restart.toml")).unwrap();
        rig.agree(EVERY);
        rig.agree(WORK);
        assert!(rig.is_over());
        assert_eq!(every.heard(), [Tell::GoOn, not_updated(Reason::WentWrong)]);
        assert_eq!(
            work.heard(),
            [Tell::AskUnsaved, Tell::GoOn],
            "nothing closes"
        );
    });
}

/// TDD 32.34. Mutations: what has closed forgotten with the Manager; the list removed.
#[test]
fn a_manager_that_ends_during_the_close_leaves_the_list_to_the_next() {
    rig(|mut rig| {
        two_closing(&mut rig);
        rig.closed(EVERY);
        // It dies: nothing of the update is carried on.
        rig.updating.running = None;
        assert_eq!(rig.started(), []);
        // The next one, as `work` is still on its way out.
        rig.updating.resume(rig.now, UNIX_NOW);
        assert_eq!(rig.started(), [None]);
        rig.closed(WORK);
        rig.tick();
        assert_eq!(rig.started(), [None, Some("work".to_owned())]);
    });
}

/// TDD 32.33. A session held up as the update is called off may close all the same.
/// Mutations: looked at once; started although its reader quit it, or while its editor is
/// still being heard.
#[test]
fn a_session_that_closes_after_the_call_off_is_started_unless_its_reader_quit_it() {
    let held_up = |rig: &mut Rig| {
        two_closing(rig);
        rig.closed(EVERY);
        rig.later(CLOSE_LIMIT);
        assert!(rig.is_over());
        assert_eq!(rig.started(), [None]);
        rig.open(EVERY);
        assert!(rig.updating.is_busy(), "it is watched");
    };
    rig(|mut rig| {
        held_up(&mut rig);
        rig.held.remove(&WORK);
        rig.tick();
        assert_eq!(rig.started(), [None], "its last words are not in");
        rig.gone(WORK);
        rig.tick();
        assert_eq!(rig.started(), [None, Some("work".to_owned())]);
    });
    rig(|mut rig| {
        held_up(&mut rig);
        rig.quit(WORK);
        rig.tick();
        assert_eq!(rig.started(), [None]);
    });
}

/// TDD 32.33. Mutation: a session its reader quit during the close started again.
#[test]
fn a_session_quit_during_the_close_stays_closed() {
    rig(|mut rig| {
        two_closing(&mut rig);
        rig.quit(WORK);
        rig.say(EVERY, Say::NotClosing);
        rig.closed(EVERY);
        rig.tick();
        assert!(rig.is_over());
        assert_eq!(rig.started(), [None]);
    });
}

/// TDD 32.34. Mutation: one open as the next Manager looks passed over for good.
#[test]
fn a_listed_session_still_ending_is_started_when_it_lets_go() {
    rig(|mut rig| {
        let names = [SessionName::parse("work").ok()];
        restart::save(rig.dir.path(), &names, UNIX_NOW).unwrap();
        rig.hold(WORK);
        rig.updating.resume(rig.now, UNIX_NOW);
        rig.tick();
        assert_eq!(rig.started(), []);
        rig.held.remove(&WORK);
        rig.tick();
        assert_eq!(rig.started(), [Some("work".to_owned())]);
    });
}

/// TDD 32.17. Mutation: told to the editor whose session has closed, which is on its way.
#[test]
fn the_reason_for_a_closed_session_waits_for_the_one_started() {
    rig(|mut rig| {
        let (every, _work) = two_closing(&mut rig);
        // Its lock is let go of and its connection has yet to end.
        rig.held.remove(&EVERY);
        rig.later(CLOSE_LIMIT);
        assert_eq!(every.heard(), [Tell::GoOn]);
        rig.gone(EVERY);
        assert_eq!(rig.open(EVERY).heard(), [not_updated(Reason::DidNotClose)]);
    });
}

/// TDD 8.16, 32.34. Mutation: the folder's name, which has lost its capitals, taken for
/// the name.
#[test]
fn a_session_is_started_under_the_name_it_was_given() {
    rig(|mut rig| {
        rig.open(SPACED);
        rig.begin(SPACED);
        rig.reach_asking();
        assert_eq!(
            rig.stand_in.started().unwrap().instance.as_deref(),
            Some("Vet Notes")
        );
        rig.agree(SPACED);
        assert!(rig.list().unwrap().contains("\"Vet Notes\""));
    });
}

/// TDD 32.14. Mutation: no more threads refused: an update begun while the last one's
/// download is still being removed.
#[test]
fn no_update_begins_while_a_download_is_being_removed() {
    rig(|mut rig| {
        let every = rig.open(EVERY);
        let (done, wait) = std::sync::mpsc::channel::<()>();
        rig.updating.sweeping = Some(std::thread::spawn(move || {
            let _ = wait.recv();
        }));
        rig.begin(EVERY);
        assert!(rig.is_over());
        assert_eq!(every.heard(), [not_updated(Reason::AnotherUpdate)]);
        drop(done);
        rig.until("free", |rig| {
            rig.updating
                .sweeping
                .as_ref()
                .is_some_and(|s| s.is_finished())
        });
        rig.begin(EVERY);
        assert!(!rig.is_over());
    });
}

/// TDD 32.33. A quit ends its connection a moment before its process lets go of the
/// session. Mutations: no grace for that; a quit that never lets go passed over.
#[test]
fn a_quit_has_a_moment_to_let_go_of_its_session() {
    rig(|mut rig| {
        let (every, _work) = two_asked(&mut rig);
        rig.say(WORK, Say::Quitting);
        rig.gone(WORK);
        rig.tick();
        rig.later(GONE_GRACE - Duration::from_millis(1));
        assert!(!rig.is_over(), "it is only on its way out");
        rig.held.remove(&WORK);
        rig.later(GONE_GRACE);
        assert!(!rig.is_over());
        rig.agree(EVERY);
        assert_eq!(
            every.heard(),
            [Tell::Notice(Notice::Leaving(NEW)), Tell::Close]
        );
    });
    rig(|mut rig| {
        let (every, _work) = two_asked(&mut rig);
        rig.say(WORK, Say::Quitting);
        rig.gone(WORK);
        rig.tick();
        rig.later(GONE_GRACE);
        assert!(rig.is_over(), "it still holds its session");
        assert_eq!(
            every.heard(),
            [Tell::GoOn, not_updated(Reason::NotConnected)]
        );
    });
}

/// TDD 32.15, 32.33. A session opened once the others were told to close was asked nothing.
/// Mutations: the installer told to go on under it; it waited for without end; one that has
/// joined not taken for a reason to call it off.
#[test]
fn a_session_opened_while_the_others_close_calls_it_off() {
    for joins in [true, false] {
        rig(|mut rig| {
            two_closing(&mut rig);
            let late = if joins {
                Some(rig.open(3))
            } else {
                rig.hold(3);
                None
            };
            rig.closed(EVERY);
            rig.closed(WORK);
            rig.tick();
            assert!(!rig.updating.has_left(), "a session is open");
            let why = if joins {
                Reason::NotConnected
            } else {
                assert!(!rig.is_over());
                assert_eq!(rig.stand_in.installer(), Installer::Running(State::Ready));
                rig.later(CLOSE_LIMIT);
                rig.tick();
                Reason::DidNotClose
            };
            assert!(rig.is_over());
            assert_eq!(rig.stand_in.installer(), Installer::Cancelled);
            assert_eq!(rig.started(), [None, Some("work".to_owned())]);
            assert!(rig.list().is_none());
            if let Some(late) = late {
                assert_eq!(late.heard(), [Tell::GoOn]);
            }
            assert_eq!(rig.open(EVERY).heard(), [not_updated(why)]);
        });
    }
}

/// TDD 32.33. Mutations: a separate copy told to close or to go on, which ends it or takes
/// back what was never asked; its connection, or a session it has borrowed, waited for.
#[test]
fn a_separate_copy_is_told_nothing_and_holds_nothing_up() {
    for goes_through in [true, false] {
        rig(|mut rig| {
            let separate = Fake::default();
            rig.editors.join(9, Who::Separate, separate.clone());
            let borrowed = rig.dir.path().join("instances").join("borrowed");
            std::fs::create_dir_all(&borrowed).unwrap();
            let lent = sessions::lock::open_lent_lock(&borrowed).unwrap();
            lent.lock().unwrap();
            two_asked(&mut rig);
            rig.updating.joined(&mut rig.editors, 9, &Who::Separate);
            rig.agree(EVERY);
            if goes_through {
                rig.agree(WORK);
                assert!(!rig.list().unwrap().contains("borrowed"));
                rig.closed(EVERY);
                rig.closed(WORK);
                rig.tick();
                assert!(rig.updating.has_left());
            } else {
                rig.say(WORK, Say::NotClosing);
                assert!(rig.is_over());
            }
            assert_eq!(separate.heard(), []);
        });
    }
}

/// TDD 32.17. Mutations: the reason told to whichever session joins next; a Manager that
/// waits for ever for one that does not come back.
#[test]
fn the_reason_waits_a_while_for_its_own_session_alone() {
    let called_off = |rig: &mut Rig| {
        two_closing(rig);
        rig.closed(EVERY);
        rig.say(WORK, Say::NotClosing);
        rig.tick();
        assert!(rig.is_over() && rig.updating.is_busy());
    };
    rig(|mut rig| {
        called_off(&mut rig);
        assert_eq!(rig.open(3).heard(), []);
        assert_eq!(rig.open(EVERY).heard(), [not_updated(Reason::Refused)]);
    });
    rig(|mut rig| {
        called_off(&mut rig);
        rig.later(OWED_LIMIT);
        assert!(!rig.updating.is_busy(), "nothing keeps the Manager");
        assert_eq!(rig.open(EVERY).heard(), []);
    });
}

/// TDD 32.33. Mutation: its reader, who chose it, told that a session was not closed.
#[test]
fn the_session_clicked_in_that_refuses_at_the_close_is_offered_it_again() {
    rig(|mut rig| {
        let (every, _work) = two_closing(&mut rig);
        rig.closed(WORK);
        rig.say(EVERY, Say::NotClosing);
        rig.tick();
        assert!(rig.is_over());
        assert_eq!(every.heard(), [Tell::GoOn, offered_again()]);
        assert_eq!(rig.started(), [Some("work".to_owned())]);
    });
}

/// TDD 32.16, 32.17. Another copy's installer was first. Mutation: the questions left up in
/// every session.
#[test]
fn a_version_installed_during_the_questions_takes_them_back() {
    rig(|mut rig| {
        let (every, work) = two_asked(&mut rig);
        rig.say(EVERY, Say::Asking);
        rig.say(WORK, Say::Asking);
        rig.stand_in.install("9.9.9");
        rig.stand_in.set(State::Ended(1));
        rig.until("over", Rig::is_over);
        assert_eq!(
            every.heard(),
            [Tell::GoOn, Tell::Notice(Notice::Installed(NEW))]
        );
        assert_eq!(work.heard(), [Tell::GoOn]);
    });
}

/// TDD 32.33: what cannot be listed cannot be asked. Mutation: taken for no session.
#[test]
fn sessions_that_cannot_be_listed_call_it_off_before_anybody_is_asked() {
    rig(|mut rig| {
        let every = rig.open(EVERY);
        std::fs::write(rig.dir.path().join("instances"), "no folder").unwrap();
        rig.begin(EVERY);
        rig.until("started", |rig| rig.stand_in.started().is_some());
        rig.stand_in.set(State::Ready);
        rig.until("over", Rig::is_over);
        assert_eq!(every.heard(), [Tell::GoOn, not_updated(Reason::WentWrong)]);
    });
}

/// TDD 32.33: Setup waits for the program that started it, by name. Mutation: either name
/// changed alone.
#[test]
fn setup_takes_this_program_for_one_of_its_own() {
    let setup = include_str!("../../../packaging/windows/scribobulate.iss");
    let name = sessions::manager::PROGRAM.trim_end_matches(".exe");
    assert!(setup.contains(&format!("#define ManagerExeName \"{name}.exe\"")));
}

/// TDD 33.22. Mutations: Setup goes on to the start after its message; a second way to start a
/// program; the finished page's launch in a silent run; no word where the Manager is gone; an
/// installation for all users taken for one user's.
#[test]
fn a_setup_told_to_start_nothing_ends_at_its_message() {
    let setup = include_str!("../../../packaging/windows/update.iss").replace("\r\n", "\n");
    let start = setup
        .split("procedure UpdStart(")
        .nth(1)
        .expect("the start");
    let start = start.split("\nend;").next().unwrap_or_default();
    let ends = "  if UpdNoStart then begin\n    UpdTell(Reason);\n    exit;\n  end;\n";
    let told = start.find(ends).expect("it ends there");
    assert!(told < start.find("ExecAsOriginalUser(").expect("the control"));
    assert_eq!(setup.matches("ExecAsOriginalUser(").count(), 1);
    assert!(!setup.contains(" Exec(") && !setup.contains("ShellExec("));

    let gone =
        "if UpdTellsRefusal and ((UpdAsked = 0) or (UpdWaitOne(UpdAsked, 0) = 0)) then\n      \
                UpdStart('failed');";
    assert!(setup.contains(gone));
    let whose = setup.find("  if UpdNoStart and UpdMistakesWhose(Handles[1]) then begin");
    assert!(whose.is_some() && whose < setup.find("  UpdSetEvent(Ready);"));

    let installer = include_str!("../../../packaging/windows/scribobulate.iss");
    let installer = installer.replace("\r\n", "\n");
    let run = installer.split("\n[Run]\n").nth(1).expect("the section");
    let run = run.split("\n;").next().unwrap_or_default();
    assert!(run.contains("Filename:"), "the control");
    assert_eq!(
        run.matches("Filename:").count(),
        run.matches("skipifsilent").count()
    );
}

mod elevated_tests;
mod late_tests;

/// TDD 32.15. Mutation: a `ready` kept once its reader's quit asks again, so that the others
/// close while that question is unanswered.
#[test]
fn a_session_that_takes_its_ready_back_holds_the_close() {
    rig(|mut rig| {
        let (every, work) = two_asked(&mut rig);
        rig.agree(EVERY);
        assert_eq!(work.heard(), [Tell::AskUnsaved]);
        rig.say(EVERY, Say::Asking);
        rig.agree(WORK);
        assert!(rig.is_asking());
        assert_eq!((every.heard(), work.heard()), (vec![], vec![]));
        rig.say(EVERY, Say::Ready);
        rig.tick();
        assert_eq!(work.heard(), [Tell::Close]);
    });
}

/// TDD 32.33: a session is one, however its name is spelled. Mutation: names compared as
/// typed, so that one quit and opened again as `Work` counts as open and not connected.
#[test]
fn a_session_opened_again_under_another_spelling_replaces_the_one_quit() {
    rig(|mut rig| {
        let (every, _work) = two_asked(&mut rig);
        rig.quit(WORK);
        rig.hold(WORK);
        let again = Who::Named(SessionName::parse("Work").unwrap());
        rig.editors.join(9, again.clone(), Fake::default());
        rig.updating.joined(&mut rig.editors, 9, &again);
        rig.tick();
        rig.later(GONE_GRACE);
        assert!(!rig.is_over());
        assert_eq!(every.heard(), []);
    });
}

/// TDD 32.33. Mutation: one that opened during the download and has not joined passed over.
#[test]
fn an_unconnected_session_opened_during_the_download_stops_it_before_anybody_is_asked() {
    rig(|mut rig| {
        let every = rig.open(EVERY);
        rig.begin(EVERY);
        rig.until("started", |rig| rig.stand_in.started().is_some());
        rig.hold(WORK);
        rig.stand_in.set(State::Ready);
        rig.until("over", Rig::is_over);
        assert_eq!(
            every.heard(),
            [Tell::GoOn, not_updated(Reason::NotConnected)]
        );
    });
}

/// TDD 32.21, 32.33. Mutation: a second request takes the place of the one that waits.
#[test]
fn an_update_that_waits_for_a_session_is_the_only_one() {
    rig(|mut rig| {
        let every = rig.open(EVERY);
        let work = rig.open(WORK);
        rig.hold(SPACED);
        rig.begin(EVERY);
        rig.begin(WORK);
        assert_eq!(work.heard(), [not_updated(Reason::AnotherUpdate)]);
        // Only the session clicked in can cancel.
        rig.say(WORK, Say::Cancel);
        assert!(rig.updating.is_busy());
        rig.say(EVERY, Say::Cancel);
        assert_eq!(every.heard()[1..], [Tell::GoOn, offered_again()]);
    });
}

/// TDD 32.15, 32.33. Mutation: still waited with once the editor that asked has gone.
#[test]
fn an_update_that_waits_for_a_session_ends_with_the_one_that_asked() {
    rig(|mut rig| {
        rig.open(EVERY);
        rig.hold(SPACED);
        rig.begin(EVERY);
        assert!(rig.updating.is_busy(), "the control");
        rig.quit(EVERY);
        rig.tick();
        assert!(!rig.updating.is_busy());
    });
}
