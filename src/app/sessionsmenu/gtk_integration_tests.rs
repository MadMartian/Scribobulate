//! TDD 33.2, 33.3 and 33.12: the Sessions commands, against a stand-in for another
//! session's copy, and with no editor really started. The stand-in is on the session bus,
//! and on macOS behind a lock and a socket of the test's own.

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;

use super::*;
use crate::testpump::{drain_for, until, Clock};
use crate::window::testkit::{test_app_suffixed, Teardown};
use crate::winstate::state;

/// A test's application with the Sessions commands, a state folder of its own, and an
/// application ID that only its stand-ins answer under.
fn with_app(name: &str, body: impl FnOnce(&Application, &Path)) {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = Teardown::new();
        managerlink::reset_for_test();
        let _reaching = testing::reach_under(&base(name), dir.path());
        testing::started();
        testing::refuse_starts(false);
        LISTED.take();
        STARTING.take();
        open_list().remove_all();
        let app = test_app_suffixed(&format!("sessions.{name}"));
        add_actions(&app);
        body(&app, dir.path());
        give_up_new();
        managerlink::reset_for_test();
    });
}

fn base(name: &str) -> String {
    format!("com.extollit.scribobulate.integrationtest.reach.{name}")
}

/// A running copy of the session `session`: how often it has been told to come forward.
struct Running {
    told: Rc<Cell<usize>>,
    #[cfg(target_os = "macos")]
    _listening: sessions::platform::mac::single_instance::Guard,
    _copy: gio::Application,
}

fn running(name: &str, session: Option<&str>) -> Running {
    let session = session.map(|s| SessionName::parse(s).unwrap());
    let id = sessions::name::app_id_for(&base(name), session.as_ref());
    let copy = gio::Application::new(Some(&id), gio::ApplicationFlags::empty());
    let told = Rc::new(Cell::new(0));
    let action = SimpleAction::new(COME_FORWARD, None);
    let count = Rc::clone(&told);
    action.connect_activate(move |_, _| count.set(count.get() + 1));
    copy.add_action(&action);
    copy.register(gio::Cancellable::NONE).unwrap();
    assert!(!copy.is_remote(), "{id} was already taken");
    Running {
        told,
        #[cfg(target_os = "macos")]
        _listening: {
            use sessions::platform::mac::single_instance::{testing, Served};
            let served = Served {
                told: |_, _| {},
                has_window: |_| true,
            };
            testing::run_as(&copy, session.as_ref(), served)
        },
        _copy: copy,
    }
}

/// A copy of the everyday session that runs and does not take a request, for as long as
/// what is returned lives: it has the name, and exports nothing under it.
#[cfg(not(target_os = "macos"))]
fn silent(name: &str) -> impl Drop {
    struct Owned(Option<gio::OwnerId>);
    impl Drop for Owned {
        fn drop(&mut self) {
            if let Some(owned) = self.0.take() {
                gio::bus_unown_name(owned);
            }
        }
    }
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).unwrap();
    let id = sessions::name::app_id_for(&base(name), None);
    let owned = gio::bus_own_name_on_connection(
        &bus,
        &id,
        gio::BusNameOwnerFlags::NONE,
        |_, _| {},
        |_, _| {},
    );
    let has_owner = || {
        bus.call_sync(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "NameHasOwner",
            Some(&(id.as_str(),).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            -1,
            gio::Cancellable::NONE,
        )
        .ok()
        .and_then(|reply| reply.get::<(bool,)>())
            == Some((true,))
    };
    until(Clock::Worker, "the name", has_owner);
    Owned(Some(owned))
}

/// See the other platforms' `silent`. macOS: a frozen copy, given up soon.
#[cfg(target_os = "macos")]
fn silent(_name: &str) -> impl Sized {
    use sessions::platform::mac::single_instance::testing::{answer_within, freeze_as};
    answer_within(std::time::Duration::from_millis(300));
    freeze_as(None)
}

