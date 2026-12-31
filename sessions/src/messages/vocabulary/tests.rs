use super::*;

const V: Version = Version {
    major: 1,
    minor: 20,
    patch: 0,
};

/// Every reason, each naming the next: the match is exhaustive, so a variant added does
/// not compile until it is in the chain, and without a word it fails the round trip.
fn every_reason() -> Vec<Reason> {
    use Reason as R;
    std::iter::successors(Some(R::WentWrong), |reason| {
        Some(match reason {
            R::WentWrong => R::NoKey,
            R::NoKey => R::GithubError(503),
            R::GithubError(_) => R::Unreachable,
            R::Unreachable => R::Certificate,
            R::Certificate => R::Damaged,
            R::Damaged => R::OutOfDate,
            R::OutOfDate => R::Unsigned,
            R::Unsigned => R::NotOurs,
            R::NotOurs => R::NewerFormat,
            R::NewerFormat => R::OtherProduct,
            R::OtherProduct => R::NoInstaller,
            R::NoInstaller => R::NotSaved,
            R::NotSaved => R::NotRead,
            R::NotRead => R::NotWhatWasSigned,
            R::NotWhatWasSigned => R::DownloadError(0),
            R::DownloadError(_) => R::DownloadUnreachable,
            R::DownloadUnreachable => R::DownloadCertificate,
            R::DownloadCertificate => R::ConnectionLost,
            R::ConnectionLost => R::CutShort,
            R::CutShort => R::Cancelled,
            R::Cancelled => R::AnotherUpdate,
            R::AnotherUpdate => R::InUse,
            R::InUse => R::Approval,
            R::Approval => R::Runtime,
            R::Runtime => R::InstallerFailed,
            R::InstallerFailed => R::Refused,
            R::Refused => R::NoAnswer,
            R::NoAnswer => R::NotConnected,
            R::NotConnected => R::DidNotClose,
            R::DidNotClose => R::Reopen,
            R::Reopen => R::Managing,
            R::Managing => return None,
        })
    })
    .collect()
}

#[test]
fn every_message_of_an_editor_has_one_spelling() {
    let named = SessionName::parse("My  Book").unwrap();
    for (say, words) in [
        (Say::Join(Who::Everyday), "join everyday"),
        (Say::Join(Who::Named(named)), "join session My  Book"),
        (Say::Join(Who::Separate), "join separate"),
        (Say::Front, "front"),
        (Say::Check, "check"),
        (Say::Automatic(true), "automatic on"),
        (Say::Automatic(false), "automatic off"),
        (Say::QuestionSeen, "question-seen"),
        (Say::Skip(V), "skip 1.20.0"),
        (Say::Update(V), "update 1.20.0"),
        (Say::Cancel, "cancel"),
        (Say::Asking, "asking"),
        (Say::Quitting, "quitting"),
        (Say::Ready, "ready"),
        (Say::NotClosing, "not-closing"),
        (Say::Shared, "shared"),
        (Say::Dismiss(V), "dismiss 1.20.0"),
        (Say::Manage(None), "manage"),
        (
            Say::Manage(FrontToken::new("a|b-7_TIME123")),
            "manage a|b-7_TIME123",
        ),
        (
            Say::NotRenamed(NotRenamed::NameTaken),
            "not-renamed name-taken",
        ),
        (Say::NotRenamed(NotRenamed::Busy), "not-renamed busy"),
        (Say::NotRenamed(NotRenamed::Late), "not-renamed late"),
        (
            Say::NotRenamed(NotRenamed::WentWrong),
            "not-renamed went-wrong",
        ),
    ] {
        let line = format!("scrib 1 {words}\n");
        assert_eq!(say.line(), line);
        assert_eq!(Say::parse(&line), Some(say));
    }
}

