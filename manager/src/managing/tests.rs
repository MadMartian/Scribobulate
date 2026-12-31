use std::cell::RefCell;
use std::io;
use std::rc::Rc;

use sessions::lock::SessionLock;
use sessions::messages::FromEditor;
use tempfile::TempDir;
use updater::platform::update::testing::StandIn;

use super::*;

const VET: u64 = 7;

#[derive(Clone, Default)]
struct Fake(Rc<RefCell<Vec<Tell>>>);

impl Told for Fake {
    fn tell(&self, tell: &Tell) -> io::Result<()> {
        self.0.borrow_mut().push(tell.clone());
        Ok(())
    }

    fn is_elevated(&self) -> bool {
        false
    }
}

fn name(raw: &str) -> SessionName {
    SessionName::parse(raw).unwrap()
}

fn delete(raw: &str) -> Change {
    Change::Delete {
        name: name(raw),
        unsaved: 0,
    }
}

fn rename(from: &str, to: &str) -> Change {
    Change::Rename {
        from: name(from),
        to: name(to),
    }
}

/// A Manager's part over a state folder of its own. A change on the disk waits in `disk`
/// until [`Rig::work`] makes it.
struct Rig {
    dir: TempDir,
    managing: Managing,
    editors: Editors<Fake>,
    disk: Rc<RefCell<Vec<Change>>>,
    vet: Fake,
    now: Instant,
}

impl Rig {
    /// The closed sessions "Vet notes" and "Work".
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        for one in ["Vet notes", "Work"] {
            alter::create(dir.path(), &name(one)).unwrap();
        }
        let disk: Rc<RefCell<Vec<Change>>> = Rc::default();
        let queue = Rc::clone(&disk);
        Self {
            managing: Managing::new(
                dir.path(),
                Box::new(move |change| queue.borrow_mut().push(change)),
            ),
            editors: Editors::new(),
            disk,
            vet: Fake::default(),
            now: Instant::now(),
            dir,
        }
    }

    /// The same with "Vet notes" open, and its lock.
    fn with_vet_open() -> (Self, SessionLock) {
        let mut rig = Self::new();
        let lock = rig.claim("Vet notes");
        let who = Who::Named(name("Vet notes"));
        rig.editors.join(VET, who, rig.vet.clone());
        (rig, lock)
    }

    fn claim(&self, raw: &str) -> SessionLock {
        let folder = store::folder(self.dir.path(), &name(raw));
        SessionLock::claim(&folder).unwrap().expect("nobody has it")
    }

    fn begin(&mut self, change: Change) -> Option<Outcome> {
        self.managing
            .begin(&mut self.editors, change, false, self.now)
    }

    fn say(&mut self, said: Say) -> Option<Outcome> {
        let said = self.editors.hear(VET, FromEditor::Said(said)).unwrap();
        self.managing.said(&mut self.editors, VET, &said, self.now)
    }

    fn tick(&mut self) -> Option<Outcome> {
        self.managing.tick(&mut self.editors, self.now)
    }

    fn ends(&mut self) {
        self.editors.hear(VET, FromEditor::Gone);
    }

    /// Make the change that waits on the disk.
    fn work(&mut self) -> Option<Outcome> {
        let change = self.disk.borrow_mut().pop().expect("a change on the disk");
        self.managing.done(carry_out(self.dir.path(), &change))
    }

    fn sessions(&self) -> Vec<String> {
        let all = store::list(self.dir.path()).unwrap();
        all.iter().map(|one| one.name.shown().to_owned()).collect()
    }

    fn heard(&self) -> Vec<Tell> {
        std::mem::take(&mut *self.vet.0.borrow_mut())
    }

    /// Nothing is waited for, the disk is not to be touched, and both sessions are there.
    fn left_alone(&self) {
        assert!(!self.managing.is_busy());
        assert!(self.disk.borrow().is_empty());
        assert_eq!(self.sessions(), ["Vet notes", "Work"]);
    }
}

fn words(outcome: Option<Outcome>) -> String {
    outcome.expect("it is over").to_string()
}

