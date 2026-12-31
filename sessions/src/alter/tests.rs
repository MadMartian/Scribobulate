use super::*;
use crate::store::{exists, folder, list};
use crate::swapfile::{self, SwapHeader};

fn name(raw: &str) -> SessionName {
    SessionName::parse(raw).expect("a valid name")
}

/// Every file under `root` but the locks, with its text.
fn files(root: &Path) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_owned()];
    while let Some(dir) = pending.pop() {
        for path in replace::entries(&dir).unwrap() {
            if replace::is_a_folder(&path) {
                pending.push(path);
            } else if !crate::lock::is_lock_file(path.file_name().unwrap()) {
                let at = path.strip_prefix(root).unwrap().to_string_lossy();
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                found.push((at.replace('\\', "/"), text));
            }
        }
    }
    found.sort();
    found
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for path in replace::entries(from).unwrap() {
        let to = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy(&path, &to);
        } else if !crate::lock::is_lock_file(path.file_name().unwrap()) {
            std::fs::copy(&path, to).unwrap();
        }
    }
}

/// What a crash now would leave, as another folder.
fn as_after_a_crash(state: &Path) -> tempfile::TempDir {
    let left = tempfile::tempdir().unwrap();
    copy(state, left.path());
    left
}

fn unsaved(owner_pid: u32) -> Vec<u8> {
    let header = SwapHeader {
        doc_id: swapfile::DocId::generate(),
        path: None,
        untitled: true,
        baseline_digest: String::new(),
        on_disk: None,
        written_at: 1,
        owner_pid,
        app_version: "1".into(),
    };
    swapfile::encode(&header, "Fed the hedgehog.").unwrap()
}

fn put_unsaved(folder: &Path, owner_pid: u32) {
    let swap = folder.join(swapfile::SWAP_DIR_NAME);
    std::fs::create_dir_all(&swap).unwrap();
    let file = swapfile::swap_file_name(None, &swapfile::DocId::generate());
    std::fs::write(swap.join(file), unsaved(owner_pid)).unwrap();
}

const WINDOWS: &str = "preview_theme = \"sepia\"\n[[windows]]\nwidth = 700\n";

/// A state folder with the closed session "Vet notes", of one window and one unsaved
/// document, with a log.
fn with_vet_notes() -> (tempfile::TempDir, PathBuf) {
    let state = tempfile::tempdir().unwrap();
    let vet = folder(state.path(), &name("Vet notes"));
    std::fs::create_dir_all(&vet).unwrap();
    let text = store::name_line(&name("Vet notes")) + WINDOWS;
    std::fs::write(vet.join(SESSION_FILE), text).unwrap();
    std::fs::write(vet.join("search.toml"), "history").unwrap();
    std::fs::write(vet.join("scribobulate.log"), "log").unwrap();
    put_unsaved(&vet, 0);
    (state, vet)
}

fn names(state: &Path) -> Vec<String> {
    let listed = list(state).unwrap();
    listed.iter().map(|s| s.name.shown().to_owned()).collect()
}

/// TDD 33.11. Mutations: the name in use not refused, or one that is open; the name not
/// written as typed; a folder left when it is refused.
#[test]
fn an_added_session_is_there_and_takes_no_name_in_use() {
    let (state, _) = with_vet_notes();
    create(state.path(), &name("Trip Plans")).unwrap();
    assert_eq!(names(state.path()), ["Trip Plans", "Vet notes"]);
    let before = files(state.path());
    for taken in ["vet NOTES", "trip plans"] {
        let refused = create(state.path(), &name(taken));
        assert!(matches!(refused, Err(Unaltered::NameTaken)), "{refused:?}");
    }
    let starting = folder(state.path(), &name("Work"));
    let held = SessionLock::claim(&starting).unwrap();
    let refused = create(state.path(), &name("Work"));
    assert!(matches!(refused, Err(Unaltered::NameTaken)), "{refused:?}");
    assert_eq!(files(state.path()), before);
    drop(held);
}

