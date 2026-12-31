//! Every message of a lasting connection, and its one spelling (SCHEMA § Session manager
//! messages and log).

use std::fmt;

use super::MAX_MESSAGE_BYTES;
use crate::name::SessionName;

/// What begins every message.
const PREFIX: &str = "scrib 1 ";

/// A released version, as its three numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

impl Version {
    fn parse(word: &str) -> Option<Self> {
        let mut numbers = word.split('.').map(|number| number.parse().ok());
        let version = Self {
            major: numbers.next()??,
            minor: numbers.next()??,
            patch: numbers.next()??,
        };
        numbers.next().is_none().then_some(version)
    }
}

/// What lets another program's window come to the front, as the display gave it (X11,
/// Wayland). Opaque, and used for nothing else: printable characters without a blank, at
/// most [`FrontToken::MAX_BYTES`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrontToken(String);

impl FrontToken {
    pub const MAX_BYTES: usize = 200;

    /// `None` for one that no message can carry.
    pub fn new(token: &str) -> Option<Self> {
        let is_one = (1..=Self::MAX_BYTES).contains(&token.len())
            && token.bytes().all(|byte| byte.is_ascii_graphic());
        is_one.then(|| Self(token.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A moment that every process of the machine counts alike: milliseconds of the system's
/// monotonic clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Moment(u64);

impl Moment {
    pub fn now() -> Self {
        Self(u64::try_from(glib::monotonic_time() / 1000).unwrap_or(0))
    }

    /// The moment `after` this one.
    pub fn plus(self, after: std::time::Duration) -> Self {
        let after = u64::try_from(after.as_millis()).unwrap_or(u64::MAX);
        Self(self.0.saturating_add(after))
    }

    pub fn has_passed(self) -> bool {
        Self::now() >= self
    }
}

/// Which editor is joining.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Who {
    Everyday,
    Named(SessionName),
    /// A separate copy (`--new-instance`), which holds no session.
    Separate,
}

/// What an editor says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Say {
    /// The first line of its connection.
    Join(Who),
    /// A window of it came to the front.
    Front,
    Check,
    /// Automatic checks on or off.
    Automatic(bool),
    /// The first-time question was on screen.
    QuestionSeen,
    Skip(Version),
    Update(Version),
    Cancel,
    /// The questions about unsaved documents are put to the reader, who may take long.
    Asking,
    /// This editor ends of its own accord. A crash says nothing.
    Quitting,
    /// Every unsaved document was asked about, and it can close.
    Ready,
    NotClosing,
    /// Asked before a delete: a separate copy works in this session too, so nobody is asked
    /// anything and it does not close.
    Shared,
    /// The reader put the news of this version away.
    Dismiss(Version),
    /// Show the Manager's window, which this lets come to the front.
    Manage(Option<FrontToken>),
    /// It is still the session it was. That it became another is told by its connection,
    /// which ends as another begins, and by the disk.
    NotRenamed(NotRenamed),
}

/// Why an editor told to rename itself has not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotRenamed {
    /// There is a session of that name.
    NameTaken,
    /// It is doing something that comes first.
    Busy,
    /// The time to do it in had passed.
    Late,
    WentWrong,
}

const NOT_RENAMED: &[(NotRenamed, &str)] = &[
    (NotRenamed::NameTaken, "name-taken"),
    (NotRenamed::Busy, "busy"),
    (NotRenamed::Late, "late"),
    (NotRenamed::WentWrong, "went-wrong"),
];

impl NotRenamed {
    fn word(self) -> &'static str {
        NOT_RENAMED
            .iter()
            .find(|(why, _)| *why == self)
            .map_or("", |(_, word)| word)
    }

    fn parse(word: &str) -> Option<Self> {
        NOT_RENAMED
            .iter()
            .find(|(_, spelled)| *spelled == word)
            .map(|(why, _)| *why)
    }
}

/// The answer about automatic checks that stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Consent {
    Unasked,
    On,
    Off,
}

/// Why something was not done. The editor writes the sentence; the Manager's log has the
/// details.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    WentWrong,
    /// This copy was built without the project's key.
    NoKey,
    // What a check can fail with.
    GithubError(u16),
    Unreachable,
    Certificate,
    Damaged,
    OutOfDate,
    Unsigned,
    NotOurs,
    NewerFormat,
    OtherProduct,
    // What a download can fail with.
    NoInstaller,
    NotSaved,
    NotRead,
    NotWhatWasSigned,
    DownloadError(u16),
    DownloadUnreachable,
    DownloadCertificate,
    ConnectionLost,
    CutShort,
    Cancelled,
    // What an installer can fail with.
    AnotherUpdate,
    InUse,
    Approval,
    Runtime,
    InstallerFailed,
    // What calls an update off before anything closes, or while it does.
    /// Somebody chose not to close a session.
    Refused,
    /// A session did not answer.
    NoAnswer,
    /// A session is open and not connected, so it cannot be asked.
    NotConnected,
    /// A session did not end when it was told to.
    DidNotClose,
    /// Called off, and a session that closed for it is not started again.
    Reopen,
    /// The Manager is renaming or deleting a session.
    Managing,
}

