use std::cell::RefCell;
use std::io;
use std::rc::Rc;

use sessions::messages::FromEditor;
use tempfile::TempDir;
use updater::testing::{InForce, Signer};

use super::*;

const DAY: i64 = 24 * 60 * 60;
const HOUR: Duration = Duration::from_secs(60 * 60);
const NOW: i64 = 1_000 * DAY;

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

impl Fake {
    /// What it was told since the last look.
    fn heard(&self) -> Vec<Tell> {
        std::mem::take(&mut self.0.borrow_mut())
    }
}

/// A Manager's updates over a state folder of its own, with a key of the test's in force.
struct Rig {
    dir: TempDir,
    signer: Signer,
    source: InForce,
    updates: Updates,
    editors: Editors<Fake>,
    now: Instant,
}

impl Rig {
    fn new() -> Self {
        Self::saved(UpdateSession::default())
    }

    fn saved(saved: UpdateSession) -> Self {
        let dir = tempfile::tempdir().unwrap();
        Record::open(dir.path()).amend(|record| *record = saved);
        let signer = Signer::new();
        // Nothing is fetched here: the tests hand back what a fetch would.
        let source = InForce::new("http://127.0.0.1:9/m", &signer.public_key());
        let now = Instant::now();
        let updates = Updates::new(Record::open(dir.path()), Source::current(), now);
        Self {
            dir,
            signer,
            source,
            updates,
            editors: Editors::new(),
            now,
        }
    }

    /// The next Manager of the same state folder.
    fn replaced(&mut self) {
        let record = Record::open(self.dir.path());
        self.updates = Updates::new(record, Source::current(), self.now);
        self.editors = Editors::new();
    }

    fn join(&mut self, id: u64, who: Who) -> Fake {
        let fake = Fake::default();
        self.editors.join(id, who.clone(), fake.clone());
        self.updates.joined(&mut self.editors, id, &who);
        fake
    }

    fn session(&mut self, id: u64) -> Fake {
        self.join(id, Who::Everyday)
    }

    fn front(&mut self, id: u64) {
        self.editors.hear(id, FromEditor::Said(Say::Front));
    }

    fn gone(&mut self, id: u64) {
        self.editors.hear(id, FromEditor::Gone);
        self.updates.settle(&mut self.editors);
    }

    /// Whether `say` started a check.
    fn say(&mut self, id: u64, say: Say) -> bool {
        self.updates
            .said(&mut self.editors, id, say, self.now)
            .is_some()
    }

    fn is_due(&mut self, after: Duration, unix_now: i64) -> bool {
        self.updates
            .tick(&self.editors, self.now + after, unix_now)
            .is_some()
    }

    fn answers(&mut self, bytes: Vec<u8>) {
        self.updates
            .checked(&mut self.editors, Some(Ok(bytes)), NOW);
    }

    fn fails(&mut self, error: updater::FetchError) {
        self.updates
            .checked(&mut self.editors, Some(Err(error)), NOW);
    }

    fn announces(&mut self, version: &str) {
        let manifest = self.signer.manifest(version);
        self.answers(manifest);
    }

    fn record(&self) -> UpdateSession {
        Record::open(self.dir.path()).saved().clone()
    }
}

fn agreed() -> UpdateSession {
    UpdateSession {
        automatic: true,
        asked: true,
        launched: true,
        ..Default::default()
    }
}

fn second_launch() -> UpdateSession {
    UpdateSession {
        launched: true,
        ..Default::default()
    }
}

fn v(text: &str) -> Version {
    said_version(text.parse().unwrap())
}

fn available(text: &str) -> Tell {
    Tell::Notice(Notice::Available(v(text)))
}

const QUESTION: Tell = Tell::Notice(Notice::Question);
const UNASKED: Tell = Tell::Automatic(Consent::Unasked);
const ON: Tell = Tell::Automatic(Consent::On);
const OFF: Tell = Tell::Automatic(Consent::Off);