/// TDD 33.11. Mutations: the old name left behind; the name in the file not changed; the
/// unsaved work, or the log, not brought along; the rest of the session file rewritten.
#[test]
fn a_renamed_session_is_whole_under_its_new_name_only() {
    let (state, vet) = with_vet_notes();
    rename(state.path(), &name("Vet notes"), &name("Hedgehog")).unwrap();
    assert_eq!(names(state.path()), ["Hedgehog"]);
    assert!(!vet.exists(), "nothing of the old name");
    let new = folder(state.path(), &name("Hedgehog"));
    let text = std::fs::read_to_string(new.join(SESSION_FILE)).unwrap();
    assert_eq!(text, format!("name = \"Hedgehog\"\n{WINDOWS}"));
    assert_eq!(contents::unsaved_documents(&new), 1);
    let has = |file: &str| new.join(file).exists();
    assert!(has("search.toml") && has("scribobulate.log"));
}

/// TDD 33.11: only how a name is written can be changed too. Mutation: refused as in use.
#[test]
fn a_name_can_be_written_otherwise() {
    let (state, _) = with_vet_notes();
    rename(state.path(), &name("Vet notes"), &name("VET Notes")).unwrap();
    assert_eq!(names(state.path()), ["VET Notes"]);
}

/// TDD 33.11. Mutations: a session of the new name replaced; an open one renamed; one that
/// a running copy keeps unsaved work in; a refusal that changes something.
#[test]
fn a_rename_that_cannot_be_leaves_all_as_it_was() {
    let (state, vet) = with_vet_notes();
    create(state.path(), &name("Work")).unwrap();
    let to = |to: &str| rename(state.path(), &name("Vet notes"), &name(to));
    let before = files(state.path());
    assert!(matches!(to("work"), Err(Unaltered::NameTaken)));
    let held = SessionLock::claim(&vet).unwrap();
    assert!(matches!(to("Hedgehog"), Err(Unaltered::Open)));
    drop(held);
    assert!(matches!(
        rename(state.path(), &name("None"), &name("Hedgehog")),
        Err(Unaltered::Gone)
    ));
    assert_eq!(files(state.path()), before);
    assert!(!folder(state.path(), &name("None")).exists());
    assert!(!folder(state.path(), &name("Hedgehog")).exists());
}

/// TDD 33.11: a separate copy that runs beside a session loses no unsaved work to it.
/// Mutation: not looked for.
#[test]
fn a_session_a_running_copy_works_in_is_neither_renamed_nor_deleted() {
    let (state, vet) = with_vet_notes();
    // This program under the application's name: the name is what is looked at.
    let suffix = std::env::consts::EXE_SUFFIX;
    let program = state.path().join(format!("scribobulate{suffix}"));
    std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let start = || {
        std::process::Command::new(&program)
            .args(["--exact", "alter::tests::stand_in_for_a_copy"])
            .env(STAND_IN, "1")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
    };
    let mut running = loop {
        match start() {
            // A program another test starts just now has the copy's descriptor until its exec.
            Err(e)
                if e.kind() == io::ErrorKind::ExecutableFileBusy
                    && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            started => break started.unwrap(),
        }
    };
    while !swapfile::owner_is_live(running.id()) && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    put_unsaved(&vet, running.id());
    let before = files(&vet);
    let renamed = rename(state.path(), &name("Vet notes"), &name("Hedgehog"));
    assert!(matches!(renamed, Err(Unaltered::Shared)), "{renamed:?}");
    let deleted = delete(state.path(), &name("Vet notes"), usize::MAX);
    assert!(matches!(deleted, Err(Unaltered::Shared)), "{deleted:?}");
    assert_eq!(files(&vet), before);
    drop(running.stdin.take());
    running.wait().unwrap();
    delete(state.path(), &name("Vet notes"), 2).expect("the copy has ended");
}

const STAND_IN: &str = "SCRIB_TEST_OPEN_COPY";

