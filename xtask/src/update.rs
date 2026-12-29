//! The release steps behind the application's update check: writing the signed manifest
//! (`sign-update-manifest`), trying that out before anything is published
//! (`check-signing`), refusing a release that could not believe one (`check-update-keys`)
//! or whose tag is not its version (`check-release-tag`), and refusing an installer whose
//! copy would send its reader to the source rather than to the release
//! (`check-published`).
//!
//! [`rehearsal`] is the same for an update that is only rehearsed, with real installers and
//! nothing published. `check-rehearsal` is its `check-published`.
//!
//! In a fork's workflow the two checks turn round: its copies are source builds, so they
//! need no key and must not be marked as published ([`Workflow`]).
//!
//! The format and the public keys are the application's own source files, compiled in
//! here, so the writer and the reader cannot disagree. A manifest is written only after
//! the application's own reader has accepted it against the built-in keys, and against
//! those of the release before, whose copies are the ones it is for.
//!
//! The private key is read from the path given and goes no further: no message here
//! carries any part of it.

use ring::signature::{Ed25519KeyPair, KeyPair};
use rustls_pki_types::{pem::PemObject, PrivatePkcs8KeyDer};
use std::collections::BTreeMap;
use std::path::Path;

#[path = "../../updater/src/keys.rs"]
mod keys;
#[path = "../../updater/src/kinds.rs"]
mod kinds;
#[path = "../../updater/src/manifest.rs"]
mod manifest;
#[path = "../../updater/src/mark.rs"]
mod mark;
mod provenance;
pub(crate) mod rehearsal;
#[path = "../../updater/src/rehearsal.rs"]
mod rehearsed;
#[cfg(test)]
mod workflow;

use manifest::{Installer, Manifest, Version, FILE_NAME, FORMAT, PRODUCT, SIGNATURE_PREFIX};
use provenance::Previous;

/// The checksums attached beside the installers, for whoever downloads one by hand.
const CHECKSUMS: &str = "SHA256SUMS.txt";
/// The length of an Ed25519 public key.
const PUBLIC_KEY_BYTES: usize = 32;

pub(crate) const SIGN_USAGE: &str =
    "cargo xtask sign-update-manifest <version> <directory of published assets> <private key>";

pub(crate) const CHECK_SIGNING_USAGE: &str =
    "cargo xtask check-signing <version> <directory of the dry run's installers> <private key>";

pub(crate) const TAG_USAGE: &str = "cargo xtask check-release-tag <tag>";

pub(crate) const PUBLISHED_USAGE: &str =
    "cargo xtask check-published <packaged executable, or an uncompressed payload holding it>...";

/// `check-published`: whether each of `files` holds a copy marked as published, so that a
/// marking lost anywhere between the workflow and the compiler stops the installer. In a
/// fork, whether each is marked as built from source. What it found, for the log.
pub(crate) fn check_published(files: &[String]) -> Result<String, String> {
    check_marks(files, Expected::of(Workflow::this()?))
}

/// `check-rehearsal`: whether each of `files` holds a copy marked as a rehearsal.
pub(crate) fn check_rehearsal(files: &[String]) -> Result<String, String> {
    check_marks(files, Expected::Rehearsal)
}

/// The mark a run's copies must have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Expected {
    Published,
    FromSource,
    Rehearsal,
}

impl Expected {
    fn of(workflow: Workflow) -> Self {
        match workflow {
            Workflow::Project => Self::Published,
            Workflow::Fork => Self::FromSource,
        }
    }
}

fn check_marks(files: &[String], expected: Expected) -> Result<String, String> {
    if files.is_empty() {
        return Err(format!("usage: {PUBLISHED_USAGE}"));
    }
    for file in files {
        let bytes = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
        rightly_marked(&bytes, expected).map_err(|why| format!("{file} {why}"))?;
    }
    let marked = match expected {
        Expected::Published => "published",
        Expected::FromSource => "built from source, as a fork's are",
        Expected::Rehearsal => "a rehearsal",
    };
    Ok(format!("marked as {marked}: {}", files.join(", ")))
}