/// TDD 33.11. Mutations: a closed session's change sent to an editor; its outcome lost.
#[test]
fn a_closed_session_is_changed_on_the_disk() {
    let mut rig = Rig::new();
    assert!(rig.begin(Change::Add(name("Trip"))).is_none());
    assert_eq!(words(rig.work()), "“Trip” was added.");
    assert!(rig.begin(rename("Trip", "Holiday")).is_none());
    assert_eq!(words(rig.work()), "“Trip” is now called “Holiday”.");
    assert!(rig.begin(delete("Holiday")).is_none());
    assert_eq!(rig.managing.waits_for(), None);
    assert_eq!(words(rig.work()), "“Holiday” was deleted.");
    rig.left_alone();
    rig.begin(rename("Work", "vet NOTES"));
    assert!(words(rig.work()).contains("has the new name already"));
    rig.left_alone();
}

/// TDD 33.11. Mutations: each refusal; adding refused during an update.
#[test]
fn a_change_waits_for_no_other_and_for_no_update() {
    let mut rig = Rig::new();
    for change in [rename("Work", "Play"), delete("Work")] {
        let outcome = rig
            .managing
            .begin(&mut rig.editors, change, true, rig.now)
            .unwrap();
        assert!(matches!(outcome.failed, Some(Why::AnUpdate)));
        rig.left_alone();
    }
    let add = Change::Add(name("Trip"));
    let outcome = rig.managing.begin(&mut rig.editors, add, true, rig.now);
    assert!(outcome.is_none(), "it touches no open session");
    let second = rig.begin(delete("Work")).unwrap();
    assert!(matches!(second.failed, Some(Why::AnotherChange)));
    rig.work();
    assert_eq!(rig.sessions(), ["Trip", "Vet notes", "Work"]);
}

/// TDD 33.36. Mutations: the check left out; made of a Manager that has no more rights than
/// the user's other programs.
#[test]
fn a_manager_that_runs_as_administrator_changes_nothing() {
    let mut rig = Rig::new();
    let stand_in = StandIn::new();
    stand_in.be_elevated();
    rig.editors = Editors::under(&stand_in.platform());
    for change in [
        Change::Add(name("Trip")),
        rename("Work", "Play"),
        delete("Work"),
    ] {
        let outcome = rig.begin(change).unwrap();
        assert!(matches!(outcome.failed, Some(Why::Elevated)));
        rig.left_alone();
    }
    let as_every_program = StandIn::new();
    as_every_program.be_elevated_as_every_program();
    rig.editors = Editors::under(&as_every_program.platform());
    assert!(rig.begin(Change::Add(name("Trip"))).is_none(), "begun");
}

/// TDD 33.11a. Mutations: closed before it is ready; deleted before its lock is free.
#[test]
fn an_open_session_is_asked_and_closed_before_it_is_deleted() {
    let (mut rig, lock) = Rig::with_vet_open();
    assert!(rig.begin(delete("Vet notes")).is_none());
    assert_eq!(rig.heard(), [Tell::AskToDelete]);
    assert!(rig.say(Say::Asking).is_none());
    assert_eq!(rig.managing.asks(rig.now), None, "it may have no question");
    // Its reader takes as long as they like.
    rig.now += Duration::from_secs(3600);
    assert!(rig.tick().is_none());
    assert!(rig.managing.can_stop());
    assert_eq!(rig.heard(), []);
    // Its question may be behind every other window.
    let shown = rig.managing.asks(rig.now);
    assert_eq!(shown, Some(Some(name("Vet notes"))));
    assert_eq!(rig.managing.asks(rig.now), None, "once");
    assert!(rig.say(Say::Ready).is_none());
    assert_eq!(rig.heard(), [Tell::Close]);
    assert!(!rig.managing.can_stop(), "it has agreed");
    rig.say(Say::Quitting);
    rig.ends();
    assert!(rig.tick().is_none());
    assert!(rig.disk.borrow().is_empty(), "its lock is held yet");
    drop(lock);
    assert!(rig.tick().is_none());
    assert_eq!(words(rig.work()), "“Vet notes” was deleted.");
    assert_eq!(rig.sessions(), ["Work"]);
}