/// Not a test of anything: what
/// [`a_session_a_running_copy_works_in_is_neither_renamed_nor_deleted`] runs.
#[test]
fn stand_in_for_a_copy() {
    if std::env::var_os(STAND_IN).is_some() {
        let _ = std::io::Read::read(&mut std::io::stdin(), &mut [0]);
    }
}

/// TDD 33.11: a crash between any two steps of a rename leaves one session, whole, under
/// one of the two names. Mutations: given to the new folder in more than one step; the old
/// one removed before.
#[test]
fn a_crash_during_a_rename_leaves_one_whole_session() {
    let (state, vet) = with_vet_notes();
    let new = folder(state.path(), &name("Hedgehog"));
    std::fs::create_dir_all(&new).unwrap();
    let crashes = std::cell::RefCell::new(Vec::new());
    move_to(&vet, &new, |step| {
        crashes
            .borrow_mut()
            .push((step, as_after_a_crash(state.path())));
        Ok(())
    })
    .unwrap();
    let crashes = crashes.into_inner();
    assert_eq!(crashes.len(), 2);
    for (step, left) in crashes {
        let of = |raw: &str| exists(left.path(), &name(raw));
        let in_new = step == Moved::Given;
        assert_eq!((of("Vet notes"), of("Hedgehog")), (!in_new, in_new));
        tidy(left.path());
        assert_eq!((of("Vet notes"), of("Hedgehog")), (!in_new, in_new));
        let whole = folder(
            left.path(),
            &name(if in_new { "Hedgehog" } else { "Vet notes" }),
        );
        assert!(whole.join(SESSION_FILE).exists() && whole.join("search.toml").exists());
        assert_eq!(contents::unsaved_documents(&whole), 1, "{step:?}");
    }
}

/// TDD 33.11: a step of a rename that fails puts everything back. Mutation: left aside.
#[test]
fn a_rename_that_fails_midway_is_taken_back() {
    let (state, vet) = with_vet_notes();
    let new = folder(state.path(), &name("Hedgehog"));
    std::fs::create_dir_all(&new).unwrap();
    let before = files(state.path());
    move_to(&vet, &new, |_| Err(io::ErrorKind::Other.into())).unwrap_err();
    assert_eq!(files(state.path()), before);
}

/// TDD 33.11. Mutations: something of it left; another session touched; unsaved work the
/// reader was not told of deleted; an open session deleted.
#[test]
fn a_deleted_session_is_gone_and_nothing_else_is() {
    let (state, vet) = with_vet_notes();
    let document = state.path().join("hedgehog.md");
    std::fs::write(&document, "text").unwrap();
    create(state.path(), &name("Work")).unwrap();
    let before = files(state.path());
    let refused = delete(state.path(), &name("Vet notes"), 0);
    assert!(matches!(refused, Err(Unaltered::Unsaved(1))), "{refused:?}");
    let held = SessionLock::claim(&vet).unwrap();
    let refused = delete(state.path(), &name("Vet notes"), 1);
    assert!(matches!(refused, Err(Unaltered::Open)), "{refused:?}");
    drop(held);
    assert_eq!(files(state.path()), before);
    delete(state.path(), &name("Vet notes"), 1).unwrap();
    assert_eq!(names(state.path()), ["Work"]);
    assert!(!vet.exists());
    assert!(document.exists());
}

/// TDD 33.11: a crash during a delete leaves the session whole or gone, and the next
/// Manager clears away the rest. Mutations: removed before it is given up; not cleared away.
#[test]
fn a_crash_during_a_delete_leaves_it_whole_or_gone() {
    let (state, vet) = with_vet_notes();
    let before = files(state.path());
    let aside = Replacement::begin(&vet, CONTENTS).unwrap();
    let whole = as_after_a_crash(state.path());
    aside.commit().unwrap();
    let gone = as_after_a_crash(state.path());
    drop(aside);

    assert_eq!(names(whole.path()).len(), 1);
    tidy(whole.path());
    assert_eq!(files(whole.path()), before);

    assert_eq!(names(gone.path()), [""; 0]);
    tidy(gone.path());
    assert!(!folder(gone.path(), &name("Vet notes")).exists());
}