fn rightly_marked(executable: &[u8], expected: Expected) -> Result<(), &'static str> {
    let holds = |mark: &str| {
        executable
            .windows(mark.len())
            .any(|at| at == mark.as_bytes())
    };
    let marks = [
        (mark::PUBLISHED, Expected::Published),
        (mark::FROM_SOURCE, Expected::FromSource),
        (mark::REHEARSAL, Expected::Rehearsal),
    ];
    let mut held = marks
        .into_iter()
        .filter_map(|(mark, kind)| holds(mark).then_some(kind));
    match (held.next(), held.next()) {
        (Some(found), None) if found == expected => Ok(()),
        (Some(Expected::Published), None) => {
            Err("is marked as published, and only the project's own may be")
        }
        (Some(Expected::FromSource), None) => Err("is marked as built from source"),
        (Some(Expected::Rehearsal), None) => {
            Err("is a rehearsal, which updates from its own machine alone and is never published")
        }
        (Some(_), Some(_)) => Err("holds more than one mark, so none can be believed"),
        (None, _) => Err("holds no mark: it is not the application"),
    }
}

/// `sign-update-manifest`: write the manifest into the directory it describes, whose
/// installers must be the ones the packaging run for that tag made.
pub(crate) fn sign(args: &[String]) -> Result<String, String> {
    sign_asking(args, keys::RELEASE_KEYS, &provenance::run)
}

/// [`sign`] with these keys built in, asking git and GitHub by `run`.
fn sign_asking(args: &[String], keys: &[&str], run: provenance::Run) -> Result<String, String> {
    let [version, assets, key] = args else {
        return Err(format!("usage: {SIGN_USAGE}"));
    };
    let assets = Path::new(assets);
    let version = the_version_here(version)?;
    let commit = provenance::tagged_commit(version, run)?;
    let signer = read_key(Path::new(key))?;
    let previous = provenance::previous(version, run)?;
    let published = installers(assets, version)?;
    let folder = tempfile::tempdir().map_err(|e| e.to_string())?;
    let packaged = provenance::packaged(version, &commit, folder.path(), run)?;
    let signed = signed_for(version, published, &packaged, &signer, keys, &previous)?;
    let out = assets.join(FILE_NAME);
    std::fs::write(&out, signed).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(format!("wrote {}", out.display()))
}

/// `check-signing`: whether the manifest could be signed for, before anything is
/// published. Nothing is written: a signed manifest of a dry run's installers would be as
/// good as the real one.
pub(crate) fn check_signing(args: &[String]) -> Result<String, String> {
    check_signing_asking(args, keys::RELEASE_KEYS, &provenance::run)
}

/// [`check_signing`] with these keys built in, asking git and GitHub by `run`.
fn check_signing_asking(
    args: &[String],
    keys: &[&str],
    run: provenance::Run,
) -> Result<String, String> {
    let [version, assets, key] = args else {
        return Err(format!("usage: {CHECK_SIGNING_USAGE}"));
    };
    let version = the_version_here(version)?;
    let signer = read_key(Path::new(key))?;
    let previous = provenance::previous(version, run)?;
    let installers = installers(Path::new(assets), version)?;
    let itself = installers.clone();
    signed_for(version, installers, &itself, &signer, keys, &previous)?;
    let earlier = if previous.keys.is_empty() {
        format!("{} has no update check to satisfy", previous.tag)
    } else {
        format!("so would {}", previous.tag)
    };
    Ok(format!(
        "{version} would believe a manifest signed with this key; {earlier}"
    ))
}

/// `version`, if it is the one this checkout builds.
fn the_version_here(version: &str) -> Result<Version, String> {
    let (asked, here): (Version, _) = (version.parse()?, provenance::version_here()?);
    if asked != here {
        return Err(format!(
            "Cargo.toml says version {here} here, not {version}"
        ));
    }
    Ok(asked)
}

/// `check-release-tag`: whether `tag` is the one the application looks for this version's
/// release under.
pub(crate) fn check_tag(args: &[String]) -> Result<String, String> {
    let [tag] = args else {
        return Err(format!("usage: {TAG_USAGE}"));
    };
    tag_is_for(tag, provenance::version_here()?)
}

fn tag_is_for(tag: &str, version: Version) -> Result<String, String> {
    let right = format!("v{version}");
    if tag != right {
        return Err(format!(
            "the tag is {tag:?}, and a release of version {version} has the tag {right:?}"
        ));
    }
    Ok(format!("{tag} is the tag of version {version}"))
}

/// Whose workflow this runs in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Workflow {
    /// The project's own, or none at all: whoever runs a check by hand means this project.
    Project,
    Fork,
}