/// A window on a document of `folder`, with an edit not saved.
fn edited(app: &Application, folder: &Path, name: &str) -> ApplicationWindow {
    let doc = folder.join(name);
    std::fs::write(&doc, "text\n").unwrap();
    let window = crate::window::new_window(app, "IT", "text\n", Some(&doc));
    state(&window).unwrap().editor_buf.set_text("edited\n");
    window
}

fn prompt_over(window: &ApplicationWindow) -> Option<gtk::MessageDialog> {
    let parent: &gtk::Window = window.upcast_ref();
    let toplevels = gtk::Window::toplevels();
    (0..toplevels.n_items())
        .filter_map(|i| toplevels.item(i))
        .filter_map(|o| o.downcast::<gtk::MessageDialog>().ok())
        .find(|d| d.is_modal() && d.transient_for().as_ref() == Some(parent))
}

/// Answer the question that comes up over one of `windows`, and say over which.
fn answer(windows: &[&ApplicationWindow], response: gtk::ResponseType) -> usize {
    until(Clock::Idle, "a question", || {
        windows.iter().any(|w| prompt_over(w).is_some())
    });
    let asked = windows
        .iter()
        .position(|w| prompt_over(w).is_some())
        .unwrap();
    prompt_over(windows[asked]).unwrap().response(response);
    asked
}

fn documents(app: &Application) -> Vec<ApplicationWindow> {
    app.windows()
        .into_iter()
        .filter_map(|w| w.downcast().ok())
        .collect()
}

fn awaits_an_answer(window: &ApplicationWindow) -> bool {
    crate::winstate::tabs_for_window(window)
        .iter()
        .any(|tab| tab.awaits_an_answer())
}

/// TDD 33.2. Mutations: New closes without asking; no blank window is opened; a window
/// asked about stays open; the session is not saved again, so that it still names one of
/// the closed windows.
#[gtktest::test]
fn new_in_the_everyday_session_asks_and_leaves_one_blank_window() {
    with_app("new", |app, folder| {
        let (one, two) = (edited(app, folder, "one.md"), edited(app, folder, "two.md"));
        app.activate_action(NEW, None);
        assert_eq!(documents(app).len(), 2, "nothing closes inside the command");
        let first = answer(&[&one, &two], gtk::ResponseType::Reject);
        let other = [&one, &two][1 - first];
        answer(&[other], gtk::ResponseType::Reject);
        until(Clock::Idle, "one window", || documents(app).len() == 1);
        let blank = documents(app).remove(0);
        assert!(blank != one && blank != two);
        let tab = state(&blank).unwrap();
        let shown = crate::saferizer::BufferText::of(&tab.editor_buf);
        assert_eq!(shown.as_str(), WELCOME);
        assert!(!awaits_an_answer(&blank));
        let saved = crate::session::load();
        assert_eq!(saved.windows.len(), 1);
        assert!(saved.windows[0].tabs.iter().all(|t| t.path.is_none()));
        assert_eq!(testing::started(), vec![]);
    });
}

/// TDD 33.2. Mutations: each window is closed as soon as it has been answered for; a
/// discard stays in force after the Cancel.
#[gtktest::test]
fn cancelling_a_question_of_new_changes_nothing() {
    with_app("newcancel", |app, folder| {
        let (one, two) = (edited(app, folder, "one.md"), edited(app, folder, "two.md"));
        app.activate_action(NEW, None);
        let first = answer(&[&one, &two], gtk::ResponseType::Reject);
        let other = [&one, &two][1 - first];
        answer(&[other], gtk::ResponseType::Cancel);
        drain_for(Clock::Idle, POLL_INTERVAL * 4);
        assert_eq!(documents(app).len(), 2);
        assert!(awaits_an_answer(&one) && awaits_an_answer(&two));
        assert!(prompt_over(&one).is_none() && prompt_over(&two).is_none());
        assert!(CLEARING.with_borrow(Option::is_none));
    });
}

