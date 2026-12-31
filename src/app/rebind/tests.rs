//! A running copy saved under another name, on real folders, windows and bus.

use super::*;
use crate::session::with_state_home_for_test;
use crate::swapfile;
use crate::testpump::{until, until_for, Clock};
use crate::window::testkit::{test_app_suffixed, Teardown};
use crate::winstate::{self, TabState};
use gtk::gio;
use std::collections::BTreeMap;
use std::rc::Rc;

mod rename_tests;

fn name(raw: &str) -> SessionName {
    SessionName::parse(raw).expect("a valid name")
}

/// A running everyday session: a window with one saved document changed, and one with an
/// untitled one, each with a recovery copy on disk.
struct Rig {
    app: Application,
    home: PathBuf,
    documents: PathBuf,
}

/// Undoes what becoming a session leaves in the process.
pub(in crate::app) struct Reset;

#[cfg(target_os = "macos")]
thread_local! {
    /// Where [`elected`] meets other copies, until [`Reset`] ends: anywhere but the user's,
    /// whose running copy holds the everyday session's lock there.
    static MEETING: std::cell::RefCell<
        Option<(
            tempfile::TempDir,
            sessions::platform::mac::single_instance::testing::Meeting,
        )>,
    > = const { std::cell::RefCell::new(None) };
}

impl Drop for Reset {
    fn drop(&mut self) {
        HOOK.set(None);
        UNDER_WAY.set(false);
        crate::session::thaw();
        answer_no_more();
        sessions::set_current(None);
        // The menu is one for the thread, and keeps the name it was last given.
        spellmenu::instance_renamed();
        sessions::lock::release();
        #[cfg(target_os = "macos")]
        MEETING.take();
    }
}

const TITLED: &str = "saved, then changed";
const UNTITLED: &str = "never saved";

fn rig(case: &str, body: impl FnOnce(&Rig)) {
    let dir = tempfile::tempdir().unwrap();
    with_state_home_for_test(dir.path(), || {
        let _teardown = Teardown::new();
        let _reset = Reset;
        let documents = tempfile::tempdir().unwrap();
        let file = documents.path().join("notes.md");
        std::fs::write(&file, "saved").unwrap();
        crate::session::hold_open_lock();
        assert!(sessions::lock::is_had(), "precondition");
        let app = test_app_suffixed(case);
        elected(&app);
        crate::window::new_window(&app, "IT", "saved", Some(&file));
        crate::window::new_window(&app, "IT", "", None);
        let rig = Rig {
            app,
            home: dir.path().join("scribobulate"),
            documents: documents.path().to_owned(),
        };
        for (tab, text) in rig.tabs().into_iter().zip([TITLED, UNTITLED]) {
            tab.editor_buf.set_text(text);
        }
        rig.settle_writes();
        crate::session::save(&crate::window::open_session(&rig.app));
        assert_eq!(rig.remembers(None), Some(2), "precondition");
        assert_eq!(rig.unsaved(None), rig.typed(), "precondition");
        body(&rig);
    });
}

/// As a launch does before there is a window: on macOS launches reach this copy by that.
pub(in crate::app) fn elected(app: &Application) {
    #[cfg(target_os = "macos")]
    {
        use crate::platform::mac::handoff::{elect, identity};
        use sessions::platform::mac::single_instance::testing::meet_in;
        MEETING.take();
        let folder = tempfile::tempdir().unwrap();
        let meeting = meet_in(folder.path());
        MEETING.set(Some((folder, meeting)));
        let guard = elect(app, &[]).expect("nobody has the test's ID");
        answer_through(identity(app, guard));
    }
    #[cfg(not(target_os = "macos"))]
    let _ = app;
}

impl Rig {
    fn windows(&self) -> Vec<ApplicationWindow> {
        let mut windows = document_windows(&self.app);
        windows.sort_by_key(|w| winstate::state(w).map(|tab| tab.has_path()) != Some(true));
        windows
    }

    /// The titled document's, then the untitled one's.
    fn tabs(&self) -> Vec<Rc<TabState>> {
        self.windows()
            .iter()
            .flat_map(winstate::tabs_for_window)
            .collect()
    }

    fn settle_writes(&self) {
        crate::window::flush_every_window(&self.app);
        until(Clock::Worker, "the recovery copies", || {
            !crate::window::is_a_write_out(&self.app)
        });
    }