/// TDD 32.1, 32.2, 33.14. Mutations: ask at the first launch; ask every session; count the
/// question as asked when it is sent; check before the answer is yes.
#[test]
fn the_question_is_put_once_and_nothing_is_sent_before_a_yes() {
    let mut rig = Rig::new();
    let editor = rig.session(1);
    assert_eq!(editor.heard(), [UNASKED], "the first launch");
    assert!(rig.record().launched);
    assert_eq!(rig.session(2).heard(), [UNASKED], "one launch a Manager");
    assert_eq!(editor.heard(), [], "nor is the first asked through it");
    assert!(!rig.is_due(Duration::ZERO, NOW));

    rig.replaced();
    let editor = rig.session(1);
    assert_eq!(editor.heard(), [UNASKED, QUESTION], "the second");
    assert_eq!(rig.session(2).heard(), [UNASKED], "in one session alone");
    assert!(!rig.record().asked, "sending it is not putting it");

    rig.replaced();
    assert_eq!(rig.session(1).heard(), [UNASKED, QUESTION], "never seen");
    assert!(!rig.say(1, Say::QuestionSeen));
    assert!(rig.record().asked);
    assert!(!rig.is_due(Duration::ZERO, NOW), "seen is not yes");

    rig.replaced();
    assert_eq!(rig.session(1).heard(), [OFF], "never again");
}

/// Mutation: drop the question with the editor that showed it.
#[test]
fn an_unanswered_question_moves_to_another_session() {
    let mut rig = Rig::saved(second_launch());
    rig.session(1);
    let other = rig.session(2);
    rig.say(1, Say::QuestionSeen);
    other.heard();
    rig.gone(1);
    assert_eq!(other.heard(), [QUESTION]);
    rig.gone(2);
    assert_eq!(rig.session(3).heard(), [OFF, QUESTION], "it waited");
    rig.say(3, Say::Automatic(false));
    rig.gone(3);
    assert_eq!(rig.session(4).heard(), [OFF], "answered");
}

/// TDD 32.3, 33.14, 33.20. Mutations: the others not told; the answer not saved; a check
/// not begun on a yes, or still due after a no.
#[test]
fn an_answer_holds_at_once_in_every_session() {
    let mut rig = Rig::saved(second_launch());
    let (one, two) = (rig.session(1), rig.session(2));
    one.heard();
    two.heard();
    assert!(!rig.is_due(Duration::ZERO, NOW), "none before the yes");
    rig.say(2, Say::Automatic(true));
    assert_eq!(one.heard(), [ON]);
    assert_eq!(two.heard(), [ON]);
    assert!(rig.record().automatic && rig.record().asked);
    assert!(rig.is_due(Duration::ZERO, NOW), "at once");
    rig.announces(updater::running_version());

    rig.say(1, Say::Automatic(false));
    assert_eq!(two.heard(), [OFF]);
    assert_eq!(
        rig.updates.wait(&rig.editors, rig.now),
        None,
        "nothing to wake for"
    );
    assert!(
        !rig.is_due(2 * HOUR, NOW + 2 * DAY),
        "off means nothing is sent"
    );
    rig.replaced();
    assert_eq!(rig.session(1).heard(), [OFF], "after a restart");
}

/// TDD 32.4: once a day. Mutations: due on every look; no look at all; a wait that does not
/// end.
#[test]
fn a_check_is_due_once_a_day_and_looked_for_within_the_hour() {
    let mut rig = Rig::saved(agreed());
    rig.session(1);
    assert!(rig.is_due(Duration::ZERO, NOW));
    assert_eq!(rig.updates.wait(&rig.editors, rig.now), None, "one is out");
    assert!(!rig.is_due(HOUR, NOW), "one at a time");
    // A release with no update information is an answer too.
    rig.fails(updater::FetchError::Status(404));
    assert_eq!(rig.record().last_check, Some(NOW));
    assert_eq!(rig.updates.wait(&rig.editors, rig.now + HOUR), Some(HOUR));
    assert!(!rig.is_due(2 * HOUR, NOW + DAY - 1));
    assert!(rig.is_due(3 * HOUR, NOW + DAY));
}

