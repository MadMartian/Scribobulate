//! What the update notice says and which answers it takes (TDD §32). Every sentence is
//! written here, from the closed vocabulary the session manager speaks
//! (`sessions::messages`). Building and showing the notice is `window::updatetoast`'s.

use sessions::messages::Reason;
use updater::{Origin, Version};

/// Where an update under way is, as its notice tells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// This many bytes have arrived.
    Downloading {
        received: u64,
    },
    Checking,
    /// The installer is getting ready. It may be waiting for the reader's approval, for as
    /// long as the reader likes.
    Preparing,
    /// Another open session has yet to be heard from. Nothing is downloaded before that.
    Awaiting,
    /// The open sessions are asked about unsaved work, for as long as their readers take.
    Asking,
    /// Every session is closing, to be started again.
    Leaving,
    /// Every session is closing, and the reader opens them again.
    LeavingToClose,
}

/// A notice about updates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Notice {
    /// May this application check by itself?
    Question,
    /// A newer version is out.
    Available { version: Version, origin: Origin },
    /// One is out that can be installed from here.
    Updatable { version: Version },
    /// The same, after which nothing is started again.
    UpdatableToClose { version: Version },
    /// It is being installed. `size` is its installer's, in bytes.
    Updating {
        version: Version,
        size: u64,
        step: Step,
    },
    /// It was installed meanwhile, by another copy or by hand.
    AlreadyInstalled { version: Version },
    /// It was not installed. The version is unknown where an installer says so afterwards.
    NotUpdated {
        version: Option<Version>,
        why: String,
    },
    /// A check the reader asked for failed.
    Failed { why: String },
    /// A check the session manager never answered, which leaves the release page.
    Unanswered { why: &'static str },
}

/// What the reader can answer a notice with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    CheckAutomatically,
    NoAutomaticChecks,
    /// Open the release's page, which holds its notes and its downloads.
    ReadNotes(Version),
    Skip(Version),
    UpdateAndRestart(Version),
    UpdateAndClose(Version),
    /// Stop the update under way.
    Cancel,
    /// Open the release's page, or the latest one's, to update by hand.
    OpenReleasePage(Option<Version>),
    Dismiss,
}

impl Answer {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Answer::CheckAutomatically => "Check Automatically",
            Answer::NoAutomaticChecks => "No Thanks",
            Answer::ReadNotes(_) => "Release Notes",
            Answer::Skip(_) => "Skip This Version",
            Answer::UpdateAndRestart(_) => "Update and Restart",
            Answer::UpdateAndClose(_) => "Update and Close",
            Answer::Cancel => "Cancel",
            Answer::OpenReleasePage(_) => "Release Page",
            Answer::Dismiss => "Dismiss",
        }
    }

    /// Whether the notice goes away with this answer. A page is read beside it, so it stays
    /// for what the reader decides afterwards.
    pub(crate) fn ends_the_notice(self) -> bool {
        !matches!(self, Answer::ReadNotes(_) | Answer::OpenReleasePage(_))
    }
}

/// How a copy built from source is updated. `install.sh` runs on Linux and macOS alone;
/// on Windows it only points to the guide named here.
fn rebuilding(on_windows: bool) -> &'static str {
    if on_windows {
        "update the source and build it again, following packaging/windows/README.md"
    } else {
        "update the source and run ./install.sh again"
    }
}

/// What the status bar says as updates go off with the Manager (TDD 33.18). Whether it
/// crashed or was ended cannot be told.
pub(crate) const MANAGER_STOPPED: &str = "The session manager stopped unexpectedly. \
    Updates are off until Scribobulate is started again";
pub(crate) const MANAGER_NOT_STARTED: &str = "The session manager could not be started. \
    Updates are off until Scribobulate is started again";