    fn folder(&self, session: Option<&str>) -> PathBuf {
        session.map_or(self.home.clone(), |s| {
            sessions::store::folder(&self.home, &name(s))
        })
    }

    /// The unsaved texts a start of `session` would offer.
    fn unsaved(&self, session: Option<&str>) -> Vec<String> {
        unsaved_in(&self.folder(session))
    }

    fn typed(&self) -> Vec<String> {
        let mut all: Vec<_> = self.tabs().iter().map(|t| t.editor_text()).collect();
        all.sort();
        all
    }

    /// How many windows `session` remembers.
    fn remembers(&self, session: Option<&str>) -> Option<usize> {
        windows_in(&self.folder(session))
    }

    fn save_as(&self, to: &str) -> Result<(), Refused> {
        self.save_as_asking(to, |_| panic!("asked about a session that is not there"))
    }

    fn save_as_asking(
        &self,
        to: &str,
        answer: impl Fn(usize) -> bool + 'static,
    ) -> Result<(), Refused> {
        let result = Rc::new(RefCell::new(None));
        let (to, app, given) = (name(to), self.app.clone(), Rc::clone(&result));
        glib::MainContext::default().spawn_local(async move {
            let done = become_session(&app, to, async |unsaved| answer(unsaved)).await;
            given.replace(Some(done));
        });
        // Longer than `WRITES_LIMIT`.
        until_for(
            Clock::Worker,
            WRITES_LIMIT * 3,
            "the session to be saved",
            || result.borrow().is_some(),
        );
        result.take().unwrap()
    }

    /// A closed session with a window, a word, a log and unsaved work of its own.
    fn closed(&self, session: &str) {
        let folder = self.folder(Some(session));
        let id = swapfile::DocId::generate();
        let header = swapfile::SwapHeader {
            doc_id: id.clone(),
            path: None,
            untitled: true,
            baseline_digest: String::new(),
            on_disk: None,
            written_at: 1,
            owner_pid: std::process::id(),
            app_version: "1".into(),
        };
        std::fs::create_dir_all(folder.join("swap")).unwrap();
        let file = folder
            .join("swap")
            .join(swapfile::swap_file_name(None, &id));
        std::fs::write(file, swapfile::encode(&header, "the closed one's").unwrap()).unwrap();
        std::fs::write(folder.join("ignored-words.toml"), "en = [\"zzclosed\"]").unwrap();
        std::fs::write(folder.join("scribobulate.log"), "").unwrap();
        let remembered = Session {
            windows: vec![Default::default(); 3],
            ..Session::default()
        };
        crate::session::write_to(&folder, Some(&name(session)), &remembered).unwrap();
    }
}

fn unsaved_in(folder: &Path) -> Vec<String> {
    let mut all: Vec<_> = std::fs::read_dir(folder.join("swap"))
        .into_iter()
        .flatten()
        .map(|file| std::fs::read(file.unwrap().path()).unwrap())
        .map(|bytes| swapfile::decode(&bytes).expect("a whole copy").1)
        .collect();
    all.sort();
    all
}

fn windows_in(folder: &Path) -> Option<usize> {
    let text = std::fs::read_to_string(folder.join("session.toml")).ok()?;
    let read: toml::Value = toml::from_str(&text).unwrap();
    Some(read.get("windows")?.as_array()?.len())
}

/// Every file under `root` but the locks, with its bytes.
fn tree(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut pending = vec![root.to_owned()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_none_or(|x| x != "lock") {
                let bytes = std::fs::read(&path).unwrap();
                found.insert(path.strip_prefix(root).unwrap().to_owned(), bytes);
            }
        }
    }
    found
}

fn plant(tree: &BTreeMap<PathBuf, Vec<u8>>, root: &Path) {
    for (path, bytes) in tree {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
}

/// Whether launches of `session` find a copy. Where there is no bus, whether it is open.
fn is_reached(rig: &Rig, session: &str) -> bool {
    if cfg!(target_os = "macos") {
        return sessions::lock::is_open(&rig.folder(Some(session))).unwrap();
    }
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).unwrap();
    let id = sessions::name::app_id_for(crate::APP_ID, Some(&name(session)));
    let args = (id.as_str(),).to_variant();
    sessions::platform::bus::ask::<bool>(&bus, "NameHasOwner", &args).unwrap()
}

