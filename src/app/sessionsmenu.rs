//! The Sessions menu's commands (TDD 33.2, 33.3, 33.12): New, and Open with its list of
//! sessions. Save As… and Manage… are only named here ([`SAVE_AS`], [`MANAGE`]).
//!
//! All of them need the session Manager ([`apply`]).
//!
//! **The list is one `GMenu` for the application.** It is read off the main thread when a
//! window becomes active and when a menu of the bar takes the focus, and changed only
//! when what it lists has changed.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk::gio::{self, Menu, SimpleAction};
use gtk::prelude::*;
use gtk::{Application, ApplicationWindow};
use sessions::reach::{Reached, COME_FORWARD};
use sessions::SessionName;

use super::{managerlink, mnem, WELCOME};
use crate::window::{Departed, Departure};
use crate::winstate::ERROR_NOTICE_TIME;

pub(super) const NEW: &str = "session-new";
/// Opens the session its string target names, the everyday one when that is empty.
pub(super) const OPEN: &str = "session-open";
/// Never activated: the Open submenu row is greyed while it is off.
pub(super) const OPEN_SUBMENU: &str = "session-open-submenu";
pub(super) use super::sessionsaveas::SAVE_AS;
pub(super) use super::sessionsmanage::MANAGE;

/// How often New looks whether its questions have been answered.
const POLL_INTERVAL: Duration = Duration::from_millis(100);

/// How long a session chosen once counts as starting: choosing it again starts no second
/// copy. Bounded, so that one that never came up, or has closed again, can be chosen.
const STARTING_TIME: Duration = Duration::from_secs(10);

/// The New that is asking about unsaved changes, and the timer that follows it.
type Clearing = (Rc<Departure>, glib::SourceId);

thread_local! {
    static OPEN_LIST: Menu = Menu::new();
    /// What [`OPEN_LIST`] shows: each entry's target.
    static LISTED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static READING: Cell<bool> = const { Cell::new(false) };
    static READ_AGAIN: Cell<bool> = const { Cell::new(false) };
    static CLEARING: RefCell<Option<Clearing>> = const { RefCell::new(None) };
    /// The sessions started of late, and when.
    static STARTING: RefCell<Vec<(Option<SessionName>, Instant)>> =
        const { RefCell::new(Vec::new()) };
    static LAUNCHES: std::cell::OnceCell<gtk::gdk::AppLaunchContext> =
        const { std::cell::OnceCell::new() };
}

/// The submenu of Sessions ▸ Open, the same model in every window.
pub(super) fn open_list() -> Menu {
    OPEN_LIST.with(Menu::clone)
}

pub(super) fn add_actions(app: &Application) {
    add(app, NEW, None, |app, _| new_session(app));
    // The items of a submenu, so through the choke point that closes what GTK leaves open.
    let open = crate::window::nested_submenu_app_action(
        app,
        OPEN,
        Some(glib::VariantTy::STRING),
        |app, target| {
            let Some(target) = target.and_then(glib::Variant::str) else {
                return;
            };
            if let Some(name) = session_named(target) {
                go_to(app, name);
            }
        },
    );
    app.add_action(&open);
    add(app, OPEN_SUBMENU, None, |_, _| {});
    add(app, MANAGE, None, |app, _| {
        super::sessionsmanage::show_window(app)
    });
    // Asked for by another session's copy (`sessions::reach`), so it needs no Manager
    // here and is never turned off.
    add(app, COME_FORWARD, None, |app, _| come_forward(app));
    apply(app);
}

/// The session [`OPEN`]'s target names, `Some(None)` the everyday one; `None` for a
/// target that names no session.
fn session_named(target: &str) -> Option<Option<SessionName>> {
    if target.is_empty() {
        return Some(None);
    }
    SessionName::parse(target)
        .inspect_err(|e| log::warn!("not a session's name: {e}"))
        .ok()
        .map(Some)
}

fn add(
    app: &Application,
    name: &str,
    parameter: Option<&glib::VariantTy>,
    run: impl Fn(&Application, Option<&glib::Variant>) + 'static,
) {
    let action = SimpleAction::new(name, parameter);
    action.connect_activate(glib::clone!(
        #[weak]
        app,
        move |_, target| run(&app, target)
    ));
    app.add_action(&action);
}