/// What a reason from the session manager is called to the reader, after "Could not check
/// for updates:" or "Scribobulate was not updated:".
pub(crate) fn reason_text(why: Reason) -> String {
    let words = match why {
        Reason::GithubError(code) => return format!("GitHub answered with error {code}"),
        Reason::DownloadError(code) => {
            return format!("the download failed: GitHub answered with error {code}")
        }
        Reason::WentWrong => "something went wrong",
        Reason::NoKey => "this copy was built without the project's key",
        Reason::Unreachable => "GitHub could not be reached",
        Reason::Certificate => "GitHub's security certificate was not accepted",
        Reason::Damaged => "the update information is damaged",
        Reason::OutOfDate => "the update information is out of date",
        Reason::Unsigned => "the update information is not signed",
        Reason::NotOurs => "the update information is not signed by the Scribobulate project",
        Reason::NewerFormat => "the update information is in a newer format",
        Reason::OtherProduct => "the update information is not about Scribobulate",
        Reason::NoInstaller => "its release has no installer for this system",
        Reason::NotSaved => "the download could not be saved",
        Reason::NotRead => "the download could not be read",
        Reason::NotWhatWasSigned => "the download is not the file the project signed",
        Reason::DownloadUnreachable => "the download failed: GitHub could not be reached",
        Reason::DownloadCertificate => {
            "the download failed: GitHub's security certificate was not accepted"
        }
        Reason::ConnectionLost => "the download failed: the connection to GitHub was lost",
        Reason::CutShort => "the download failed: it was cut short",
        Reason::Cancelled => "it was cancelled",
        Reason::AnotherUpdate => "another update is in progress",
        Reason::InUse => "some of its files were in use",
        Reason::Approval => "approval was not given",
        Reason::Runtime => "a component the new version needs could not be installed",
        Reason::InstallerFailed => "the installer failed",
        Reason::Refused => "a session was not closed",
        Reason::NoAnswer => "a session did not answer",
        Reason::NotConnected => {
            "another Scribobulate session has to be closed and opened again first"
        }
        Reason::DidNotClose => "a session did not close in time",
        Reason::Managing => "a session is being renamed or deleted",
        Reason::Reopen => "it was called off, and the sessions that closed have to be opened again",
    };
    words.to_owned()
}

/// One megabyte, as downloads are counted.
const MEGABYTE: u64 = 1_000_000;

fn progress(version: Version, size: u64, step: Step) -> String {
    match step {
        Step::Downloading { received } => {
            format!(
                "Downloading Scribobulate {version}: {} of {} MB.",
                received / MEGABYTE,
                size.div_ceil(MEGABYTE)
            )
        }
        Step::Checking => format!("Checking the download of Scribobulate {version}."),
        Step::Preparing => format!(
            "Preparing Scribobulate {version}. This can take a while, and your computer may ask \
             for your approval. Nothing closes until it is ready."
        ),
        Step::Awaiting => format!(
            "Scribobulate {version} will be downloaded once every open session has responded. \
             Waiting for another session."
        ),
        Step::Asking => format!(
            "Scribobulate {version} is ready. Waiting for answers about unsaved documents in \
             the open sessions."
        ),
        Step::Leaving => format!("Scribobulate {version} is ready. Every session restarts."),
        Step::LeavingToClose => {
            format!("Scribobulate {version} is ready. Every session closes.")
        }
    }
}

impl Notice {
    pub(crate) fn text(&self) -> String {
        match self {
            Notice::Question => "Check for new versions automatically? Scribobulate would ask \
                                 GitHub once a day, and again within the hour whenever a check \
                                 fails. You can change this on the Help menu."
                .to_owned(),
            Notice::Available {
                version,
                origin: Origin::Published,
            } => format!("Scribobulate {version} is available on its release page."),
            Notice::Available {
                version,
                origin: Origin::FromSource,
            } => format!(
                "Scribobulate {version} is available. This copy was built from source: {}.",
                rebuilding(cfg!(windows))
            ),
            Notice::Updatable { version } => format!("Scribobulate {version} is available."),
            Notice::UpdatableToClose { version } => format!(
                "Scribobulate {version} is available. Updating closes Scribobulate, which you \
                 open again once the installer says that it is done."
            ),
            Notice::Updating {
                version,
                size,
                step,
            } => progress(*version, *size, *step),
            Notice::AlreadyInstalled { version } => format!(
                "Scribobulate {version} is installed already. This copy uses it the next time \
                 it starts."
            ),
            Notice::NotUpdated { why, .. } => format!("Scribobulate was not updated: {why}."),
            Notice::Failed { why } => format!("Could not check for updates: {why}."),
            Notice::Unanswered { why } => format!("Could not check for updates: {why}."),
        }
    }