/// An update's questions can begin while New is asking, and Cancel is still New's to
/// hear. Mutation: one departure under way at a time, the later one.
#[gtktest::test]
fn a_later_departure_does_not_take_the_cancel_of_new() {
    with_app("newtwo", |app, folder| {
        let window = edited(app, folder, "one.md");
        app.activate_action(NEW, None);
        until(Clock::Idle, "the question", || {
            prompt_over(&window).is_some()
        });
        let _update = Departure::new();
        answer(&[&window], gtk::ResponseType::Cancel);
        drain_for(Clock::Idle, POLL_INTERVAL * 4);
        assert!(prompt_over(&window).is_none(), "New asked again");
        assert!(CLEARING.with_borrow(Option::is_none));
    });
}

/// TDD 33.26: a quit while New is asking asks about everything again, what New was told to discard
/// included. Mutation: the quit leaves New as it is, and the window it was answered for
/// closes unasked.
#[gtktest::test]
fn a_quit_gives_up_new_and_asks_about_every_window() {
    with_app("newquit", |app, folder| {
        let (one, two) = (edited(app, folder, "one.md"), edited(app, folder, "two.md"));
        app.activate_action(NEW, None);
        let first = answer(&[&one, &two], gtk::ResponseType::Reject);
        let (answered, other) = ([&one, &two][first], [&one, &two][1 - first]);
        until(Clock::Idle, "the second question", || {
            prompt_over(other).is_some()
        });
        crate::window::quit_all_windows(app);
        assert!(CLEARING.with_borrow(Option::is_none));
        until(Clock::Idle, "the quit's question", || {
            prompt_over(answered).is_some()
        });
        for window in [answered, other] {
            prompt_over(window)
                .unwrap()
                .response(gtk::ResponseType::Cancel);
        }
        drain_for(Clock::Idle, POLL_INTERVAL * 2);
        assert_eq!(documents(app).len(), 2);
    });
}

/// TDD 33.3. Mutations: New in a named session clears it; the running everyday session is
/// started again, or not told.
#[gtktest::test]
fn new_in_a_named_session_brings_the_everyday_one_forward_and_clears_neither() {
    with_app("newnamed", |app, folder| {
        sessions::current::testing::as_session("Vet Notes", || {
            let window = edited(app, folder, "one.md");
            let everyday = running("newnamed", None);
            app.activate_action(NEW, None);
            until(Clock::Worker, "the request", || everyday.told.get() == 1);
            drain_for(Clock::Idle, POLL_INTERVAL * 3);
            assert_eq!(everyday.told.get(), 1);
            assert_eq!(testing::started(), vec![]);
            assert_eq!(documents(app), vec![window.clone()]);
            assert!(awaits_an_answer(&window) && prompt_over(&window).is_none());
        });
    });
}

/// TDD 33.3. Mutation: nothing is started when no copy answers.
#[gtktest::test]
fn new_in_a_named_session_starts_an_everyday_session_that_is_not_running() {
    with_app("newstart", |app, _| {
        sessions::current::testing::as_session("Vet Notes", || {
            app.activate_action(NEW, None);
            let mut started = Vec::new();
            until(Clock::Worker, "a start", || {
                started.extend(testing::started());
                !started.is_empty()
            });
            assert_eq!(started, vec![None]);
        });
    });
}

/// The session folder `name` under the test's state folder, with its name as typed.
fn stored(name: &str) {
    let parsed = SessionName::parse(name).unwrap();
    let app_state = sessions::statehome::app_state_directory().unwrap();
    let folder = sessions::store::folder(&app_state, &parsed);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("session.toml"), format!("name = {name:?}\n")).unwrap();
}

/// Each entry of the Open submenu, as label and target.
fn entries() -> Vec<(String, String)> {
    let list = open_list();
    let mut all = Vec::new();
    for i in 0..list.n_items() {
        let section = list.item_link(i, "section").unwrap();
        for j in 0..section.n_items() {
            let text = |name| {
                section
                    .item_attribute_value(j, name, None)
                    .and_then(|v| v.str().map(str::to_owned))
                    .unwrap()
            };
            all.push((text("label"), text("target")));
        }
    }
    all
}