/// TDD 33.11a. Mutations: each way out left as deleted, or its editor not told to go on.
#[test]
fn a_session_that_does_not_close_is_kept() {
    let refuses = |rig: &mut Rig| rig.say(Say::NotClosing);
    let is_frozen = |rig: &mut Rig| {
        rig.now += ACKNOWLEDGE_LIMIT - Duration::from_secs(1);
        assert!(rig.tick().is_none(), "it still has a second");
        rig.now += Duration::from_secs(1);
        rig.tick()
    };
    let is_stopped = |rig: &mut Rig| {
        rig.say(Say::Asking);
        rig.managing.stop(&mut rig.editors)
    };
    let hangs_closing = |rig: &mut Rig| {
        rig.say(Say::Ready);
        rig.now += CLOSE_LIMIT;
        rig.tick()
    };
    let refuses_after_all = |rig: &mut Rig| {
        rig.say(Say::Ready);
        rig.say(Say::NotClosing)
    };
    type Way<'a> = (&'a dyn Fn(&mut Rig) -> Option<Outcome>, &'a str);
    let ways: [Way<'_>; 5] = [
        (&refuses, "closing it was cancelled, so it is still open"),
        (&is_frozen, "did not answer"),
        (&is_stopped, "still open"),
        (&hangs_closing, "did not close in time"),
        (&refuses_after_all, "still open"),
    ];
    for (way, says) in ways {
        let (mut rig, _lock) = Rig::with_vet_open();
        rig.begin(delete("Vet notes"));
        let said = words(way(&mut rig));
        assert!(said.starts_with("“Vet notes” was not deleted"), "{said}");
        assert!(said.contains(says), "{said}");
        assert_eq!(rig.heard().last(), Some(&Tell::GoOn), "{says}");
        rig.left_alone();
    }
}

/// TDD 33.11a. Mutations: a crash taken for a quit; a quit taken for a crash.
#[test]
fn one_that_crashed_is_kept_and_one_its_reader_quit_is_deleted() {
    let (mut rig, lock) = Rig::with_vet_open();
    rig.begin(delete("Vet notes"));
    rig.say(Say::Asking);
    rig.ends();
    drop(lock);
    let outcome = rig.tick().unwrap();
    assert!(matches!(outcome.failed, Some(Why::Crashed)));
    rig.left_alone();

    let (mut rig, lock) = Rig::with_vet_open();
    rig.begin(delete("Vet notes"));
    rig.say(Say::Asking);
    rig.say(Say::Quitting);
    rig.ends();
    assert!(rig.tick().is_none(), "its lock is held yet");
    drop(lock);
    assert!(rig.tick().is_none());
    assert_eq!(words(rig.work()), "“Vet notes” was deleted.");
}

/// TDD 33.11a. Mutations: deleted without the lock; one opened again closed or lost.
#[test]
fn a_session_opened_at_that_moment_is_kept() {
    let (mut rig, lock) = Rig::with_vet_open();
    rig.begin(delete("Vet notes"));
    rig.say(Say::Ready);
    rig.ends();
    drop(lock);
    assert!(rig.tick().is_none());
    let again = rig.claim("Vet notes");
    let outcome = rig.work().unwrap();
    assert!(matches!(outcome.failed, Some(Why::Disk(Unaltered::Open))));
    rig.left_alone();
    drop(again);
}

/// TDD 33.11, 33.11a. Mutation: one that is not connected treated as closed.
#[test]
fn an_open_session_that_cannot_be_asked_is_left_alone() {
    let mut rig = Rig::new();
    let _lock = rig.claim("Vet notes");
    for change in [delete("Vet notes"), rename("Vet notes", "Pets")] {
        let outcome = rig.begin(change).unwrap();
        assert!(matches!(outcome.failed, Some(Why::CannotBeAsked)));
        rig.left_alone();
    }
}

/// TDD 33.11. Mutations: the time not sent; success taken from the connection alone; the
/// old name's staying not seen.
#[test]
fn an_open_session_is_renamed_by_its_editor() {
    let (mut rig, lock) = Rig::with_vet_open();
    assert!(rig.begin(rename("Vet notes", "Pets")).is_none());
    let [Tell::Rename { before, to }] = &rig.heard()[..] else {
        panic!("one request");
    };
    assert_eq!(to.shown(), "Pets");
    assert!(!before.has_passed());
    let late = Moment::now().plus(RENAME_LIMIT + Duration::from_secs(1));
    assert!(*before < late, "it is no longer than this waits");
    assert!(rig.tick().is_none());
    assert!(!rig.managing.can_stop());

    // What the editor does.
    drop(lock);
    alter::rename(rig.dir.path(), &name("Vet notes"), &name("Pets")).unwrap();
    rig.ends();
    assert_eq!(words(rig.tick()), "“Vet notes” is now called “Pets”.");
    assert_eq!(rig.sessions(), ["Pets", "Work"]);
}

