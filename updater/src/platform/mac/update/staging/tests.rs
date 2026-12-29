use super::*;
use crate::testing::APP_ID;
use std::os::unix::net::UnixStream;

/// A folder on the private folder's volume, as an installed bundle's must be.
fn folder() -> tempfile::TempDir {
    tempfile::tempdir_in(private_folder().expect("a private folder")).unwrap()
}

/// One test at a time makes a folder in the shared private one or sweeps that: a sweep looks
/// whether a new folder is held by holding it, and its maker is then refused.
static SHARED: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn staging() -> Staging {
    let _alone = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    Staging::create(APP_ID).unwrap()
}

fn sweep_shared(private: &Path) {
    let _alone = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    sweep(private);
}

/// Runs each step to its end.
struct Plainly;

impl Steps for Plainly {
    fn run(&mut self, mut command: Command) -> Result<bool, Ending> {
        Ok(command.status().map_err(|_| Ending::Failed)?.success())
    }

    fn read(&mut self, mut command: Command) -> Result<Option<String>, Ending> {
        let said = command.stdout(std::process::Stdio::piped()).output();
        let said = said.map_err(|_| Ending::WillNotRun)?;
        Ok(said
            .status
            .success()
            .then(|| String::from_utf8_lossy(&said.stdout).into_owned()))
    }
}

/// What differs between the bundles made here.
#[derive(Clone, Copy)]
struct Made {
    identifier: &'static str,
    version: &'static str,
    minimum_system: &'static str,
    program: &'static str,
    damaged: bool,
}

const GOOD: Made = Made {
    identifier: APP_ID,
    version: "2.0.0",
    minimum_system: "11.0",
    program: "#!/bin/sh\n[ \"$1\" = --probe-startup ] && echo 'scribobulate: startup-probe ok'\n",
    damaged: false,
};

fn make_bundle(at: &Path, made: Made) {
    std::fs::create_dir_all(at.join("Contents/MacOS")).unwrap();
    std::fs::write(
        at.join("Contents/Info.plist"),
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict>\
             <key>CFBundleExecutable</key><string>scribobulate</string>\
             <key>CFBundlePackageType</key><string>APPL</string>\
             <key>CFBundleIdentifier</key><string>{}</string>\
             <key>CFBundleShortVersionString</key><string>{}</string>\
             <key>LSMinimumSystemVersion</key><string>{}</string></dict></plist>\n",
            made.identifier, made.version, made.minimum_system
        ),
    )
    .unwrap();
    let program = at.join(PROGRAM);
    std::fs::write(&program, made.program).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut sign = Command::new(CODESIGN);
    sign.args(["--force", "--sign", "-"]).arg(at);
    assert!(sign.output().unwrap().status.success(), "codesign");
    if made.damaged {
        std::fs::write(at.join("Contents/extra"), "x").unwrap();
    }
}

/// A disk image holding the bundle `made` describes, opened.
fn installer(made: Made) -> File {
    let dir = folder();
    let source = dir.path().join("source");
    make_bundle(&source.join(BUNDLE_IN_INSTALLER), made);
    let image = dir.path().join("a.dmg");
    let created = Command::new("/usr/bin/hdiutil")
        .args(["create", "-quiet", "-format", "UDZO", "-volname", "T"])
        .arg("-srcfolder")
        .arg(&source)
        .arg(&image)
        .status()
        .unwrap();
    assert!(created.success(), "hdiutil create");
    // Removed with the folder: from here it has no name, as a locked one has none.
    File::open(image).unwrap()
}

struct Setting {
    dir: tempfile::TempDir,
    installed: Installed,
}

fn setting() -> Setting {
    let dir = folder();
    let bundle = dir.path().join("Installed.app");
    let old = Made {
        version: "1.0.0",
        ..GOOD
    };
    make_bundle(&bundle, old);
    let installed = Installed::hold(&bundle).unwrap();
    Setting { dir, installed }
}

fn version_of(bundle: &Path) -> String {
    Info::of(bundle).expect("a bundle").version
}

fn inode(path: &Path) -> u64 {
    std::fs::symlink_metadata(path).unwrap().ino()
}

/// The whole of what is done to files, from a real disk image that has no name. It also
/// proves that this macOS's `diskutil` can open one, which [`system_can_attach`] infers
/// from its help.
#[test]
fn an_update_is_prepared_exchanged_and_taken_back() {
    assert!(system_can_attach());
    let Setting { dir, installed } = setting();
    let bundle = installed.path().to_path_buf();
    let original = inode(&bundle);

    let mut staging = staging();
    let place = staging.path.clone();
    assert_eq!(
        staging.prepare(installer(GOOD), &installed, &mut Plainly),
        Ok(())
    );
    assert_eq!(version_of(&bundle), "1.0.0", "nothing has changed yet");

    assert_eq!(staging.exchange(&installed), Ok(()));
    assert_eq!(version_of(&bundle), "2.0.0");
    assert_eq!(
        Installed::hold(&bundle).map(|_| ()),
        Err(Ending::AnotherUpdate),
        "the new one is held as the old one was"
    );
    assert!(!staging.is_confirmed());
    std::fs::remove_file(marker_for(&bundle).unwrap()).unwrap();
    assert!(staging.is_confirmed());

    staging.exchange_back(&installed).unwrap();
    assert_eq!(version_of(&bundle), "1.0.0");
    assert_eq!(inode(&bundle), original, "the original, not a copy");

    drop(staging);
    assert!(!place.exists(), "the staging folder is gone");
    drop(dir);
}