/// TDD 32.4, 32.6, 33.20. Mutations: announced to every session; announced again; a skipped
/// one announced; a later one not.
#[test]
fn a_newer_version_is_announced_once_and_a_skipped_one_not_again() {
    let mut rig = Rig::saved(agreed());
    let (one, two) = (rig.session(1), rig.session(2));
    rig.front(1);
    rig.front(2);
    one.heard();
    two.heard();
    assert!(rig.is_due(Duration::ZERO, NOW));
    rig.announces("98.0.0");
    assert_eq!(two.heard(), [available("98.0.0")], "the one in front");
    assert_eq!(one.heard(), []);

    rig.say(2, Say::Dismiss(v("98.0.0")));
    assert!(rig.is_due(HOUR, NOW + DAY));
    rig.announces("98.0.0");
    assert_eq!(two.heard(), [], "once in one run");

    assert!(rig.say(2, Say::Check), "but always when asked");
    rig.announces("98.0.0");
    assert_eq!(two.heard(), [available("98.0.0")]);
    rig.say(2, Say::Skip(v("98.0.0")));
    let withdrawn = Tell::Withdraw(v("98.0.0"));
    // Once when it showed in the other session, and once when skipped there.
    assert_eq!(one.heard(), [withdrawn.clone(), withdrawn]);
    assert_eq!(two.heard(), [Tell::Withdraw(v("98.0.0"))], "it was heard");
    assert_eq!(rig.record().skipped.as_deref(), Some("98.0.0"));

    rig.replaced();
    let one = rig.session(1);
    one.heard();
    assert!(rig.is_due(Duration::ZERO, NOW + DAY));
    rig.announces("98.0.0");
    assert_eq!(one.heard(), [], "skipped");
    assert!(rig.is_due(HOUR, NOW + 2 * DAY));
    rig.announces("98.0.1");
    assert_eq!(one.heard(), [available("98.0.1")]);
}

/// Mutations: news lost with its editor; shown again after it was put away; given to a
/// separate copy.
#[test]
fn unanswered_news_waits_for_an_editor_and_moves_with_it() {
    let mut rig = Rig::saved(agreed());
    rig.session(9);
    assert!(rig.is_due(Duration::ZERO, NOW));
    rig.gone(9);
    rig.announces("98.0.0");
    let separate = rig.join(1, Who::Separate);
    assert_eq!(separate.heard(), [ON]);
    assert_eq!(rig.session(2).heard(), [ON, available("98.0.0")]);
    let three = rig.session(3);
    three.heard();
    rig.gone(2);
    assert_eq!(three.heard(), [available("98.0.0")]);
    rig.say(3, Say::Dismiss(v("98.0.0")));
    let four = rig.session(4);
    four.heard();
    rig.gone(3);
    assert_eq!(four.heard(), []);
}