/// TDD 33.11. Mutations: each failure taken for a rename; a frozen editor waited for for
/// ever, or given up before its own limit.
#[test]
fn a_rename_that_was_not_made_says_so() {
    let (mut rig, _lock) = Rig::with_vet_open();
    rig.begin(rename("Vet notes", "Work"));
    let said = words(rig.say(Say::NotRenamed(NotRenamed::NameTaken)));
    assert!(said.contains("has the new name already"), "{said}");
    rig.left_alone();

    let (mut rig, _lock) = Rig::with_vet_open();
    rig.begin(rename("Vet notes", "Pets"));
    rig.now += RENAME_LIMIT;
    assert!(rig.tick().is_none(), "it may have begun at the last moment");
    rig.now += RENAME_GRACE;
    let outcome = rig.tick().unwrap();
    assert!(matches!(outcome.failed, Some(Why::NoAnswer)));
    rig.left_alone();

    let (mut rig, _lock) = Rig::with_vet_open();
    rig.begin(rename("Vet notes", "Pets"));
    rig.ends();
    let outcome = rig.tick().unwrap();
    assert!(matches!(outcome.failed, Some(Why::Crashed)));
    rig.left_alone();

    // Another session took the name meanwhile: that one is not this one renamed.
    let (mut rig, _lock) = Rig::with_vet_open();
    rig.begin(rename("Vet notes", "Pets"));
    alter::create(rig.dir.path(), &name("Pets")).unwrap();
    rig.ends();
    let outcome = rig.tick().unwrap();
    assert!(outcome.failed.is_some());
}

/// Mutation: any editor's word taken for the one's that was asked.
#[test]
fn another_sessions_words_change_nothing() {
    let (mut rig, _lock) = Rig::with_vet_open();
    let other = Fake::default();
    rig.editors
        .join(VET + 1, Who::Named(name("Work")), other.clone());
    rig.begin(delete("Vet notes"));
    let said = Say::Ready;
    let outcome = rig.managing.said(&mut rig.editors, VET + 1, &said, rig.now);
    assert!(outcome.is_none());
    assert!(other.0.borrow().is_empty());
    assert_eq!(rig.heard(), [Tell::AskToDelete]);
}

/// TDD 33.11a: a session a separate copy still holds is not closed for a delete that cannot
/// be. Mutation: found out only once it is closed.
#[test]
fn an_open_session_that_cannot_be_deleted_is_not_asked_to_close() {
    let (mut rig, _lock) = Rig::with_vet_open();
    let folder = store::folder(rig.dir.path(), &name("Vet notes"));
    let lent = lock::open_lent_lock(&folder).unwrap();
    assert!(lock::lock_alone(&lent).unwrap(), "precondition");
    let outcome = rig.begin(delete("Vet notes"));
    assert_eq!(rig.heard(), []);
    let refused = outcome.unwrap().failed;
    assert!(
        matches!(refused, Some(Why::Disk(Unaltered::Shared))),
        "{refused:?}"
    );
    rig.left_alone();
}

/// TDD 33.37. Mutation: the late answer to a request given up taken for the next one's.
#[test]
fn a_late_answer_to_an_earlier_rename_does_not_end_the_next() {
    let (mut rig, _lock) = Rig::with_vet_open();
    rig.begin(rename("Vet notes", "Pets"));
    rig.now += RENAME_LIMIT + RENAME_GRACE;
    let outcome = rig.tick().unwrap();
    assert!(
        matches!(outcome.failed, Some(Why::NoAnswer)),
        "precondition"
    );
    assert!(rig.begin(rename("Vet notes", "Pets")).is_none());
    let outcome = rig.say(Say::NotRenamed(NotRenamed::Late));
    assert!(outcome.is_none(), "{outcome:?}");
    assert!(rig.managing.is_busy(), "the second is still waited for");
}

/// TDD 33.37. Mutation: a session whose new name is not yet written as typed taken for one
/// that was not renamed.
#[test]
fn a_rename_cut_short_after_the_move_is_still_one() {
    let (mut rig, lock) = Rig::with_vet_open();
    rig.begin(rename("Vet notes", "Pets"));
    let new_lock = rig.claim("Pets");
    let [old, new] = ["Vet notes", "Pets"].map(|one| store::folder(rig.dir.path(), &name(one)));
    alter::move_to(&old, &new, |_| Ok(())).unwrap();
    drop((lock, new_lock));
    rig.ends();
    assert_eq!(words(rig.tick()), "“Vet notes” is now called “Pets”.");
}