impl Workflow {
    /// Asked of what every runner is given, and not of the workflow file.
    fn this() -> Result<Self, String> {
        let Some(name) = std::env::var_os("GITHUB_REPOSITORY") else {
            return Ok(Self::Project);
        };
        let event = std::env::var_os("GITHUB_EVENT_PATH").ok_or("GITHUB_EVENT_PATH is not set")?;
        let event = std::fs::read_to_string(event).map_err(|e| format!("the event: {e}"))?;
        Self::of(&name.to_string_lossy(), is_fork(&event)?)
    }

    /// Whether GitHub calls the repository a fork decides, and its name must agree. A
    /// repository that is neither the one named here nor a fork is the project under a new
    /// name, whose release would otherwise pass as a fork's.
    fn of(repository: &str, fork: bool) -> Result<Self, String> {
        // GitHub names are the same in either case.
        let ours = repository.eq_ignore_ascii_case(mark::REPOSITORY);
        match (ours, fork) {
            (true, false) => Ok(Self::Project),
            (false, true) => Ok(Self::Fork),
            (false, false) => Err(format!(
                "{repository} is not a fork, and updater/src/mark.rs calls the project {}. If \
                 it was renamed, change the name there and in the packaging workflow",
                mark::REPOSITORY
            )),
            (true, true) => Err(format!(
                "{repository} is a fork, and updater/src/mark.rs gives its name as the project's"
            )),
        }
    }
}

/// What the event a workflow runs for says of its repository. Only a repository has the
/// field, and no text in the event can hold it: a quote inside JSON text is escaped.
fn is_fork(event: &str) -> Result<bool, String> {
    let field = regex::Regex::new(r#""fork"\s*:\s*(true|false)\b"#).map_err(|e| e.to_string())?;
    let mut said = field.captures_iter(event).map(|found| &found[1] == "true");
    let first = said
        .next()
        .ok_or("the event does not say whether the repository is a fork")?;
    if said.any(|other| other != first) {
        return Err("the event names both a fork and a repository that is none".to_owned());
    }
    Ok(first)
}

/// `check-update-keys`: whether a release built from this tree could believe a manifest.
/// What it found, for the log.
pub(crate) fn check_keys() -> Result<String, String> {
    keys_for(Workflow::this()?, keys::RELEASE_KEYS)
}

fn keys_for(workflow: Workflow, keys: &[&str]) -> Result<String, String> {
    match workflow {
        Workflow::Project => {
            check_these(keys).map(|count| format!("{count} public key(s) built in"))
        }
        Workflow::Fork => Ok("a fork's copies are source builds and need no key".to_owned()),
    }
}

fn check_these(keys: &[&str]) -> Result<usize, String> {
    if keys.is_empty() {
        return Err(
            "updater/src/keys.rs holds no public key, so a release built from this tree \
             would never hear of a later one"
                .to_owned(),
        );
    }
    for key in keys {
        if manifest::from_hex(key).map(|k| k.len()) != Some(PUBLIC_KEY_BYTES) {
            return Err(format!(
                "updater/src/keys.rs: {key:?} is not an Ed25519 public key"
            ));
        }
    }
    Ok(keys.len())
}

/// An Ed25519 private key, PKCS#8 in PEM (as `openssl genpkey` writes
/// it) or in DER. What went wrong with it is not said in detail, because the detail would
/// describe the key.
fn read_key(path: &Path) -> Result<Ed25519KeyPair, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("the private key: {}", e.kind()))?;
    let der = PrivatePkcs8KeyDer::from_pem_slice(&bytes)
        .map(|der| der.secret_pkcs8_der().to_vec())
        .unwrap_or(bytes);
    // "Maybe unchecked": openssl leaves the public half out, so there is nothing to check
    // it against here. `signed_manifest` checks it against the built-in keys instead.
    Ed25519KeyPair::from_pkcs8_maybe_unchecked(&der)
        .map_err(|_| "the private key is not an Ed25519 key in PKCS#8".to_owned())
}

/// The manifest for `version` and its `published` installers, which must be the ones that
/// were `packaged`, signed by `signer` and read back as this version (`keys`) and the
/// `previous` one will.
fn signed_for(
    version: Version,
    published: Vec<Installer>,
    packaged: &[Installer],
    signer: &Ed25519KeyPair,
    keys: &[&str],
    previous: &Previous,
) -> Result<Vec<u8>, String> {
    provenance::same_files(&published, packaged)?;
    let signed = signed_with(version, published, signer, keys)?;
    if !previous.keys.is_empty() {
        manifest::open(&signed, &previous.keys).map_err(|refusal| {
            format!(
                "copies of {} would refuse the manifest: {refusal}. Sign with a key that \
                 release already has",
                previous.tag
            )
        })?;
    }
    Ok(signed)
}

