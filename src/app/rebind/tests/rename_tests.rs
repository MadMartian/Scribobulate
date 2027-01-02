//! A running session given another name (TDD 33.11), on real folders, windows and bus.

use super::*;
use std::future::Future;

const SOON: Duration = Duration::from_secs(60);

impl Rig {
    fn rename_before(&self, to: &str, before: Moment) -> Result<(), NotRenamed> {
        let result = Rc::new(RefCell::new(None));
        let (to, app, given) = (name(to), self.app.clone(), Rc::clone(&result));
        glib::MainContext::default().spawn_local(async move {
            let done = rename_session(&app, to, before).await;
            given.replace(Some(done));
        });
        until(Clock::Worker, "the session to be renamed", || {
            result.borrow().is_some()
        });
        result.take().unwrap()
    }

    fn rename(&self, to: &str) -> Result<(), NotRenamed> {
        self.rename_before(to, Moment::now().plus(SOON))
    }

    fn named(&self) -> Vec<String> {
        listed(&self.home)
    }
}

fn listed(home: &Path) -> Vec<String> {
    let all = sessions::store::list(home).unwrap();
    all.iter().map(|one| one.name.shown().to_owned()).collect()
}

/// [`rig`], as the session "Vet notes".
fn vet_notes(case: &str, body: impl FnOnce(&Rig)) {
    rig(case, |rig| {
        assert_eq!(rig.save_as("Vet notes"), Ok(()), "precondition");
        rig.settle_writes();
        body(rig);
    });
}

/// TDD 33.11. Mutations: the old session left; its lock or its launches kept; the titles, the
/// words or a recovery copy's place left behind; the new name in the old one's letters.
#[gtktest::test]
fn an_open_session_is_renamed_and_nothing_of_the_old_name_stays() {
    vet_notes("rebind.rename.open", |rig| {
        let old = rig.folder(Some("Vet notes"));
        std::fs::write(old.join("ignored-words.toml"), "en = [\"zzword\"]").unwrap();
        std::fs::write(old.join("scribobulate.log"), "a line\n").unwrap();
        let titled = Rc::clone(&rig.tabs()[0]);
        let typed = rig.typed();

        assert_eq!(rig.rename("Pets"), Ok(()));
        assert_eq!(rig.named(), ["Pets"]);
        assert!(!old.exists(), "{:?}", tree(&old));
        assert_eq!(sessions::current(), Some(&name("Pets")));
        let new = rig.folder(Some("Pets"));
        assert!(sessions::lock::is_open(&new).unwrap());
        assert!(is_reached(rig, "Pets") && !is_reached(rig, "Vet notes"));
        for window in rig.windows() {
            let title = window.title().unwrap();
            assert!(title.ends_with("Pets"), "{title}");
        }
        assert_eq!(rig.typed(), typed);
        assert_eq!(rig.unsaved(Some("Pets")), typed);
        assert_eq!(rig.remembers(Some("Pets")), Some(2));
        let words = std::fs::read_to_string(new.join("ignored-words.toml")).unwrap();
        assert!(words.contains("zzword"));
        let log = std::fs::read_to_string(new.join("scribobulate.log")).unwrap();
        assert!(log.starts_with("a line"));

        // It is the session it was: what is typed and saved is found there. Saved first, with
        // nothing written since that would have found the copy's new place by itself.
        titled.editor_buf.set_text("saved");
        rig.settle_writes();
        assert_eq!(rig.unsaved(Some("Pets")), [UNTITLED]);
        titled.editor_buf.set_text("typed since");
        rig.settle_writes();
        assert_eq!(rig.unsaved(Some("Pets")), rig.typed());
        titled.editor_buf.set_text("saved");
        rig.settle_writes();
        assert_eq!(rig.unsaved(Some("Pets")), [UNTITLED]);
        assert!(!old.exists());

        // Only written otherwise: the same folder and the same lock.
        assert_eq!(rig.rename("PETS"), Ok(()));
        assert_eq!(rig.named(), ["PETS"]);
        assert_eq!(sessions::current().unwrap().shown(), "PETS");
        assert!(sessions::lock::is_open(&new).unwrap());
        assert_eq!(rig.unsaved(Some("PETS")), [UNTITLED]);
    });
}