/// TDD 33.4, 33.8, and 31.17 for the words. Mutations: the title not brought along; the lock
/// or the name not given up; the everyday session's windows left; a named one's not written;
/// a copy left in the old folder; one that was removed not written
/// anew; the words left behind.
#[gtktest::test]
fn a_running_copy_becomes_another_session_and_then_another() {
    rig("rebind.twice", |rig| {
        std::fs::write(rig.home.join("ignored-words.toml"), "en = [\"zzword\"]").unwrap();
        let titled = Rc::clone(&rig.tabs()[0]);
        let mut end = titled.editor_buf.end_iter();
        titled.editor_buf.insert(&mut end, ", and more");
        assert!(titled.editor_buf.can_undo(), "precondition");
        let typed = rig.typed();

        assert_eq!(rig.save_as("Vet notes"), Ok(()));
        assert_eq!(sessions::current(), Some(&name("Vet notes")));
        for window in rig.windows() {
            let title = window.title().unwrap();
            assert!(title.ends_with("Vet notes"), "{title}");
        }
        assert_eq!(rig.typed(), typed);
        assert!(titled.is_dirty() && titled.editor_buf.can_undo());
        assert_eq!(rig.remembers(Some("Vet notes")), Some(2));
        assert_eq!(rig.unsaved(Some("Vet notes")), typed);
        assert_eq!(
            rig.remembers(None).unwrap_or(0),
            0,
            "the everyday one is blank"
        );
        assert!(rig.unsaved(None).is_empty());
        let words =
            std::fs::read_to_string(rig.folder(Some("Vet notes")).join("ignored-words.toml"));
        assert!(words.unwrap().contains("zzword"));
        assert!(sessions::lock::is_open(&rig.folder(Some("Vet notes"))).unwrap());
        assert!(!sessions::lock::is_open(&rig.home).unwrap());
        assert!(is_reached(rig, "Vet notes"));
        let stored = sessions::store::list(&rig.home).unwrap();
        assert_eq!(stored[0].name.shown(), "Vet notes");

        // What is typed from here on is this session's, and so is what is discarded.
        titled.editor_buf.set_text("changed again");
        rig.settle_writes();
        assert_eq!(rig.unsaved(Some("Vet notes")), rig.typed());
        assert!(rig.unsaved(None).is_empty());

        // What it last saved is older than its windows are, and somebody removed a copy.
        let first = rig.folder(Some("Vet notes"));
        crate::session::write_to(&first, Some(&name("Vet notes")), &Session::default()).unwrap();
        std::fs::remove_file(rig.tabs()[1].swap.on_disk.borrow().as_ref().unwrap()).unwrap();
        assert_eq!(rig.save_as("Second"), Ok(()));
        rig.settle_writes();
        assert_eq!(rig.remembers(Some("Second")), Some(2));
        assert_eq!(rig.unsaved(Some("Second")), rig.typed());
        assert_eq!(
            rig.remembers(Some("Vet notes")),
            Some(2),
            "a named one keeps its windows"
        );
        assert!(rig.unsaved(Some("Vet notes")).is_empty());
        assert!(is_reached(rig, "Second") && !is_reached(rig, "Vet notes"));
        assert!(!sessions::lock::is_open(&rig.folder(Some("Vet notes"))).unwrap());
        titled.editor_buf.set_text("saved");
        rig.settle_writes();
        assert_eq!(
            rig.unsaved(Some("Second")),
            [UNTITLED],
            "the copy in its new place goes"
        );
        // And back over the first, which is closed now.
        assert_eq!(
            rig.save_as_asking("vet NOTES", |unsaved| unsaved == 0),
            Ok(())
        );
        assert_eq!(rig.unsaved(Some("Vet notes")), [UNTITLED]);
    });
}

/// TDD 33.5. Mutations: the lock not looked at; the name's owner taken for a failure.
#[gtktest::test]
fn an_open_session_is_never_replaced() {
    rig("rebind.open", |rig| {
        rig.closed("Vet notes");
        let before = tree(&rig.home);
        let held = sessions::lock::SessionLock::claim(&rig.folder(Some("Vet notes"))).unwrap();
        assert_eq!(rig.save_as("vet Notes"), Err(Refused::Open));
        drop(held);
        if !cfg!(target_os = "macos") {
            // A copy that holds the name and no lock, as one that could not lock does.
            let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).unwrap();
            let other = gio::DBusConnection::for_address_sync(
                &gio::dbus_address_get_for_bus_sync(gio::BusType::Session, gio::Cancellable::NONE)
                    .unwrap(),
                gio::DBusConnectionFlags::AUTHENTICATION_CLIENT
                    | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
                None,
                gio::Cancellable::NONE,
            )
            .unwrap();
            assert_ne!(bus.unique_name(), other.unique_name(), "precondition");
            let id = sessions::name::app_id_for(crate::APP_ID, Some(&name("Vet notes")));
            let args = (id.as_str(), 0u32).to_variant();
            let owned = sessions::platform::bus::ask::<u32>(&other, "RequestName", &args);
            assert_eq!(owned, Some(1), "precondition");
            assert_eq!(rig.save_as("Vet notes"), Err(Refused::Open));
        }
        assert_eq!(tree(&rig.home), before);
        assert_eq!(sessions::current(), None);
        assert!(sessions::lock::is_open(&rig.home).unwrap());
    });
}