/// Turn the session commands on or off. They need a Manager, so they are off in a copy
/// that depends on none (`--new-instance`, a guest) and in an editor that has gone on
/// without its own.
pub(super) fn apply(app: &impl IsA<gio::ActionMap>) {
    // A session held for an update has its commands off, and gets them back by itself.
    if crate::window::is_held_for_an_update() {
        return;
    }
    let available = managerlink::keeps_one() && !managerlink::is_over();
    let is_listing = LISTED.with_borrow(|listed| !listed.is_empty());
    let set = |name: &str, on: bool| {
        if let Some(action) = app.lookup_action(name).and_downcast::<SimpleAction>() {
            action.set_enabled(on);
        }
    };
    set(NEW, available);
    set(OPEN, available);
    set(OPEN_SUBMENU, available && is_listing);
    set(MANAGE, available);
    // Its own command says when it can be used; this only takes it away.
    if !available {
        set(SAVE_AS, false);
    }
}

/// Keep the list current as the application's windows come to the front.
pub(super) fn watch(app: &Application) {
    app.connect_active_window_notify(refresh);
    refresh(app);
}

/// Read the list again when one of `bar`'s menus takes the focus, which opening one does.
pub(crate) fn watch_menu_bar(window: &ApplicationWindow, bar: &gtk::PopoverMenuBar) {
    let was_inside = Cell::new(false);
    let bar = bar.downgrade();
    window.connect_notify_local(Some("focus-widget"), move |window, _| {
        let Some(bar) = bar.upgrade() else { return };
        let is_inside =
            gtk::prelude::GtkWindowExt::focus(window).is_some_and(|f| f.is_ancestor(&bar));
        if !was_inside.replace(is_inside) && is_inside {
            if let Some(app) = window.application() {
                refresh(&app);
            }
        }
    });
}

/// Read the sessions off the main thread, and show what is there.
pub(super) fn refresh(app: &Application) {
    apply(app);
    if READING.replace(true) {
        READ_AGAIN.set(true);
        return;
    }
    let folder = sessions::statehome::app_state_directory();
    let app = app.clone();
    glib::spawn_future_local(async move {
        // Without a state folder there is nothing saved to list.
        let listed = match folder {
            Some(folder) => crate::docio::list_sessions(folder).await,
            None => Ok(Vec::new()),
        };
        READING.set(false);
        match listed {
            Ok(stored) => show(stored.into_iter().map(|s| s.name).collect()),
            Err(e) => log::warn!("cannot list the sessions: {e}"),
        }
        apply(&app);
        if READ_AGAIN.take() {
            refresh(&app);
        }
    });
}

/// List every session but this one: the everyday session first, on its own, then those
/// with names.
fn show(named: Vec<SessionName>) {
    let current = sessions::current();
    let everyday = current.map(|_| String::new());
    let others: Vec<SessionName> = named
        .into_iter()
        .filter(|name| current.is_none_or(|current| current.key() != name.key()))
        .collect();
    let targets: Vec<String> = everyday
        .iter()
        .cloned()
        .chain(others.iter().map(|name| name.shown().to_owned()))
        .collect();
    if LISTED.with_borrow(|listed| *listed == targets) {
        return;
    }
    let entry = |label: &str, target: &str| {
        let item = gio::MenuItem::new(Some(label), None);
        item.set_action_and_target_value(Some(&format!("app.{OPEN}")), Some(&target.to_variant()));
        item
    };
    let section = Menu::new();
    if everyday.is_some() {
        section.append_item(&entry(&mnem("Everyday Session"), ""));
    }
    let names = Menu::new();
    for name in &others {
        let label = super::escape_mnemonic(name.shown());
        names.append_item(&entry(&label, name.shown()));
    }
    let list = open_list();
    list.remove_all();
    for section in [section, names] {
        if section.n_items() > 0 {
            list.append_section(None, &section);
        }
    }
    LISTED.set(targets);
}

/// Sessions ▸ New: the everyday session is cleared; a named one goes to the everyday one.
fn new_session(app: &Application) {
    if sessions::current().is_some() {
        go_to(app, None);
        return;
    }
    // An update that is asking would share this one's answers.
    if CLEARING.with_borrow(Option::is_some) || super::updateclose::is_asking() {
        return;
    }
    let timer = glib::timeout_add_local(
        POLL_INTERVAL,
        glib::clone!(
            #[weak]
            app,
            // Never `Break`: only what holds this source removes it, and removing one
            // that has ended panics.
            #[upgrade_or]
            glib::ControlFlow::Continue,
            move || {
                follow(&app);
                glib::ControlFlow::Continue
            }
        ),
    );
    // The windows there are now: one opened while this asks, by a launch say, stays.
    let departure = Departure::of(&document_windows(app));
    CLEARING.set(Some((Rc::new(departure), timer)));
    // Not from here: a menu is still handing over the command, and with nothing unsaved
    // its window closes at once (GTK4Rs/AP-30).
    glib::idle_add_local_once(glib::clone!(
        #[weak]
        app,
        move || follow(&app)
    ));
}

