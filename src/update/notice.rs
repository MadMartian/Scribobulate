//! What the update notice says and which answers it takes. Building and showing it is
//! `window::updatetoast`'s.

use super::{mark, Now, Offer, Source, Version};

/// Where this copy came from, which decides how its reader updates it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Origin {
    /// Built by the packaging workflow and published on a release.
    Published,
    /// Built from source, by anybody, or packaged by a fork.
    FromSource,
}

impl Origin {
    /// This copy. `published_build` is set by `build.rs` when the packaging workflow says
    /// so; every other build is a source build.
    pub(crate) const THIS: Self = if cfg!(published_build) {
        Origin::Published
    } else {
        Origin::FromSource
    };

    /// What this copy updates as: [`THIS`](Self::THIS), except that a build driven against a
    /// manifest on this machine shows what a published copy would.
    pub(crate) fn current() -> Self {
        if Source::current().is_some_and(|source| source.is_a_rehearsal()) {
            Origin::Published
        } else {
            Self::THIS
        }
    }

    /// What this copy's executable holds to say so. A constant, so that it holds this one
    /// and not the other; it stays in the executable because the log is given it.
    pub(crate) const MARK: &str = if cfg!(rehearsal_build) {
        mark::REHEARSAL
    } else {
        match Self::THIS {
            Origin::Published => mark::PUBLISHED,
            Origin::FromSource => mark::FROM_SOURCE,
        }
    };
}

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
    /// The reader is asked about unsaved work, and the application ends.
    Leaving,
}

impl Step {
    /// The step an update that is `now` there shows, or `None` when it is over.
    pub(crate) fn of(now: &Now) -> Option<Self> {
        match now {
            Now::Downloading(received) => Some(Step::Downloading {
                received: *received,
            }),
            Now::Checking => Some(Step::Checking),
            Now::Preparing => Some(Step::Preparing),
            Now::Ready => Some(Step::Leaving),
            Now::Over(_) => None,
        }
    }
}

/// A notice about updates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Notice {
    /// May this application check by itself?
    Question,
    /// A newer version is out.
    Available { version: Version, origin: Origin },
    /// One is out that this copy can install.
    Updatable { offer: Offer },
    /// It is being installed.
    Updating { offer: Offer, step: Step },
    /// It was installed meanwhile, by another copy or by hand.
    AlreadyInstalled { version: Version },
    /// It was not installed. The version is unknown where an installer says so afterwards.
    NotUpdated {
        version: Option<Version>,
        why: String,
    },
    /// A check the reader asked for failed.
    Failed { why: String },
}

/// What the reader can answer a notice with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    CheckAutomatically,
    NoAutomaticChecks,
    /// Open the release's page, which holds its notes and its downloads.
    ReadNotes(Version),
    Skip(Version),
    UpdateAndRestart(Offer),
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

/// One megabyte, as downloads are counted.
const MEGABYTE: u64 = 1_000_000;

fn progress(Offer { version, download }: &Offer, step: Step) -> String {
    match step {
        Step::Downloading { received } => {
            let size = download.map_or(0, |download| download.size);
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
        Step::Leaving => format!(
            "Scribobulate {version} is ready. It restarts once your unsaved documents are \
             taken care of."
        ),
    }
}

impl Notice {
    /// What a copy from `origin` says of `offer`. The update is offered to a published copy
    /// that can do it, with the download that says so, and whose windows the next start
    /// brings back: those of a guest of the copy that holds the session would be lost.
    pub(crate) fn about(offer: Offer, origin: Origin, is_guest: bool) -> Self {
        if origin == Origin::Published && offer.download.is_some() && !is_guest {
            Notice::Updatable { offer }
        } else {
            Notice::Available {
                version: offer.version,
                origin,
            }
        }
    }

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
            Notice::Updatable { offer } => {
                format!("Scribobulate {} is available.", offer.version)
            }
            Notice::Updating { offer, step } => progress(offer, *step),
            Notice::AlreadyInstalled { version } => format!(
                "Scribobulate {version} is installed already. This copy uses it the next time \
                 it starts."
            ),
            Notice::NotUpdated { why, .. } => format!("Scribobulate was not updated: {why}."),
            Notice::Failed { why } => format!("Could not check for updates: {why}."),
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
            Notice::Updatable { offer } => vec![
                Answer::UpdateAndRestart(*offer),
                Answer::ReadNotes(offer.version),
                Answer::Skip(offer.version),
                Answer::Dismiss,
            ],
            Notice::Updating { .. } => vec![Answer::Cancel],
            Notice::NotUpdated { version, .. } => {
                vec![Answer::OpenReleasePage(*version), Answer::Dismiss]
            }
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

    fn offer() -> Offer {
        crate::update::testing::Signer::new().offer("1.5.0", &[0; 2_500_000])
    }

    /// TDD 32.19. Mutation: any of the three conditions left out.
    #[test]
    fn only_a_copy_that_can_be_replaced_is_offered_the_update() {
        let offer = offer();
        let about = Notice::about(offer, Origin::Published, false);
        assert_eq!(about, Notice::Updatable { offer });
        assert_eq!(about.answers()[0], Answer::UpdateAndRestart(offer));
        let without = Offer {
            download: None,
            ..offer
        };
        for notice in [
            Notice::about(without, Origin::Published, false),
            Notice::about(offer, Origin::Published, true),
        ] {
            assert_eq!(notice, available(Origin::Published));
        }
        assert_eq!(
            Notice::about(offer, Origin::FromSource, false),
            available(Origin::FromSource)
        );
    }

    /// TDD 32.14.
    #[test]
    fn progress_is_told_in_whole_megabytes_and_can_be_cancelled() {
        let step = Step::Downloading {
            received: 1_999_999,
        };
        let notice = Notice::Updating {
            offer: offer(),
            step,
        };
        assert_eq!(notice.text(), "Downloading Scribobulate 1.5.0: 1 of 3 MB.");
        assert_eq!(notice.answers(), [Answer::Cancel]);
    }

    #[test]
    fn a_copy_with_no_source_of_its_own_is_what_it_was_built_as() {
        assert_eq!(Origin::current(), Origin::THIS);
    }

    #[test]
    fn a_build_nobody_marked_is_a_source_build() {
        assert_eq!(Origin::THIS == Origin::Published, cfg!(published_build));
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
}