/// The reasons that are one word each, and their words. The two that carry a number are
/// spelled in [`Reason`]'s own functions.
const REASONS: &[(Reason, &str)] = &[
    (Reason::WentWrong, "went-wrong"),
    (Reason::NoKey, "no-key"),
    (Reason::Unreachable, "unreachable"),
    (Reason::Certificate, "certificate"),
    (Reason::Damaged, "damaged"),
    (Reason::OutOfDate, "out-of-date"),
    (Reason::Unsigned, "unsigned"),
    (Reason::NotOurs, "not-ours"),
    (Reason::NewerFormat, "newer-format"),
    (Reason::OtherProduct, "other-product"),
    (Reason::NoInstaller, "no-installer"),
    (Reason::NotSaved, "not-saved"),
    (Reason::NotRead, "not-read"),
    (Reason::NotWhatWasSigned, "not-what-was-signed"),
    (Reason::DownloadUnreachable, "download-unreachable"),
    (Reason::DownloadCertificate, "download-certificate"),
    (Reason::ConnectionLost, "connection-lost"),
    (Reason::CutShort, "cut-short"),
    (Reason::Cancelled, "cancelled"),
    (Reason::AnotherUpdate, "another-update"),
    (Reason::InUse, "in-use"),
    (Reason::Approval, "approval"),
    (Reason::Runtime, "runtime"),
    (Reason::InstallerFailed, "installer-failed"),
    (Reason::Refused, "refused"),
    (Reason::NoAnswer, "no-answer"),
    (Reason::NotConnected, "not-connected"),
    (Reason::DidNotClose, "did-not-close"),
    (Reason::Reopen, "reopen"),
    (Reason::Managing, "managing"),
];

const GITHUB_ERROR: &str = "github-error";
const DOWNLOAD_ERROR: &str = "download-error";

impl Reason {
    fn words(self) -> String {
        match self {
            Self::GithubError(code) => format!("{GITHUB_ERROR} {code}"),
            Self::DownloadError(code) => format!("{DOWNLOAD_ERROR} {code}"),
            word => REASONS
                .iter()
                .find(|(reason, _)| *reason == word)
                .map_or_else(String::new, |(_, word)| (*word).to_owned()),
        }
    }

    fn parse(words: &[&str]) -> Option<Self> {
        match words {
            [GITHUB_ERROR, code] => code.parse().ok().map(Self::GithubError),
            [DOWNLOAD_ERROR, code] => code.parse().ok().map(Self::DownloadError),
            [word] => REASONS
                .iter()
                .find(|(_, spelled)| spelled == word)
                .map(|(reason, _)| *reason),
            _ => None,
        }
    }
}

/// A notice for the editor to show, by kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    /// May the application check by itself?
    Question,
    Available(Version),
    /// One this copy can install, with its installer's size in bytes.
    Updatable {
        version: Version,
        size: u64,
    },
    /// The same, after which nothing is started again: the reader opens what closed.
    UpdatableToClose {
        version: Version,
        size: u64,
    },
    Downloading {
        version: Version,
        received: u64,
        size: u64,
    },
    Checking(Version),
    Preparing(Version),
    /// Not begun: an open session has yet to join.
    Awaiting(Version),
    /// The open sessions are asked about unsaved documents.
    AskingAll(Version),
    Leaving(Version),
    /// The same, for an update after which nothing is started again.
    LeavingToClose(Version),
    /// It was installed already.
    Installed(Version),
    /// The version is unknown where an installer says so afterwards.
    NotUpdated {
        version: Option<Version>,
        why: Reason,
    },
    /// A check the reader asked for failed.
    CheckFailed(Reason),
    /// The newest release, which is the Manager's own version: an editor compares it with
    /// its own, which may be older.
    UpToDate(Version),
    /// No release is newer than the Manager; the version of the one there is, if any.
    NoneKnown(Option<Version>),
}

/// What stands for a version that is not known.
const UNKNOWN: &str = "unknown";

fn or_unknown(version: Option<Version>) -> String {
    version.map_or_else(|| UNKNOWN.to_owned(), |v| v.to_string())
}