/// Give up a New that is still asking: what was discarded is unsaved work again, and no
/// window closes. For a quit, a system that is ending, and an update.
pub(crate) fn give_up_new() {
    if let Some((departure, timer)) = CLEARING.take() {
        timer.remove();
        drop(departure);
    }
}

fn document_windows(app: &Application) -> Vec<ApplicationWindow> {
    app.windows()
        .into_iter()
        .filter_map(|window| window.downcast().ok())
        .collect()
}

/// Whether a New that is asking is going to close `window`.
pub(crate) fn is_being_cleared_by_new(window: &ApplicationWindow) -> bool {
    CLEARING.with_borrow(|c| c.as_ref().is_some_and(|(d, _)| d.is_closing(window)))
}

fn follow(app: &Application) {
    let Some(departure) = CLEARING.with_borrow(|c| c.as_ref().map(|(d, _)| Rc::clone(d))) else {
        return;
    };
    // An update's questions come first.
    if crate::window::is_held_for_an_update() {
        give_up_new();
        return;
    }
    match departure.poll(app) {
        Departed::Asking => {}
        Departed::CalledOff => give_up_new(),
        Departed::Answered => {
            departure.done();
            give_up_new();
            leave_one_blank_window(app, &departure.windows());
        }
    }
}

/// Close the windows `asked`, nothing being left to ask, and leave a blank one with the
/// zoom and the chrome of the one in front.
fn leave_one_blank_window(app: &Application, asked: &[ApplicationWindow]) {
    let source = super::setup::front_window(app)
        .filter(|window| asked.contains(window))
        .or_else(|| asked.first().cloned());
    // First, so that the application is never without a window.
    let blank =
        crate::window::new_window_from_source(app, "Scribobulate", WELCOME, None, source.as_ref());
    for window in asked {
        window.close();
    }
    // Each close saved the windows still open, itself among them.
    crate::window::persist_all_windows_session(&blank);
    blank.present();
}

thread_local! {
    /// The right to the front that came with the request now being answered.
    static ASKED_WITH: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// The request about to be answered came with `right`; `None` once it has been.
pub(super) fn asked_with(right: Option<String>) {
    ASKED_WITH.set(right);
}

/// The question one of `app`'s windows is waiting on, which is what a reader brought here
/// has to see and answer (TDD 33.11a, 33.11b): it may be over another window than the one
/// last used.
fn question_over(app: &Application) -> Option<gtk::Window> {
    let toplevels = gtk::Window::toplevels();
    (0..toplevels.n_items())
        .filter_map(|at| toplevels.item(at).and_downcast::<gtk::Window>())
        .rfind(|one| {
            let over = one.transient_for().and_then(|over| over.application());
            one.is_visible() && one.is_modal() && over.as_ref() == Some(app.upcast_ref())
        })
}

/// Bring this session forward, as another session asked.
fn come_forward(app: &Application) {
    let question = question_over(app);
    let asking = question.as_ref().and_then(|question| {
        let over = question.transient_for()?;
        over.downcast::<ApplicationWindow>().ok()
    });
    if let Some(window) = asking.or_else(|| super::setup::front_window(app)) {
        window.present();
        crate::platform::raise_for_second_launch(&window);
        // The question has the keyboard, not the window it is over.
        let wanted = question.unwrap_or_else(|| window.upcast());
        wanted.present();
        ASKED_WITH.with_borrow(|right| {
            gtkbase::front::ask_for_the_front(&wanted, right.as_deref());
        });
    }
}

/// Bring the session `name` forward, or start it. What fails is told to the reader in the
/// window the choice was made in.
fn go_to(app: &Application, name: Option<SessionName>) {
    let chosen_in = super::setup::front_window(app).map(|window| window.downgrade());
    // A process registered for itself alone has no connection of its own.
    let bus = app
        .dbus_connection()
        .or_else(|| gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).ok());
    let (base, right) = (base_id(), right_to_the_front());
    let hold = app.hold();
    let app = app.clone();
    glib::spawn_future_local(async move {
        let reached = sessions::reach::come_forward(bus, base, name.clone(), right.clone()).await;
        let called = called(name.as_ref());
        // Chosen again while it starts: it is not there to be told yet, and one start is
        // on its way.
        if !matches!(reached, Reached::Told(_)) && is_starting(name.as_ref()) {
            // Nobody will say that it has started: the desktop would go on waiting.
            launch_failed(right);
            return;
        }
        match reached {
            Reached::Told(pid) => {
                no_longer_starting(name.as_ref());
                if let Some(pid) = pid {
                    crate::platform::give_the_front_to(pid);
                }
            }
            Reached::NotRunning => {
                let notice = format!("{called} could not be started");
                STARTING.with_borrow_mut(|all| all.push((name.clone(), Instant::now())));
                let failed = name.clone();
                start(name.as_ref(), right.clone().as_deref(), move || {
                    let _hold = hold;
                    launch_failed(right);
                    no_longer_starting(failed.as_ref());
                    tell(&app, chosen_in.as_ref(), &notice);
                });
            }
            Reached::Silent => {
                launch_failed(right);
                let notice = format!("{called} did not come forward");
                tell(&app, chosen_in.as_ref(), &notice);
            }
        }
    });
}