/// TDD 8.24. Mutations: nothing told; the class or the ID alone; the open windows alone, or
/// the later ones alone; a later window still given the name before last.
#[gtktest::test]
fn the_taskbar_counts_every_window_to_the_present_name() {
    rig("rebind.grouping", |rig| {
        let can_be_asked = gtkbase::grouping::group_of(&rig.windows()[0]).is_some();
        if !can_be_asked {
            println!("SKIPPED [TDD 8.24]: only X11 can be asked what a window is counted to");
        }
        let all_are = |key: &str| {
            for window in rig.windows().iter().filter(|_| can_be_asked) {
                let (program, id) = gtkbase::grouping::group_of(window).unwrap();
                assert!(program.ends_with(&format!("-{key}")), "{program}");
                assert_eq!(id, format!("{}.{key}", crate::APP_ID));
            }
        };
        assert_eq!(rig.save_as("Vet notes"), Ok(()));
        all_are("vet_snotes");
        crate::window::new_window(&rig.app, "IT", "", None);
        assert_eq!(rig.windows().len(), 3, "precondition");
        all_are("vet_snotes");

        assert_eq!(rig.rename("Pets"), Ok(()));
        all_are("pets");
        crate::window::new_window(&rig.app, "IT", "", None);
        assert_eq!(rig.windows().len(), 4, "precondition");
        all_are("pets");
    });
}

/// TDD 33.11: the process dying at any step leaves one whole session. Mutations: its files
/// copied; the recovery copies left in the old folder; the old one cleared away first.
#[gtktest::test]
fn a_crash_during_a_rename_leaves_the_session_under_one_name() {
    vet_notes("rebind.rename.crash", |rig| {
        let left: Rc<RefCell<Vec<(Step, BTreeMap<_, _>)>>> = Rc::default();
        let (seen, home) = (Rc::clone(&left), rig.home.clone());
        HOOK.set(Some(Box::new(move |step| {
            seen.borrow_mut().push((step, tree(&home)));
            Ok(())
        })));
        let typed = rig.typed();
        assert_eq!(rig.rename("Pets"), Ok(()));
        HOOK.set(None);
        let left = left.take();
        let steps: Vec<Step> = left.iter().map(|(step, _)| *step).collect();
        let all = [Step::SetAside, Step::Committed, Step::Switched];
        assert_eq!(steps, all, "the control");
        for (step, files) in left {
            let after = tempfile::tempdir().unwrap();
            plant(&files, after.path());
            // Before anybody has put it in order, and after the Manager has.
            for _ in 0..2 {
                let there = listed(after.path());
                assert_eq!(there.len(), 1, "{step:?}: {there:?}");
                let is_new = there[0].eq_ignore_ascii_case("pets");
                assert_eq!(is_new, step != Step::SetAside, "{step:?}: {there:?}");
                sessions::alter::tidy(after.path());
            }
            let there = listed(after.path());
            let folder = sessions::store::folder(after.path(), &name(&there[0]));
            assert_eq!(windows_in(&folder), Some(2), "{step:?}");
            assert_eq!(unsaved_in(&folder), typed, "{step:?}");
        }
    });
}

/// TDD 33.11. Mutations: a session that is there replaced, or its name taken from one that
/// has it open; the time not looked at, or only at the start; the everyday session renamed.
#[gtktest::test]
fn a_rename_that_cannot_be_leaves_the_session_as_it_was() {
    vet_notes("rebind.rename.refused", |rig| {
        rig.closed("Work");
        // As its windows are now, which it writes before it moves.
        let (old, current) = (rig.folder(Some("Vet notes")), name("Vet notes"));
        let session = crate::window::open_session(&rig.app);
        crate::session::write_to(&old, Some(&current), &session).unwrap();
        let before = tree(&rig.home);
        let unchanged = |what: &str| {
            let now = tree(&rig.home);
            let differs = |path: &&PathBuf| now.get(*path) != before.get(*path);
            let changed: Vec<_> = now.keys().chain(before.keys()).filter(differs).collect();
            assert!(changed.is_empty(), "{what}: {changed:?}");
            assert_eq!(sessions::current(), Some(&name("Vet notes")), "{what}");
            assert!(!rig.folder(Some("Pets")).exists(), "{what}");
            assert!(is_reached(rig, "Vet notes"), "{what}");
        };
        assert_eq!(rig.rename("work"), Err(NotRenamed::NameTaken));
        unchanged("a closed session has the name");
        let held = SessionLock::claim(&rig.folder(Some("Pets"))).unwrap();
        assert_eq!(rig.rename("Pets"), Err(NotRenamed::NameTaken));
        drop(held);
        unchanged("another process is taking the name");
        for to in ["Pets", "VET NOTES"] {
            let late = rig.rename_before(to, Moment::now());
            assert_eq!(late, Err(NotRenamed::Late), "{to}");
            unchanged("asked too long ago");
        }
        crate::session::freeze_while(|| true);
        assert_eq!(rig.rename("Pets"), Err(NotRenamed::Busy));
        crate::session::thaw();
        unchanged("quitting");
        HOOK.set(Some(Box::new(|step| match step {
            Step::SetAside => Err("the disk is full".to_owned()),
            _ => Ok(()),
        })));
        assert_eq!(rig.rename("Pets"), Err(NotRenamed::WentWrong));
        HOOK.set(None);
        unchanged("the disk is full");
        rig.tabs()[0].editor_buf.set_text("typed since");
        rig.settle_writes();
        assert_eq!(rig.unsaved(Some("Vet notes")), rig.typed());
        assert_eq!(rig.rename("Pets"), Ok(()), "the control");
    });
    rig("rebind.rename.everyday", |rig| {
        let before = tree(&rig.home);
        assert_eq!(rig.rename("Pets"), Err(NotRenamed::WentWrong));
        assert_eq!(tree(&rig.home), before);
        assert_eq!(sessions::current(), None);
    });
}