/// The manifest for `version` and `installers`, signed and read back.
fn signed_with(
    version: Version,
    installers: Vec<Installer>,
    signer: &Ed25519KeyPair,
    keys: &[&str],
) -> Result<Vec<u8>, String> {
    let written = Manifest {
        format: FORMAT,
        product: PRODUCT.to_owned(),
        version: version.to_string(),
        installers,
    };
    let body = toml::to_string(&written).map_err(|e| e.to_string())?;
    let signature = hex(signer.sign(body.as_bytes()).as_ref());
    let signed = format!("{SIGNATURE_PREFIX}{signature}\n{body}").into_bytes();
    match manifest::open(&signed, keys) {
        Ok(read) if read == written => Ok(signed),
        Ok(_) => Err("the manifest did not read back as it was written".to_owned()),
        Err(refusal) => Err(format!(
            "this version of the application would refuse the manifest: {refusal}. The \
             public key that goes with the key given is {}; updater/src/keys.rs lists the \
             ones it believes",
            hex(signer.public_key().as_ref())
        )),
    }
}

/// The installers in `dir`: one of each kind, each named for `version` and matching the
/// checksum beside it. That they agree says only that the files arrived whole
/// ([`provenance`]).
fn installers(dir: &Path, version: Version) -> Result<Vec<Installer>, String> {
    let recorded = std::fs::read_to_string(dir.join(CHECKSUMS))
        .map_err(|e| format!("{}: {e}", dir.join(CHECKSUMS).display()))?;
    // `sha256sum`'s own format: the digest, a space, a space or `*`, the name.
    let recorded: BTreeMap<&str, &str> = recorded
        .lines()
        .filter_map(|line| line.split_once(' '))
        .map(|(digest, name)| (name.trim_start_matches([' ', '*']), digest))
        .collect();
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect();
    names.sort();
    // The whole name is matched, so another version's installer never passes for this one's.
    kinds::EVERY
        .iter()
        .map(|kind| {
            let extension = kind.extension;
            let of_kind: Vec<&String> = names
                .iter()
                .filter(|name| {
                    Path::new(name)
                        .extension()
                        .is_some_and(|found| found == extension)
                })
                .collect();
            let [name] = of_kind[..] else {
                return Err(format!(
                    "expected one .{extension} in {}, found {}",
                    dir.display(),
                    of_kind.len()
                ));
            };
            if *name != kind.name(version) {
                return Err(format!("{name} is not named for version {version}"));
            }
            let bytes = std::fs::read(dir.join(name)).map_err(|e| format!("{name}: {e}"))?;
            let installer = Installer::describing(name, &bytes);
            if recorded.get(name.as_str()) != Some(&installer.sha256.as_str()) {
                return Err(format!("{name} does not match {CHECKSUMS}"));
            }
            Ok(installer)
        })
        .collect()
}

impl Installer {
    fn describing(name: &str, content: &[u8]) -> Self {
        Self {
            name: name.to_owned(),
            size: content.len() as u64,
            sha256: hex(ring::digest::digest(&ring::digest::SHA256, content).as_ref()),
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const VERSION: &str = "1.5.0";

    /// What the four packaging scripts call the installers of `version`.
    fn names(version: &str) -> [String; 4] {
        [
            format!("scribobulate_{version}_amd64.deb"),
            format!("Scribobulate-{version}-arm64.dmg"),
            format!("Scribobulate-{version}-x64-setup.exe"),
            format!("scribobulate-{version}-1.x86_64.rpm"),
        ]
    }

    /// A release's assets, with a checksum file that is right about them.
    fn release() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let mut sums = String::new();
        for name in names(VERSION) {
            let body = format!("the {}", name.rsplit('.').next().unwrap());
            let digest = ring::digest::digest(&ring::digest::SHA256, body.as_bytes());
            sums += &format!("{}  {name}\n", hex(digest.as_ref()));
            std::fs::write(dir.path().join(name), body).unwrap();
        }
        std::fs::write(dir.path().join(CHECKSUMS), sums).unwrap();
        dir
    }

    fn throwaway() -> Vec<u8> {
        Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new())
            .unwrap()
            .as_ref()
            .to_vec()
    }