/// TDD 32.7. Mutations: a second fetch for a second request; only the first answered; a
/// request left unanswered by a failure.
#[test]
fn a_reader_is_always_answered_and_one_check_answers_all() {
    let mut rig = Rig::new();
    let (one, two) = (rig.session(1), rig.session(2));
    one.heard();
    two.heard();
    assert!(rig.say(1, Say::Check));
    assert!(!rig.say(2, Say::Check), "it joins the one out");
    assert!(!rig.say(2, Say::Check));
    assert!(rig.updates.is_answering(&rig.editors));
    rig.fails(updater::FetchError::Status(404));
    let none = Tell::Notice(Notice::NoneKnown(None));
    assert_eq!(one.heard(), std::slice::from_ref(&none));
    assert_eq!(two.heard(), [none]);
    assert!(!rig.updates.is_answering(&rig.editors));
    assert!(!rig.record().automatic, "asking is not consenting");

    assert!(rig.say(1, Say::Check), "the next is free");
    rig.announces(updater::running_version());
    let own = v(updater::running_version());
    assert_eq!(one.heard(), [Tell::Notice(Notice::UpToDate(own))]);
    assert_eq!(two.heard(), [], "it did not ask");

    for (error, why) in [
        (updater::FetchError::Status(503), Reason::GithubError(503)),
        (updater::FetchError::UnsupportedScheme, Reason::Unreachable),
    ] {
        rig.say(1, Say::Check);
        rig.fails(error);
        assert_eq!(one.heard(), [failed(why)]);
    }
    rig.say(1, Say::Check);
    let unsigned = Signer::new().manifest("98.0.0");
    rig.answers(unsigned);
    assert_eq!(one.heard(), [failed(Reason::NotOurs)]);

    rig.say(1, Say::Check);
    rig.updates.checked(&mut rig.editors, None, NOW);
    assert_eq!(one.heard(), [failed(Reason::WentWrong)]);
    assert!(rig.say(1, Say::Check));
}

/// TDD 32.8. Mutations: told to every session, or in a notice; counted as the day's check;
/// not tried again within the hour.
#[test]
fn a_scheduled_check_that_fails_is_told_quietly_and_tried_again() {
    let mut rig = Rig::saved(agreed());
    let (one, two) = (rig.session(1), rig.session(2));
    rig.front(2);
    one.heard();
    two.heard();
    assert!(rig.is_due(Duration::ZERO, NOW));
    rig.fails(updater::FetchError::Status(503));
    let quiet = Tell::CheckFailedQuietly(Reason::GithubError(503));
    assert_eq!(two.heard(), [quiet]);
    assert_eq!(one.heard(), []);
    assert_eq!(rig.record().last_check, None);
    assert!(!rig.is_due(HOUR - Duration::from_secs(1), NOW));
    assert!(rig.is_due(HOUR, NOW));

    // Turned off while the check was out: the reader wants to hear nothing.
    rig.say(1, Say::Automatic(false));
    two.heard();
    rig.fails(updater::FetchError::Status(503));
    assert_eq!(two.heard(), []);
}

/// A reader's request joins the scheduled check, and that check answers it.
#[test]
fn a_request_during_a_scheduled_check_is_answered_by_it() {
    let mut rig = Rig::saved(agreed());
    let one = rig.session(1);
    one.heard();
    assert!(rig.is_due(Duration::ZERO, NOW));
    assert!(!rig.say(1, Say::Check));
    rig.fails(updater::FetchError::Status(503));
    assert_eq!(one.heard(), [failed(Reason::GithubError(503))]);
}

/// TDD 32.10. Mutation: do not save what was announced, or do not compare with it.
#[test]
fn a_version_once_announced_is_never_taken_back() {
    let mut rig = Rig::saved(agreed());
    let one = rig.session(1);
    rig.say(1, Say::Check);
    rig.announces("98.0.0");
    assert_eq!(rig.record().newest.as_deref(), Some("98.0.0"));
    rig.replaced();
    let one_again = rig.session(1);
    one.heard();
    one_again.heard();
    for older in ["97.0.0", updater::running_version()] {
        rig.say(1, Say::Check);
        rig.announces(older);
        assert_eq!(one_again.heard(), [failed(Reason::OutOfDate)], "{older}");
    }
    assert_eq!(rig.record().newest.as_deref(), Some("98.0.0"));
}

/// TDD 32.10. Mutation: keep what a rehearsal finds, skips or times.
#[test]
fn a_rehearsal_leaves_nothing_a_published_copy_would_go_by() {
    let mut rig = Rig::saved(agreed());
    rig.source.rehearse();
    rig.updates.source = Source::current();
    let one = rig.session(1);
    rig.say(1, Say::Check);
    rig.announces("98.0.0");
    assert!(one.heard().contains(&available("98.0.0")));
    rig.say(1, Say::Skip(v("98.0.0")));
    let record = rig.record();
    assert_eq!(
        (record.newest, record.skipped, record.last_check),
        (None, None, None)
    );
}

