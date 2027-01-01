//! Is there a newer Scribobulate, and how does this copy's reader get it?
//!
//! Display-free. [`conclude`] turns what a fetch brought back into a [`Finding`], believing
//! only a manifest one of the built-in keys signed ([`keys`]); [`schedule`] says when to ask
//! and when to check. The session manager runs the checks; the editor words what it is told.
//!
//! [`Update`] is one update carried out, from the reader's click to the installer that
//! waits for this process to end. It knows no window and no session, so that a process
//! without either can run it.

mod host;
#[cfg_attr(rehearsal_build, allow(dead_code))] // A rehearsal believes its own key alone.
mod keys;
mod kinds;
mod manifest;
mod mark;
mod offer;
mod origin;
pub mod platform;
mod record;
#[cfg(any(test, feature = "test-support", rehearsal_build))]
mod rehearsal;
mod run;
mod schedule;
#[cfg(any(test, feature = "test-support"))]
mod selection;
mod source;
mod staging;

pub use fetch::FetchError;

/// The line a program prints for [`STARTUP_PROBE_SWITCH`], having got as far as running
/// its own code: an installer's copy is asked for it before it takes this one's place.
///
/// Deliberately ASCII, deliberately not routed through the logger, and deliberately not
/// translated. It replaces a grep for GLib's `Unknown option`, which was none of those
/// things: that string belongs to GLib's message catalogue and is translated, so the gate
/// it backed passed in English and FAILED on a German machine against the same bundle —
/// measured across four locales. A gate whose verdict depends on the tester's locale is
/// not a gate.
pub const STARTUP_PROBE_MARKER: &str = "scribobulate: startup-probe ok";

/// The switch that asks for [`STARTUP_PROBE_MARKER`].
pub const STARTUP_PROBE_SWITCH: &str = "--probe-startup";
pub use host::{Host, SessionName};
pub use manifest::Version;
pub use offer::{Download, Offer};
pub use origin::Origin;
pub use record::{read_record, recorded_choice, UpdateSession};
pub use run::{installed_at_least, Now, Outcome, Update};
pub use schedule::{
    check_is_due, is_worth_announcing, opening, remember, Opening, RECHECK_INTERVAL,
};
pub use source::{latest_release_page, release_page, Source};
pub use staging::sweep;

/// The status a release with no manifest is answered with.
const NOT_FOUND: u16 = 404;

/// What a check found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Finding {
    /// A version later than the running one.
    Newer(Offer),
    /// A version later than the running one, which is on disk already or is behind what is.
    Installed(Version),
    /// The newest release is the running version.
    UpToDate,
    /// The newest release says nothing about updates, or is older than this copy, which was
    /// built from source.
    NoneKnown(Option<Version>),
    /// Nothing was learnt.
    Failed(CheckFailure),
}

impl Finding {
    /// The version the project's signed information was about, when it is believed.
    pub fn announced(&self) -> Option<Version> {
        match self {
            Finding::Newer(offer) => Some(offer.version),
            Finding::UpToDate => running_version().parse().ok(),
            Finding::Installed(_) | Finding::NoneKnown(_) | Finding::Failed(_) => None,
        }
    }
}

/// Why a check learnt nothing, for whoever words it to the reader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Something in this copy went wrong.
    WentWrong,
    GithubError(u16),
    Unreachable,
    Certificate,
    Damaged,
    OutOfDate,
    Unsigned,
    NotOurs,
    NewerFormat,
    OtherProduct,
}

/// A check that learnt nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckFailure {
    pub why: Why,
    /// For the log.
    pub logged: String,
}

impl CheckFailure {
    /// What is logged is cleaned here, once for every way to fail: some of it quotes what
    /// was fetched.
    fn new(why: Why, logged: impl AsRef<str>) -> Self {
        Self {
            why,
            logged: support::quoted::logged(logged.as_ref()),
        }
    }

    /// A check that ended without a word, because something in this copy went wrong.
    pub fn cut_short() -> Self {
        Self::new(Why::WentWrong, "the check ended without an answer")
    }
}

/// Why an update failed, for whoever words it to the reader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotUpdated {
    /// Something in this copy went wrong.
    WentWrong,
    /// The release has no installer for this system.
    NoInstaller,
    NotSaved,
    NotRead,
    NotWhatWasSigned,
    /// The download was answered with this HTTP status.
    DownloadError(u16),
    DownloadUnreachable,
    DownloadCertificate,
    ConnectionLost,
    CutShort,
    Cancelled,
    /// The installer's own end, as the platform reads it.
    Installer(platform::update::Failure),
}

/// An update that failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub why: NotUpdated,
    /// For the log.
    pub logged: String,
}

