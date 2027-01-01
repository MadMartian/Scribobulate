//! Where a release's installers and keys come from, asked of something other than the
//! release itself.
//!
//! Whoever can replace an installer on a release can replace the checksums beside it too,
//! so neither vouches for the other. What the packaging run for the tagged commit kept as
//! its own artefacts does ([`packaged`]): a run's artefacts cannot be replaced afterwards,
//! and the commit is the one the tag names in this checkout, not the one GitHub says.

use super::rehearsal::repository;
use super::{kinds, mark, Installer, Version};
use std::path::Path;

/// The public keys' source file, as git names it.
const KEYS_FILE: &str = "updater/src/keys.rs";
/// Where an earlier release, tagged before the updater was a crate of its own, has it.
const KEYS_FILE_BEFORE: &str = "src/update/keys.rs";
/// The first version with an update check, and so with [`KEYS_FILE`].
const FIRST_WITH_KEYS: &str = "1.4.0";
/// The workflow whose release run makes the installers.
const WORKFLOW: &str = "pipeline.yml";

/// Runs a program and gives what it printed.
pub(super) type Run<'a> = &'a dyn Fn(&str, &[&str]) -> Result<String, String>;

/// [`Run`] for real, in this repository.
pub(super) fn run(program: &str, args: &[&str]) -> Result<String, String> {
    let root = repository()?;
    let mut command = std::process::Command::new(program);
    command.args(args).current_dir(&root);
    if is_the_tests_folder(std::env::var_os("XDG_CONFIG_HOME"), &root) {
        command.env_remove("XDG_CONFIG_HOME");
    }
    let ran = command.output().map_err(|e| format!("{program}: {e}"))?;
    if !ran.status.success() {
        return Err(format!(
            "{program} {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&ran.stderr).trim()
        ));
    }
    String::from_utf8(ran.stdout).map_err(|e| format!("{program}: {e}"))
}

/// Whether `given` is the settings folder that `.cargo/config.toml` gives whatever Cargo
/// starts, for the tests' sake. `gh` would look for its login there.
fn is_the_tests_folder(given: Option<std::ffi::OsString>, root: &Path) -> bool {
    given.is_some_and(|given| Path::new(&given) == root.join("target").join("test-config"))
}

/// The application's version in this checkout, which its installers have.
pub(super) fn version_here() -> Result<Version, String> {
    let manifest = std::fs::read_to_string(repository()?.join("Cargo.toml"))
        .map_err(|e| format!("Cargo.toml: {e}"))?;
    let manifest: toml::Table = toml::from_str(&manifest).map_err(|e| e.to_string())?;
    manifest["package"]["version"]
        .as_str()
        .ok_or("Cargo.toml: the version is not text")?
        .parse()
}

/// The commit `version`'s tag names, which must be the one checked out, unchanged: the
/// keys compiled in here are then the ones its copies have.
pub(super) fn tagged_commit(version: Version, run: Run) -> Result<String, String> {
    let tagged = format!("refs/tags/v{version}^{{commit}}");
    let tagged = run("git", &["rev-parse", "--verify", &tagged])?;
    if run("git", &["rev-parse", "HEAD"])? != tagged {
        return Err(format!("this checkout is not at the tag v{version}"));
    }
    if !run("git", &["status", "--porcelain", "--untracked-files=no"])?.is_empty() {
        return Err("this checkout has changes the tag does not".to_owned());
    }
    Ok(tagged.trim().to_owned())
}

/// The installers of `version` that the packaging run for `commit` made, downloaded from
/// the run into `folder`.
pub(super) fn packaged(
    version: Version,
    commit: &str,
    folder: &Path,
    run: Run,
) -> Result<Vec<Installer>, String> {
    let repository = mark::REPOSITORY;
    let runs = format!(
        "repos/{repository}/actions/workflows/{WORKFLOW}/runs?event=release&head_sha={commit}"
    );
    let of_the_tag = format!(".workflow_runs[] | select(.head_branch == \"v{version}\") | .id");
    let runs = run("gh", &["api", &runs, "--jq", &of_the_tag])?;
    // GitHub lists the newest first. Its files are the ones on the release.
    let id = runs
        .lines()
        .next()
        .ok_or_else(|| format!("GitHub has no packaging run for v{version} at {commit}"))?;
    let into = folder.to_str().ok_or("the temporary folder has no name")?;
    let args = ["run", "download", id, "--repo", repository];
    let what = ["--pattern", "installers-*", "--dir", into];
    run("gh", &[&args[..], &what].concat())?;
    kinds::EVERY
        .iter()
        .map(|kind| the_one_named(&kind.name(version), folder))
        .collect::<Result<_, _>>()
        .map_err(|why| format!("packaging run {id}: {why}"))
}

