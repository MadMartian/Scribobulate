use std::sync::Mutex;
use std::time::{Duration, Instant};

use sessions::alter;
use sessions::lock::SessionLock;
use tempfile::TempDir;

use super::*;

type Case = (&'static str, fn());

macro_rules! cases {
    ($($name:ident),* $(,)?) => { &[$((stringify!($name), $name as fn())),*] };
}

pub(crate) const CASES: &[Case] = cases![
    every_session_is_listed_by_name_and_whether_it_is_open,
    the_list_follows_and_keeps_what_was_chosen,
    every_control_has_a_name,
    adding_and_renaming_ask_for_a_name_that_can_be_used,
    deleting_asks_first,
    the_keyboard_belongs_to_the_question,
    a_wait_can_be_stopped_and_its_end_is_said,
    asked_for_again_it_is_the_same_window,
    a_manager_that_runs_as_administrator_only_lists,
    a_list_from_before_a_change_does_not_move_the_choice,
    the_desktop_can_tell_whose_window_it_is,
    closed_it_is_gone,
    the_usual_keys_close_it,
    what_goes_wrong_in_it_is_its_own,
    an_open_session_can_be_closed_and_a_closed_one_cannot,
    done_closes_the_window_and_no_session,
    escape_closes_the_window,
    the_keyboard_is_not_lost_when_close_session_goes_grey,
    what_acts_on_the_session_stands_apart_from_done,
];

fn name(raw: &str) -> SessionName {
    SessionName::parse(raw).unwrap()
}

/// Run the main loop until `held`.
#[track_caller]
fn pump(what: &str, mut held: impl FnMut() -> bool) {
    let context = glib::MainContext::default();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !held() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        if !context.iteration(false) {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

/// A window over a state folder of its own, and what it has told the Manager.
struct Rig {
    dir: TempDir,
    desk: Desk,
    orders: Arc<Mutex<Vec<Order>>>,
}

impl Rig {
    /// Over the closed sessions "work" and "Vet notes".
    fn new() -> Self {
        Self::with(true)
    }

    fn with(may_change: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        for one in ["work", "Vet notes"] {
            alter::create(dir.path(), &name(one)).unwrap();
        }
        let orders: Arc<Mutex<Vec<Order>>> = Arc::default();
        let told = Arc::clone(&orders);
        let desk = Desk::new(dir.path(), move |order| told.lock().unwrap().push(order));
        let rig = Self { dir, desk, orders };
        rig.desk.show(None, may_change, Vec::new());
        pump("the window", || {
            SHOWN.with_borrow(|shown| {
                shown.as_ref().is_some_and(|shown| {
                    shown.window.is_visible() && !shown.listed.borrow().is_empty()
                })
            })
        });
        assert_eq!(rig.orders(), [Order::Shown(true)]);
        rig
    }

    fn orders(&self) -> Vec<Order> {
        std::mem::take(&mut *self.orders.lock().unwrap())
    }

    fn claim(&self, raw: &str) -> SessionLock {
        let folder = store::folder(self.dir.path(), &name(raw));
        SessionLock::claim(&folder).unwrap().expect("nobody has it")
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        if std::thread::panicking() {
            return;
        }
        let shown = SHOWN.with_borrow(Clone::clone);
        if let Some(shown) = shown {
            shown.window.close();
            drop(shown);
            pump("the window to go", || SHOWN.with_borrow(Option::is_none));
        }
    }
}

fn shown() -> Rc<Shown> {
    SHOWN.with_borrow(Clone::clone).expect("the window is open")
}

/// Every widget under `root`, itself among them, but not GTK's own inside an entry.
fn all_under(root: &gtk::Widget) -> Vec<gtk::Widget> {
    let mut found = vec![root.clone()];
    if root.is::<gtk::Entry>() {
        return found;
    }
    let mut child = root.first_child();
    while let Some(one) = child {
        found.extend(all_under(&one));
        child = one.next_sibling();
    }
    found
}

/// What each row says, as "name" or "name: Open".
fn rows() -> Vec<String> {
    let shown = shown();
    let mut rows = Vec::new();
    while let Some(row) = i32::try_from(rows.len())
        .ok()
        .and_then(|at| shown.rows.row_at_index(at))
    {
        let labels = all_under(row.upcast_ref());
        let texts: Vec<String> = labels
            .iter()
            .filter_map(|one| one.downcast_ref::<gtk::Label>())
            .map(|label| label.text().to_string())
            .filter(|text| !text.is_empty())
            .collect();
        rows.push(texts.join(": "));
    }
    rows
}

fn choose(raw: Option<&str>) {
    let shown = shown();
    let wanted = raw.unwrap_or(EVERYDAY);
    let at = shown
        .listed
        .borrow()
        .iter()
        .position(|one| one.title() == wanted)
        .expect("it is listed");
    let row = shown.rows.row_at_index(i32::try_from(at).unwrap());
    shown.rows.select_row(row.as_ref());
}

/// The dialog over the window, once it is there.
fn dialog() -> gtk::Window {
    let find = || {
        gtk::Window::list_toplevels()
            .into_iter()
            .filter_map(|one| one.downcast::<gtk::Window>().ok())
            .find(|one| one.is_visible() && one.transient_for().is_some())
    };
    pump("the dialog", || find().is_some());
    find().unwrap()
}

fn no_dialog() {
    pump("the dialog to go", || {
        !gtk::Window::list_toplevels()
            .iter()
            .filter_map(|one| one.downcast_ref::<gtk::Window>())
            .any(|one| one.is_visible() && one.transient_for().is_some())
    });
}

fn button_of(window: &gtk::Window, label: &str) -> gtk::Button {
    all_under(window.upcast_ref())
        .into_iter()
        .filter_map(|one| one.downcast::<gtk::Button>().ok())
        .find(|button| button.label().is_some_and(|text| text == label))
        .unwrap_or_else(|| panic!("a button {label}"))
}

/// TDD 33.10. Mutations: a name in small letters; one left out; open ones not marked; the
/// everyday session last, or changeable.
fn every_session_is_listed_by_name_and_whether_it_is_open() {
    let rig = Rig::new();
    let _open = rig.claim("Vet notes");
    rig.desk.refresh(Vec::new());
    let listed = [EVERYDAY, "Vet notes: Open", "work"];
    pump("the rows", || rows() == listed);
    // One that has saved nothing yet, whose folder has its name in small letters.
    let _new = rig.claim("Bird Log");
    let folder = store::folder(rig.dir.path(), &name("Bird Log"));
    std::fs::write(folder.join("scribobulate.log"), "").unwrap();
    rig.desk.refresh(vec![name("Bird Log")]);
    pump("its name as typed", || {
        rows().contains(&"Bird Log: Open".to_owned())
    });
    let shown = shown();
    assert_eq!(shown.window.title().as_deref(), Some("Scribobulate"));
    let may =
        || [&shown.open, &shown.add, &shown.rename, &shown.delete].map(WidgetExt::is_sensitive);
    choose(None);
    assert_eq!(may(), [true, true, false, false]);
    choose(Some("work"));
    assert_eq!(may(), [true; 4]);
}

/// TDD 33.10. Mutations: the rows not made anew; the choice lost, or moved to another.
fn the_list_follows_and_keeps_what_was_chosen() {
    let rig = Rig::new();
    choose(Some("work"));
    alter::create(rig.dir.path(), &name("Aviary")).unwrap();
    rig.desk.refresh(Vec::new());
    // The window's first list may be read while the session is being added, and shows it open:
    // that takes its lock. The one after it does not.
    let listed = [EVERYDAY, "Aviary", "Vet notes", "work"];
    pump("the new row", || rows() == listed);
    let chosen = || shown().chosen().map(|one| one.title().to_owned());
    assert_eq!(chosen().as_deref(), Some("work"));
    alter::rename(rig.dir.path(), &name("work"), &name("Zoo")).unwrap();
    rig.desk.over("done".into(), Some(name("Zoo")));
    pump("the renamed row", || rows().contains(&"Zoo".to_owned()));
    assert_eq!(chosen().as_deref(), Some("Zoo"), "the reader's own");
}

/// TDD 33.10. Mutations: a button, the list, a row or a field without a name.
fn every_control_has_a_name() {
    let _rig = Rig::new();
    let looked_at = |window: &gtk::Window| {
        let controls: Vec<gtk::Widget> = all_under(window.upcast_ref())
            .into_iter()
            .filter(|one| {
                one.is::<gtk::Button>()
                    || one.is::<gtk::Entry>()
                    || one.is::<gtk::ListBox>()
                    || one.is::<gtk::ListBoxRow>()
            })
            // The window frame's own, where there is one, are GTK's to name.
            .filter(|one| one.ancestor(gtk::WindowControls::static_type()).is_none())
            .collect();
        // A button with words on it is named by them; GTK 4.24 sets no label property for
        // that (measured), where 4.6 did. One with only an icon needs a name of its own.
        let named = |one: &gtk::Widget| {
            gtkbase::a11y::has_name(one)
                || one
                    .downcast_ref::<gtk::Button>()
                    .and_then(gtk::Button::label)
                    .is_some_and(|label| !label.is_empty())
        };
        for one in &controls {
            assert!(named(one), "{one:?}");
        }
        controls.len()
    };
    let shown = shown();
    assert_eq!(looked_at(&shown.window), 11, "7 buttons, the list, 3 rows");
    shown.add.emit_clicked();
    let asking = dialog();
    assert_eq!(looked_at(&asking), 3);
    asking.close();
    no_dialog();
    choose(Some("work"));
    shown.delete.emit_clicked();
    let asking = dialog();
    assert_eq!(looked_at(&asking), 2);
    asking.close();
    no_dialog();
}

/// TDD 33.11. Mutations: a name in use let through; the reason not shown; the order without
/// the name it had; the present name refused in other capitals.
fn adding_and_renaming_ask_for_a_name_that_can_be_used() {
    let rig = Rig::new();
    let shown = shown();
    let field = |asking: &gtk::Window| {
        all_under(asking.upcast_ref())
            .into_iter()
            .find_map(|one| one.downcast::<gtk::Entry>().ok())
            .unwrap()
    };
    let says = |asking: &gtk::Window, what: &str| {
        all_under(asking.upcast_ref())
            .iter()
            .filter_map(|one| one.downcast_ref::<gtk::Label>())
            .any(|label| label.text().contains(what))
    };
    shown.add.emit_clicked();
    let asking = dialog();
    let add = button_of(&asking, "_Add");
    assert!(!add.is_sensitive(), "nothing is typed");
    field(&asking).set_text("WORK");
    assert!(!add.is_sensitive());
    assert!(says(&asking, "There is a session with that name."));
    field(&asking).set_text("Trip");
    assert!(add.is_sensitive());
    add.emit_clicked();
    no_dialog();
    assert_eq!(rig.orders(), [Order::Change(Change::Add(name("Trip")))]);
    assert!(!shown.add.is_sensitive(), "one at a time");
    assert!(shown.open.is_sensitive(), "opening is no change");

    rig.desk.over("“Trip” was added.".into(), None);
    pump("it to be ready again", || shown.add.is_sensitive());
    choose(Some("work"));
    shown.rename.emit_clicked();
    let asking = dialog();
    let rename = button_of(&asking, "_Rename");
    assert_eq!(field(&asking).text(), "work");
    assert!(!rename.is_sensitive());
    field(&asking).set_text("Vet notes");
    assert!(!rename.is_sensitive());
    field(&asking).set_text("Work");
    rename.emit_clicked();
    no_dialog();
    let (from, to) = (name("work"), name("Work"));
    assert_eq!(rig.orders(), [Order::Change(Change::Rename { from, to })]);
}

/// TDD 33.40, macOS: what is made the key window where one is asked for. Mutations: the window
/// under its question; a question that has gone; another window's question.
fn the_keyboard_belongs_to_the_question() {
    #[cfg(target_os = "macos")]
    {
        use gtkbase::platform::mac::giveway::question_over;
        let _rig = Rig::new();
        let shown = shown();
        assert_eq!(question_over(&shown.window), shown.window);
        choose(Some("work"));
        shown.delete.emit_clicked();
        let asking = dialog();
        assert_eq!(question_over(&shown.window), asking);
        assert_eq!(question_over(&asking), asking);
        let other = gtk::Window::new();
        assert_eq!(question_over(&other), other);
        other.destroy();
        asking.close();
        no_dialog();
        assert_eq!(question_over(&shown.window), shown.window);
    }
    #[cfg(not(target_os = "macos"))]
    println!("SKIPPED [TDD 33.40]: the key window is macOS's");
}

/// TDD 33.11. Mutations: deleted unasked; Cancel taken for yes; what is lost not told, or
/// not passed on.
fn deleting_asks_first() {
    let rig = Rig::new();
    let shown = shown();
    let folder = store::folder(rig.dir.path(), &name("work")).join("swap");
    std::fs::create_dir_all(&folder).unwrap();
    for one in ["one", "two"] {
        let file = sessions::swapfile::SwapHeader {
            doc_id: sessions::swapfile::DocId::generate(),
            path: None,
            untitled: true,
            baseline_digest: String::new(),
            on_disk: None,
            written_at: 1,
            owner_pid: 0,
            app_version: "1".into(),
        };
        let name = sessions::swapfile::swap_file_name(None, &file.doc_id);
        let bytes = sessions::swapfile::encode(&file, one).unwrap();
        std::fs::write(folder.join(name), bytes).unwrap();
    }
    choose(Some("work"));
    shown.delete.emit_clicked();
    let asking = dialog();
    let told: Vec<String> = all_under(asking.upcast_ref())
        .iter()
        .filter_map(|one| one.downcast_ref::<gtk::Label>())
        .map(|label| label.text().to_string())
        .collect();
    let told = told.join(" ");
    assert!(told.contains("Delete the session “work”?"), "{told}");
    assert!(told.contains("unsaved work in 2 documents"), "{told}");
    button_of(&asking, "_Cancel").emit_clicked();
    no_dialog();
    assert_eq!(rig.orders(), []);

    shown.delete.emit_clicked();
    button_of(&dialog(), "_Delete").emit_clicked();
    no_dialog();
    let (name, unsaved) = (name("work"), 2);
    assert_eq!(
        rig.orders(),
        [Order::Change(Change::Delete { name, unsaved })]
    );
}

/// TDD 33.11a. Mutations: no way to stop; the way left there afterwards; what came of it
/// not said.
fn a_wait_can_be_stopped_and_its_end_is_said() {
    let rig = Rig::new();
    let shown = shown();
    assert!(!shown.stop.is_visible());
    rig.desk
        .waiting(Some("Waiting for “work” to close…".into()), true);
    pump("the way to stop", || shown.stop.is_visible());
    assert!(shown.said.text().contains("Waiting"));
    assert!(!shown.add.is_sensitive());
    shown.stop.emit_clicked();
    assert_eq!(rig.orders(), [Order::Stop]);
    rig.desk
        .over("“work” was not deleted: it is still open.".into(), None);
    pump("its end", || shown.said.text().contains("not deleted"));
    assert!(!shown.stop.is_visible());
    assert!(shown.add.is_sensitive());
}

/// TDD 33.10. Mutation: another window for every time it is asked for.
fn asked_for_again_it_is_the_same_window() {
    let rig = Rig::new();
    let first = shown().window.clone();
    rig.desk.show(Some("a-token".into()), true, Vec::new());
    pump("the answer", || !rig.orders.lock().unwrap().is_empty());
    assert_eq!(rig.orders(), [Order::Shown(true)]);
    assert_eq!(shown().window, first);
}

/// TDD 33.36. Mutation: the buttons there all the same.
fn a_manager_that_runs_as_administrator_only_lists() {
    let _rig = Rig::with(false);
    let shown = shown();
    choose(Some("work"));
    for button in [&shown.add, &shown.rename, &shown.delete] {
        assert!(!button.is_visible());
    }
    assert!(shown.open.is_sensitive());
    assert!(shown.said.text().contains("runs as administrator"));
    assert!(
        shown.said.text().contains("Close Session"),
        "what it can do"
    );
    // Its editor closes it; this Manager writes nothing.
    let _open = _rig.claim("work");
    _rig.desk.refresh(Vec::new());
    pump("it open", || rows().contains(&"work: Open".to_owned()));
    assert!(shown.close.is_visible() && shown.close.is_sensitive());
}

/// TDD 33.10. Mutations: the Manager not told; the window kept.
fn closed_it_is_gone() {
    let rig = Rig::new();
    let (window, held) = {
        let shown = shown();
        (shown.window.downgrade(), Rc::downgrade(&shown))
    };
    window.upgrade().unwrap().close();
    pump("the Manager to be told", || {
        !rig.orders.lock().unwrap().is_empty()
    });
    assert_eq!(rig.orders(), [Order::Closed]);
    pump("all of it to go", || {
        window.upgrade().is_none() && held.upgrade().is_none()
    });
    // What comes late for it is nobody's.
    rig.desk.refresh(Vec::new());
    rig.desk.over("done".into(), None);
}

/// TDD 33.10: macOS, where nothing but the window answers the keys that the menu bar shows.
/// Mutations: the keys not given to the window; one of the two left out.
fn the_usual_keys_close_it() {
    if !cfg!(target_os = "macos") {
        println!("SKIPPED [TDD 33.10]: the window manager closes windows by keys here");
        return;
    }
    for key in ["<Meta>w", "<Meta>q"] {
        let rig = Rig::new();
        let window = shown().window.clone();
        let wanted = gtk::ShortcutTrigger::parse_string(key).unwrap().to_str();
        let shortcut = window
            .observe_controllers()
            .iter::<glib::Object>()
            .flatten()
            .filter_map(|one| one.downcast::<gtk::ShortcutController>().ok())
            .flat_map(|keys| keys.iter::<glib::Object>().flatten().collect::<Vec<_>>())
            .filter_map(|one| one.downcast::<gtk::Shortcut>().ok())
            .find(|one| one.trigger().is_some_and(|by| by.to_str() == wanted))
            .unwrap_or_else(|| panic!("{key} does nothing"));
        let action = shortcut.action().unwrap();
        assert!(action.activate(gtk::ShortcutActionFlags::empty(), &window, None));
        pump("the Manager to be told", || {
            !rig.orders.lock().unwrap().is_empty()
        });
        assert_eq!(rig.orders(), [Order::Closed], "{key}");
    }
}

/// Mutation: the panic not caught, which ends every session's Manager.
fn what_goes_wrong_in_it_is_its_own() {
    let rig = Rig::new();
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    on_the_main_thread(|| panic!("something in the window"));
    rig.desk.refresh(Vec::new());
    let shown = shown();
    alter::create(rig.dir.path(), &name("Trip")).unwrap();
    rig.desk.refresh(Vec::new());
    pump("it to go on", || shown.listed.borrow().len() == 4);
    std::panic::set_hook(hook);
}

/// TDD 33.10. Mutation: the choice given up because a list read before the change lacks it.
fn a_list_from_before_a_change_does_not_move_the_choice() {
    let rig = Rig::new();
    let shown = shown();
    choose(Some("work"));
    pump("the reading to end", || !shown.is_reading.get());
    let before = shown.listed.borrow().clone();
    // A read that is under way, whose list comes after the change.
    shown.is_reading.set(true);
    alter::create(rig.dir.path(), &name("Trip")).unwrap();
    rig.desk.over("done".into(), Some(name("Trip")));
    pump("its end", || shown.said.text() == "done");
    shown.is_reading.set(false);
    shown.show(before);
    shown.refresh();
    pump("the new row", || rows().contains(&"Trip".to_owned()));
    let chosen = shown.chosen().map(|one| one.title().to_owned());
    assert_eq!(chosen.as_deref(), Some("Trip"));
}

/// TDD 33.10. Mutation: the program name left as it is, which no launcher goes by.
fn the_desktop_can_tell_whose_window_it_is() {
    let _rig = Rig::new();
    assert_eq!(glib::prgname().as_deref(), Some(crate::updating::APP_ID));
}

/// TDD 33.11b. Mutations: Close Session for a closed session, or while a change is under way;
/// the order without the session; the everyday session left out.
fn an_open_session_can_be_closed_and_a_closed_one_cannot() {
    let rig = Rig::new();
    let shown = shown();
    choose(Some("work"));
    assert!(!shown.close.is_sensitive(), "it is closed");
    let _open = rig.claim("work");
    rig.desk.refresh(Vec::new());
    pump("it open", || rows().contains(&"work: Open".to_owned()));
    choose(Some("work"));
    assert!(shown.close.is_sensitive());
    assert!(shown.open.is_sensitive(), "brings it forward");
    shown.close.emit_clicked();
    let work = Some(name("work"));
    assert_eq!(rig.orders(), [Order::Change(Change::Close(work))]);
    assert!(!shown.close.is_sensitive(), "one at a time");
    rig.desk.over("“work” was closed.".into(), None);
    pump("it to be ready again", || shown.close.is_sensitive());

    let _everyday = SessionLock::claim(rig.dir.path()).unwrap().unwrap();
    rig.desk.refresh(Vec::new());
    pump("it open", || rows()[0] == format!("{EVERYDAY}: Open"));
    choose(None);
    assert!(shown.close.is_sensitive(), "the everyday session too");
    shown.close.emit_clicked();
    assert_eq!(rig.orders(), [Order::Change(Change::Close(None))]);
}

/// TDD 33.41. Mutations: Done closing a session, or nothing; Done with the accent.
fn done_closes_the_window_and_no_session() {
    let rig = Rig::new();
    let _open = rig.claim("work");
    rig.desk.refresh(Vec::new());
    pump("it open", || rows().contains(&"work: Open".to_owned()));
    choose(Some("work"));
    let (done, window) = {
        let shown = shown();
        (shown.done.clone(), shown.window.downgrade())
    };
    assert!(!done.has_css_class("suggested-action"));
    done.emit_clicked();
    pump("the Manager to be told", || {
        !rig.orders.lock().unwrap().is_empty()
    });
    assert_eq!(rig.orders(), [Order::Closed], "and no change");
    pump("it to go", || window.upgrade().is_none());
}

/// TDD 33.41. Mutations: Escape does nothing; any key closes the window.
fn escape_closes_the_window() {
    let rig = Rig::new();
    let window = shown().window.clone();
    let press = |key: gtk::gdk::Key| {
        window
            .observe_controllers()
            .iter::<glib::Object>()
            .flatten()
            .filter_map(|one| one.downcast::<gtk::EventControllerKey>().ok())
            .any(|keys| {
                let (code, held) = (0u32, gtk::gdk::ModifierType::empty());
                keys.emit_by_name::<bool>("key-pressed", &[&key, &code, &held])
            })
    };
    assert!(!press(gtk::gdk::Key::a));
    assert!(press(gtk::gdk::Key::Escape));
    pump("the Manager to be told", || {
        !rig.orders.lock().unwrap().is_empty()
    });
    assert_eq!(rig.orders(), [Order::Closed]);
}

/// TDD 33.11b. Mutation: the keyboard left with a button that cannot be used. On macOS GTK
/// 4.24.1 the mutation stays green: GTK moves the focus to the selected row itself
/// (measured), so the hand-back in `apply` is for the GTKs that do not.
fn the_keyboard_is_not_lost_when_close_session_goes_grey() {
    let rig = Rig::new();
    let _open = rig.claim("work");
    rig.desk.refresh(Vec::new());
    pump("it open", || rows().contains(&"work: Open".to_owned()));
    choose(Some("work"));
    let shown = shown();
    // The window's own focus: whether it is the active window is the desktop's to decide.
    let focus = || GtkWindowExt::focus(&shown.window);
    GtkWindowExt::set_focus(&shown.window, Some(&shown.close));
    assert_eq!(focus().as_ref(), Some(shown.close.upcast_ref()));
    shown.close.emit_clicked();
    assert!(!shown.close.is_sensitive());
    let row = shown.rows.selected_row().unwrap();
    assert_eq!(focus().as_ref(), Some(row.upcast_ref()));
}

/// TDD 33.41. Mutations: Done among the buttons for the session; a button called "Close"; a
/// mnemonic used twice.
fn what_acts_on_the_session_stands_apart_from_done() {
    let _rig = Rig::new();
    let shown = shown();
    let column = shown.open.parent().unwrap();
    assert_eq!(shown.close.parent().as_ref(), Some(&column));
    assert!(!shown.done.is_ancestor(&column));
    for button in [&shown.add, &shown.rename, &shown.delete] {
        assert!(button.is_ancestor(&column), "{:?}", button.label());
    }
    let labels: Vec<String> = all_under(shown.window.upcast_ref())
        .into_iter()
        .filter_map(|one| one.downcast::<gtk::Button>().ok())
        .filter_map(|button| ButtonExt::label(&button).map(|label| label.to_string()))
        .collect();
    assert!(
        labels.iter().all(|label| label.replace('_', "") != "Close"),
        "{labels:?}"
    );
    let keys: Vec<char> = labels
        .iter()
        .filter_map(|label| {
            label
                .split_once('_')
                .and_then(|(_, rest)| rest.chars().next())
        })
        .map(|key| key.to_ascii_lowercase())
        .collect();
    let mut unique = keys.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), keys.len(), "{labels:?}");
}