#[test]
fn an_installer_that_will_not_do_changes_nothing() {
    let Setting {
        dir: _dir,
        installed,
    } = setting();
    let original = inode(installed.path());
    let cases = [
        (
            Made {
                version: "1.0.0",
                ..GOOD
            },
            Ending::NotNewer,
        ),
        (
            Made {
                version: "0.9.0",
                ..GOOD
            },
            Ending::NotNewer,
        ),
        (
            Made {
                identifier: "com.example.other",
                ..GOOD
            },
            Ending::BadInstaller,
        ),
        (
            Made {
                damaged: true,
                ..GOOD
            },
            Ending::BadInstaller,
        ),
        (
            Made {
                minimum_system: "99.0",
                ..GOOD
            },
            Ending::WillNotRun,
        ),
        (
            Made {
                program: "#!/bin/sh\nexit 1\n",
                ..GOOD
            },
            Ending::WillNotRun,
        ),
        (
            Made {
                program: "#!/bin/sh\necho something else\n",
                ..GOOD
            },
            Ending::WillNotRun,
        ),
    ];
    for (made, ending) in cases {
        let mut staging = staging();
        make_bundle(&staging.bundle(), made);
        assert_eq!(staging.check(&installed, &mut Plainly), Err(ending));
        assert!(
            staging.exchange(&installed).is_err(),
            "what was refused can never be exchanged"
        );
    }
    let mut staging = staging();
    let mut junk = tempfile::tempfile().unwrap();
    std::io::Write::write_all(&mut junk, &[7; 100_000]).unwrap();
    assert_eq!(
        staging.prepare(junk, &installed, &mut Plainly),
        Err(Ending::BadInstaller)
    );
    assert_eq!(inode(installed.path()), original);
}

/// Two copies choosing to update at once.
#[test]
fn a_bundle_is_held_by_one_update() {
    let Setting {
        dir: _dir,
        installed,
    } = setting();
    let path = installed.path().to_path_buf();
    assert_eq!(
        Installed::hold(&path).map(|_| ()),
        Err(Ending::AnotherUpdate)
    );
    // Not by closing alone: a child another test starts has a copy until it runs its program.
    installed.held.unlock().unwrap();
    drop(installed);
    assert!(Installed::hold(&path).is_ok(), "the control: let go again");
}

/// Something else, an installation by hand say, put another bundle at the path.
#[test]
fn a_bundle_replaced_meanwhile_is_left_alone() {
    let Setting { dir, installed } = setting();
    let mut staging = staging();
    make_bundle(&staging.bundle(), GOOD);
    staging.check(&installed, &mut Plainly).unwrap();
    std::fs::rename(installed.path(), dir.path().join("aside")).unwrap();
    make_bundle(
        installed.path(),
        Made {
            version: "1.5.0",
            ..GOOD
        },
    );
    assert_eq!(staging.exchange(&installed), Err(Ending::AnotherUpdate));
    assert_eq!(version_of(installed.path()), "1.5.0");
}

/// A stand-in for the private folder, holding what helpers leave.
#[test]
fn what_a_killed_helper_left_is_cleared_and_a_live_ones_is_not() {
    let private = folder();
    let make = |name: &str| {
        let path = private.path().join(name);
        std::fs::create_dir_all(path.join("bundle/Contents")).unwrap();
        path
    };
    let left = make("scribobulate-update-1-0");
    let live = make("scribobulate-update-2-0");
    let other = make("something-else");
    let held = open_folder(&live).unwrap();
    held.try_lock().unwrap();
    // Made and not yet held: its helper is between the two.
    let new = private.path().join("scribobulate-update-3-0");
    std::fs::create_dir(&new).unwrap();
    let marker = private.path().join("scribobulate-updated-1-2");
    std::fs::write(&marker, "").unwrap();

    sweep(private.path());
    assert!(!left.exists(), "nobody holds it");
    assert!(live.exists() && other.exists() && new.exists());
    assert!(marker.exists(), "a new copy may be about to delete it");
}