/// TDD 32.9. Mutations: ask, or check, in a build with no key.
#[test]
fn a_build_with_no_key_neither_asks_nor_checks() {
    let mut rig = Rig::saved(second_launch());
    rig.updates.source = None;
    let one = rig.session(1);
    assert_eq!(one.heard(), [UNASKED]);
    assert!(!rig.say(1, Say::Check));
    assert_eq!(one.heard(), [failed(Reason::NoKey)]);
    rig.say(1, Say::Automatic(true));
    assert!(!rig.is_due(Duration::ZERO, NOW));
    assert_eq!(rig.updates.wait(&rig.editors, rig.now), None);
}

/// Mutations: a separate copy counted as the launch or asked the question; its answer
/// shown again in a session once it has gone.
#[test]
fn a_separate_copy_is_asked_nothing_and_answered() {
    let mut rig = Rig::saved(second_launch());
    let separate = rig.join(1, Who::Separate);
    assert_eq!(separate.heard(), [UNASKED]);
    assert_eq!(rig.session(2).heard(), [UNASKED, QUESTION]);
    let mut rig = Rig::new();
    let one = rig.session(1);
    let separate = rig.join(2, Who::Separate);
    one.heard();
    separate.heard();
    rig.say(2, Say::Check);
    rig.announces("98.0.0");
    assert_eq!(separate.heard(), [available("98.0.0")]);
    rig.gone(2);
    assert_eq!(one.heard(), [], "nobody there asked, and checks are off");
}

/// Mutations: the reader's answer saved as anything else is; a launch or a check's result
/// saved as an answer.
#[test]
fn over_a_file_that_cannot_be_read_only_the_readers_answers_are_written() {
    let version = Version {
        major: 98,
        minor: 0,
        patch: 0,
    };
    for answer in [Say::Automatic(false), Say::Skip(version)] {
        let mut rig = Rig::new();
        let record = rig.dir.path().join("updates.toml");
        std::fs::remove_file(&record).unwrap();
        std::fs::create_dir(rig.dir.path().join("session.toml")).unwrap();
        rig.replaced();
        rig.session(1);
        rig.say(1, Say::Check);
        rig.announces("98.0.0");
        rig.say(1, Say::Dismiss(version));
        rig.say(1, Say::QuestionSeen);
        assert!(!record.exists(), "{answer:?}");
        rig.say(1, answer.clone());
        assert!(record.is_file(), "{answer:?}");
    }
}

/// Mutations: an answer kept as news; news kept when checks are turned off.
#[test]
fn only_what_would_be_announced_anyway_moves_to_another_session() {
    let skipped = UpdateSession {
        skipped: Some("98.0.0".to_owned()),
        ..agreed()
    };
    let cases = [(second_launch(), false), (skipped, false), (agreed(), true)];
    for (saved, moves) in cases {
        let mut rig = Rig::saved(saved);
        let (_one, two) = (rig.session(1), rig.session(2));
        rig.say(1, Say::Check);
        rig.announces("98.0.0");
        two.heard();
        rig.gone(1);
        assert_eq!(two.heard().contains(&available("98.0.0")), moves);
    }

    let mut rig = Rig::saved(agreed());
    let (_one, two) = (rig.session(1), rig.session(2));
    rig.front(1);
    assert!(rig.is_due(Duration::ZERO, NOW));
    rig.announces("98.0.0");
    rig.say(2, Say::Automatic(false));
    two.heard();
    rig.gone(1);
    assert_eq!(two.heard(), []);
}

