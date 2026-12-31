//! Where update manifests and installers come from, and whose signature on them counts.

#[cfg_attr(
    any(test, feature = "test-support", rehearsal_build),
    allow(unused_imports)
)] // It believes its own key alone.
use super::keys;
use super::{manifest, mark, Download};
use fetch::download::{self, DownloadError, Progress};
use fetch::FetchError;
use std::io::Write;
use std::sync::Arc;

/// The project's releases on GitHub.
fn releases() -> String {
    format!("https://github.com/{}/releases", mark::REPOSITORY)
}

/// Where manifests are fetched from, the keys they are checked against, and where the
/// installers they name are.
#[derive(Clone, Debug)]
pub struct Source {
    address: String,
    keys: Vec<String>,
    fetch: fn(&str) -> Result<Vec<u8>, FetchError>,
    installers: Installers,
    /// Whether what it says counts for every other build as well: they share one record.
    is_genuine: bool,
}

/// Where a version's installers are.
#[derive(Clone, Copy, Debug)]
enum Installers {
    /// On its release, over HTTPS alone.
    OnTheRelease,
    /// Beside the manifest, on this machine, unencrypted. For a source with a manifest of
    /// that kind, and so in no published build, and in no optimised one that is no rehearsal.
    #[cfg(any(
        test,
        feature = "test-support",
        rehearsal_build,
        all(debug_assertions, not(published_build))
    ))]
    BesideTheManifest,
}

impl Source {
    /// Where this build looks, or `None` for one with no key in it: it could believe
    /// nothing it was sent, so it does not ask (TDD 32.9).
    pub fn current() -> Option<Self> {
        #[cfg(any(test, feature = "test-support"))]
        if crate::selection::is_selected() {
            return testing::in_force();
        }
        #[cfg(rehearsal_build)]
        return Some(Self::rehearsed());
        #[cfg(not(rehearsal_build))]
        {
            #[cfg(all(debug_assertions, not(published_build)))]
            if let Some(source) = Self::overridden() {
                return Some(source);
            }
            Self::with_keys(keys::RELEASE_KEYS)
        }
    }

    /// The newest release's manifest, checked against `keys`.
    // `current` answers with another source in a rehearsal.
    #[cfg_attr(rehearsal_build, allow(dead_code))]
    fn with_keys(keys: &[&str]) -> Option<Self> {
        (!keys.is_empty()).then(|| Self {
            address: format!("{}/latest/download/{}", releases(), manifest::FILE_NAME),
            keys: keys.iter().map(|key| (*key).to_owned()).collect(),
            fetch: fetch::fetch_manifest,
            installers: Installers::OnTheRelease,
            is_genuine: true,
        })
    }

    /// The server on this machine and the throwaway key this rehearsal was compiled with.
    #[cfg(rehearsal_build)]
    fn rehearsed() -> Self {
        Self {
            address: super::rehearsal::manifest_address(),
            keys: vec![env!("SCRIB_REHEARSAL_KEY").to_ascii_lowercase()],
            fetch: fetch::fetch_manifest_unencrypted,
            installers: Installers::BesideTheManifest,
            is_genuine: false,
        }
    }

    /// A manifest on this machine and a throwaway key, for driving the feature by hand.
    /// In an unoptimised source build alone, so neither a published build nor anybody's
    /// release build holds this.
    #[cfg(all(debug_assertions, not(published_build), not(rehearsal_build)))]
    fn overridden() -> Option<Self> {
        Some(Self {
            address: std::env::var("SCRIB_UPDATE_TEST_ADDRESS").ok()?,
            keys: vec![std::env::var("SCRIB_UPDATE_TEST_KEY").ok()?],
            fetch: fetch::fetch_manifest_unencrypted,
            installers: Installers::BesideTheManifest,
            is_genuine: false,
        })
    }

    /// Whether this is a manifest on this machine: a rehearsal's, a test's, or one for
    /// driving the feature by hand. Never in a published build, which has no such source.
    pub(super) fn is_a_rehearsal(&self) -> bool {
        !matches!(self.installers, Installers::OnTheRelease)
    }