/// TDD 33.6. Mutations: not asked; the unsaved work not counted; replaced all the same; the
/// closed one's work kept, and offered with this one's.
#[gtktest::test]
fn a_closed_session_is_replaced_only_when_the_reader_agrees() {
    rig("rebind.replace", |rig| {
        rig.closed("Vet notes");
        let before = tree(&rig.home);
        let declined = rig.save_as_asking("Vet notes", |unsaved| {
            assert_eq!(unsaved, 1);
            false
        });
        assert_eq!(declined, Err(Refused::Declined));
        assert_eq!(tree(&rig.home), before);
        assert!(!sessions::lock::is_open(&rig.folder(Some("Vet notes"))).unwrap());

        assert_eq!(rig.save_as_asking("Vet notes", |_| true), Ok(()));
        assert_eq!(rig.remembers(Some("Vet notes")), Some(2));
        assert_eq!(rig.unsaved(Some("Vet notes")), rig.typed());
        let folder = rig.folder(Some("Vet notes"));
        assert!(!folder.join("ignored-words.toml").exists());
        assert!(
            folder.join("scribobulate.log").exists(),
            "what tells of a crash stays"
        );
        let left = std::fs::read_dir(&folder).unwrap();
        let left = left.filter(|e| {
            let name = e.as_ref().unwrap().file_name();
            name.to_string_lossy().starts_with("save-as")
        });
        assert_eq!(left.count(), 0);
    });
}

const FAILING: [Step; 6] = [
    Step::OldSaved,
    Step::SetAside,
    Step::Written,
    Step::WordsWritten,
    Step::Committed,
    Step::Moved,
];

/// TDD 33.7: whichever step fails. Mutations: the replacement not put back; the copies left
/// where they went; a copy put back and its place not noted, so that later text is filed
/// twice.
#[gtktest::test]
fn a_failure_at_any_step_leaves_everything_as_it_was() {
    rig("rebind.fails", |rig| {
        for closed in [false, true] {
            if closed {
                rig.closed("Vet notes");
            }
            for step in FAILING {
                let before = tree(&rig.home);
                HOOK.set(Some(Box::new(move |at| {
                    if at == step {
                        return Err("the disk is full".to_owned());
                    }
                    Ok(())
                })));
                let refused = rig.save_as_asking("Vet notes", |_| true);
                HOOK.set(None);
                let what = format!("{step:?}, closed: {closed}");
                let Err(Refused::Failed(why)) = refused else {
                    panic!("{what}: {refused:?}");
                };
                assert!(why.contains("the disk is full"), "{why}");
                assert_eq!(tree(&rig.home), before, "{what}");
                assert_eq!(rig.folder(Some("Vet notes")).exists(), closed, "{what}");
                assert_eq!(sessions::current(), None, "{what}");
                assert!(sessions::lock::is_open(&rig.home).unwrap(), "{what}");
                // Still protected, and in the one place.
                for tab in rig.tabs() {
                    let copy = tab.swap.on_disk.borrow().clone();
                    assert!(copy.is_some_and(|copy| copy.exists()), "{what}");
                }
                rig.tabs()[0].editor_buf.set_text(&what);
                rig.settle_writes();
                assert_eq!(rig.unsaved(None), rig.typed(), "{what}");
            }
        }
        assert_eq!(rig.save_as_asking("Vet notes", |_| true), Ok(()));
    });
}