impl Version {
    /// A version, or the word for none; `None` when `text` is neither.
    fn parse_or_unknown(text: &str) -> Option<Option<Self>> {
        match text {
            UNKNOWN => Some(None),
            text => Self::parse(text).map(Some),
        }
    }
}

impl Notice {
    fn words(self) -> String {
        match self {
            Self::Question => "question".to_owned(),
            Self::Available(v) => format!("available {v}"),
            Self::Updatable { version, size } => format!("updatable {version} {size}"),
            Self::UpdatableToClose { version, size } => {
                format!("updatable-to-close {version} {size}")
            }
            Self::Downloading {
                version,
                received,
                size,
            } => format!("downloading {version} {received} {size}"),
            Self::Checking(v) => format!("checking {v}"),
            Self::Preparing(v) => format!("preparing {v}"),
            Self::Awaiting(v) => format!("awaiting {v}"),
            Self::AskingAll(v) => format!("asking-all {v}"),
            Self::Leaving(v) => format!("leaving {v}"),
            Self::LeavingToClose(v) => format!("leaving-to-close {v}"),
            Self::Installed(v) => format!("installed {v}"),
            Self::NotUpdated { version, why } => {
                format!("not-updated {} {}", or_unknown(version), why.words())
            }
            Self::CheckFailed(why) => format!("check-failed {}", why.words()),
            Self::UpToDate(v) => format!("up-to-date {v}"),
            Self::NoneKnown(v) => format!("none-known {}", or_unknown(v)),
        }
    }

    fn parse(words: &[&str]) -> Option<Self> {
        let version = Version::parse;
        Some(match words {
            ["question"] => Self::Question,
            ["available", v] => Self::Available(version(v)?),
            ["updatable", v, size] => Self::Updatable {
                version: version(v)?,
                size: size.parse().ok()?,
            },
            ["updatable-to-close", v, size] => Self::UpdatableToClose {
                version: version(v)?,
                size: size.parse().ok()?,
            },
            ["downloading", v, received, size] => Self::Downloading {
                version: version(v)?,
                received: received.parse().ok()?,
                size: size.parse().ok()?,
            },
            ["checking", v] => Self::Checking(version(v)?),
            ["preparing", v] => Self::Preparing(version(v)?),
            ["awaiting", v] => Self::Awaiting(version(v)?),
            ["asking-all", v] => Self::AskingAll(version(v)?),
            ["leaving", v] => Self::Leaving(version(v)?),
            ["leaving-to-close", v] => Self::LeavingToClose(version(v)?),
            ["installed", v] => Self::Installed(version(v)?),
            ["not-updated", v, why @ ..] => Self::NotUpdated {
                version: Version::parse_or_unknown(v)?,
                why: Reason::parse(why)?,
            },
            ["check-failed", why @ ..] => Self::CheckFailed(Reason::parse(why)?),
            ["up-to-date", v] => Self::UpToDate(version(v)?),
            ["none-known", v] => Self::NoneKnown(Version::parse_or_unknown(v)?),
            _ => return None,
        })
    }
}

/// What the Manager says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tell {
    /// The standing answer about automatic checks.
    Automatic(Consent),
    Notice(Notice),
    /// A check nobody asked for failed.
    CheckFailedQuietly(Reason),
    /// Ask about unsaved documents, and close nothing.
    AskUnsaved,
    /// The same, of a session that is to be deleted once it is closed.
    AskToDelete,
    Close,
    /// What it was to close for is off: go on as before.
    GoOn,
    /// This version's news has been answered in another session.
    Withdraw(Version),
    /// Whether the Manager's window, asked for with `manage`, could be shown.
    Window(bool),
    /// Become the session `to`, unless it is `before` already.
    Rename {
        before: Moment,
        to: SessionName,
    },
}

/// The words of `line`, if it is a message of this build's.
fn words(line: &str) -> Option<Vec<&str>> {
    if line.len() > MAX_MESSAGE_BYTES {
        return None;
    }
    let body = line.strip_prefix(PREFIX)?.strip_suffix('\n')?;
    Some(body.split(' ').collect())
}