/// TDD 33.38. Mutation: the number the reader was told of not passed on.
#[test]
fn one_that_closed_with_unsaved_work_is_not_deleted() {
    use sessions::swapfile::{swap_file_name, DocId, SWAP_DIR_NAME};
    let (mut rig, lock) = Rig::with_vet_open();
    let swap = store::folder(rig.dir.path(), &name("Vet notes")).join(SWAP_DIR_NAME);
    std::fs::create_dir_all(&swap).unwrap();
    let copy = swap.join(swap_file_name(None, &DocId::generate()));
    std::fs::write(&copy, "somebody's text").unwrap();
    rig.begin(delete("Vet notes"));
    rig.say(Say::Ready);
    rig.ends();
    drop(lock);
    assert!(rig.tick().is_none());
    let outcome = rig.work().unwrap();
    assert!(matches!(
        outcome.failed,
        Some(Why::Disk(Unaltered::Unsaved(1)))
    ));
    assert!(copy.exists());
    rig.left_alone();
}

/// TDD 33.11a: the editor alone can tell that a separate copy keeps unsaved work in its
/// session, and says so instead of asking. Mutation: not heeded, and waited out.
#[test]
fn a_session_a_separate_copy_works_in_is_left_open() {
    let (mut rig, _lock) = Rig::with_vet_open();
    assert!(rig.begin(delete("Vet notes")).is_none());
    let refused = rig.say(Say::Shared).unwrap().failed;
    assert!(
        matches!(refused, Some(Why::Disk(Unaltered::Shared))),
        "{refused:?}"
    );
    rig.left_alone();
}

const EVERYDAY_EDITOR: u64 = 3;

fn close(raw: Option<&str>) -> Change {
    Change::Close(raw.map(name))
}

/// TDD 33.11b. Mutations: closed before it is ready; called done before its lock is free;
/// its question not brought forward; the session deleted after all.
#[test]
fn an_open_session_is_closed_as_its_quit_would() {
    let (mut rig, lock) = Rig::with_vet_open();
    assert!(rig.begin(close(Some("Vet notes"))).is_none());
    assert_eq!(
        rig.heard(),
        [Tell::AskUnsaved],
        "a quit's questions, no delete"
    );
    assert_eq!(
        rig.managing.waits_for().as_deref(),
        Some("Waiting for “Vet notes” to close…")
    );
    assert!(rig.say(Say::Asking).is_none());
    rig.now += QUESTION_AFTER;
    assert_eq!(rig.managing.asks(rig.now), Some(Some(name("Vet notes"))));
    assert!(rig.managing.can_stop());
    assert!(rig.say(Say::Ready).is_none());
    assert_eq!(rig.heard(), [Tell::Close]);
    rig.say(Say::Quitting);
    rig.ends();
    assert!(rig.tick().is_none(), "its lock is held yet");
    drop(lock);
    assert_eq!(words(rig.tick()), "“Vet notes” was closed.");
    rig.left_alone();
}

/// TDD 33.11b: the everyday session too, whose lock is the state folder's. Mutations: its
/// editor looked for by a name it has not; its lock looked for in a session's folder.
#[test]
fn the_everyday_session_can_be_closed() {
    let mut rig = Rig::new();
    let lock = SessionLock::claim(rig.dir.path()).unwrap().expect("free");
    let everyday = Fake::default();
    rig.editors
        .join(EVERYDAY_EDITOR, Who::Everyday, everyday.clone());
    assert!(rig.begin(close(None)).is_none());
    assert_eq!(*everyday.0.borrow(), [Tell::AskUnsaved]);
    let said = rig
        .editors
        .hear(EVERYDAY_EDITOR, FromEditor::Said(Say::Ready))
        .unwrap();
    rig.managing
        .said(&mut rig.editors, EVERYDAY_EDITOR, &said, rig.now);
    assert_eq!(everyday.0.borrow().last(), Some(&Tell::Close));
    rig.editors.hear(EVERYDAY_EDITOR, FromEditor::Gone);
    drop(lock);
    assert_eq!(words(rig.tick()), "“Everyday Session” was closed.");
    rig.left_alone();
}