impl Failure {
    fn new(why: NotUpdated, logged: impl AsRef<str>) -> Self {
        Self {
            why,
            logged: support::quoted::logged(logged.as_ref()),
        }
    }
}

/// The largest installer that is downloaded to update the application, in bytes. The largest
/// so far is 41 MB. The signed manifest gives each one's exact size, and no more than that
/// is read; this is the most a manifest may ask for.
pub const MAX_INSTALLER_BYTES: u64 = 256 * 1024 * 1024;

/// The version of this copy.
pub fn running_version() -> &'static str {
    env!("SCRIB_VERSION")
}

/// The version as `--version` and the About window show it, where a rehearsal says that it
/// is one.
pub const VERSION_SHOWN: &str = if cfg!(rehearsal_build) {
    concat!(env!("SCRIB_VERSION"), " (rehearsal)")
} else {
    env!("SCRIB_VERSION")
};

/// What `fetched` says to a copy that is version `running`, believes `keys`, and has seen
/// `newest` announced before.
///
/// Releases only go forward, so genuine information about a version older than either is an
/// old file sent again, perhaps to hide a newer one. It counts as nothing learnt (TDD 32.10).
/// A `newest` that is no version is disregarded.
///
/// A copy built from source may be ahead of every release, so its own version is no evidence
/// that information about an earlier one is old.
pub fn conclude(
    fetched: Result<Vec<u8>, FetchError>,
    running: &str,
    newest: Option<&str>,
    origin: Origin,
    keys: &[impl AsRef<str>],
    installer_limit: u64,
) -> Finding {
    let bytes = match fetched {
        Ok(bytes) => bytes,
        Err(FetchError::Status(NOT_FOUND)) => return Finding::NoneKnown(None),
        Err(error) => return Finding::Failed(describe(&error)),
    };
    let versions = manifest::open(&bytes, keys)
        .map_err(|refusal| {
            CheckFailure::new(why_refused(&refusal), format!("refused: {refusal:?}"))
        })
        .and_then(|manifest| {
            let parse = |text: &str| {
                text.parse::<Version>()
                    .map_err(|why| CheckFailure::new(Why::Damaged, why))
            };
            Ok((
                parse(&manifest.version)?,
                parse(running)?,
                manifest.installers,
            ))
        });
    match versions {
        Ok((offered, running, installers)) => {
            let newest = newest.and_then(|newest| newest.parse().ok());
            let released = (origin == Origin::Published).then_some(running);
            let known: Option<Version> = newest.max(released);
            if let Some(known) = known.filter(|known| offered < *known) {
                Finding::Failed(CheckFailure::new(
                    Why::OutOfDate,
                    format!("refused: it is about {offered}, and {known} is known"),
                ))
            } else if offered > running {
                let kind = offer::this_machines_kind();
                Finding::Newer(Offer::new(offered, &installers, kind, installer_limit))
            } else if offered < running {
                Finding::NoneKnown(Some(offered))
            } else {
                Finding::UpToDate
            }
        }
        Err(failure) => Finding::Failed(failure),
    }
}

fn why_refused(refusal: &manifest::Refusal) -> Why {
    use manifest::Refusal;
    match refusal {
        Refusal::Unsigned => Why::Unsigned,
        Refusal::NotOurs => Why::NotOurs,
        Refusal::LaterFormat(_) => Why::NewerFormat,
        Refusal::OtherProduct => Why::OtherProduct,
        Refusal::Unreadable(_) => Why::Damaged,
    }
}

fn describe(error: &FetchError) -> CheckFailure {
    let why = match error {
        FetchError::Status(code) => Why::GithubError(*code),
        FetchError::TooLarge => Why::Damaged,
        FetchError::Certificate(_) => Why::Certificate,
        FetchError::UnsupportedScheme | FetchError::Transport(_) => Why::Unreachable,
    };
    CheckFailure::new(why, error.to_string())
}

#[cfg(any(test, feature = "test-support"))]
pub mod testing {
    pub use super::source::testing::InForce;

    /// Answer this process with the stand-ins, so that no test of the application's
    /// reaches the real release address or platform. Its test harness calls this.
    #[cfg(feature = "test-support")]
    pub fn select_stand_ins() {
        crate::selection::select();
    }

    use super::Host;
    use std::path::{Path, PathBuf};
    use std::sync::{Mutex, PoisonError};

    /// The application id the stand-in host carries.
    pub const APP_ID: &str = "org.example.UpdaterTest";