/// The one file called `name` anywhere in `folder`: the run keeps its build trees.
fn the_one_named(name: &str, folder: &Path) -> Result<Installer, String> {
    let mut found = Vec::new();
    for entry in walkdir::WalkDir::new(folder) {
        let entry = entry.map_err(|e| e.to_string())?;
        if entry.file_type().is_file() && entry.file_name() == name {
            found.push(entry.into_path());
        }
    }
    let [file] = &found[..] else {
        return Err(format!("expected one {name}, found {}", found.len()));
    };
    let bytes = std::fs::read(file).map_err(|e| format!("{name}: {e}"))?;
    Ok(Installer::describing(name, &bytes))
}

/// Refuse `published` unless each is the file of that name in `packaged`.
pub(super) fn same_files(published: &[Installer], packaged: &[Installer]) -> Result<(), String> {
    match published.iter().find(|file| !packaged.contains(file)) {
        Some(file) => Err(format!(
            "{} is not the file the packaging run made: do not sign for it, and find out \
             who replaced it",
            file.name
        )),
        None => Ok(()),
    }
}

/// An earlier release, and the keys its copies believe.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Previous {
    pub(super) tag: String,
    pub(super) keys: Vec<String>,
}

/// The release before `version`. The list of releases is GitHub's, so that a tag missing
/// here is an error and not an earlier release with no keys.
pub(super) fn previous(version: Version, run: Run) -> Result<Previous, String> {
    let tags = format!("repos/{}/tags", mark::REPOSITORY);
    let tags = run("gh", &["api", &tags, "--paginate", "--jq", ".[].name"])?;
    let before = tags
        .lines()
        .filter_map(|tag| tag.strip_prefix('v')?.parse::<Version>().ok())
        .filter(|earlier| *earlier < version)
        .max()
        .ok_or_else(|| format!("GitHub has no release before {version}"))?;
    let tag = format!("v{before}");
    let fetch = |why| format!("{why} (`git fetch --tags` brings a missing tag)");
    let asked = [
        "ls-tree",
        "--name-only",
        &tag,
        "--",
        KEYS_FILE,
        KEYS_FILE_BEFORE,
    ];
    let listed = run("git", &asked).map_err(fetch)?;
    let keys = if let Some(file) = listed.lines().next() {
        let source = run("git", &["show", &format!("{tag}:{file}")])?;
        keys_in(&source).ok_or_else(|| format!("{tag}: found no list of keys in {file}"))?
    } else if before < FIRST_WITH_KEYS.parse()? {
        Vec::new()
    } else {
        return Err(format!("{tag} has no {KEYS_FILE}: did the file move?"));
    };
    Ok(Previous { tag, keys })
}