/// TDD 33.7, 33.9: the process dying between any two steps loses no unsaved text and offers
/// none twice, of this session or of the one replaced. Mutations: the copies moved ahead of
/// the commit, so that settling takes them for the closed session's or drops them; copied
/// instead of moved; the closed session settled away before the commit.
#[gtktest::test]
fn a_crash_between_any_two_steps_loses_nothing_and_offers_nothing_twice() {
    rig("rebind.crash", |rig| {
        rig.closed("First");
        rig.closed("Second");
        // From the everyday session, then from a named one.
        for (from, to) in [(None, "First"), (Some("First"), "Second")] {
            let home = rig.home.clone();
            let left: Rc<RefCell<Vec<(String, BTreeMap<_, _>)>>> = Rc::default();
            let seen = Rc::clone(&left);
            HOOK.set(Some(Box::new(move |step| {
                seen.borrow_mut().push((format!("{step:?}"), tree(&home)));
                Ok(())
            })));
            let typed = rig.typed();
            assert_eq!(rig.save_as_asking(to, |_| true), Ok(()));
            HOOK.set(None);
            let mut left = left.take();
            assert_eq!(left.len(), FAILING.len() + 3, "the control");
            // And between the moves of two copies.
            let is_committed = |(step, _): &&(String, _)| step == "Committed";
            let (_, committed) = left.iter().find(is_committed).expect("the step").clone();
            let old = from.map_or(PathBuf::new(), |f| {
                rig.folder(Some(f))
                    .strip_prefix(&rig.home)
                    .unwrap()
                    .to_owned()
            });
            let new = rig.folder(Some(to));
            let new = new.strip_prefix(&rig.home).unwrap();
            let one = committed
                .keys()
                .find(|path| path.starts_with(old.join("swap")))
                .cloned();
            let mut half = committed;
            let bytes = one.as_ref().and_then(|one| half.remove(one));
            if let (Some(one), Some(bytes)) = (&one, bytes) {
                half.insert(new.join("swap").join(one.file_name().unwrap()), bytes);
            }
            left.push(("one copy moved".into(), half));

            for (what, files) in left {
                let what = format!("{from:?} to {to}, dead after {what}");
                let after = tempfile::tempdir().unwrap();
                plant(&files, after.path());
                let (old, new) = (after.path().join(&old), after.path().join(new));
                // As the next start of each does, and once more.
                for folder in [&new, &old, &new] {
                    sessions::contents::settle(folder).unwrap();
                }
                let there = unsaved_in(&new);
                let is_replaced = windows_in(&new) == Some(2);
                let mut offered = unsaved_in(&old);
                if is_replaced {
                    offered.extend(there);
                } else {
                    assert_eq!(windows_in(&new), Some(3), "{what}");
                    assert_eq!(there, ["the closed one's"], "{what}");
                }
                offered.sort();
                assert_eq!(offered, typed, "{what}");
            }
            assert!(one.is_some(), "the control: a copy to move");
        }
    });
}

/// TDD 33.4: refused, with the reason, while the session is not whole or not this copy's.
/// Mutations: each question left out.
#[gtktest::test]
fn a_session_being_taken_apart_is_not_saved_as_another() {
    rig("rebind.notnow", |rig| {
        let before = tree(&rig.home);
        let refused = |what: &str| {
            let result = rig.save_as("Vet notes");
            assert!(
                matches!(result, Err(Refused::NotNow(_))),
                "{what}: {result:?}"
            );
        };
        crate::session::freeze_while(|| true);
        refused("quitting");
        crate::session::thaw();
        let window = rig.windows()[0].clone();
        winstate::chrome(&window).unwrap().asking_to_close.set(true);
        refused("a window asking to close");
        winstate::chrome(&window)
            .unwrap()
            .asking_to_close
            .set(false);
        {
            let _restoring = crate::window::Restoring::new();
            refused("restoring");
        }
        {
            let _recovering = crate::window::Recovering::new();
            refused("recovering");
        }
        let version = crate::app::update::gtk_integration_tests::NEW;
        updateclose::step(
            &rig.app,
            version,
            1,
            super::super::updatenotice::Step::Checking,
        );
        refused("an update");
        updateclose::over();
        {
            let _beside = crate::session::HeldElsewhereGuard::set();
            refused("a separate copy");
        }
        sessions::lock::release();
        refused("a lock not had");
        crate::session::hold_open_lock();
        assert_eq!(tree(&rig.home), before);
        assert!(rig.documents.join("notes.md").exists());
        assert_eq!(rig.save_as("Vet notes"), Ok(()));
        refused("its own name");
    });
}