/// TDD 33.11: a session open somewhere is not put in order under it. Mutation: no lock.
#[test]
fn an_open_session_is_not_tidied() {
    let (state, vet) = with_vet_notes();
    let held = SessionLock::claim(&vet).unwrap();
    let aside = Replacement::begin(&vet, CONTENTS).unwrap();
    tidy(state.path());
    assert!(replace::is_unsettled(&vet));
    drop((aside, held));
}

/// TDD 33.11, 33.33: no link is followed out of the sessions' folder. Mutations: the folder
/// of a session that is a link taken for one; a link in a session gone through.
#[cfg(unix)]
#[test]
fn no_link_is_followed() {
    let (state, vet) = with_vet_notes();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join(SESSION_FILE), "").unwrap();
    let linked = folder(state.path(), &name("Linked"));
    std::os::unix::fs::symlink(outside.path(), &linked).unwrap();
    let refused = delete(state.path(), &name("Linked"), usize::MAX);
    assert!(matches!(refused, Err(Unaltered::Linked)), "{refused:?}");
    let refused = rename(state.path(), &name("Linked"), &name("Other"));
    assert!(matches!(refused, Err(Unaltered::Linked)), "{refused:?}");
    let refused = rename(state.path(), &name("Vet notes"), &name("Linked"));
    assert!(matches!(refused, Err(Unaltered::Linked)), "{refused:?}");

    std::fs::remove_dir_all(vet.join(swapfile::SWAP_DIR_NAME)).unwrap();
    std::os::unix::fs::symlink(outside.path(), vet.join(swapfile::SWAP_DIR_NAME)).unwrap();
    delete(state.path(), &name("Vet notes"), usize::MAX).unwrap();
    assert!(!vet.exists());
    assert!(outside.path().join(SESSION_FILE).exists());
}

/// TDD 33.11: two at once for one name, one gets it. Mutation: looked before the lock only.
#[test]
fn one_of_two_gets_a_name() {
    for _ in 0..50 {
        let state = tempfile::tempdir().unwrap();
        let go = std::sync::Barrier::new(2);
        let made: usize = std::thread::scope(|threads| {
            let one = || {
                go.wait();
                usize::from(create(state.path(), &name("Work")).is_ok())
            };
            let both = [threads.spawn(one), threads.spawn(one)];
            both.into_iter().map(|t| t.join().unwrap()).sum()
        });
        assert_eq!(made, 1);
    }
}

/// TDD 33.37: a renamed session that could not be put in order yet keeps its windows.
/// Mutation: a session file written while the real one is still aside.
#[test]
fn a_renamed_session_not_yet_in_order_keeps_its_windows() {
    let (state, vet) = with_vet_notes();
    let new = folder(state.path(), &name("Hedgehog"));
    std::fs::create_dir_all(&new).unwrap();
    // Given, and not settled: as where another program has one of its files open.
    move_to(&vet, &new, |step| match step {
        Moved::Given => Err(io::ErrorKind::Other.into()),
        Moved::Aside => Ok(()),
    })
    .unwrap();
    assert!(!new.join(SESSION_FILE).exists(), "precondition");
    respell(&new, &name("Hedgehog")).unwrap_err();
    contents::settle(&new).unwrap();
    let text = std::fs::read_to_string(new.join(SESSION_FILE)).unwrap();
    assert!(text.ends_with(WINDOWS), "{text}");
}