    /// The answers offered, the suggested one first.
    pub(crate) fn answers(&self) -> Vec<Answer> {
        match self {
            Notice::Question => vec![Answer::CheckAutomatically, Answer::NoAutomaticChecks],
            Notice::Available { version, .. } => vec![
                Answer::ReadNotes(*version),
                Answer::Skip(*version),
                Answer::Dismiss,
            ],
            Notice::Updatable { version } => vec![
                Answer::UpdateAndRestart(*version),
                Answer::ReadNotes(*version),
                Answer::Skip(*version),
                Answer::Dismiss,
            ],
            Notice::UpdatableToClose { version } => vec![
                Answer::UpdateAndClose(*version),
                Answer::ReadNotes(*version),
                Answer::Skip(*version),
                Answer::Dismiss,
            ],
            // Once the sessions close, nothing can be called off cleanly.
            Notice::Updating {
                step: Step::Leaving | Step::LeavingToClose,
                ..
            } => Vec::new(),
            Notice::Updating { .. } => vec![Answer::Cancel],
            Notice::NotUpdated { version, .. } => {
                vec![Answer::OpenReleasePage(*version), Answer::Dismiss]
            }
            Notice::Unanswered { .. } => vec![Answer::OpenReleasePage(None), Answer::Dismiss],
            Notice::AlreadyInstalled { .. } | Notice::Failed { .. } => vec![Answer::Dismiss],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn available(origin: Origin) -> Notice {
        Notice::Available {
            version: "1.5.0".parse().unwrap(),
            origin,
        }
    }

    /// TDD 32.11.
    #[test]
    fn each_kind_of_copy_is_told_how_it_updates() {
        let published = available(Origin::Published);
        assert!(published.text().contains("1.5.0"));
        assert!(published.text().contains("release page"));
        assert!(!published.text().contains("install.sh"));
        let source = available(Origin::FromSource);
        assert!(source.text().contains("1.5.0"));
        assert!(source.text().contains(rebuilding(cfg!(windows))));
        assert_eq!(published.answers(), source.answers());
    }

    /// TDD 32.11. Mutation: one wording for both.
    #[test]
    fn a_source_copy_is_sent_only_to_what_its_platform_has() {
        assert!(rebuilding(false).contains("./install.sh"));
        assert!(!rebuilding(true).contains("install.sh"));
        // The guide it names is in the source the reader is to update.
        let guide = rebuilding(true).rsplit(' ').next().unwrap();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        assert!(root.join(guide).is_file(), "{guide}");
    }

    /// TDD 32.19.
    #[test]
    fn the_update_is_the_first_answer_where_it_is_offered() {
        let version = "1.5.0".parse().unwrap();
        let notice = Notice::Updatable { version };
        assert_eq!(notice.answers()[0], Answer::UpdateAndRestart(version));
    }

    /// TDD 33.22. Mutations: the restart promised; Cancel offered once the sessions close.
    #[test]
    fn an_update_that_starts_nothing_says_so() {
        let version = "1.5.0".parse().unwrap();
        let offer = Notice::UpdatableToClose { version };
        assert_eq!(offer.answers()[0], Answer::UpdateAndClose(version));
        assert_eq!(offer.answers()[0].label(), "Update and Close");
        assert!(offer.text().contains("open again"), "{}", offer.text());
        let last = Notice::Updating {
            version,
            size: 0,
            step: Step::LeavingToClose,
        };
        assert_eq!(
            last.text(),
            "Scribobulate 1.5.0 is ready. Every session closes."
        );
        assert!(last.answers().is_empty());
    }

    /// TDD 33.24.
    #[test]
    fn sessions_left_closed_are_to_be_opened_again() {
        assert!(reason_text(Reason::Reopen).contains("opened again"));
    }

    /// TDD 32.14.
    #[test]
    fn progress_is_told_in_whole_megabytes_and_can_be_cancelled() {
        let step = Step::Downloading {
            received: 1_999_999,
        };
        let notice = Notice::Updating {
            version: "1.5.0".parse().unwrap(),
            size: 2_500_000,
            step,
        };
        assert_eq!(notice.text(), "Downloading Scribobulate 1.5.0: 1 of 3 MB.");
        assert_eq!(notice.answers(), [Answer::Cancel]);
    }

    /// TDD 32.33. Mutation: Cancel offered once the sessions close, where it does nothing.
    #[test]
    fn cancel_is_offered_until_the_sessions_close() {
        let at = |step| Notice::Updating {
            version: "1.5.0".parse().unwrap(),
            size: 0,
            step,
        };
        assert_eq!(at(Step::Awaiting).answers(), [Answer::Cancel]);
        assert_eq!(at(Step::Asking).answers(), [Answer::Cancel]);
        assert!(at(Step::Leaving).answers().is_empty());
    }

    /// TDD 32.33. Mutation: one text for both, which promised a question nobody was put.
    #[test]
    fn waiting_for_a_session_is_not_told_as_waiting_for_an_answer() {
        let told = |step| {
            let version = "1.5.0".parse().unwrap();
            let size = 0;
            Notice::Updating {
                version,
                size,
                step,
            }
            .text()
        };
        let awaiting = told(Step::Awaiting);
        assert!(awaiting.contains("another session"), "{awaiting}");
        assert!(!awaiting.contains("answers") && !awaiting.contains("ready"));
        assert!(told(Step::Asking).contains("answers about unsaved documents"));
    }

    #[test]
    fn only_reading_the_notes_leaves_the_notice_up() {
        let mut staying = Vec::new();
        for notice in [
            Notice::Question,
            available(Origin::Published),
            Notice::Failed { why: "x".into() },
        ] {
            staying.extend(
                notice
                    .answers()
                    .into_iter()
                    .filter(|a| !a.ends_the_notice()),
            );
        }
        assert_eq!(staying, [Answer::ReadNotes("1.5.0".parse().unwrap())]);
    }

    /// TDD 32.7, 32.9, 32.10: what the reader is told of each way a check fails.
    #[test]
    fn each_reason_a_check_fails_for_has_its_sentence() {
        for (why, said) in [
            (Reason::GithubError(503), "GitHub answered with error 503"),
            (Reason::Unreachable, "GitHub could not be reached"),
            (Reason::OutOfDate, "the update information is out of date"),
            (
                Reason::NotOurs,
                "the update information is not signed by the Scribobulate project",
            ),
            (
                Reason::NoKey,
                "this copy was built without the project's key",
            ),
            (Reason::WentWrong, "something went wrong"),
            (
                Reason::Certificate,
                "GitHub's security certificate was not accepted",
            ),
            (Reason::Damaged, "the update information is damaged"),
            (Reason::Unsigned, "the update information is not signed"),
            (
                Reason::NewerFormat,
                "the update information is in a newer format",
            ),
            (
                Reason::OtherProduct,
                "the update information is not about Scribobulate",
            ),
        ] {
            assert_eq!(reason_text(why), said);
        }
        let unanswered = Notice::Unanswered { why: "x" };
        assert_eq!(unanswered.text(), "Could not check for updates: x.");
        assert_eq!(
            unanswered.answers(),
            [Answer::OpenReleasePage(None), Answer::Dismiss]
        );
    }
}