fn pair(label: &str, target: &str) -> (String, String) {
    (label.to_owned(), target.to_owned())
}

/// TDD 33.12. Mutations: the names as their folders spell them; an `_` in a name taken as
/// an access key; the submenu left on with nothing to list, or never turned on.
#[gtktest::test]
fn open_lists_the_sessions_by_name_and_is_off_with_none() {
    with_app("list", |app, _| {
        refresh(app);
        drain_for(Clock::Worker, std::time::Duration::from_millis(300));
        assert_eq!(entries(), vec![]);
        assert!(!app.is_action_enabled(OPEN_SUBMENU));
        stored("Vet Notes");
        stored("Bird_Log");
        refresh(app);
        until(Clock::Worker, "the list", || entries().len() == 2);
        assert_eq!(
            entries(),
            vec![
                pair("Bird__Log", "Bird_Log"),
                pair("Vet Notes", "Vet Notes")
            ]
        );
        until(Clock::Idle, "the submenu", || {
            app.is_action_enabled(OPEN_SUBMENU)
        });
    });
}

/// TDD 33.25. Mutations: the running session is listed; the everyday one is missing.
#[gtktest::test]
fn a_named_session_lists_the_everyday_one_and_not_itself() {
    with_app("listnamed", |app, _| {
        stored("Vet Notes");
        stored("Bird Log");
        sessions::current::testing::as_session("Vet Notes", || {
            refresh(app);
            until(Clock::Worker, "the list", || entries().len() == 2);
            assert_eq!(
                entries(),
                vec![pair("_Everyday Session", ""), pair("Bird Log", "Bird Log")]
            );
        });
    });
}

/// TDD 33.12. Mutations: the choice starts another copy of a running session; the wrong
/// session is started.
#[gtktest::test]
fn choosing_a_session_starts_it_or_brings_it_forward() {
    with_app("choose", |app, _| {
        let vets = running("choose", Some("Vet Notes"));
        app.activate_action(OPEN, Some(&"Vet Notes".to_variant()));
        until(Clock::Worker, "the request", || vets.told.get() == 1);
        assert_eq!(testing::started(), vec![]);
        app.activate_action(OPEN, Some(&"Bird Log".to_variant()));
        let mut started = Vec::new();
        until(Clock::Worker, "a start", || {
            started.extend(testing::started());
            !started.is_empty()
        });
        assert_eq!(started, vec![Some("Bird Log".to_owned())]);
        assert_eq!(vets.told.get(), 1);
    });
}

/// TDD 33.40: a session that has to be started is given the launch's right to the front.
/// Mutations: none handed on; the launch given up before the start.
#[gtktest::test]
fn a_session_that_is_started_is_given_the_right_to_the_front() {
    with_app("startright", |app, _| {
        testing::right();
        let given_up = given_up_launches();
        app.activate_action(OPEN, Some(&"Bird Log".to_variant()));
        until(Clock::Worker, "a start", || !testing::started().is_empty());
        let right = testing::right();
        // macOS announces no launch.
        if cfg!(not(target_os = "macos")) {
            assert!(right.is_some(), "no right was handed on");
        }
        assert!(given_up.borrow().is_empty());
    });
}

/// What another session's request does here. Mutation: the action does nothing.
#[gtktest::test]
fn a_request_to_come_forward_shows_the_window() {
    with_app("forward", |app, folder| {
        let window = edited(app, folder, "one.md");
        window.set_visible(false);
        app.activate_action(COME_FORWARD, None);
        assert!(window.is_visible());
        assert_eq!(documents(app).len(), 1);
    });
}