/// TDD 32.28: to the helper that still watches, a missing marker says that the new version
/// runs. Mutation: judge a marker by `LEFTOVER_AFTER`, as a folder is.
#[test]
fn a_marker_is_kept_for_as_long_as_a_helper_may_watch_it() {
    let private = folder();
    let marker = private.path().join("scribobulate-updated-1-2");
    let sweep_when_aged = |age: Duration| {
        let made = std::time::SystemTime::now() - age;
        File::create(&marker).unwrap().set_modified(made).unwrap();
        sweep(private.path());
        marker.exists()
    };
    assert!(sweep_when_aged(super::super::helper::WATCHED_AT_MOST));
    assert!(
        !sweep_when_aged(super::super::helper::WATCHED_AT_MOST * 2),
        "left for ever"
    );
}

#[test]
fn the_private_folder_is_the_systems_and_private() {
    let folder = private_folder().expect("every account has one");
    let mode = std::fs::metadata(&folder).unwrap().permissions().mode();
    assert_eq!(mode & 0o077, 0);
    assert!(folder.is_absolute());
}

#[test]
fn system_versions_compare_as_numbers() {
    assert!(numbers("26.0") > numbers("15.7.1"));
    assert_eq!(numbers("26"), numbers("26.0.0"));
    assert!(numbers("26.10") > numbers("26.9.9"));
    let own = system_version().expect("this macOS has a version");
    assert!(numbers(&own) >= numbers("26.0"), "{own}");
}

/// What a helper starts gets neither its socket nor its environment.
#[test]
fn a_step_inherits_nothing() {
    let (_ours, _theirs) = UnixStream::pair().unwrap();
    let mut env = command("/usr/bin/env");
    env.stdout(std::process::Stdio::piped());
    let said = String::from_utf8(env.output().unwrap().stdout).unwrap();
    let names: Vec<_> = said.lines().filter_map(|l| l.split('=').next()).collect();
    assert!(
        names
            .iter()
            .all(|n| ["PATH", "__CF_USER_TEXT_ENCODING", "PWD"].contains(n)),
        "{names:?}"
    );
}

/// The reader moved the application away while nothing was on the screen, so the old version
/// has no place to go back to. Mutation: `Drop` without its look at `is_kept`, or `keep`
/// leaving the bundle where a sweep finds it.
#[test]
fn a_version_that_cannot_be_put_back_is_kept() {
    let Setting { dir, installed } = setting();
    let bundle = installed.path().to_path_buf();
    let original = inode(&bundle);
    let mut staging = staging();
    make_bundle(&staging.bundle(), GOOD);
    staging.check(&installed, &mut Plainly).unwrap();
    staging.exchange(&installed).unwrap();
    std::fs::rename(&bundle, dir.path().join("Trashed.app")).unwrap();
    staging.exchange_back(&installed).unwrap_err();
    staging.keep();
    let place = staging.path.clone();
    drop(staging);
    assert!(!place.exists(), "only the bundle is kept");

    let private = private_folder().unwrap();
    sweep_shared(&private);
    let kept: Vec<PathBuf> = std::fs::read_dir(&private)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| name.as_bytes().starts_with(KEPT_PREFIX.as_bytes()))
                && std::fs::symlink_metadata(path.join(BUNDLE_IN_INSTALLER))
                    .is_ok_and(|bundle| bundle.ino() == original)
        })
        .collect();
    assert_eq!(kept.len(), 1, "the original, not a copy");
    assert_eq!(version_of(&kept[0].join(BUNDLE_IN_INSTALLER)), "1.0.0");
    std::fs::remove_dir_all(&kept[0]).unwrap();
}

/// Mutation: `remove` without its look for a process that runs from the folder.
#[test]
fn a_bundle_another_copy_runs_from_is_kept_until_that_copy_ends() {
    let private = folder();
    let private = std::fs::canonicalize(private.path()).unwrap();
    let left = private.join("scribobulate-update-1-0");
    let program = left.join("bundle").join(PROGRAM);
    std::fs::create_dir_all(program.parent().unwrap()).unwrap();
    // A program of the system's would not do: macOS kills a copy of one as it starts.
    std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
    let mut copy = Command::new(&program)
        .args(["--ignored", "--exact", "--nocapture"])
        .arg("platform::mac::update::staging::tests::runs_until_its_input_ends")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut said = std::io::BufReader::new(copy.stdout.take().unwrap());
    let mut line = String::new();
    while !line.contains(RUNS) {
        line.clear();
        let read = std::io::BufRead::read_line(&mut said, &mut line).unwrap();
        assert_ne!(read, 0, "precondition: the copy runs");
    }

    sweep_shared(&private);
    let kept = program.exists();
    drop(copy.stdin.take());
    std::io::copy(&mut said, &mut std::io::sink()).unwrap();
    assert!(copy.wait().unwrap().success(), "it ran until it was told");
    assert!(kept, "the copy still ran");
    sweep_shared(&private);
    assert!(!left.exists(), "the copy has ended");
}

const RUNS: &str = "the copy runs";

#[test]
#[ignore = "the program the test above runs"]
fn runs_until_its_input_ends() {
    println!("{RUNS}");
    std::io::copy(&mut std::io::stdin(), &mut std::io::sink()).unwrap();
}