    /// Whether what comes of asking it may be kept in the update record, which a rehearsal shares
    /// with the published copy: that one would refuse every real release older than the
    /// version rehearsed, and put off its own next check (TDD 32.10).
    pub fn is_genuine(&self) -> bool {
        self.is_genuine
    }

    pub fn keys(&self) -> &[String] {
        &self.keys
    }

    /// Fetch the manifest. **Blocks the calling thread**, so it is called on a thread of its own.
    pub fn fetch(&self) -> Result<Vec<u8>, FetchError> {
        (self.fetch)(&self.address)
    }

    /// Where `wanted` is. Made of the project's address, the version's numbers and a name
    /// this copy composed; nothing in it was fetched.
    fn installer_address(&self, wanted: &Download) -> String {
        let name = wanted.file_name();
        match self.installers {
            Installers::OnTheRelease => {
                format!("{}/download/v{}/{name}", releases(), wanted.version())
            }
            #[cfg(any(
                test,
                feature = "test-support",
                rehearsal_build,
                all(debug_assertions, not(published_build))
            ))]
            Installers::BesideTheManifest => {
                let folder = self
                    .address
                    .rsplit_once('/')
                    .map_or("", |(folder, _)| folder);
                format!("{folder}/{name}")
            }
        }
    }

    /// Download `wanted` into the writer. **Blocks the calling thread**, for minutes; it is
    /// called on GLib's pool.
    pub(super) fn download(
        &self,
        wanted: &Download,
        into: &mut dyn Write,
        progress: &Arc<Progress>,
    ) -> Result<(), DownloadError> {
        let get = match self.installers {
            Installers::OnTheRelease => download::download,
            #[cfg(any(
                test,
                feature = "test-support",
                rehearsal_build,
                all(debug_assertions, not(published_build))
            ))]
            Installers::BesideTheManifest => download::download_unencrypted,
        };
        get(&self.installer_address(wanted), wanted.size, into, progress)
    }
}

/// The page of the release of `version`: its notes and its downloads. Built from the
/// version rather than read from the manifest, so nothing fetched chooses an address.
pub fn release_page(version: super::Version) -> String {
    format!("{}/tag/v{version}", releases())
}

/// The page of whichever release is the latest.
pub fn latest_release_page() -> String {
    format!("{}/latest", releases())
}

#[cfg(any(test, feature = "test-support"))]
pub mod testing {
    use super::Source;
    use std::cell::RefCell;

    thread_local! {
        static SOURCE: RefCell<Option<Source>> = const { RefCell::new(None) };
    }

    pub(super) fn in_force() -> Option<Source> {
        SOURCE.with_borrow(Clone::clone)
    }

    /// `address` in force as this thread's source until dropped. A test never sees the
    /// built-in one, so none can reach the real network.
    #[must_use]
    pub struct InForce;

    impl InForce {
        pub fn new(address: &str, key: &str) -> Self {
            Self::fetching(address, key, fetch::fetch_manifest_unencrypted)
        }

        /// [`InForce::new`] with another way to fetch.
        pub fn fetching(
            address: &str,
            key: &str,
            fetch: fn(&str) -> Result<Vec<u8>, fetch::FetchError>,
        ) -> Self {
            crate::selection::select();
            SOURCE.set(Some(Source {
                address: address.to_owned(),
                keys: vec![key.to_owned()],
                fetch,
                installers: super::Installers::BesideTheManifest,
                is_genuine: true,
            }));
            Self
        }

        /// The source in force is a rehearsal's from here on.
        #[cfg(feature = "test-support")]
        pub fn rehearse(&self) {
            SOURCE.with_borrow_mut(|source| {
                source.as_mut().expect("one is in force").is_genuine = false;
            });
        }
    }