/// TDD 33.40: what the application's `before_emit` and `after_emit` hold for an action, with
/// a request made over the bus as another process makes it. Mutations: the right not held
/// while the request is answered; still held after it.
#[cfg(target_os = "linux")]
#[gtktest::test]
fn the_right_a_request_brings_is_held_while_it_is_answered() {
    let id = "com.extollit.scribobulate.integrationtest.rightheld";
    let app = crate::app::ScribobulateApplication::new(id, gio::ApplicationFlags::empty());
    app.register(gio::Cancellable::NONE).unwrap();
    let seen: Rc<std::cell::RefCell<Vec<Option<String>>>> = Rc::default();
    let all = Rc::clone(&seen);
    let action = SimpleAction::new(COME_FORWARD, None);
    action.connect_activate(move |_, _| {
        all.borrow_mut()
            .push(super::ASKED_WITH.with_borrow(Clone::clone));
    });
    app.add_action(&action);
    let answered: Rc<Cell<bool>> = Rc::default();
    let done = Rc::clone(&answered);
    let bus = app.dbus_connection();
    glib::spawn_future_local(async move {
        sessions::reach::come_forward(bus, id.to_owned(), None, Some("right_TIME7".to_owned()))
            .await;
        done.set(true);
    });
    until(Clock::Worker, "the answer", || answered.get());
    assert_eq!(*seen.borrow(), vec![Some("right_TIME7".to_owned())]);
    assert_eq!(super::ASKED_WITH.with_borrow(Clone::clone), None);
    // Dropping a subclassed application that never ran panics (GTK4Rs/AP-438).
    std::mem::forget(app);
}

/// TDD 33.11b: a session that is asking is brought forward at its question. Mutations: any
/// window over another taken for one; one that is not shown taken.
#[gtktest::test]
fn a_session_that_is_asking_comes_forward_at_its_question() {
    with_app("question", |app, folder| {
        let window = edited(app, folder, "one.md");
        window.present();
        let other = gtk::Window::builder().transient_for(&window).build();
        other.present();
        assert_eq!(question_over(app), None);
        let question = gtk::Window::builder()
            .transient_for(&window)
            .modal(true)
            .build();
        assert_eq!(question_over(app), None);
        question.present();
        assert_eq!(question_over(app), Some(question.clone()));
        question.destroy();
        other.destroy();
    });
}

/// The menu of the bar taking the focus reads the list anew. Mutation: no watch on the
/// bar.
#[gtktest::test]
fn opening_a_menu_reads_the_list_again() {
    with_app("menuopen", |app, folder| {
        let window = edited(app, folder, "one.md");
        window.present();
        let bar = crate::winstate::chrome(&window).unwrap().menubar.clone();
        let Some(bar) = bar else {
            return; // macOS: the system's menu bar.
        };
        drain_for(Clock::Idle, std::time::Duration::from_millis(100));
        stored("Vet Notes");
        assert_eq!(entries(), vec![]);
        assert!(bar.first_child().unwrap().grab_focus());
        until(Clock::Worker, "the list", || entries().len() == 1);
    });
}

/// TDD 33.27: a separate copy depends on no Manager, so it has none of the commands. Mutation: they
/// are on in any copy.
#[gtktest::test]
fn a_separate_copy_has_no_session_commands() {
    with_app("separate", |app, _| {
        app.add_action(&SimpleAction::new(SAVE_AS, None));
        stored("Vet Notes");
        managerlink::this_is_a_separate_copy();
        refresh(app);
        until(Clock::Worker, "the list", || entries().len() == 1);
        for name in [NEW, OPEN, OPEN_SUBMENU, SAVE_AS] {
            assert!(!app.is_action_enabled(name), "{name}");
        }
        assert!(app.is_action_enabled(COME_FORWARD));
    });
}