/// TDD 33.7: what goes wrong with the folder itself is said, and nothing moves.
#[gtktest::test]
fn a_session_with_nowhere_to_go_is_refused() {
    rig("rebind.nowhere", |rig| {
        std::fs::write(rig.home.join("instances"), "a file").unwrap();
        let before = tree(&rig.home);
        assert!(matches!(rig.save_as("Vet notes"), Err(Refused::Failed(_))));
        assert_eq!(tree(&rig.home), before);
        assert_eq!(sessions::current(), None);
    });
}

/// TDD 33.4: text typed while the reader is asked is taken along. Mutation: what is on disk
/// taken as it was when Save As began.
#[gtktest::test]
fn text_typed_during_the_question_goes_to_the_new_session() {
    rig("rebind.typing", |rig| {
        rig.closed("Vet notes");
        let tab = Rc::clone(&rig.tabs()[1]);
        let agreed = rig.save_as_asking("Vet notes", move |_| {
            tab.editor_buf.set_text("typed meanwhile");
            true
        });
        assert_eq!(agreed, Ok(()));
        assert_eq!(rig.unsaved(Some("Vet notes")), rig.typed());
        assert!(rig.typed().contains(&"typed meanwhile".to_owned()));
        assert!(rig.unsaved(None).is_empty());
    });
}

/// Do `act` when Save As reaches `step`.
fn at(step: Step, act: impl Fn() -> Result<(), String> + 'static) {
    HOOK.set(Some(Box::new(
        move |now| if now == step { act() } else { Ok(()) },
    )));
}

/// CAM, operations in flight, row 18. Mutation: not asked again after the waits.
#[gtktest::test]
fn a_quit_begun_during_the_question_calls_it_off() {
    rig("rebind.meanwhile", |rig| {
        rig.closed("Vet notes");
        let before = tree(&rig.home);
        let refused = rig.save_as_asking("Vet notes", |_| {
            crate::session::freeze_while(|| true);
            true
        });
        crate::session::thaw();
        assert!(matches!(refused, Err(Refused::NotNow(_))), "{refused:?}");
        assert_eq!(tree(&rig.home), before);
    });
}

/// One at a time. Mutation: a second one let in while the first asks.
#[gtktest::test]
fn a_second_save_as_during_the_question_is_refused() {
    use std::future::Future;
    use std::task::{Context, Poll, Waker};
    rig("rebind.second", |rig| {
        rig.closed("Vet notes");
        let second = Rc::new(RefCell::new(None));
        let (app, seen) = (rig.app.clone(), Rc::clone(&second));
        let first = rig.save_as_asking("Vet notes", move |_| {
            let mut next = Box::pin(become_session(&app, name("Second"), async |_| true));
            let mut context = Context::from_waker(Waker::noop());
            seen.replace(Some(next.as_mut().poll(&mut context)));
            true
        });
        let second = second.take();
        assert!(
            matches!(second, Some(Poll::Ready(Err(Refused::NotNow(_))))),
            "{second:?}"
        );
        assert_eq!(first, Ok(()));
    });
}

/// A copy that never finishes being written stops it. Mutation: gone on without it.
#[gtktest::test]
fn a_copy_still_being_written_stops_it() {
    rig("rebind.slow", |rig| {
        let (before, tab) = (tree(&rig.home), Rc::clone(&rig.tabs()[0]));
        tab.swap.in_flight.set(true);
        let refused = rig.save_as("Vet notes");
        tab.swap.in_flight.set(false);
        assert!(matches!(refused, Err(Refused::Failed(_))), "{refused:?}");
        assert_eq!(tree(&rig.home), before);
    });
}

/// TDD 33.5: a separate copy that borrows the session as it is being claimed has it.
/// Mutation: the loan looked for only before the name is claimed.
#[gtktest::test]
fn a_session_borrowed_as_it_is_claimed_is_open() {
    rig("rebind.lent", |rig| {
        rig.closed("Vet notes");
        let before = tree(&rig.home);
        let lent = sessions::lock::lent_lock_path(&rig.folder(Some("Vet notes")));
        let borrower = Rc::new(RefCell::new(None));
        let holds = Rc::clone(&borrower);
        at(Step::Claimed, move || {
            let file = std::fs::File::create(&lent).unwrap();
            file.try_lock().unwrap();
            holds.replace(Some(file));
            Ok(())
        });
        assert_eq!(rig.save_as("Vet notes"), Err(Refused::Open));
        assert!(borrower.borrow().is_some(), "the control");
        assert_eq!(tree(&rig.home), before);
    });
}