/// TDD 33.38. Mutations: unsaved work that a crash left aside not counted; any number deleted
/// once the reader knows of some.
#[test]
fn unsaved_work_the_reader_was_not_told_of_is_never_deleted() {
    let (state, vet) = with_vet_notes();
    // As a crash leaves it: all of it aside.
    Replacement::begin(&vet, CONTENTS).unwrap().finish();
    let refused = delete(state.path(), &name("Vet notes"), 0);
    assert!(matches!(refused, Err(Unaltered::Unsaved(1))), "{refused:?}");
    put_unsaved(&vet, 0);
    let refused = delete(state.path(), &name("Vet notes"), 1);
    assert!(matches!(refused, Err(Unaltered::Unsaved(2))), "{refused:?}");
    assert_eq!(contents::unsaved_documents(&vet), 2);
}

/// TDD 33.11: where the folder of recovery copies is a link, what a crash left aside stays
/// aside, and nothing is moved to where the link leads. Mutation: the link taken for the
/// folder.
#[cfg(unix)]
#[test]
fn a_linked_folder_of_recovery_copies_is_not_written_in() {
    let (state, vet) = with_vet_notes();
    let elsewhere = tempfile::tempdir().unwrap();
    let swap = vet.join(swapfile::SWAP_DIR_NAME);
    std::fs::remove_dir_all(&swap).unwrap();
    std::os::unix::fs::symlink(elsewhere.path(), &swap).unwrap();
    let aside = vet.join("save-as.part").join(swapfile::SWAP_DIR_NAME);
    std::fs::create_dir_all(&aside).unwrap();
    std::fs::write(aside.join("copy"), "text").unwrap();
    tidy(state.path());
    assert!(replace::entries(elsewhere.path()).unwrap().is_empty());
    assert!(aside.join("copy").exists());
}

/// TDD 33.7, 33.11: the mark a crash can leave last, by itself, makes no session, stands in
/// the way of none, and is cleared away. Mutations: not known to be unsettled; taken for
/// something of a session; a session given a folder with it in lost.
#[test]
fn the_last_mark_by_itself_is_nothing() {
    const WHOLE: &str = "save-as.whole";
    let state = tempfile::tempdir().unwrap();
    let left = folder(state.path(), &name("Hedgehog"));
    std::fs::create_dir_all(&left).unwrap();
    std::fs::write(left.join(WHOLE), "").unwrap();
    assert!(names(state.path()).is_empty());
    assert!(!replace::is_incomplete(&left));
    tidy(state.path());
    assert!(!left.exists());

    let (state, vet) = with_vet_notes();
    let left = folder(state.path(), &name("Hedgehog"));
    std::fs::create_dir_all(&left).unwrap();
    for in_folder in [&left, &vet] {
        std::fs::write(in_folder.join(WHOLE), "").unwrap();
    }
    rename(state.path(), &name("Vet notes"), &name("Hedgehog")).unwrap();
    assert_eq!(names(state.path()), ["Hedgehog"]);
    let text = std::fs::read_to_string(left.join(SESSION_FILE)).unwrap();
    assert!(text.ends_with(WINDOWS), "{text}");
    assert!(!vet.exists() && !left.join(WHOLE).exists());
}

/// TDD 33.11: a file that another program has open for a moment, as a virus scanner does,
/// stops no change. Mutation: tried once.
#[cfg(windows)]
#[test]
fn a_file_held_open_for_a_moment_stops_nothing() {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_READ: u32 = 1;
    let state = tempfile::tempdir().unwrap();
    let (old, new) = (name("work"), name("Zoo"));
    create(state.path(), &old).unwrap();
    let while_held = |held: &SessionName, change: &dyn Fn()| {
        let file = folder(state.path(), held).join("session.toml");
        let mut options = std::fs::File::options();
        let file = options.read(true).share_mode(FILE_SHARE_READ).open(file);
        std::thread::scope(|threads| {
            threads.spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(120));
                drop(file.unwrap());
            });
            change();
        });
    };
    while_held(&old, &|| rename(state.path(), &old, &new).unwrap());
    assert!(exists(state.path(), &new) && !exists(state.path(), &old));
    while_held(&new, &|| delete(state.path(), &new, 0).unwrap());
    assert!(!exists(state.path(), &new));
}