/// TDD 33.11: an editor held up past the limit renames nothing, though it was asked in time.
/// Mutation: the time looked at only as the request arrives.
#[gtktest::test]
fn an_editor_that_was_frozen_does_not_rename_itself_afterwards() {
    vet_notes("rebind.rename.frozen", |rig| {
        let limit = Duration::from_millis(200);
        let (before, app) = (Moment::now().plus(limit), rig.app.clone());
        let result = Rc::new(RefCell::new(None));
        let given = Rc::clone(&result);
        glib::MainContext::default().spawn_local(async move {
            assert!(!before.has_passed(), "precondition");
            let mut renaming = Box::pin(rename_session(&app, name("Pets"), before));
            // Its first step is in time, and then the process stands still.
            std::future::poll_fn(|cx| {
                let first = renaming.as_mut().poll(cx);
                std::thread::sleep(limit);
                std::task::Poll::Ready(first)
            })
            .await
            .is_ready()
            .then(|| panic!("the control: it has to wait for its recovery copies"));
            given.replace(Some(renaming.await));
        });
        // Something to write, so that it waits.
        rig.tabs()[0].editor_buf.set_text("typed just now");
        until(Clock::Worker, "its answer", || result.borrow().is_some());
        assert_eq!(result.take(), Some(Err(NotRenamed::Late)));
        assert_eq!(rig.named(), ["Vet notes"]);
    });
}

/// TDD 33.11: a separate copy that had borrowed the session still finds that it was taken
/// back. Mutation: the loan not looked for.
#[gtktest::test]
fn a_session_that_a_separate_copy_had_borrowed_is_not_renamed() {
    vet_notes("rebind.rename.lent", |rig| {
        let old = rig.folder(Some("Vet notes"));
        let lent = sessions::lock::open_lent_lock(&old).unwrap();
        assert!(sessions::lock::lock_alone(&lent).unwrap(), "precondition");
        std::fs::write(old.join("lent.returned"), "").unwrap();
        assert_eq!(rig.rename("Pets"), Err(NotRenamed::Busy));
        assert!(old.join("lent.returned").exists());
        assert_eq!(rig.named(), ["Vet notes"]);
    });
}

/// TDD 33.37. Mutation: whether it can be renamed looked at only before the wait.
#[gtktest::test]
fn a_quit_begun_while_a_rename_waits_stops_it() {
    vet_notes("rebind.rename.quit", |rig| {
        let (app, result) = (rig.app.clone(), Rc::new(RefCell::new(None)));
        let given = Rc::clone(&result);
        glib::MainContext::default().spawn_local(async move {
            let before = Moment::now().plus(SOON);
            let mut renaming = Box::pin(rename_session(&app, name("Pets"), before));
            let first =
                std::future::poll_fn(|cx| std::task::Poll::Ready(renaming.as_mut().poll(cx))).await;
            assert!(
                first.is_pending(),
                "the control: it waits for its recovery copies"
            );
            crate::session::freeze_while(|| true);
            given.replace(Some(renaming.await));
        });
        rig.tabs()[0].editor_buf.set_text("typed just now");
        until(Clock::Worker, "its answer", || result.borrow().is_some());
        crate::session::thaw();
        assert_eq!(result.take(), Some(Err(NotRenamed::Busy)));
        assert_eq!(rig.named(), ["Vet notes"]);
    });
}

/// TDD 33.37. Mutation: a request whose time is over answered with another reason.
#[gtktest::test]
fn a_rename_whose_time_is_over_is_late_whatever_else_stops_it() {
    vet_notes("rebind.rename.latefirst", |rig| {
        rig.closed("Work");
        assert_eq!(
            rig.rename_before("Work", Moment::now()),
            Err(NotRenamed::Late)
        );
    });
}