/// TDD 22.20: another copy's file of the same name is not written over. Mutation: not
/// looked for.
#[gtktest::test]
fn a_copy_in_the_way_is_not_overwritten() {
    rig("rebind.intheway", |rig| {
        let own = rig.tabs()[0].swap.on_disk.borrow().clone().unwrap();
        let theirs = rig
            .folder(Some("Vet notes"))
            .join("swap")
            .join(own.file_name().unwrap());
        let planted = theirs.clone();
        at(Step::Committed, move || {
            std::fs::create_dir_all(planted.parent().unwrap()).unwrap();
            std::fs::write(&planted, "theirs").map_err(|e| e.to_string())
        });
        let refused = rig.save_as("Vet notes");
        assert!(matches!(refused, Err(Refused::Failed(_))), "{refused:?}");
        assert_eq!(std::fs::read(&theirs).unwrap(), b"theirs");
        assert_eq!(rig.unsaved(None), rig.typed());
    });
}

/// TDD 33.7: a copy that can neither go back nor be written anew stays where it is, so that
/// the text is on disk somewhere, and goes once another is written. Mutations: removed first;
/// not tried again.
#[gtktest::test]
fn a_copy_that_cannot_be_put_back_is_not_lost() {
    rig("rebind.noway", |rig| {
        rig.closed("Vet notes");
        let swap = rig.home.join("swap");
        let blocked = swap.clone();
        at(Step::Moved, move || {
            std::fs::remove_dir(&blocked).unwrap();
            std::fs::write(&blocked, "in the way").unwrap();
            Err("the log cannot be opened".to_owned())
        });
        let refused = rig.save_as_asking("Vet notes", |_| true);
        HOOK.set(None);
        assert!(matches!(refused, Err(Refused::Failed(_))), "{refused:?}");
        let there = rig.unsaved(Some("Vet notes"));
        for text in rig.typed() {
            assert!(there.contains(&text), "{text:?} is only in memory");
        }
        assert!(there.contains(&"the closed one's".to_owned()));

        std::fs::remove_file(&swap).unwrap();
        rig.settle_writes();
        assert_eq!(rig.unsaved(None), rig.typed());
        assert_eq!(rig.unsaved(Some("Vet notes")), ["the closed one's"]);
    });
}

/// TDD 33.7: a copy that is gone when it is to go back is written anew, before the failure is
/// told. Mutations: not written; only started, on a worker.
#[gtktest::test]
fn a_copy_that_went_missing_is_written_anew_at_once() {
    rig("rebind.missing", |rig| {
        let there = rig.folder(Some("Vet notes")).join("swap");
        let (home, typed) = (rig.home.clone(), rig.typed());
        at(Step::Moved, move || {
            for copy in std::fs::read_dir(&there).unwrap() {
                std::fs::remove_file(copy.unwrap().path()).unwrap();
            }
            Err("the disk is full".to_owned())
        });
        // Looked at as soon as it is refused, with no turn of the main loop between.
        let seen = Rc::new(RefCell::new(None));
        let (app, to, on_disk) = (rig.app.clone(), name("Vet notes"), Rc::clone(&seen));
        glib::MainContext::default().spawn_local(async move {
            let refused = become_session(&app, to, async |_| true).await;
            on_disk.replace(Some((refused.is_err(), unsaved_in(&home))));
        });
        until(Clock::Worker, "the refusal", || seen.borrow().is_some());
        assert_eq!(seen.take(), Some((true, typed)));
    });
}

/// TDD 33.7. Mutations: not written anew; left for the closed session to offer.
#[gtktest::test]
fn a_copy_that_cannot_be_put_back_is_written_anew() {
    rig("rebind.putback", |rig| {
        rig.closed("Vet notes");
        let own: Vec<PathBuf> = rig
            .tabs()
            .iter()
            .filter_map(|t| t.swap.on_disk.borrow().clone())
            .collect();
        assert_eq!(own.len(), 2, "precondition");
        let blocked = own.clone();
        at(Step::Moved, move || {
            blocked
                .iter()
                .for_each(|path| std::fs::create_dir(path).unwrap());
            Err("the disk is full".to_owned())
        });
        let refused = rig.save_as_asking("Vet notes", |_| true);
        own.iter()
            .for_each(|path| std::fs::remove_dir(path).unwrap());
        assert!(matches!(refused, Err(Refused::Failed(_))), "{refused:?}");
        rig.settle_writes();
        assert_eq!(rig.unsaved(None), rig.typed());
        assert_eq!(rig.unsaved(Some("Vet notes")), ["the closed one's"]);
    });
}