/// TDD 33.18: an editor that goes on without its Manager turns the commands off. Mutations:
/// `update::without_a_manager` leaves them on; a later reading of the list turns them on.
#[gtktest::test]
fn an_editor_without_its_manager_has_no_session_commands() {
    use crate::app::update::gtk_integration_tests::{self as update, joined};
    use sessions::messages::{Notice as Told, Tell};
    joined("sessionsgone", |rig, manager| {
        let app = &rig.app;
        LISTED.take();
        open_list().remove_all();
        add_actions(app);
        app.add_action(&SimpleAction::new(SAVE_AS, None));
        stored("Vet Notes");
        refresh(app);
        until(Clock::Worker, "the list", || entries().len() == 1);
        until(Clock::Idle, "the commands", || {
            app.is_action_enabled(OPEN_SUBMENU)
        });
        manager.tells(Tell::Notice(Told::Available(update::NEW)));
        rig.shows("the Manager has spoken", |notice| notice.is_some());
        manager.drops_the_connection();
        until(Clock::Worker, "the Manager to be given up", || {
            !app.is_action_enabled(NEW)
        });
        for name in [OPEN, OPEN_SUBMENU, SAVE_AS] {
            assert!(!app.is_action_enabled(name), "{name}");
        }
        LISTED.take();
        refresh(app);
        until(Clock::Worker, "the list", || entries().len() == 1);
        assert!(!app.is_action_enabled(NEW));
    });
}

/// The launches given up as they were announced, from now on.
fn given_up_launches() -> Rc<std::cell::RefCell<Vec<String>>> {
    let given_up: Rc<std::cell::RefCell<Vec<String>>> = Rc::default();
    let all = Rc::clone(&given_up);
    launches()
        .unwrap()
        .connect_launch_failed(move |_, id| all.borrow_mut().push(id.to_owned()));
    given_up
}

/// The launch was announced and given up. macOS announces none.
fn assert_given_up(launches: &std::cell::RefCell<Vec<String>>) {
    if cfg!(not(target_os = "macos")) {
        assert_eq!(launches.borrow().len(), 1);
    }
}

fn status_holds(window: &ApplicationWindow, words: &str) -> bool {
    let chrome = crate::winstate::chrome(window).unwrap();
    let held = chrome.status.borrow().holds(words);
    held
}

/// TDD 33.28. Mutations: the failure only logged; said in a dialog; the launch announced
/// and never given up.
#[gtktest::test]
fn a_session_that_cannot_be_started_is_said_in_the_window_it_was_chosen_in() {
    with_app("nostart", |app, folder| {
        let window = edited(app, folder, "one.md");
        window.present();
        testing::refuse_starts(true);
        let given_up = given_up_launches();
        app.activate_action(OPEN, Some(&"Bird Log".to_variant()));
        until(Clock::Worker, "the notice", || {
            status_holds(&window, "\u{201c}Bird Log\u{201d} could not be started")
        });
        assert_given_up(&given_up);
        assert!(prompt_over(&window).is_none());
    });
}

/// TDD 33.28: a copy that holds the name and takes no request. Mutations: the silence only
/// logged; another copy started beside it; the launch never given up.
#[gtktest::test]
fn a_session_that_does_not_come_forward_is_said_in_the_status_bar() {
    with_app("silent", |app, folder| {
        let window = edited(app, folder, "one.md");
        window.present();
        let _silent = silent("silent");
        let given_up = given_up_launches();
        sessions::current::testing::as_session("Vet Notes", || {
            app.activate_action(NEW, None);
            until(Clock::Worker, "the notice", || {
                status_holds(&window, "The everyday session did not come forward")
            });
        });
        assert_eq!(testing::started(), vec![]);
        assert_given_up(&given_up);
    });
}

/// TDD 9.51: Open's items are a submenu's, so its action goes through the choke point
/// that closes what GTK leaves open on the bar. A menu of the bar, open when the action
/// is activated, stands in for that one.
///
/// Mutation: the action added as any other.
#[gtktest::test]
fn choosing_a_session_closes_what_is_left_open_on_the_menu_bar() {
    with_app("stray", |app, folder| {
        let window = edited(app, folder, "one.md");
        window.present();
        until(Clock::Frame, "the window to map", || window.is_mapped());
        let Some(bar) = crate::winstate::chrome(&window).unwrap().menubar.clone() else {
            if !cfg!(target_os = "macos") {
                panic!("an in-window menu bar off macOS");
            }
            println!("SKIPPED [9.51]: the menu bar is the system's");
            return;
        };
        let item = bar.first_child().unwrap();
        let menu = std::iter::successors(item.first_child(), |w| w.next_sibling())
            .find_map(|w| w.downcast::<gtk::Popover>().ok())
            .unwrap();
        menu.popup();
        until(Clock::Frame, "the menu to open", || menu.is_mapped());
        app.activate_action(OPEN, Some(&"Bird Log".to_variant()));
        until(Clock::Frame, "the menu to be closed", || !menu.is_mapped());
    });
}