/// TDD 32.8. Mutations: check with nobody to tell, or with a separate copy alone; wake for
/// it meanwhile.
#[test]
fn a_check_nobody_asked_for_waits_for_a_session() {
    let mut rig = Rig::saved(agreed());
    assert!(!rig.is_due(Duration::ZERO, NOW));
    rig.join(1, Who::Separate);
    assert!(!rig.is_due(Duration::ZERO, NOW));
    assert_eq!(rig.updates.wait(&rig.editors, rig.now), None);
    rig.session(2);
    assert!(rig.is_due(Duration::ZERO, NOW));
}

/// Mutation: whether a check is due judged by the record as it was.
#[test]
fn a_check_another_manager_has_made_is_not_made_again() {
    let mut rig = Rig::saved(agreed());
    rig.session(1);
    Record::open(rig.dir.path()).amend(|saved| saved.last_check = Some(NOW));
    assert!(!rig.is_due(Duration::ZERO, NOW));
}

/// TDD 33.20. Mutations: both notices left up; the news left with the session it was taken
/// from.
#[test]
fn news_shown_in_another_session_is_withdrawn_from_the_first() {
    let mut rig = Rig::saved(agreed());
    let (one, two) = (rig.session(1), rig.session(2));
    rig.front(1);
    assert!(rig.is_due(Duration::ZERO, NOW));
    rig.announces("98.0.0");
    one.heard();
    two.heard();
    rig.say(2, Say::Check);
    rig.announces("98.0.0");
    assert_eq!(one.heard(), [Tell::Withdraw(v("98.0.0"))]);
    assert_eq!(two.heard(), [available("98.0.0")]);
    rig.gone(2);
    assert_eq!(one.heard(), [available("98.0.0")], "it moves back");
}

/// TDD 32.6. Mutations: skipped news kept; news kept past an answer that there is none, or
/// past a no.
#[test]
fn news_that_is_answered_or_no_longer_true_moves_nowhere() {
    let announced = || {
        let mut rig = Rig::saved(agreed());
        let (one, two) = (rig.session(1), rig.session(2));
        rig.front(1);
        assert!(rig.is_due(Duration::ZERO, NOW));
        rig.announces("98.0.0");
        one.heard();
        two.heard();
        (rig, two)
    };
    let (mut rig, two) = announced();
    rig.say(1, Say::Skip(v("98.0.0")));
    rig.gone(1);
    assert_eq!(two.heard(), [Tell::Withdraw(v("98.0.0"))]);

    let (mut rig, two) = announced();
    rig.say(2, Say::Check);
    rig.fails(updater::FetchError::Status(404));
    two.heard();
    rig.gone(1);
    assert_eq!(two.heard(), []);

    let mut rig = Rig::saved(agreed());
    rig.session(9);
    assert!(rig.is_due(Duration::ZERO, NOW));
    rig.gone(9);
    rig.announces("98.0.0");
    rig.join(1, Who::Separate);
    rig.say(1, Say::Automatic(false));
    assert_eq!(rig.session(2).heard(), [OFF]);
}

/// Mutation: any cause told as another.
#[test]
fn each_way_a_check_fails_is_told_as_itself() {
    for (why, told) in [
        (Why::WentWrong, Reason::WentWrong),
        (Why::GithubError(503), Reason::GithubError(503)),
        (Why::Unreachable, Reason::Unreachable),
        (Why::Certificate, Reason::Certificate),
        (Why::Damaged, Reason::Damaged),
        (Why::OutOfDate, Reason::OutOfDate),
        (Why::Unsigned, Reason::Unsigned),
        (Why::NotOurs, Reason::NotOurs),
        (Why::NewerFormat, Reason::NewerFormat),
        (Why::OtherProduct, Reason::OtherProduct),
    ] {
        assert_eq!(reason(why), told);
    }
}