/// TDD 33.6. Mutation: the question asked before what a crash left is put in order.
#[gtktest::test]
fn unsaved_work_a_crash_left_set_aside_is_counted() {
    rig("rebind.unsettled", |rig| {
        rig.closed("Vet notes");
        let folder = rig.folder(Some("Vet notes"));
        let aside = folder.join("save-as.undo");
        std::fs::create_dir(&aside).unwrap();
        for part in ["session.toml", "ignored-words.toml", "swap"] {
            std::fs::rename(folder.join(part), aside.join(part)).unwrap();
        }
        let counted = Rc::new(Cell::new(None));
        let seen = Rc::clone(&counted);
        let refused = rig.save_as_asking("Vet notes", move |unsaved| {
            seen.set(Some(unsaved));
            false
        });
        assert_eq!(refused, Err(Refused::Declined));
        assert_eq!(counted.get(), Some(1));
        assert_eq!(rig.remembers(Some("Vet notes")), Some(3));
    });
}

/// TDD 33.8: whoever can open the everyday session finds it blank. Mutation: it is settled
/// after its lock is given up.
#[gtktest::test]
fn the_everyday_session_is_blank_before_anyone_can_open_it() {
    rig("rebind.blankfirst", |rig| {
        let home = rig.home.clone();
        let seen: Rc<RefCell<Vec<_>>> = Rc::default();
        let steps = Rc::clone(&seen);
        HOOK.set(Some(Box::new(move |step| {
            let is_free = !sessions::lock::is_open(&home).unwrap();
            let windows = windows_in(&home).unwrap_or(0);
            steps.borrow_mut().push((step, is_free, windows));
            Ok(())
        })));
        assert_eq!(rig.save_as("Vet notes"), Ok(()));
        HOOK.set(None);
        let seen = seen.take();
        assert!(seen.iter().any(|(_, is_free, _)| *is_free), "the control");
        assert!(
            seen.iter()
                .all(|(_, is_free, windows)| !is_free || *windows == 0),
            "{seen:?}"
        );
    });
}

/// TDD 33.4, 33.8. Mutations: a launch of the new name dropped; the Manager or the menu not
/// told; the everyday session's settings lost.
#[gtktest::test]
fn everything_that_goes_by_the_name_follows_it() {
    rig("rebind.follows", |rig| {
        managerlink::reset_for_test();
        crate::session::save(&Session {
            spell_language: Some("en_GB".into()),
            ..crate::window::open_session(&rig.app)
        });
        let manager = crate::app::update::gtk_integration_tests::Manager::listening();
        managerlink::join_unless_joined();
        until(Clock::Worker, "the control", || manager.joined().len() == 1);
        let menu = spellmenu::build();
        let launched = Rc::new(Cell::new(0));
        let seen = Rc::clone(&launched);
        rig.app.connect_activate(move |_| seen.set(seen.get() + 1));
        assert_eq!(rig.save_as("Vet notes"), Ok(()));
        until(Clock::Worker, "the Manager to be told", || {
            manager.joined().len() == 2
        });
        let named = sessions::messages::Who::Named(name("Vet notes"));
        assert_eq!(manager.joined()[1], named);
        until(Clock::Worker, "the menu", || {
            let row = menu.item_link(1, "section").unwrap();
            let words = row.item_link(0, "submenu").unwrap();
            let label = words.item_attribute_value(1, "label", None);
            label.and_then(|l| l.get::<String>()).as_deref() == Some("Vet notes _instance")
        });
        let everyday = std::fs::read_to_string(rig.home.join("session.toml")).unwrap();
        assert!(everyday.contains("en_GB"), "{everyday}");
        if !cfg!(target_os = "macos") {
            let id = sessions::name::app_id_for(crate::APP_ID, Some(&name("Vet notes")));
            let nothing = glib::Variant::tuple_from_iter([glib::VariantDict::new(None).end()]);
            let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).unwrap();
            bus.call(
                Some(&id),
                &format!("/{}", id.replace('.', "/")),
                "org.gtk.Application",
                "Activate",
                Some(&nothing),
                None,
                gio::DBusCallFlags::NONE,
                5000,
                gio::Cancellable::NONE,
                |_| {},
            );
            until(Clock::Worker, "the launch", || launched.get() == 1);
        }
        managerlink::reset_for_test();
    });
}