/// TDD 8.20, 33.2. Mutation: New closes every window there is at its last answer.
#[gtktest::test]
fn a_file_opened_while_new_is_asking_stays_open() {
    with_app("newhanded", |app, folder| {
        let asked = edited(app, folder, "one.md");
        app.activate_action(NEW, None);
        until(Clock::Idle, "the question", || {
            prompt_over(&asked).is_some()
        });
        let handed = crate::window::new_window(app, "IT", "text\n", None);
        answer(&[&asked], gtk::ResponseType::Reject);
        until(Clock::Idle, "New to end", || asked.application().is_none());
        assert!(handed.application().is_some());
    });
}
/// TDD 33.2. Mutation: the blank window takes the fresh defaults.
#[gtktest::test]
fn the_blank_window_of_new_keeps_the_zoom_and_the_chrome() {
    with_app("newzoom", |app, _| {
        let window = crate::window::new_window(app, "IT", "text\n", None);
        crate::winstate::chrome(&window)
            .unwrap()
            .zoom_level
            .set(1.5);
        ActionGroupExt::change_action_state(&window, "show-statusbar", &false.to_variant());
        app.activate_action(NEW, None);
        until(Clock::Idle, "New to end", || window.application().is_none());
        let blank = documents(app).remove(0);
        assert_eq!(
            crate::winstate::chrome(&blank).unwrap().zoom_level.get(),
            1.5
        );
        assert!(!crate::window::read_window_chrome(&blank).show_statusbar);
    });
}
/// TDD 33.2, 7.4: Enter saves, as at any close. Mutation: Enter is Cancel.
#[gtktest::test]
fn enter_saves_when_new_asks() {
    with_app("newenter", |app, folder| {
        let window = edited(app, folder, "one.md");
        app.activate_action(NEW, None);
        until(Clock::Idle, "the question", || {
            prompt_over(&window).is_some()
        });
        let prompt = prompt_over(&window).unwrap();
        assert_eq!(
            prompt.default_widget(),
            prompt.widget_for_response(gtk::ResponseType::Accept)
        );
    });
}

/// TDD 33.12. Mutation: a session that is still starting is started again.
#[gtktest::test]
fn a_session_chosen_again_while_it_starts_is_started_once() {
    with_app("twice", |app, _| {
        let mut started = Vec::new();
        app.activate_action(OPEN, Some(&"Bird Log".to_variant()));
        until(Clock::Worker, "a start", || {
            started.extend(testing::started());
            !started.is_empty()
        });
        app.activate_action(OPEN, Some(&"Bird Log".to_variant()));
        drain_for(Clock::Worker, std::time::Duration::from_millis(500));
        started.extend(testing::started());
        assert_eq!(started, vec![Some("Bird Log".to_owned())]);
    });
}

/// TDD 33.28. Mutation: a session that is open, and that the bus does not know, is started.
#[gtktest::test]
fn no_copy_is_started_beside_one_that_only_its_lock_tells_of() {
    with_app("lockonly", |app, _| {
        stored("Vet Notes");
        let app_state = sessions::statehome::app_state_directory().unwrap();
        let name = SessionName::parse("Vet Notes").unwrap();
        let folder = sessions::store::folder(&app_state, &name);
        let _open = sessions::lock::SessionLock::claim(&folder)
            .unwrap()
            .unwrap();
        app.activate_action(OPEN, Some(&"Vet Notes".to_variant()));
        drain_for(Clock::Worker, std::time::Duration::from_millis(500));
        assert_eq!(testing::started(), vec![]);
    });
}
