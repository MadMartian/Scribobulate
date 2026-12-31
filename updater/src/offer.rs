//! A newer version, and the one installer on its release that this copy could use.
//!
//! The manifest's list is signed, and still only compared: a name in it is looked for by
//! the name this copy expects, and never used to make an address or a path (TDD 32.12).

use super::kinds::Kind;
use super::manifest::{from_hex, Installer, Version};

/// A version later than the running one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Offer {
    pub version: Version,
    /// The installer for this machine, if its release has one that makes sense.
    pub download: Option<Download>,
}

/// What is to be downloaded, and what it must turn out to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Download {
    kind: Kind,
    version: Version,
    /// Its size in bytes: from 1 to the host's installer limit.
    pub size: u64,
    pub sha256: [u8; SHA256_BYTES],
}

const SHA256_BYTES: usize = 32;

impl Download {
    /// The file's name on the release and on this disk. Made here from the version's three
    /// numbers, never taken from the manifest.
    pub fn file_name(&self) -> String {
        self.kind.name(self.version)
    }

    #[cfg(test)]
    pub(super) fn for_test(kind: Kind, version: Version, size: u64) -> Self {
        Self {
            kind,
            version,
            size,
            sha256: [0; SHA256_BYTES],
        }
    }

    pub(super) fn version(&self) -> Version {
        self.version
    }

    fn find(
        kind: Kind,
        version: Version,
        installers: &[Installer],
        limit: u64,
    ) -> Result<Self, &'static str> {
        let name = kind.name(version);
        let mut named = installers.iter().filter(|installer| installer.name == name);
        let installer = named.next().ok_or("it names none for this system")?;
        if named.next().is_some() {
            return Err("it names two for this system");
        }
        if !(1..=limit).contains(&installer.size) {
            return Err("its size makes no sense");
        }
        let sha256 = from_hex(&installer.sha256)
            .and_then(|digest| digest.try_into().ok())
            .ok_or("its digest is not a SHA-256")?;
        Ok(Self {
            kind,
            version,
            size: installer.size,
            sha256,
        })
    }
}

impl Offer {
    /// What a release of `version` with `installers` offers a copy that updates with
    /// `kind`. An installer that cannot be used is no reason not to announce the version.
    pub(super) fn new(
        version: Version,
        installers: &[Installer],
        kind: Option<Kind>,
        limit: u64,
    ) -> Self {
        let download = kind.and_then(|kind| {
            Download::find(kind, version, installers, limit)
                .inspect_err(|why| log::warn!("updates: {version} has no usable installer: {why}"))
                .ok()
        });
        Self { version, download }
    }
}

/// The kind of installer this copy is replaced with.
pub(super) fn this_machines_kind() -> Option<Kind> {
    // Every platform's tests update the same stand-in.
    #[cfg(any(test, feature = "test-support"))]
    if crate::selection::is_selected() {
        return Kind::that_updates("windows", "x86_64");
    }
    // Driving an update with real programs, on a system that has no installer of its own.
    #[cfg(all(
        debug_assertions,
        not(published_build),
        not(rehearsal_build),
        target_os = "linux"
    ))]
    if crate::platform::update::driven::is_asked_for() {
        return Kind::that_updates("windows", "x86_64");
    }
    Kind::that_updates(std::env::consts::OS, std::env::consts::ARCH)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT: u64 = 256 * 1024 * 1024;
    const NAME: &str = "Scribobulate-9.9.9-x64-setup.exe";

    fn installer(name: &str, size: u64, sha256: &str) -> Installer {
        Installer {
            name: name.to_owned(),
            size,
            sha256: sha256.to_owned(),
        }
    }

    fn offered(installers: &[Installer]) -> Option<Download> {
        let version = "9.9.9".parse().unwrap();
        let offer = Offer::new(version, installers, this_machines_kind(), LIMIT);
        assert_eq!(offer.version, version, "announced whatever its installers");
        offer.download
    }

    #[test]
    fn each_system_is_updated_by_its_own_installer_and_linux_by_none() {
        let name =
            |os: &str, arch: &str| Kind::that_updates(os, arch).map(|kind| kind.name("9.9.9"));
        assert_eq!(name("windows", "x86_64").as_deref(), Some(NAME));
        assert_eq!(
            name("macos", "aarch64").as_deref(),
            Some("Scribobulate-9.9.9-arm64.dmg")
        );
        for (os, arch) in [
            ("linux", "x86_64"),
            ("windows", "aarch64"),
            ("macos", "x86_64"),
        ] {
            assert_eq!(name(os, arch), None, "{os} {arch}");
        }
    }

    /// TDD 32.12.
    #[test]
    fn only_the_installer_expected_is_chosen_and_its_name_is_ours() {
        let sum = "0a".repeat(SHA256_BYTES);
        let good = installer(NAME, 5, &sum);
        let other = installer("scribobulate_9.9.9_amd64.deb", 7, &sum);
        let chosen = offered(&[other.clone(), good.clone()]).expect("the control");
        assert_eq!((chosen.size, chosen.sha256), (5, [0x0a; SHA256_BYTES]));
        assert_eq!(chosen.file_name(), NAME);

        for refused in [
            vec![],
            vec![other],
            vec![good.clone(), good.clone()],
            vec![installer("../Scribobulate-9.9.9-x64-setup.exe", 5, &sum)],
            vec![installer("Scribobulate-9.9.8-x64-setup.exe", 5, &sum)],
            vec![installer(&NAME.to_lowercase(), 5, &sum)],
            vec![installer(NAME, 0, &sum)],
            vec![installer(NAME, LIMIT + 1, &sum)],
            vec![installer(NAME, 5, &sum[2..])],
            vec![installer(NAME, 5, &"zz".repeat(SHA256_BYTES))],
            vec![installer(NAME, 5, "")],
        ] {
            assert_eq!(offered(&refused), None, "{refused:?}");
        }
        assert!(offered(&[installer(NAME, LIMIT, &sum)]).is_some());
    }
}