impl Say {
    pub(crate) fn line(&self) -> String {
        let words = match self {
            Self::Join(Who::Everyday) => "join everyday".to_owned(),
            Self::Join(Who::Named(name)) => format!("join session {}", name.shown()),
            Self::Join(Who::Separate) => "join separate".to_owned(),
            Self::Front => "front".to_owned(),
            Self::Check => "check".to_owned(),
            Self::Automatic(on) => format!("automatic {}", if *on { "on" } else { "off" }),
            Self::QuestionSeen => "question-seen".to_owned(),
            Self::Skip(v) => format!("skip {v}"),
            Self::Update(v) => format!("update {v}"),
            Self::Cancel => "cancel".to_owned(),
            Self::Asking => "asking".to_owned(),
            Self::Quitting => "quitting".to_owned(),
            Self::Ready => "ready".to_owned(),
            Self::NotClosing => "not-closing".to_owned(),
            Self::Shared => "shared".to_owned(),
            Self::Dismiss(v) => format!("dismiss {v}"),
            Self::Manage(None) => "manage".to_owned(),
            Self::Manage(Some(token)) => format!("manage {}", token.as_str()),
            Self::NotRenamed(why) => format!("not-renamed {}", why.word()),
        };
        format!("{PREFIX}{words}\n")
    }

    pub(crate) fn parse(line: &str) -> Option<Self> {
        let say = match words(line)?.as_slice() {
            ["join", "everyday"] => Self::Join(Who::Everyday),
            // The last thing on the line, so a name's blanks are its own.
            ["join", "session", name @ ..] => {
                Self::Join(Who::Named(SessionName::parse(&name.join(" ")).ok()?))
            }
            ["join", "separate"] => Self::Join(Who::Separate),
            ["front"] => Self::Front,
            ["check"] => Self::Check,
            ["automatic", "on"] => Self::Automatic(true),
            ["automatic", "off"] => Self::Automatic(false),
            ["question-seen"] => Self::QuestionSeen,
            ["skip", v] => Self::Skip(Version::parse(v)?),
            ["update", v] => Self::Update(Version::parse(v)?),
            ["cancel"] => Self::Cancel,
            ["asking"] => Self::Asking,
            ["quitting"] => Self::Quitting,
            ["ready"] => Self::Ready,
            ["not-closing"] => Self::NotClosing,
            ["shared"] => Self::Shared,
            ["dismiss", v] => Self::Dismiss(Version::parse(v)?),
            ["manage"] => Self::Manage(None),
            ["manage", token] => Self::Manage(Some(FrontToken::new(token)?)),
            ["not-renamed", why] => Self::NotRenamed(NotRenamed::parse(why)?),
            _ => return None,
        };
        // One spelling: a number written another way, such as `+1` or `01`, is refused.
        (say.line() == line).then_some(say)
    }
}

impl Tell {
    pub(crate) fn line(&self) -> String {
        let words = match self {
            Self::Automatic(Consent::Unasked) => "automatic unasked".to_owned(),
            Self::Automatic(Consent::On) => "automatic on".to_owned(),
            Self::Automatic(Consent::Off) => "automatic off".to_owned(),
            Self::Notice(notice) => format!("notice {}", notice.words()),
            Self::CheckFailedQuietly(why) => format!("failed-quietly {}", why.words()),
            Self::AskUnsaved => "ask-unsaved".to_owned(),
            Self::AskToDelete => "ask-to-delete".to_owned(),
            Self::Close => "close".to_owned(),
            Self::GoOn => "go-on".to_owned(),
            Self::Withdraw(v) => format!("withdraw {v}"),
            Self::Window(true) => "window shown".to_owned(),
            Self::Window(false) => "window unavailable".to_owned(),
            Self::Rename { before, to } => format!("rename {} {}", before.0, to.shown()),
        };
        format!("{PREFIX}{words}\n")
    }

    pub(crate) fn parse(line: &str) -> Option<Self> {
        let tell = match words(line)?.as_slice() {
            ["automatic", "unasked"] => Self::Automatic(Consent::Unasked),
            ["automatic", "on"] => Self::Automatic(Consent::On),
            ["automatic", "off"] => Self::Automatic(Consent::Off),
            ["notice", notice @ ..] => Self::Notice(Notice::parse(notice)?),
            ["failed-quietly", why @ ..] => Self::CheckFailedQuietly(Reason::parse(why)?),
            ["ask-unsaved"] => Self::AskUnsaved,
            ["ask-to-delete"] => Self::AskToDelete,
            ["close"] => Self::Close,
            ["go-on"] => Self::GoOn,
            ["withdraw", v] => Self::Withdraw(Version::parse(v)?),
            ["window", "shown"] => Self::Window(true),
            ["window", "unavailable"] => Self::Window(false),
            ["rename", before, name @ ..] => Self::Rename {
                before: Moment(before.parse().ok()?),
                to: SessionName::parse(&name.join(" ")).ok()?,
            },
            _ => return None,
        };
        (tell.line() == line).then_some(tell)
    }
}

#[cfg(test)]
mod tests;