    impl Drop for InForce {
        fn drop(&mut self) {
            SOURCE.set(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TDD 32.9.
    #[test]
    fn a_build_with_no_key_asks_nobody() {
        assert!(Source::with_keys(&[]).is_none());
        let source = Source::with_keys(&["aa", "bb"]).expect("keys");
        assert_eq!(source.keys(), ["aa", "bb"]);
        assert!(source.address.starts_with("https://"));
        assert!(source.address.ends_with(manifest::FILE_NAME));
    }

    /// What every other test relies on to stay off the network.
    #[test]
    fn a_test_has_only_the_source_it_supplies() {
        assert!(Source::current().is_none());
        let supplied = testing::InForce::new("http://127.0.0.1:9/m", "aa");
        let source = Source::current().expect("the one supplied");
        assert_eq!(
            (source.address.as_str(), source.keys().len()),
            ("http://127.0.0.1:9/m", 1)
        );
        drop(supplied);
        assert!(Source::current().is_none());
    }

    /// Holds of an empty list too, which is what `cargo xtask check-update-keys` refuses.
    #[test]
    fn every_built_in_key_is_an_ed25519_public_key() {
        for key in keys::RELEASE_KEYS {
            assert_eq!(manifest::from_hex(key).map(|k| k.len()), Some(32), "{key}");
        }
    }

    /// TDD 32.12.
    #[test]
    fn an_installer_comes_from_the_projects_own_release() {
        let signer = crate::testing::Signer::new();
        let offer = signer.offer("1.5.0", b"setup");
        let source = Source::with_keys(&["aa"]).expect("a key");
        assert_eq!(
            source.installer_address(&offer.download.expect("an installer")),
            "https://github.com/MadMartian/Scribobulate/releases/download/v1.5.0/\
             Scribobulate-1.5.0-x64-setup.exe"
        );
        assert!(matches!(source.installers, Installers::OnTheRelease));
    }

    /// The address, TLS and the redirects of a real release, by the published source's own
    /// code. It asks GitHub, so it is never part of a suite; it reads one release and
    /// changes nothing. Run it by hand (`tests/MANUAL-TEST.md` §32):
    /// `cargo test --lib the_latest_release_can_be_downloaded -- --ignored`.
    ///
    /// The checksum list stands in for the manifest, which no release had at first, and
    /// says which version is the latest and what its installer must be.
    #[test]
    #[ignore = "asks GitHub; run by hand before a release"]
    fn the_latest_release_can_be_downloaded() {
        let mut source = Source::with_keys(&["aa"]).expect("a key");
        source.address = source
            .address
            .replace(manifest::FILE_NAME, "SHA256SUMS.txt");
        let sums = String::from_utf8(source.fetch().expect("the list")).expect("text");
        let kind = super::super::kinds::Kind::that_updates("windows", "x86_64").unwrap();
        let (digest, version) = sums
            .lines()
            .filter_map(|line| line.split_once(' '))
            .find_map(|(digest, name)| {
                let name = name.trim_start_matches([' ', '*']);
                let version = name.split('-').nth(1)?.parse().ok()?;
                (kind.name(version) == name).then_some((digest, version))
            })
            .expect("an installer named as this application expects");
        // Its size is not in the list, so more is asked for than there is, and what came
        // is known by its digest.
        let size = 256 * 1024 * 1024;
        let wanted = Download::for_test(kind, version, size);
        let (mut content, progress) = (Vec::new(), Arc::default());
        let result = source.download(&wanted, &mut content, &progress);
        assert!(
            matches!(result, Err(DownloadError::Incomplete)),
            "{result:?}"
        );
        let found = ring::digest::digest(&ring::digest::SHA256, &content);
        assert_eq!(Some(found.as_ref().to_vec()), manifest::from_hex(digest));
        println!("{version}: {} bytes, as published", content.len());
    }

    /// Nothing but this machine is ever asked by a rehearsal.
    #[test]
    fn a_rehearsal_asks_this_machine_alone() {
        let address = crate::rehearsal::manifest_address();
        assert!(address.starts_with("http://127.0.0.1:"), "{address}");
    }

    /// TDD 32.10: only the project's own word is kept for the copies that share the session.
    #[test]
    fn a_rehearsal_is_not_genuine() {
        assert!(Source::with_keys(&["ab"]).unwrap().is_genuine());
        #[cfg(rehearsal_build)]
        assert!(!Source::rehearsed().is_genuine());
        #[cfg(not(rehearsal_build))]
        println!("SKIPPED [32.10 rehearsal]: only a rehearsal build has a rehearsal's source");
    }

    #[test]
    fn the_release_page_is_the_versions_own() {
        assert_eq!(
            release_page("1.5.0".parse().unwrap()),
            "https://github.com/MadMartian/Scribobulate/releases/tag/v1.5.0"
        );
    }
}