fn is_starting(name: Option<&SessionName>) -> bool {
    STARTING.with_borrow_mut(|all| {
        all.retain(|(_, since)| since.elapsed() < STARTING_TIME);
        all.iter().any(|(one, _)| one.as_ref() == name)
    })
}

fn no_longer_starting(name: Option<&SessionName>) {
    STARTING.with_borrow_mut(|all| all.retain(|(one, _)| one.as_ref() != name));
}

/// The session `name`, as a sentence begins with it.
fn called(name: Option<&SessionName>) -> String {
    name.map_or_else(
        || "The everyday session".to_owned(),
        |name| format!("\u{201c}{}\u{201d}", name.shown()),
    )
}

/// Say `notice` for a while in the status bar of `chosen_in`, or of the window in front
/// when that one has closed.
fn tell(app: &Application, chosen_in: Option<&glib::WeakRef<ApplicationWindow>>, notice: &str) {
    let window = chosen_in
        .and_then(glib::WeakRef::upgrade)
        .filter(|window| window.application().is_some())
        .or_else(|| super::setup::front_window(app));
    if let Some(chrome) = window.and_then(|window| crate::winstate::chrome(&window)) {
        chrome.push_timed_notice(notice, ERROR_NOTICE_TIME);
    }
}

/// Say `notice` for a while in the status bar of the window in front.
pub(super) fn notify(app: &Application, notice: &str) {
    tell(app, None, notice);
}

/// Nothing will come to the front by `right` after all: the desktop would go on waiting.
pub(super) fn launch_failed(right: Option<String>) {
    if let (Some(right), Some(launches)) = (right, launches()) {
        launches.launch_failed(&right);
    }
}

/// What every launch of this application is announced through.
fn launches() -> Option<gtk::gdk::AppLaunchContext> {
    let display = gtk::gdk::Display::default()?;
    Some(LAUNCHES.with(|context| context.get_or_init(|| display.app_launch_context()).clone()))
}

/// What lets another process of the application come to the front, where the display
/// gives such a thing (X11 and Wayland).
pub(super) fn right_to_the_front() -> Option<String> {
    let program = gio::AppInfo::create_from_commandline(
        "scribobulate",
        None,
        gio::AppInfoCreateFlags::SUPPORTS_STARTUP_NOTIFICATION,
    )
    .ok()?;
    launches()?
        .startup_notify_id(Some(&program), &[])
        .map(Into::into)
}

/// Start an editor on the session `name`, as a launch of its own with the `right` to come
/// to the front. `not_started` runs if it cannot be.
fn start(name: Option<&SessionName>, right: Option<&str>, not_started: impl FnOnce() + 'static) {
    let name = name.map(SessionName::shown);
    // A test's "editor" would be the test program itself.
    #[cfg(all(test, feature = "gtk-integration-tests"))]
    testing::start(name, right, not_started);
    #[cfg(not(all(test, feature = "gtk-integration-tests")))]
    match sessions::manager::this_program() {
        Ok(editor) => sessions::manager::start_session(editor, name, right, not_started),
        Err(e) => {
            log::warn!("cannot tell which program this is: {e}");
            not_started();
        }
    }
}