    /// Process-wide, because a download asks from a thread of its own.
    static STATE_DIRECTORY: Mutex<Option<PathBuf>> = Mutex::new(None);
    static ONE_STATE_DIRECTORY: Mutex<()> = Mutex::new(());
    static DOWNLOADS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

    /// The folder of every download since the state directory in force was put there,
    /// whether it is still there or not. Not each is in that directory: an administrator's
    /// is kept elsewhere, and a test that looked for it there would find nothing left.
    pub fn downloads() -> Vec<PathBuf> {
        DOWNLOADS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn note_download(folder: &Path) {
        DOWNLOADS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(folder.to_owned());
    }

    fn forget_downloads() -> Vec<PathBuf> {
        std::mem::take(&mut *DOWNLOADS.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// An application that is nobody's: its folder is the one a test puts in force, or
    /// none, and it takes a session name of ASCII letters, digits and spaces.
    pub fn host() -> Host {
        Host {
            app_id: APP_ID,
            state_directory: || {
                STATE_DIRECTORY
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone()
            },
            installer_limit: 256 * 1024 * 1024,
            session_switch: "--session",
            session_name: |raw| {
                (raw.starts_with(|c: char| c.is_ascii_alphabetic())
                    && raw.bytes().all(|b| b.is_ascii_alphanumeric() || b == b' '))
                .then(|| raw.to_owned())
            },
        }
    }

    /// Run `body` with `folder` as the stand-in host's state directory.
    pub fn with_state_directory(folder: PathBuf, body: impl FnOnce()) {
        let _one = ONE_STATE_DIRECTORY
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let set = |to| {
            *STATE_DIRECTORY
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = to;
        };
        forget_downloads();
        set(Some(folder));
        body();
        set(None);
        // One kept for an installer, where no temporary folder of the test's goes with it.
        for left in forget_downloads() {
            drop(std::fs::remove_dir_all(left));
        }
    }

    use super::manifest::{FORMAT, PRODUCT, SIGNATURE_PREFIX};
    use ring::signature::{Ed25519KeyPair, KeyPair};

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// A key made for one test and gone with it.
    pub struct Signer(Ed25519KeyPair);

    impl Default for Signer {
        fn default() -> Self {
            Self::new()
        }
    }

    impl Signer {
        pub fn new() -> Self {
            crate::selection::select();
            let made = Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new())
                .expect("a throwaway key");
            Self(Ed25519KeyPair::from_pkcs8(made.as_ref()).expect("a throwaway key"))
        }

        pub fn public_key(&self) -> String {
            hex(self.0.public_key().as_ref())
        }

        pub fn sign(&self, body: &str) -> Vec<u8> {
            let signature = hex(self.0.sign(body.as_bytes()).as_ref());
            format!("{SIGNATURE_PREFIX}{signature}\n{body}").into_bytes()
        }

        pub fn manifest(&self, version: &str) -> Vec<u8> {
            self.sign(&format!(
                "format = {FORMAT}\nproduct = \"{PRODUCT}\"\nversion = \"{version}\"\n"
            ))
        }

        /// A manifest that names `installer` as the one for a test's machine.
        pub fn manifest_with(&self, version: &str, installer: &[u8]) -> Vec<u8> {
            let name = super::offer::this_machines_kind().unwrap().name(version);
            let digest = ring::digest::digest(&ring::digest::SHA256, installer);
            self.sign(&format!(
                "format = {FORMAT}\nproduct = \"{PRODUCT}\"\nversion = \"{version}\"\n\n[[installer]]\n\
                 name = \"{name}\"\nsize = {}\nsha256 = \"{}\"\n",
                installer.len(),
                hex(digest.as_ref())
            ))
        }

        /// What that manifest offers a copy of version 1.0.0.
        pub fn offer(&self, version: &str, installer: &[u8]) -> super::Offer {
            let manifest = self.manifest_with(version, installer);
            match super::conclude(
                Ok(manifest),
                "1.0.0",
                None,
                super::Origin::Published,
                &[self.public_key()],
                host().installer_limit,
            ) {
                super::Finding::Newer(offer) => offer,
                other => panic!("expected an offer, got {other:?}"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::Signer;
    use super::*;

    /// [`super::conclude`] with the stand-in host's installer limit.
    fn conclude(
        fetched: Result<Vec<u8>, FetchError>,
        running: &str,
        newest: Option<&str>,
        origin: Origin,
        keys: &[impl AsRef<str>],
    ) -> Finding {
        let limit = super::testing::host().installer_limit;
        super::conclude(fetched, running, newest, origin, keys, limit)
    }

    const RUNNING: &str = "1.4.0";

    fn found(bytes: Vec<u8>, key: &str) -> Finding {
        conclude(Ok(bytes), RUNNING, None, Origin::Published, &[key])
    }

    fn told(finding: Finding) -> Why {
        match finding {
            Finding::Failed(failure) => failure.why,
            other => panic!("expected a failure, got {other:?}"),
        }
    }

    /// TDD 32.10.
    #[test]
    fn only_a_later_version_is_an_update() {
        let ours = Signer::new();
        let key = ours.public_key();
        for later in ["1.4.1", "1.10.0", "2.0.0"] {
            assert_eq!(
                found(ours.manifest(later), &key),
                Finding::Newer(Offer {
                    version: later.parse().unwrap(),
                    download: None
                })
            );
        }
        assert_eq!(found(ours.manifest(RUNNING), &key), Finding::UpToDate);
    }

    /// TDD 32.10. Genuine every time; what it is older than is what this copy runs, or what
    /// it was once told of. Mutation: leave either out of what is known.
    #[test]
    fn information_older_than_what_is_known_is_a_failed_check() {
        let ours = Signer::new();
        let keys = [ours.public_key()];
        let found = |offered: &str, newest: Option<&str>| {
            conclude(
                Ok(ours.manifest(offered)),
                RUNNING,
                newest,
                Origin::Published,
                &keys,
            )
        };
        for (offered, newest) in [
            ("1.3.99", None),
            ("1.3.99", Some("1.0.0")),
            (RUNNING, Some("1.4.1")),
            ("1.5.0", Some("1.10.0")),
        ] {
            let why = told(found(offered, newest));
            assert_eq!(why, Why::OutOfDate, "{offered}, {newest:?}");
        }
        for (offered, newest) in [("1.5.0", "1.5.0"), ("1.5.1", "1.5.0"), ("1.5.0", "junk")] {
            let finding = found(offered, Some(newest));
            assert!(matches!(finding, Finding::Newer(_)), "{finding:?}");
        }
        for newest in ["1.3.0", RUNNING, "", "1.5"] {
            assert_eq!(found(RUNNING, Some(newest)), Finding::UpToDate, "{newest}");
        }
    }

    /// TDD 32.10. Mutation: count the running version as released whatever the origin.
    #[test]
    fn a_source_build_ahead_of_every_release_has_nothing_to_hear() {
        let ours = Signer::new();
        let keys = [ours.public_key()];
        let found = |offered: &str, newest: Option<&str>| {
            let manifest = Ok(ours.manifest(offered));
            conclude(manifest, RUNNING, newest, Origin::FromSource, &keys)
        };
        for newest in [None, Some("1.3.0"), Some("1.3.4")] {
            let older = "1.3.4".parse().ok();
            assert_eq!(
                found("1.3.4", newest),
                Finding::NoneKnown(older),
                "{newest:?}"
            );
        }
        assert_eq!(told(found("1.3.4", Some("1.3.5"))), Why::OutOfDate);
        assert_eq!(found(RUNNING, None), Finding::UpToDate);
        assert!(matches!(found("1.5.0", None), Finding::Newer(_)));
    }

    /// TDD 32.9. The signature is good every time. Mutation: do not compare the product.
    #[test]
    fn a_manifest_for_another_program_is_refused() {
        let ours = Signer::new();
        for product in [
            "",
            "product = \"Another\"\n",
            "product = \"scribobulate\"\n",
        ] {
            let body = format!("format = 1\n{product}version = \"9.9.9\"\n");
            let why = told(found(ours.sign(&body), &ours.public_key()));
            assert_eq!(why, Why::OtherProduct, "{body:?}");
        }
    }

    /// TDD 21.15. Mutation: keep what is to be logged as it is given.
    #[test]
    fn a_failure_is_logged_in_a_short_excerpt() {
        let quoted = Failure::new(NotUpdated::WentWrong, "\u{202E}\n".repeat(1_000)).logged;
        assert!(!quoted.contains(['\n', '\u{202E}']), "{quoted}");
        assert!(quoted.chars().count() < 10_000, "{}", quoted.len());
    }

    /// TDD 32.9. Each case carries a version that would be offered if it were believed.
    #[test]
    fn a_manifest_the_project_did_not_sign_is_refused() {
        let (ours, theirs) = (Signer::new(), Signer::new());
        let key = ours.public_key();
        let genuine = ours.manifest("9.9.9");
        assert!(
            matches!(found(genuine.clone(), &key), Finding::Newer(_)),
            "the control: unaltered, it is believed"
        );

        let altered = String::from_utf8(genuine.clone())
            .unwrap()
            .replace("9.9.9", "9.9.8");
        let not_ours = told(found(altered.into_bytes(), &key));
        assert_eq!(not_ours, Why::NotOurs);
        assert_eq!(told(found(theirs.manifest("9.9.9"), &key)), not_ours);
        assert_eq!(
            told(found(genuine[..genuine.len() - 1].to_vec(), &key)),
            not_ours,
            "cut short by one byte"
        );

        let unsigned = "format = 1\nversion = \"9.9.9\"\n";
        for bytes in [
            unsigned.to_owned(),
            format!("# signature: \n{unsigned}"),
            format!("# signature: zz\n{unsigned}"),
            String::new(),
        ] {
            assert_eq!(told(found(bytes.into_bytes(), &key)), Why::Unsigned);
        }
        assert_eq!(
            told(found(
                format!("# signature: aa\n{unsigned}").into_bytes(),
                &key
            )),
            not_ours
        );
    }

    #[test]
    fn any_of_several_keys_will_do_and_none_accepts_nothing() {
        let (old, new) = (Signer::new(), Signer::new());
        let keys = [old.public_key(), "not a key".to_owned(), new.public_key()];
        for signer in [&old, &new] {
            let finding = conclude(
                Ok(signer.manifest("9.9.9")),
                RUNNING,
                None,
                Origin::Published,
                &keys,
            );
            assert!(matches!(finding, Finding::Newer(_)), "{finding:?}");
        }
        let none: [&str; 0] = [];
        let finding = conclude(
            Ok(old.manifest("9.9.9")),
            RUNNING,
            None,
            Origin::Published,
            &none,
        );
        assert!(matches!(finding, Finding::Failed(_)), "{finding:?}");
    }

    #[test]
    fn a_signed_file_that_is_no_manifest_is_a_failure() {
        let ours = Signer::new();
        let key = ours.public_key();
        use Why::{Damaged, NewerFormat};
        for (body, expected) in [
            ("format = 2\nother = true\n", NewerFormat),
            ("format = 1\nproduct = \"Scribobulate\"\n", Damaged),
            ("version = \"9.9.9\"\n", Damaged),
            (
                "format = 1\nproduct = \"Scribobulate\"\nversion = \"9.9\"\n",
                Damaged,
            ),
            (
                "format = 1\nproduct = \"Scribobulate\"\nversion = \"9.9.9-rc1\"\n",
                Damaged,
            ),
            (
                "format = 1\nproduct = \"Scribobulate\"\nversion = \"9.+9.9\"\n",
                Damaged,
            ),
            ("not toml", Damaged),
        ] {
            assert_eq!(told(found(ours.sign(body), &key)), expected, "{body:?}");
        }
    }

    /// A later release may say more than this version understands.
    #[test]
    fn a_key_this_version_does_not_know_is_ignored() {
        let ours = Signer::new();
        let body = "format = 1\nproduct = \"Scribobulate\"\nversion = \"9.9.9\"\nurgent = true\n\n[[installer]]\n\
                    name = \"a.exe\"\nsize = 3\nsha256 = \"00\"\nkind = \"new\"\n";
        let finding = found(ours.sign(body), &ours.public_key());
        assert!(matches!(finding, Finding::Newer(_)), "{finding:?}");
    }

    /// TDD 32.12.
    #[test]
    fn a_newer_version_brings_its_installer_with_it() {
        let ours = Signer::new();
        let finding = found(ours.manifest_with("9.9.9", b"setup"), &ours.public_key());
        let Finding::Newer(offer) = finding else {
            panic!("{finding:?}");
        };
        assert_eq!(offer.download.map(|download| download.size), Some(5));
    }

    #[test]
    fn a_release_with_no_manifest_is_not_a_failure() {
        let keys = ["aa"];
        assert_eq!(
            conclude(
                Err(FetchError::Status(404)),
                RUNNING,
                None,
                Origin::Published,
                &keys
            ),
            Finding::NoneKnown(None)
        );
        let status = told(conclude(
            Err(FetchError::Status(503)),
            RUNNING,
            None,
            Origin::Published,
            &keys,
        ));
        assert_eq!(status, Why::GithubError(503));
        for error in [
            FetchError::Transport("dns".into()),
            FetchError::UnsupportedScheme,
        ] {
            let why = told(conclude(
                Err(error),
                RUNNING,
                None,
                Origin::Published,
                &keys,
            ));
            assert_eq!(why, Why::Unreachable);
        }
        let refused = told(conclude(
            Err(FetchError::Certificate("expired".into())),
            RUNNING,
            None,
            Origin::Published,
            &keys,
        ));
        assert_eq!(refused, Why::Certificate);
    }

    #[test]
    fn this_copy_has_a_version_that_compares() {
        assert!(running_version().parse::<Version>().is_ok());
    }
}