/// TDD 32.33. Mutations: an installer offered where this installation cannot use one; any
/// version installable on an editor's word.
#[test]
fn only_the_version_found_is_installable_and_only_where_this_copy_can() {
    let found = said_version("9.9.9".parse().unwrap());
    let other = said_version("9.9.8".parse().unwrap());
    let size = b"installer".len() as u64;
    for can in [true, false] {
        let mut rig = Rig::new();
        let one = rig.session(1);
        one.heard();
        rig.say(1, Say::Check);
        let manifest = rig.signer.manifest_with("9.9.9", b"installer");
        rig.updates.can_update(can);
        assert!(
            rig.updates.installable(found).is_none(),
            "nothing found yet"
        );
        rig.answers(manifest);
        let announced = match can {
            true => Notice::Updatable {
                version: found,
                size,
            },
            false => Notice::Available(found),
        };
        assert_eq!(one.heard(), [Tell::Notice(announced)]);
        assert_eq!(rig.updates.installable(found).is_some(), can);
        assert!(rig.updates.installable(other).is_none());
    }
}

/// TDD 32.4. Mutation: an answer about any version clears the news.
#[test]
fn an_answer_about_another_version_keeps_the_news() {
    let mut rig = Rig::saved(agreed());
    let (_one, two) = (rig.session(1), rig.session(2));
    rig.front(1);
    assert!(rig.is_due(Duration::ZERO, NOW));
    rig.announces("98.0.1");
    rig.say(1, Say::Dismiss(v("98.0.0")));
    two.heard();
    rig.gone(1);
    assert_eq!(two.heard(), [available("98.0.1")]);
}

/// TDD 32.6. Mutations: the version skipped last recorded, whichever it is; the notice of
/// an older one left up when a later one becomes the news.
#[test]
fn a_skip_only_raises_and_a_later_version_takes_down_the_older_news() {
    let mut rig = Rig::saved(agreed());
    let (one, two) = (rig.session(1), rig.session(2));
    rig.front(1);
    assert!(rig.is_due(Duration::ZERO, NOW));
    rig.announces("98.0.0");
    one.heard();
    two.heard();
    rig.front(2);
    assert!(rig.is_due(2 * HOUR, NOW + 2 * DAY));
    rig.announces("99.0.0");
    let withdrawn = Tell::Withdraw(v("98.0.0"));
    assert_eq!(one.heard(), std::slice::from_ref(&withdrawn));
    assert_eq!(two.heard(), [withdrawn, available("99.0.0")]);

    rig.say(2, Say::Skip(v("99.0.0")));
    rig.say(1, Say::Skip(v("98.0.0")));
    assert_eq!(rig.record().skipped.as_deref(), Some("99.0.0"));
}

/// TDD 32.3, 33.14. Mutation: one joining told the answer as this Manager last read it.
#[test]
fn one_joining_is_told_the_answer_another_manager_saved() {
    let mut rig = Rig::saved(agreed());
    Record::open(rig.dir.path()).answer(|saved| saved.automatic = false);
    assert_eq!(rig.session(1).heard(), [OFF]);
}

/// Mutation: a check made on the strength of an answer that may no longer stand.
#[test]
fn no_check_is_scheduled_while_the_record_cannot_be_read() {
    let mut rig = Rig::saved(agreed());
    rig.session(1);
    let path = rig.dir.path().join("updates.toml");
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    assert!(!rig.is_due(Duration::ZERO, NOW));
    std::fs::remove_dir(&path).unwrap();
    assert!(rig.is_due(2 * HOUR, NOW), "the control");
}

/// Mutations: an answer that could not be written not tried again at a join; nor at the end.
#[test]
fn an_answer_that_could_not_be_written_is_tried_again() {
    type Again = fn(&mut Rig);
    let agains: [Again; 2] = [|rig| drop(rig.session(2)), |rig| rig.updates.ending()];
    for again in agains {
        let mut rig = Rig::saved(agreed());
        rig.session(1);
        let path = rig.dir.path().join("updates.toml");
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        rig.say(1, Say::Automatic(false));
        std::fs::remove_dir(&path).unwrap();
        again(&mut rig);
        assert!(path.is_file());
        assert!(!rig.record().automatic);
    }
}