#[test]
fn every_message_of_the_manager_has_one_spelling() {
    let notices = [
        (Notice::Question, "question"),
        (Notice::Available(V), "available 1.20.0"),
        (
            Notice::Updatable {
                version: V,
                size: 7,
            },
            "updatable 1.20.0 7",
        ),
        (
            Notice::UpdatableToClose {
                version: V,
                size: 7,
            },
            "updatable-to-close 1.20.0 7",
        ),
        (Notice::LeavingToClose(V), "leaving-to-close 1.20.0"),
        (
            Notice::Downloading {
                version: V,
                received: 3,
                size: 7,
            },
            "downloading 1.20.0 3 7",
        ),
        (Notice::Checking(V), "checking 1.20.0"),
        (Notice::Preparing(V), "preparing 1.20.0"),
        (Notice::Awaiting(V), "awaiting 1.20.0"),
        (Notice::Leaving(V), "leaving 1.20.0"),
        (Notice::Installed(V), "installed 1.20.0"),
        (
            Notice::NotUpdated {
                version: None,
                why: Reason::InUse,
            },
            "not-updated unknown in-use",
        ),
        (
            Notice::NotUpdated {
                version: Some(V),
                why: Reason::DownloadError(404),
            },
            "not-updated 1.20.0 download-error 404",
        ),
        (
            Notice::CheckFailed(Reason::GithubError(500)),
            "check-failed github-error 500",
        ),
        (Notice::UpToDate(V), "up-to-date 1.20.0"),
        (Notice::NoneKnown(Some(V)), "none-known 1.20.0"),
        (Notice::NoneKnown(None), "none-known unknown"),
    ];
    let mut tells: Vec<(Tell, String)> = notices
        .into_iter()
        .map(|(notice, words)| (Tell::Notice(notice), format!("notice {words}")))
        .collect();
    tells.extend(
        [
            (Tell::Automatic(Consent::Unasked), "automatic unasked"),
            (Tell::Automatic(Consent::On), "automatic on"),
            (Tell::Automatic(Consent::Off), "automatic off"),
            (
                Tell::CheckFailedQuietly(Reason::Unreachable),
                "failed-quietly unreachable",
            ),
            (Tell::AskUnsaved, "ask-unsaved"),
            (Tell::AskToDelete, "ask-to-delete"),
            (Tell::Close, "close"),
            (Tell::GoOn, "go-on"),
            (Tell::Withdraw(V), "withdraw 1.20.0"),
            (Tell::Window(true), "window shown"),
            (Tell::Window(false), "window unavailable"),
            (
                Tell::Rename {
                    before: Moment(90210),
                    to: SessionName::parse("My  Book").unwrap(),
                },
                "rename 90210 My  Book",
            ),
        ]
        .map(|(tell, words)| (tell, words.to_owned())),
    );
    for (tell, words) in tells {
        let line = format!("scrib 1 {words}\n");
        assert_eq!(tell.line(), line);
        assert_eq!(Tell::parse(&line), Some(tell));
    }
    for why in every_reason() {
        let tell = Tell::CheckFailedQuietly(why);
        assert_eq!(Tell::parse(&tell.line()), Some(tell), "{why:?}");
    }
}

/// Mutations: the spelling not compared again, so that a number has several; a newline
/// not asked for; words after a message ignored; a name with another blank at either end.
#[test]
fn whatever_is_spelled_otherwise_is_refused() {
    for words in [
        "",
        "join",
        "join session",
        "join session  My book",
        "join session My book ",
        "join session ab",
        "join session ../../etc",
        "front now",
        "front ",
        " front",
        "skip 1.2",
        "skip 1.2.3.4",
        "skip 01.2.3",
        "skip +1.2.3",
        "skip 1.2.-3",
        "skip 1.2.18446744073709551616",
        "skip the newest one",
        "automatic maybe",
        "notice",
        "notice question please",
        "notice updatable 1.2.3 007",
        "notice updatable 1.2.3",
        "notice not-updated 1.2.3",
        "notice not-updated 1.2.3 because",
        "notice check-failed github-error 70000",
        "notice check-failed github-error 0500",
        "failed-quietly in use",
        "manage ",
        "manage two tokens",
        "manage caf\u{e9}",
        "not-renamed",
        "not-renamed because",
        "window",
        "window open",
        "rename My book",
        "rename 090210 My book",
        "rename -1 My book",
        "rename 90210 ../../etc",
        "shut down",
    ] {
        let line = format!("scrib 1 {words}\n");
        assert_eq!(Say::parse(&line), None, "{line:?}");
        assert_eq!(Tell::parse(&line), None, "{line:?}");
    }
    for line in [
        "scrib 1 front",
        "scrib 2 front\n",
        "front\n",
        "scrib 1 front\n\n",
        "scrib 1 close",
        "scrib 1 close\r\n",
    ] {
        assert_eq!(Say::parse(line), None, "{line:?}");
        assert_eq!(Tell::parse(line), None, "{line:?}");
    }
}

/// The longest of each there is fits in a message.
#[test]
fn no_message_is_longer_than_the_limit() {
    let version = Version {
        major: u64::MAX,
        minor: u64::MAX,
        patch: u64::MAX,
    };
    let longest = Tell::Notice(Notice::Downloading {
        version,
        received: u64::MAX,
        size: u64::MAX,
    });
    let name = SessionName::parse(&format!("1{}", "-".repeat(31))).unwrap();
    let rename = Tell::Rename {
        before: Moment(u64::MAX),
        to: name.clone(),
    };
    let token = "t".repeat(FrontToken::MAX_BYTES);
    assert_eq!(FrontToken::new(&format!("{token}t")), None);
    let manage = Say::Manage(Some(FrontToken::new(&token).unwrap()));
    let join = Say::Join(Who::Named(name));
    for line in [longest.line(), join.line(), rename.line(), manage.line()] {
        assert!(line.len() <= MAX_MESSAGE_BYTES, "{line}");
    }
    assert_eq!(Tell::parse(&longest.line()), Some(longest));
}

/// TDD 33.11: a time limit is the same moment to every process. Mutation: `Instant`'s own
/// start, or one that has always passed.
#[test]
fn a_moment_passes_once() {
    let now = Moment::now();
    assert!(now.has_passed());
    assert!(!now.plus(std::time::Duration::from_secs(60)).has_passed());
}