/// TDD 33.11b. Mutations: each way out taken for closed, or its editor not told to go on.
#[test]
fn a_session_that_is_not_closed_stays_open_and_says_so() {
    let refuses = |rig: &mut Rig| rig.say(Say::NotClosing);
    let is_frozen = |rig: &mut Rig| {
        rig.now += ACKNOWLEDGE_LIMIT;
        rig.tick()
    };
    let is_stopped = |rig: &mut Rig| {
        rig.say(Say::Asking);
        rig.managing.stop(&mut rig.editors)
    };
    let hangs_closing = |rig: &mut Rig| {
        rig.say(Say::Ready);
        rig.now += CLOSE_LIMIT;
        rig.tick()
    };
    type Way<'a> = (&'a dyn Fn(&mut Rig) -> Option<Outcome>, &'a str);
    let ways: [Way<'_>; 4] = [
        (&refuses, "closing it was cancelled, so it is still open"),
        (&is_frozen, "did not answer"),
        (&is_stopped, "still open"),
        (&hangs_closing, "did not close in time"),
    ];
    for (way, says) in ways {
        let (mut rig, _lock) = Rig::with_vet_open();
        rig.begin(close(Some("Vet notes")));
        let said = words(way(&mut rig));
        assert!(said.starts_with("“Vet notes” was not closed"), "{said}");
        assert!(said.contains(says), "{said}");
        assert_eq!(rig.heard().last(), Some(&Tell::GoOn), "{says}");
        rig.left_alone();
    }
    // One that ended without a word was not closed by anybody's quit.
    let (mut rig, _lock) = Rig::with_vet_open();
    rig.begin(close(Some("Vet notes")));
    rig.ends();
    let outcome = rig.tick().unwrap();
    assert!(matches!(outcome.failed, Some(Why::Crashed)));
}

/// TDD 33.11b: the reader quitting it meanwhile closes it all the same. Mutation: taken for
/// a crash.
#[test]
fn a_session_its_reader_quits_meanwhile_is_closed() {
    let (mut rig, lock) = Rig::with_vet_open();
    rig.begin(close(Some("Vet notes")));
    rig.say(Say::Asking);
    rig.say(Say::Quitting);
    rig.ends();
    assert!(rig.tick().is_none(), "its lock is held yet");
    drop(lock);
    assert_eq!(words(rig.tick()), "“Vet notes” was closed.");
}

/// TDD 33.11b. Mutations: an editor asked about a closed session; something said of it.
#[test]
fn a_session_that_is_closed_already_is_so_quietly() {
    let mut rig = Rig::new();
    let outcome = rig.begin(close(Some("Work"))).unwrap();
    assert!(outcome.failed.is_none());
    assert_eq!(outcome.to_string(), "");
    assert_eq!(rig.heard(), []);
    rig.left_alone();
}

/// TDD 33.11b, 33.36. Mutations: closing refused to a Manager that runs as administrator;
/// allowed during an update or another change; the delete's words for one that cannot be
/// asked.
#[test]
fn closing_is_refused_only_where_a_rename_would_be() {
    let (mut rig, _lock) = Rig::with_vet_open();
    let outcome = rig
        .managing
        .begin(&mut rig.editors, close(Some("Vet notes")), true, rig.now)
        .unwrap();
    assert!(matches!(outcome.failed, Some(Why::AnUpdate)));
    rig.begin(Change::Add(name("Trip")));
    let outcome = rig.begin(close(Some("Vet notes"))).unwrap();
    assert!(matches!(outcome.failed, Some(Why::AnotherChange)));
    assert_eq!(rig.heard(), []);

    let (mut rig, _lock) = Rig::with_vet_open();
    let stand_in = StandIn::new();
    stand_in.be_elevated();
    rig.editors = Editors::under(&stand_in.platform());
    rig.editors
        .join(VET, Who::Named(name("Vet notes")), rig.vet.clone());
    assert!(rig.begin(close(Some("Vet notes"))).is_none());
    assert_eq!(
        rig.heard(),
        [Tell::AskUnsaved],
        "its editor does the closing"
    );

    let mut rig = Rig::new();
    let _lock = rig.claim("Work");
    let said = words(rig.begin(close(Some("Work"))));
    assert!(
        said.contains("Quit it from one of its own windows"),
        "{said}"
    );
    assert!(!said.contains("Close it first"), "{said}");
}