/// TDD 33.19. Mutation: an asker that has gone still waited for.
#[test]
fn a_reader_who_has_gone_is_not_waited_for() {
    let mut rig = Rig::new();
    rig.join(1, Who::Separate);
    rig.say(1, Say::Check);
    assert!(rig.updates.is_answering(&rig.editors));
    rig.gone(1);
    assert!(!rig.updates.is_answering(&rig.editors));
}

/// TDD 32.8. Mutation: a failure whose asker has gone told to nobody.
#[test]
fn a_failure_whose_asker_has_gone_is_told_quietly() {
    let mut rig = Rig::saved(agreed());
    let _one = rig.session(1);
    let two = rig.session(2);
    rig.say(1, Say::Check);
    rig.gone(1);
    two.heard();
    rig.fails(updater::FetchError::Status(503));
    let quiet = Tell::CheckFailedQuietly(Reason::GithubError(503));
    assert_eq!(two.heard(), [quiet]);
}

/// TDD 32.7. Mutation: a fetch that never came back taken for no news.
#[test]
fn a_fetch_that_never_came_back_is_a_failed_check() {
    let mut rig = Rig::new();
    let editor = rig.session(1);
    rig.say(1, Say::Check);
    editor.heard();
    rig.updates.checked(&mut rig.editors, None, NOW);
    assert_eq!(
        editor.heard(),
        [Tell::Notice(Notice::CheckFailed(Reason::WentWrong))]
    );
}

/// TDD 32.2. Mutation: a separate copy counted as a launch.
#[test]
fn a_separate_copy_is_no_launch() {
    let mut rig = Rig::new();
    rig.join(1, Who::Separate);
    assert!(!rig.record().launched);
}

/// TDD 32.12, 32.33. Mutations: a version with no installer for this machine offered; one
/// that a later check no longer finds still installable.
#[test]
fn a_version_is_installable_only_with_an_installer_and_while_it_is_the_one_found() {
    let mut rig = Rig::new();
    let one = rig.session(1);
    one.heard();
    rig.updates.can_update(true);
    rig.say(1, Say::Check);
    rig.announces("9.9.9");
    assert_eq!(one.heard(), [available("9.9.9")]);
    assert!(rig.updates.installable(v("9.9.9")).is_none());

    let with_installer = rig.signer.manifest_with("9.9.9", b"installer");
    rig.say(1, Say::Check);
    rig.answers(with_installer);
    assert!(rig.updates.installable(v("9.9.9")).is_some(), "the control");
    rig.say(1, Say::Check);
    rig.announces("9.9.10");
    assert!(rig.updates.installable(v("9.9.9")).is_none());
    assert!(rig.updates.installable(v("9.9.10")).is_none());

    let with_installer = rig.signer.manifest_with("9.9.10", b"installer");
    rig.say(1, Say::Check);
    rig.answers(with_installer);
    assert!(rig.updates.installable(v("9.9.10")).is_some());
    rig.say(1, Say::Check);
    rig.fails(updater::FetchError::Status(500));
    assert!(rig.updates.installable(v("9.9.10")).is_some(), "no answer");
}

/// TDD 32.1, 33.4: what a session shows stays there when it is saved as another, which joins
/// and is in front before the old name quits (the editor's `managerlink::rejoin`). Mutation:
/// given to whichever session was there before.
#[test]
fn a_question_stays_with_a_session_saved_as_another() {
    let mut rig = Rig::saved(second_launch());
    assert_eq!(rig.session(1).heard(), [UNASKED, QUESTION], "the control");
    let other = rig.session(2);
    other.heard();
    let name = sessions::SessionName::parse("Vet notes").unwrap();
    let renamed = rig.join(3, Who::Named(name));
    rig.front(3);
    rig.say(1, Say::Quitting);
    rig.gone(1);
    assert_eq!(other.heard(), [], "it is still up in the renamed one");
    assert!(renamed.heard().contains(&QUESTION));
}