fn base_id() -> String {
    #[cfg(all(test, feature = "gtk-integration-tests"))]
    return testing::base_id();
    #[cfg(not(all(test, feature = "gtk-integration-tests")))]
    crate::APP_ID.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(raw: &str) -> SessionName {
        SessionName::parse(raw).unwrap()
    }

    /// What the Open submenu holds: each section's labels and targets.
    fn listed() -> Vec<Vec<(String, String)>> {
        let list = open_list();
        let text = |menu: &gio::MenuModel, i, attribute| {
            menu.item_attribute_value(i, attribute, None)
                .and_then(|value| value.get::<String>())
                .unwrap()
        };
        (0..list.n_items())
            .map(|i| {
                let section = list.item_link(i, "section").unwrap();
                (0..section.n_items())
                    .map(|i| (text(&section, i, "label"), text(&section, i, "target")))
                    .collect()
            })
            .collect()
    }

    /// TDD 33.3: every session but this one is listed, the everyday one first and on its
    /// own, a name's underscore shown as typed. Mutations: this session listed; the
    /// everyday one offered to itself; the underscore taken as an access key.
    #[test]
    fn the_list_offers_every_session_but_this_one() {
        let named = || vec![name("Vet_notes"), name("Second")];
        let row = |label: &str, target: &str| (label.to_owned(), target.to_owned());

        show(named());
        assert_eq!(
            listed(),
            [[row("Vet__notes", "Vet_notes"), row("Second", "Second")]]
        );

        sessions::current::testing::as_session("second", || {
            show(named());
            let listed = listed();
            assert_eq!(listed[0], [row(&mnem("Everyday Session"), "")]);
            assert_eq!(listed[1], [row("Vet__notes", "Vet_notes")]);

            // The same sessions again leave the menu as it is.
            open_list().remove_all();
            show(named());
            assert_eq!(open_list().n_items(), 0);
            show(Vec::new());
            assert_eq!(open_list().n_items(), 1);
        });
    }

    /// TDD 33.3. Mutations: the empty target read as a name; a bad one as the everyday
    /// session.
    #[test]
    fn an_opens_target_names_a_session() {
        assert_eq!(session_named(""), Some(None));
        assert_eq!(session_named("Vet notes"), Some(Some(name("Vet notes"))));
        assert_eq!(session_named("a/b"), None);
    }

    /// TDD 33.2, 33.3, 33.12: the commands need a Manager, the list's row something to list,
    /// and Save As is only ever taken away here. Mutations: the row left on with nothing
    /// listed; Save As turned back on.
    #[test]
    fn the_commands_follow_whether_a_manager_is_kept() {
        let group = gio::SimpleActionGroup::new();
        for command in [NEW, OPEN, OPEN_SUBMENU, MANAGE, SAVE_AS] {
            group.add_action(&SimpleAction::new(command, None));
        }
        let on = || {
            [NEW, OPEN, OPEN_SUBMENU, MANAGE, SAVE_AS].map(|command| {
                group
                    .lookup_action(command)
                    .is_some_and(|action| action.is_enabled())
            })
        };
        apply(&group);
        assert_eq!(on(), [true, true, false, true, true], "nothing listed");
        show(vec![name("Second")]);
        apply(&group);
        assert_eq!(on(), [true; 5]);
        managerlink::this_is_a_separate_copy();
        apply(&group);
        managerlink::reset_for_test();
        assert_eq!(on(), [false; 5]);
    }

    /// Choosing a session again while it starts starts no second copy, for so long only.
    /// Mutations: never forgotten; one name's start taken for another's.
    #[test]
    fn a_session_counts_as_starting_for_a_while() {
        let (vet, second) = (name("Vet notes"), name("Second"));
        assert!(!is_starting(Some(&vet)));
        STARTING.with_borrow_mut(|all| all.push((Some(vet.clone()), Instant::now())));
        assert!(is_starting(Some(&vet)));
        assert!(!is_starting(Some(&second)) && !is_starting(None));
        no_longer_starting(Some(&second));
        assert!(is_starting(Some(&vet)));
        no_longer_starting(Some(&vet));
        assert!(!is_starting(Some(&vet)));

        let long_ago = Instant::now().checked_sub(STARTING_TIME);
        let long_ago = long_ago.expect("the clock has run that long");
        STARTING.with_borrow_mut(|all| all.push((None, long_ago)));
        assert!(!is_starting(None));
    }

    #[test]
    fn a_session_is_called_by_its_name() {
        assert_eq!(called(None), "The everyday session");
        assert_eq!(
            called(Some(&name("Vet notes"))),
            "\u{201c}Vet notes\u{201d}"
        );
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod testing;

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests;