/// The keys listed in `source`, a version of [`KEYS_FILE`].
fn keys_in(source: &str) -> Option<Vec<String>> {
    let code: Vec<&str> = source
        .lines()
        .filter_map(|line| line.split("//").next())
        .collect();
    let code = code.join("\n");
    // `cargo fmt` puts a list too long for the line on the next one.
    let (_, list) = code.split_once("RELEASE_KEYS: &[&str] =")?;
    let list = list.trim_start().strip_prefix("&[")?;
    let (list, _) = list.split_once(']')?;
    // Every second piece is between quotes.
    Some(
        list.split('"')
            .skip(1)
            .step_by(2)
            .map(str::to_owned)
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const COMMIT: &str = "c0ffee";

    fn version(text: &str) -> Version {
        text.parse().unwrap()
    }

    /// What this file's own reader makes of the keys file as it is now.
    /// Mutation: the folder left in place, and `gh` asks for a login it has.
    #[test]
    fn what_is_run_keeps_the_users_own_settings_folder() {
        let root = repository().unwrap();
        // Cargo gave this test the folder, unless whoever started it has one of their own.
        let given = std::env::var_os("XDG_CONFIG_HOME");
        let own = std::ffi::OsString::from("/home/reader/.config");
        assert!(!is_the_tests_folder(Some(own), &root));
        assert!(!is_the_tests_folder(None, &root));
        let tests = root.join("target").join("test-config").into_os_string();
        assert!(is_the_tests_folder(Some(tests.clone()), &root));
        if cfg!(unix) && given.as_ref() == Some(&tests) {
            let seen = run("sh", &["-c", "echo \"[$XDG_CONFIG_HOME]\""]).unwrap();
            assert_eq!(seen.trim(), "[]");
        }
    }

    #[test]
    fn the_keys_of_a_release_are_read_from_its_source() {
        let now = std::fs::read_to_string(repository().unwrap().join(KEYS_FILE)).unwrap();
        let built_in = super::super::keys::RELEASE_KEYS;
        assert_eq!(keys_in(&now).unwrap(), built_in);
        let source = "/// \"no\"\npub(crate) const RELEASE_KEYS: &[&str] = &[\n    \
                      \"aa\", // the first\n    // \"dropped\",\n    \"bb\",\n];\n";
        assert_eq!(keys_in(source).unwrap(), ["aa", "bb"]);
        assert_eq!(keys_in("const OTHER: &[&str] = &[\"aa\"];"), None);
    }

    /// As `cargo fmt` lays the list out, which depends on how many keys there are: with one
    /// it starts on the next line.
    #[test]
    fn the_keys_are_found_however_cargo_fmt_lays_them_out() {
        let formatted = |source: &str| {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("keys.rs");
            std::fs::write(&file, source).unwrap();
            let ran = std::process::Command::new("rustfmt").arg(&file).output();
            assert!(ran.unwrap().status.success());
            std::fs::read_to_string(&file).unwrap()
        };
        for count in 0..=3 {
            let keys: Vec<String> = ["a", "b", "c"][..count]
                .iter()
                .map(|digit| digit.repeat(64))
                .collect();
            let source = format!("pub(crate) const RELEASE_KEYS: &[&str] = &{keys:?};\n");
            let source = formatted(&source);
            assert_eq!(keys_in(&source), Some(keys), "{source}");
        }
    }

    /// The newest release before the one being made, and nothing assumed when its keys
    /// cannot be read.
    #[test]
    fn the_previous_release_is_the_newest_before_this_one() {
        let source = "const RELEASE_KEYS: &[&str] = &[\"aa\"];";
        let asked = |tags: &'static str, listed: Result<&'static str, String>| {
            previous(
                version("1.6.0"),
                &|program, args| match (program, args[0]) {
                    ("gh", "api") => Ok(tags.to_owned()),
                    ("git", "ls-tree") => listed.clone().map(str::to_owned),
                    ("git", "show") => Ok(source.to_owned()),
                    other => panic!("{other:?}"),
                },
            )
        };
        let there = || Ok("src/update/keys.rs\n");
        let found = asked(
            "v1.10.0\nv1.6.0\nv1.5.9\nv1.5.10\nv1.5.11-rc1\nother\n",
            there(),
        );
        let keys = vec!["aa".to_owned()];
        let tag = "v1.5.10".to_owned();
        assert_eq!(found, Ok(Previous { tag, keys }));
        // Read from wherever the tag has the file.
        for file in [KEYS_FILE, KEYS_FILE_BEFORE] {
            let shown = previous(
                version("1.6.0"),
                &|program, args| match (program, args[0]) {
                    ("gh", "api") => Ok("v1.5.0\n".to_owned()),
                    // As git does: only a path it was asked about is listed.
                    ("git", "ls-tree") => Ok(match args.contains(&file) {
                        true => format!("{file}\n"),
                        false => String::new(),
                    }),
                    ("git", "show") => {
                        assert_eq!(args[1], format!("v1.5.0:{file}"));
                        Ok(source.to_owned())
                    }
                    other => panic!("{other:?}"),
                },
            );
            assert_eq!(shown.unwrap().keys, ["aa"], "{file}");
        }
        // Releases from before there was an update check have no keys, and only those.
        assert_eq!(asked("v1.3.4\n", Ok("")).unwrap().keys, [""; 0]);
        assert!(asked("v1.4.0\n", Ok("")).unwrap_err().contains("move"));
        let absent = asked("v1.5.0\n", Err("not a tree".to_owned()));
        assert!(absent.unwrap_err().contains("git fetch --tags"));
        assert!(asked("v1.6.0\n", there()).is_err());
    }

    #[test]
    fn only_the_tagged_commit_unchanged_signs() {
        let judged = |head: &'static str, changes: &'static str| {
            tagged_commit(version("1.5.0"), &|_, args| {
                Ok(match args {
                    ["rev-parse", "--verify", "refs/tags/v1.5.0^{commit}"] => "aaaa\n",
                    ["rev-parse", "HEAD"] => head,
                    ["status", ..] => changes,
                    other => panic!("{other:?}"),
                }
                .to_owned())
            })
        };
        assert_eq!(judged("aaaa\n", ""), Ok("aaaa".to_owned()));
        assert!(judged("bbbb\n", "").unwrap_err().contains("not at the tag"));
        let changed = judged("aaaa\n", " M src/update/keys.rs\n");
        assert!(changed.unwrap_err().contains("changes"));
    }

    /// The artefacts of a run, laid out as `gh run download` leaves them.
    fn download(folder: &Path) {
        for (kind, place) in kinds::EVERY.iter().zip([
            "installers-linux/deb",
            "installers-macos",
            "installers-windows",
            "installers-linux/rpm/RPMS/x86_64",
        ]) {
            let place = folder.join(place);
            std::fs::create_dir_all(&place).unwrap();
            let name = kind.name("1.5.0");
            std::fs::write(place.join(&name), format!("made: {name}")).unwrap();
        }
    }

    /// The newest run for the tag, asked of the project's own repository.
    #[test]
    fn what_the_packaging_run_made_is_read_from_the_run() {
        let folder = tempfile::tempdir().unwrap();
        let said = RefCell::new(Vec::new());
        let gh = |program: &str, args: &[&str]| {
            assert_eq!(program, "gh");
            said.borrow_mut().push(args.join(" "));
            if args[0] == "run" {
                download(folder.path());
            }
            Ok("22\n11\n".to_owned())
        };
        let made = packaged(version("1.5.0"), COMMIT, folder.path(), &gh).unwrap();
        let names: Vec<_> = made.iter().map(|file| file.name.clone()).collect();
        assert_eq!(names, kinds::EVERY.map(|kind| kind.name("1.5.0")));
        let said = said.borrow();
        assert!(said[0].contains("MadMartian/Scribobulate/actions/workflows/pipeline.yml/"));
        assert!(
            said[0].contains("event=release&head_sha=c0ffee"),
            "{said:?}"
        );
        assert!(said[0].contains("== \"v1.5.0\""), "{said:?}");
        assert!(said[1].starts_with("run download 22 --repo MadMartian/Scribobulate "));
    }

    #[test]
    fn a_run_that_is_not_there_or_incomplete_vouches_for_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let none = packaged(version("1.5.0"), COMMIT, folder.path(), &|_, _| {
            Ok(String::new())
        });
        assert!(none.unwrap_err().contains("no packaging run"));
        let ask = || {
            packaged(version("1.5.0"), COMMIT, folder.path(), &|_, _| {
                Ok("22\n".to_owned())
            })
        };
        assert!(ask().unwrap_err().contains("found 0"));
        download(folder.path());
        assert!(ask().is_ok());
        let again = folder.path().join(kinds::EVERY[0].name("1.5.0"));
        std::fs::write(again, "another").unwrap();
        assert!(ask().unwrap_err().contains("found 2"));
    }
}