    fn key(pkcs8: &[u8]) -> Ed25519KeyPair {
        Ed25519KeyPair::from_pkcs8(pkcs8).unwrap()
    }

    /// A release that no copy with an update check came before.
    fn first() -> Previous {
        after(&[])
    }

    fn after(keys: &[&str]) -> Previous {
        Previous {
            tag: "v1.4.0".to_owned(),
            keys: keys.iter().map(|key| (*key).to_owned()).collect(),
        }
    }

    /// The manifest for the installers in `assets`, taken to be the packaging run's own.
    fn signed_manifest(
        version: &str,
        assets: &Path,
        signer: &Ed25519KeyPair,
        keys: &[&str],
    ) -> Result<Vec<u8>, String> {
        let version: Version = version.parse()?;
        let published = installers(assets, version)?;
        let made = published.clone();
        signed_for(version, published, &made, signer, keys, &first())
    }

    #[test]
    fn a_manifest_lists_each_published_installer_and_reads_back() {
        let (dir, signer) = (release(), key(&throwaway()));
        let public = hex(signer.public_key().as_ref());
        let signed = signed_manifest(VERSION, dir.path(), &signer, &[&public]).unwrap();
        let read = manifest::open(&signed, &[&public]).unwrap();
        assert_eq!(read.version, VERSION);
        let kinds: Vec<_> = read
            .installers
            .iter()
            .map(|i| i.name.rsplit('.').next().unwrap())
            .collect();
        assert_eq!(kinds, kinds::EVERY.map(|kind| kind.extension));
        assert_eq!(read.installers[0].size, "the deb".len() as u64);
    }

    /// TDD 32.11.
    #[test]
    fn only_a_copy_marked_as_published_passes() {
        let copy = |marks: &[&str]| format!("\0code\0{}\0data", marks.join("\0"));
        let judged = |marks: &[&str]| rightly_marked(copy(marks).as_bytes(), Expected::Published);
        assert_eq!(judged(&[mark::PUBLISHED]), Ok(()));
        assert!(judged(&[mark::FROM_SOURCE]).unwrap_err().contains("source"));
        assert!(judged(&[mark::PUBLISHED, mark::FROM_SOURCE]).is_err());
        assert!(judged(&[]).unwrap_err().contains("no mark"));
        assert!(check_published(&[]).unwrap_err().contains("usage"));
        assert!(check_published(&["absent".to_owned()]).is_err());
    }

    /// TDD 32.11.
    #[test]
    fn a_forks_copy_passes_only_as_a_source_build() {
        for ours in ["MadMartian/Scribobulate", "madmartian/scribobulate"] {
            assert_eq!(Workflow::of(ours, false), Ok(Workflow::Project), "{ours}");
            assert!(Workflow::of(ours, true).is_err(), "{ours}");
        }
        for other in ["someone/Scribobulate", "MadMartian/Scribobulate2", ""] {
            assert_eq!(Workflow::of(other, true), Ok(Workflow::Fork), "{other:?}");
            // The project, renamed or given to another owner.
            let why = Workflow::of(other, false).unwrap_err();
            assert!(why.contains("renamed"), "{why}");
        }
        let judged = |mark: &str| rightly_marked(mark.as_bytes(), Expected::FromSource);
        assert_eq!(judged(mark::FROM_SOURCE), Ok(()));
        assert!(judged(mark::PUBLISHED)
            .unwrap_err()
            .contains("only the project's"));
        assert!(judged("neither").is_err());
    }

    /// TDD 32.11: one wrong copy among the files refuses them all, whichever it is, and says
    /// which. Mutation: look at each file and go on whatever it holds.
    #[test]
    fn one_wrongly_marked_installer_refuses_the_run() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str, mark: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, format!("\0{mark}\0")).unwrap();
            path.to_str().unwrap().to_owned()
        };
        let published = file("published", mark::PUBLISHED);
        let source = file("source", mark::FROM_SOURCE);
        let neither = file("neither", "");
        for (workflow, right, wrong) in [
            (Workflow::Project, &published, &source),
            (Workflow::Fork, &source, &published),
        ] {
            let checked = |files: &[&String]| {
                let files: Vec<String> = files.iter().map(|f| (*f).clone()).collect();
                check_marks(&files, Expected::of(workflow))
            };
            assert!(checked(&[right, right]).unwrap().contains(right.as_str()));
            for bad in [wrong, &neither] {
                for files in [[bad, right], [right, bad]] {
                    let why = checked(&files).unwrap_err();
                    assert!(why.starts_with(bad.as_str()), "{workflow:?}: {why}");
                }
            }
        }
    }

    /// What GitHub says of the repository, in the shape its events have.
    #[test]
    fn the_event_says_whether_the_repository_is_a_fork() {
        let event = |fork: &str| {
            format!(
                "{{\"release\": {{\"body\": \"says \\\"fork\\\": true\", \"id\": 1}}, \
                 \"repository\": {{\"id\": 2, {fork}\"forks\": 3, \"forks_count\": 3}}}}"
            )
        };
        assert_eq!(is_fork(&event("\"fork\": false, ")), Ok(false));
        assert_eq!(is_fork(&event("\"fork\":true, ")), Ok(true));
        assert!(is_fork(&event("")).unwrap_err().contains("does not say"));
        assert!(is_fork(&event("\"fork\": true, \"fork\": false, ")).is_err());
    }

    /// TDD 32.23. The project's own release needs a key and a fork's does not. Mutation:
    /// swap the two.
    #[test]
    fn only_a_fork_may_package_without_a_key() {
        let good = "ab".repeat(PUBLIC_KEY_BYTES);
        assert!(keys_for(Workflow::Project, &[&good]).is_ok());
        assert!(keys_for(Workflow::Project, &[]).is_err());
        assert!(keys_for(Workflow::Fork, &[]).is_ok());
        // By hand, as the release procedure runs it, it judges this project's own list.
        if std::env::var_os("GITHUB_REPOSITORY").is_none() {
            assert_eq!(
                check_keys().is_ok(),
                check_these(keys::RELEASE_KEYS).is_ok()
            );
        }
    }

    /// TDD 32.23.
    #[test]
    fn a_release_is_tagged_with_its_version_alone() {
        let version: Version = "1.5.0".parse().unwrap();
        assert!(tag_is_for("v1.5.0", version).is_ok());
        for wrong in [
            "1.5.0",
            "V1.5.0",
            "v1.5.0-rc1",
            "v1.5",
            "v1.5.1",
            "v1.5.0 ",
            "",
        ] {
            assert!(tag_is_for(wrong, version).is_err(), "{wrong:?}");
        }
        // And the version is this checkout's.
        let here = format!("v{}", provenance::version_here().unwrap());
        assert!(check_tag(&[here]).is_ok());
        assert!(check_tag(&["v0.0.1".to_owned()]).is_err());
        assert!(the_version_here("0.0.1").is_err());
    }

    /// TDD 32.24: whoever replaces an installer on a release can replace the checksums
    /// beside it, so the two agreeing proves nothing. Mutation: do not ask the run.
    #[test]
    fn an_installer_replaced_together_with_its_checksum_is_not_signed_for() {
        let signer = key(&throwaway());
        let public = hex(signer.public_key().as_ref());
        let version: Version = VERSION.parse().unwrap();
        for (i, name) in names(VERSION).iter().enumerate() {
            let dir = release();
            let made = installers(dir.path(), version).unwrap();
            let sign = || {
                let published = installers(dir.path(), version)?;
                signed_for(version, published, &made, &signer, &[&public], &first())
            };
            assert!(sign().is_ok());
            std::fs::write(dir.path().join(name), "hostile").unwrap();
            let sums = std::fs::read_to_string(dir.path().join(CHECKSUMS)).unwrap();
            let hostile = Installer::describing(name, b"hostile").sha256;
            let sums = sums.replace(&made[i].sha256, &hostile);
            std::fs::write(dir.path().join(CHECKSUMS), sums).unwrap();
            let why = sign().unwrap_err();
            assert!(why.starts_with(name.as_str()), "{why}");
            assert!(why.contains("not the file the packaging run made"), "{why}");
        }
    }

    /// TDD 32.23, 32.24: the two commands themselves, with a git and a GitHub that answer as
    /// told. Mutations: sign for the published files whatever the run made; do not ask for
    /// the previous release's keys; have the trial write the manifest.
    #[test]
    fn the_commands_ask_the_packaging_run_and_the_previous_release() {
        let version = provenance::version_here().unwrap().to_string();
        let signer = throwaway();
        let public = hex(key(&signer).public_key().as_ref());
        // What the run made, what is published, and the previous release's key.
        let tried = |made: &str, published: &str, previous: &str, trial: bool| {
            let dir = tempfile::tempdir().unwrap();
            let mut sums = String::new();
            for name in names(&version) {
                std::fs::write(dir.path().join(&name), published).unwrap();
                let digest = Installer::describing(&name, published.as_bytes()).sha256;
                sums += &format!("{digest}  {name}\n");
            }
            std::fs::write(dir.path().join(CHECKSUMS), sums).unwrap();
            let outside = tempfile::tempdir().unwrap();
            let key_file = outside.path().join("key");
            std::fs::write(&key_file, &signer).unwrap();
            let run = |program: &str, args: &[&str]| {
                Ok(match (program, args[0]) {
                    ("git", "rev-parse") => "c0ffee\n".to_owned(),
                    ("git", "status") => String::new(),
                    ("git", "ls-tree") => "src/update/keys.rs\n".to_owned(),
                    ("git", "show") => {
                        format!("const RELEASE_KEYS: &[&str] = &[\"{previous}\"];")
                    }
                    ("gh", "api") if args[1].ends_with("/tags") => "v0.0.1\n".to_owned(),
                    ("gh", "api") => "22\n".to_owned(),
                    ("gh", "run") => {
                        let into = Path::new(args.last().unwrap());
                        for name in names(&version) {
                            std::fs::write(into.join(name), made).unwrap();
                        }
                        String::new()
                    }
                    other => panic!("{other:?}"),
                })
            };
            let args = [
                version.clone(),
                dir.path().to_str().unwrap().to_owned(),
                key_file.to_str().unwrap().to_owned(),
            ];
            let command = if trial {
                check_signing_asking
            } else {
                sign_asking
            };
            let said = command(&args, &[&public], &run);
            let written = std::fs::read(dir.path().join(FILE_NAME)).ok();
            if let Some(signed) = &written {
                assert!(manifest::open(signed, &[&public]).is_ok());
            }
            (said, written.is_some())
        };
        let (said, written) = tried("genuine", "genuine", &public, false);
        assert!(said.is_ok() && written, "{said:?}");
        let (said, written) = tried("genuine", "hostile", &public, false);
        let why = said.unwrap_err();
        assert!(why.contains("not the file the packaging run made"), "{why}");
        assert!(!written);
        let (said, written) = tried("genuine", "genuine", &public, true);
        assert!(said.is_ok() && !written, "{said:?}");
        let other = hex(key(&throwaway()).public_key().as_ref());
        for trial in [false, true] {
            let (said, written) = tried("genuine", "genuine", &other, trial);
            assert!(said.unwrap_err().contains("copies of v0.0.1 would refuse"));
            assert!(!written);
        }
    }

    /// TDD 32.23: the copies a manifest is for are of the release before. Mutation: ask
    /// only this version's keys.
    #[test]
    fn a_key_the_previous_release_does_not_hold_signs_nothing() {
        let (dir, old, new) = (release(), key(&throwaway()), key(&throwaway()));
        let public = |signer: &Ed25519KeyPair| hex(signer.public_key().as_ref());
        let (old_public, new_public) = (public(&old), public(&new));
        let version: Version = VERSION.parse().unwrap();
        let sign = |signer, previous: &Previous| {
            let published = installers(dir.path(), version).unwrap();
            let made = published.clone();
            let keys = [old_public.as_str(), &new_public];
            signed_for(version, published, &made, signer, &keys, previous)
        };
        assert!(sign(&old, &after(&[&old_public])).is_ok());
        assert!(sign(&new, &after(&[&old_public, &new_public])).is_ok());
        assert!(sign(&new, &first()).is_ok());
        let why = sign(&new, &after(&[&old_public])).unwrap_err();
        assert!(why.contains("copies of v1.4.0 would refuse"), "{why}");
    }

    /// A rehearsal is refused wherever a published or a fork's copy is wanted, and the
    /// reverse. Mutation: leave its mark out of those looked for.
    #[test]
    fn a_rehearsal_passes_only_as_one() {
        let rehearsal = mark::REHEARSAL.as_bytes();
        for expected in [Expected::Published, Expected::FromSource] {
            let why = rightly_marked(rehearsal, expected).unwrap_err();
            assert!(why.contains("rehearsal"), "{why}");
        }
        assert_eq!(rightly_marked(rehearsal, Expected::Rehearsal), Ok(()));
        for other in [mark::PUBLISHED, mark::FROM_SOURCE, "neither"] {
            assert!(rightly_marked(other.as_bytes(), Expected::Rehearsal).is_err());
        }
        let both = [mark::PUBLISHED, mark::REHEARSAL].concat();
        assert!(rightly_marked(both.as_bytes(), Expected::Published).is_err());
    }

    #[test]
    fn a_key_the_application_does_not_hold_signs_nothing() {
        let (dir, signer) = (release(), key(&throwaway()));
        let other = hex(key(&throwaway()).public_key().as_ref());
        for keys in [&[][..], &[other.as_str()]] {
            let why = signed_manifest(VERSION, dir.path(), &signer, keys).unwrap_err();
            assert!(why.contains(&hex(signer.public_key().as_ref())), "{why}");
        }
    }

    #[test]
    fn assets_that_are_not_the_release_are_refused() {
        let signer = key(&throwaway());
        let public = hex(signer.public_key().as_ref());
        let refused = |version: &str, spoil: &dyn Fn(&Path)| {
            let dir = release();
            spoil(dir.path());
            signed_manifest(version, dir.path(), &signer, &[&public]).unwrap_err()
        };
        let [_, _, exe, _] = names(VERSION);
        let missing = refused(VERSION, &|d| std::fs::remove_file(d.join(&exe)).unwrap());
        assert!(missing.contains("expected one .exe"), "{missing}");
        let twice = refused(VERSION, &|d| {
            std::fs::write(d.join("old-1.5.0.exe"), "x").unwrap()
        });
        assert!(twice.contains("found 2"), "{twice}");
        let altered = refused(VERSION, &|d| std::fs::write(d.join(&exe), "x").unwrap());
        assert!(altered.contains("does not match"), "{altered}");
        let unlisted = refused(VERSION, &|d| std::fs::write(d.join(CHECKSUMS), "").unwrap());
        assert!(unlisted.contains("does not match"), "{unlisted}");
        let other = refused("1.6.0", &|_| {});
        assert!(other.contains("not named for version"), "{other}");
        for (i, right) in names(VERSION).iter().enumerate() {
            for near in ["1.5.01", "1.5.0.1", "11.5.0", "1.5.0-rc1"] {
                let wrong = &names(near)[i];
                let why = refused(VERSION, &|d| {
                    std::fs::rename(d.join(right), d.join(wrong)).unwrap()
                });
                let expected = format!("{wrong} is not named for version");
                assert!(why.contains(&expected), "{why}");
            }
        }
        assert!(refused("v1.5.0", &|_| {}).contains("not a version"));
    }

    /// Both shapes a key file comes in; the second is what `openssl genpkey` writes, which
    /// leaves the public half out.
    #[test]
    fn a_key_file_may_be_pem_or_der_and_its_contents_are_never_repeated() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("key");
        let whole = throwaway();
        std::fs::write(&path, &whole).unwrap();
        let public = hex(read_key(&path).unwrap().public_key().as_ref());

        // PKCS#8 version 1: a sequence of the version, the algorithm and the seed.
        let seed_ends = 48;
        let mut bare = whole[..seed_ends].to_vec();
        bare[1] = (seed_ends - 2) as u8;
        bare[4] = 0;
        let pem = format!(
            "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n",
            base64(&bare)
        );
        std::fs::write(&path, &pem).unwrap();
        let read = read_key(&path).unwrap_or_else(|why| panic!("{why}"));
        assert_eq!(hex(read.public_key().as_ref()), public);

        std::fs::write(&path, "SECRET").unwrap();
        let why = read_key(&path).unwrap_err();
        assert!(!why.contains("SECRET"), "{why}");
    }

    fn base64(bytes: &[u8]) -> String {
        const DIGITS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        assert_eq!(bytes.len() % 3, 0, "no padding here");
        bytes
            .chunks(3)
            .flat_map(|c| {
                let n = u32::from(c[0]) << 16 | u32::from(c[1]) << 8 | u32::from(c[2]);
                [18, 12, 6, 0].map(|shift| char::from(DIGITS[(n >> shift & 63) as usize]))
            })
            .collect()
    }

    #[test]
    fn a_tree_with_no_key_or_a_bad_one_cannot_release() {
        assert!(check_these(&[]).unwrap_err().contains("no public key"));
        assert!(check_these(&["abcd"]).is_err());
        let good = "ab".repeat(PUBLIC_KEY_BYTES);
        assert_eq!(check_these(&[&good]), Ok(1));
        assert!(check_these(&[&good, "nonsense"]).is_err());
    }
}
