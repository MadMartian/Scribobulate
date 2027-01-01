//! The Manager's window: every session, which are open, and what can be done with them
//! (TDD 33.10, 33.11, 33.11a, 33.11b, 33.41).
//!
//! **What acts on the selected session stands beside the list; what closes the window stands
//! alone below.** Close Session ends a session, Done closes this window as Escape and the
//! title bar do, and nothing is called just "Close", which would say neither.
//!
//! **It is on the process's main thread, and the Manager is not.** GTK is started when the
//! window is first asked for, so a Manager nobody asks has none of its cost. The Manager
//! ([`Desk`]) hands over what it has to say and never waits; the window hands back what the
//! reader asks for ([`Order`]). A window that is held up holds up nobody.
//!
//! **The list is read from the disk**, by a thread of its own, whenever the Manager has seen
//! a session open, end or change, and when the window comes to the front. The window decides
//! nothing: what is refused, and why, is `managing.rs`'s and comes back as words.
//!
//! Opening a session is the window's own, as it is an editor's (`sessions::reach`): it
//! changes nothing.

mod ask;

use std::cell::{Cell, RefCell};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use gtk::prelude::*;
use gtk::{gio, glib};
use gtkbase::a11y;
use sessions::reach::Reached;
use sessions::{contents, lock, store, SessionName};

use crate::managing::Change;
use crate::resident::LOG_TARGET;
use crate::restart::Session;

/// What its windows are called, dialogs among them.
pub(crate) const TITLE: &str = "Scribobulate";
const EVERYDAY: &str = "Everyday Session";
const WIDTH: i32 = 600;
const HEIGHT: i32 = 420;
const GAP: i32 = 12;
const SMALL_GAP: i32 = 6;

/// What the reader, or the window by itself, tells the Manager.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Order {
    /// Whether the window that was asked for is there.
    Shown(bool),
    Closed,
    Change(Change),
    /// Give up waiting for a session to close.
    Stop,
}

/// The Manager's end: anything of it can be called from any thread, and returns at once.
#[derive(Clone)]
pub(crate) struct Desk {
    app_state: Arc<Path>,
    orders: Arc<dyn Fn(Order) + Send + Sync>,
}

impl Desk {
    pub(crate) fn new(app_state: &Path, orders: impl Fn(Order) + Send + Sync + 'static) -> Self {
        Self {
            app_state: Arc::from(app_state),
            orders: Arc::new(orders),
        }
    }

    /// Show the window, or bring it forward by `right`. [`Order::Shown`] answers. With
    /// `may_change` false it only lists sessions and brings them forward.
    pub(crate) fn show(&self, right: Option<String>, may_change: bool, typed: Vec<SessionName>) {
        let desk = self.clone();
        on_the_main_thread(move || {
            let is_there = has_gtk() && {
                let shown = SHOWN.with_borrow(Clone::clone);
                let shown = shown.unwrap_or_else(|| Shown::open(&desk, may_change));
                shown.typed.set(typed);
                shown.refresh();
                come_forward(&shown.window, right.as_deref());
                true
            };
            (desk.orders)(Order::Shown(is_there));
        });
    }

    /// What there is may be otherwise than it was. `typed` are the names of the sessions that
    /// are connected.
    pub(crate) fn refresh(&self, typed: Vec<SessionName>) {
        on_the_main_thread(|| {
            with_the_window(|shown| {
                shown.typed.set(typed);
                shown.refresh();
            });
        });
    }

    /// Show what is waited for, with a way to stop if it `can_stop`, or that nothing is.
    pub(crate) fn waiting(&self, what: Option<String>, can_stop: bool) {
        on_the_main_thread(move || with_the_window(|shown| shown.wait(what.as_deref(), can_stop)));
    }

    /// Bring `session` forward, which asks its reader something. The right to come to
    /// the front is the window's, where the reader has just been.
    pub(crate) fn bring_forward(&self, session: Session) {
        on_the_main_thread(move || with_the_window(|shown| shown.go_to(session, false)));
    }

    /// A change is over: say what came of it, and be ready for the next. `selects` is the
    /// session that is there now.
    pub(crate) fn over(&self, words: String, selects: Option<SessionName>) {
        on_the_main_thread(move || {
            with_the_window(|shown| {
                shown.is_working.set(false);
                if let Some(name) = selects {
                    shown.selected.set(Some(Some(name)));
                }
                shown.wait(None, false);
                shown.say(&words);
                shown.refresh();
            });
        });
    }
}

/// Run `work` on the main thread, soon. What goes wrong in it is the window's alone.
fn on_the_main_thread(work: impl FnOnce() + Send + 'static) {
    glib::MainContext::default().invoke(move || {
        if catch_unwind(AssertUnwindSafe(work)).is_err() {
            log::error!(target: LOG_TARGET, "the window: something went wrong in it");
        }
    });
}

/// Whether GTK runs, started now if it does not. It cannot without a display.
fn has_gtk() -> bool {
    if gtk::is_initialized() {
        return true;
    }
    // The desktop goes by these three for the icon and the name it groups the window under.
    // GTK takes this one, a window's class on X11, as it starts.
    glib::set_prgname(Some(crate::updating::APP_ID));
    #[cfg(target_os = "macos")]
    gtkbase::platform::mac::bundle::write_the_prepared_cache();
    if let Err(e) = gtk::init() {
        log::warn!(target: LOG_TARGET, "the window: cannot be shown: {e}");
        return false;
    }
    glib::set_application_name(TITLE);
    gtk::Window::set_default_icon_name(crate::updating::APP_ID);
    gtkbase::follow_the_desktop();
    #[cfg(target_os = "macos")]
    gtkbase::platform::mac::menubar::finish_launching();
    gtkbase::focusrelease::install();
    log::info!(target: LOG_TARGET, "the window: GTK started");
    true
}

/// Bring `window` to the front by `right`, which the desktop gave the editor that asked.
fn come_forward(window: &gtk::Window, right: Option<&str>) {
    if let Some(right) = right {
        window.set_startup_id(right);
    }
    window.present();
    gtkbase::front::ask_for_the_front(window, right);
    #[cfg(windows)]
    gtkbase::platform::win32::foreground::raise(window);
    #[cfg(target_os = "macos")]
    gtkbase::platform::mac::giveway::take_the_front_from(crate::updating::APP_ID.to_owned());
}

/// One session of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Listed {
    session: Session,
    is_open: bool,
}

impl Listed {
    fn title(&self) -> &str {
        called(&self.session)
    }
}

/// The session's name, or what the everyday one is called.
pub(crate) fn called(session: &Session) -> &str {
    session.as_ref().map_or(EVERYDAY, SessionName::shown)
}

/// The everyday session, then the others by name, which is as in `typed` for one that has
/// not written it yet. **Reads the disk**.
fn list(app_state: &Path, typed: &[SessionName]) -> std::io::Result<Vec<Listed>> {
    let everyday = Listed {
        session: None,
        is_open: lock::is_owned(app_state),
    };
    let as_typed = |name: SessionName| {
        let known = typed.iter().find(|one| one.key() == name.key());
        known.cloned().unwrap_or(name)
    };
    let named = store::list(app_state)?.into_iter().map(|one| Listed {
        is_open: one.open,
        session: Some(if one.open {
            as_typed(one.name)
        } else {
            one.name
        }),
    });
    Ok(std::iter::once(everyday).chain(named).collect())
}

thread_local! {
    static SHOWN: RefCell<Option<Rc<Shown>>> = const { RefCell::new(None) };
}

fn with_the_window(work: impl FnOnce(&Rc<Shown>)) {
    // Out of the cell first: what it does may close the window.
    if let Some(shown) = SHOWN.with_borrow(Clone::clone) {
        work(&shown);
    }
}

/// The window while it is open.
struct Shown {
    window: gtk::Window,
    rows: gtk::ListBox,
    open: gtk::Button,
    close: gtk::Button,
    add: gtk::Button,
    rename: gtk::Button,
    delete: gtk::Button,
    said: gtk::Label,
    stop: gtk::Button,
    done: gtk::Button,
    desk: Desk,
    may_change: bool,
    /// The names of the sessions that are connected.
    typed: RefCell<Vec<SessionName>>,
    /// What the rows show.
    listed: RefCell<Vec<Listed>>,
    /// The session whose row is selected, so that it stays so when the rows are made anew.
    selected: RefCell<Option<Session>>,
    /// A change is asked for and not over.
    is_working: Cell<bool>,
    is_reading: Cell<bool>,
    read_again: Cell<bool>,
}

trait SetCell<T> {
    fn set(&self, value: T);
}

impl<T> SetCell<T> for RefCell<T> {
    fn set(&self, value: T) {
        self.replace(value);
    }
}

fn button(label: &str, explained: &str) -> gtk::Button {
    let button = gtk::Button::with_mnemonic(label);
    a11y::name_with_tooltip(&button, &label.replace('_', ""), explained);
    button
}

impl Shown {
    fn open(desk: &Desk, may_change: bool) -> Rc<Self> {
        gtkbase::show_in_the_dock(true);
        let window = gtk::Window::builder()
            .title(TITLE)
            .default_width(WIDTH)
            .default_height(HEIGHT)
            .build();
        #[cfg(windows)]
        {
            gtkbase::platform::win32::caption::follow(&window);
            gtkbase::platform::win32::maximized::track_maximized_size(&window);
        }
        let heading = gtk::Label::new(Some("Sessions"));
        heading.add_css_class("title-4");
        heading.set_xalign(0.0);

        let rows = gtk::ListBox::new();
        rows.set_selection_mode(gtk::SelectionMode::Browse);
        // Return and a double click open; a click selects.
        rows.set_activate_on_single_click(false);
        a11y::name_field(&rows, "Sessions");
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .has_frame(true)
            .child(&rows)
            .build();

        let said = gtk::Label::new(None);
        said.set_xalign(0.0);
        said.set_wrap(true);
        said.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        said.set_hexpand(true);
        said.set_selectable(false);
        let stop = button("_Stop Waiting", "Leave the session open as it is");
        stop.set_visible(false);
        stop.set_valign(gtk::Align::Center);
        let status = gtk::Box::new(gtk::Orientation::Horizontal, GAP);
        status.append(&said);
        status.append(&stop);

        let open = button("_Open Session", "Open the session, or bring it forward");
        open.add_css_class("suggested-action");
        let close = button(
            "_Close Session",
            "Quit the session. Its windows close, and come back when it is next opened",
        );
        let add = button("_Add…", "Add a session with no documents");
        let rename = button("_Rename…", "Change the name of the session");
        let delete = button("_Delete…", "Delete the session, but none of its documents");
        // A column, so that every button is as wide as the widest.
        let changes = gtk::Box::new(gtk::Orientation::Vertical, SMALL_GAP);
        changes.set_margin_top(GAP);
        for button in [&add, &rename, &delete] {
            changes.append(button);
            button.set_visible(may_change);
        }
        let on_the_selected = gtk::Box::new(gtk::Orientation::Vertical, SMALL_GAP);
        on_the_selected.set_valign(gtk::Align::Start);
        on_the_selected.append(&open);
        on_the_selected.append(&close);
        on_the_selected.append(&changes);
        let middle = gtk::Box::new(gtk::Orientation::Horizontal, GAP);
        scrolled.set_hexpand(true);
        middle.append(&scrolled);
        middle.append(&on_the_selected);

        let done = button("Do_ne", "Close this window. Every session stays as it is");
        done.set_halign(gtk::Align::End);

        let all = gtk::Box::new(gtk::Orientation::Vertical, GAP);
        all.set_margin_top(GAP);
        all.set_margin_bottom(GAP);
        all.set_margin_start(GAP);
        all.set_margin_end(GAP);
        all.append(&heading);
        all.append(&middle);
        all.append(&status);
        all.append(&done);
        window.set_child(Some(&all));
        ask::close_on_escape(&window);
        gtkbase::close_by_the_usual_keys(&window);

        let shown = Rc::new(Self {
            window,
            rows,
            open,
            close,
            add,
            rename,
            delete,
            said,
            stop,
            done,
            desk: desk.clone(),
            may_change,
            typed: RefCell::new(Vec::new()),
            listed: RefCell::new(Vec::new()),
            selected: RefCell::new(None),
            is_working: Cell::new(false),
            is_reading: Cell::new(false),
            read_again: Cell::new(false),
        });
        if !may_change {
            shown.say(
                "Scribobulate runs as administrator, so here a session can only be brought \
                 forward with Open Session, or ended with Close Session. To add, rename or \
                 delete one, close every session and open Scribobulate as usual.",
            );
        }
        shown.connect();
        shown.apply();
        SHOWN.set(Some(Rc::clone(&shown)));
        shown
    }

    /// No closure here holds the window: each goes with it.
    fn connect(self: &Rc<Self>) {
        let on = |button: &gtk::Button, run: fn(&Rc<Self>)| {
            let shown = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(shown) = shown.upgrade() {
                    run(&shown);
                }
            });
        };
        on(&self.open, Self::open_selected);
        on(&self.close, Self::close_selected);
        // The way Escape and the title bar close it.
        on(&self.done, |shown| shown.window.close());
        on(&self.add, ask::new_name);
        on(&self.rename, ask::other_name);
        on(&self.delete, ask::delete);
        on(&self.stop, |shown| shown.order(Order::Stop));
        let shown = Rc::downgrade(self);
        self.rows.connect_row_selected(move |_, row| {
            let Some(shown) = shown.upgrade() else { return };
            // Also run as the rows are taken out, which chooses nothing.
            if let Some(listed) = row.and_then(|row| shown.of_the_row(row)) {
                shown.selected.set(Some(listed.session));
            }
            shown.apply();
        });
        let shown = Rc::downgrade(self);
        self.rows.connect_row_activated(move |_, _| {
            if let Some(shown) = shown.upgrade() {
                shown.open_selected();
            }
        });
        let shown = Rc::downgrade(self);
        self.window.connect_is_active_notify(move |window| {
            if let Some(shown) = shown.upgrade().filter(|_| window.is_active()) {
                shown.refresh();
            }
        });
        self.window.connect_close_request(|_| {
            // The last reference to it, so that nothing of it is left. Not in the middle of
            // its own signal.
            glib::idle_add_local_once(|| {
                if let Some(shown) = SHOWN.take() {
                    gtkbase::show_in_the_dock(false);
                    shown.order(Order::Closed);
                }
            });
            glib::Propagation::Proceed
        });
    }

    fn order(&self, order: Order) {
        (self.desk.orders)(order);
    }

    fn change(&self, change: Change) {
        self.is_working.set(true);
        self.say("");
        self.apply();
        // The session may have something to ask, and the keyboard is to be the question's.
        #[cfg(target_os = "macos")]
        if let Ok(editor) = std::ffi::CString::new(crate::updating::APP_ID) {
            gtkbase::platform::mac::giveway::give_way_to(&editor);
        }
        self.order(Order::Change(change));
    }

    fn of_the_row(&self, row: &gtk::ListBoxRow) -> Option<Listed> {
        let at = usize::try_from(row.index()).ok()?;
        self.listed.borrow().get(at).cloned()
    }

    fn chosen(&self) -> Option<Listed> {
        self.of_the_row(&self.rows.selected_row()?)
    }

    /// Which buttons can be used. The everyday session has no name to change, and is always
    /// there.
    ///
    /// A session can be closed while it is open, by a Manager that runs as administrator too:
    /// its editor does the closing.
    fn apply(&self) {
        let chosen = self.chosen();
        let is_named = chosen.as_ref().is_some_and(|one| one.session.is_some());
        let is_open = chosen.as_ref().is_some_and(|one| one.is_open);
        let is_free = !self.is_working.get();
        let may_change = self.may_change && is_free;
        let buttons = [
            (&self.open, chosen.is_some()),
            (&self.close, is_open && is_free),
            (&self.add, may_change),
            (&self.rename, may_change && is_named),
            (&self.delete, may_change && is_named),
        ];
        // A button that cannot be used gives the keyboard to the list, not to nobody. GTK
        // 4.24.1 does so itself (measured on macOS); this is for the GTKs that do not. The
        // window's own focus, which it keeps while another application is in front.
        let focus = GtkWindowExt::focus(&self.window);
        let is_lost = buttons
            .iter()
            .any(|(button, may)| !may && focus.as_ref() == Some(button.upcast_ref()));
        for (button, may) in buttons {
            button.set_sensitive(may);
        }
        if is_lost {
            if let Some(row) = self.rows.selected_row() {
                row.grab_focus();
            }
        }
    }

    fn say(&self, words: &str) {
        self.said.set_text(words);
    }

    fn wait(&self, what: Option<&str>, can_stop: bool) {
        if let Some(what) = what {
            self.is_working.set(true);
            self.say(what);
        }
        self.stop.set_visible(can_stop);
        self.apply();
    }

    /// Read the sessions on a thread of their own, and show what is there.
    fn refresh(self: &Rc<Self>) {
        if self.is_reading.replace(true) {
            self.read_again.set(true);
            return;
        }
        let app_state = Arc::clone(&self.desk.app_state);
        let typed = self.typed.borrow().clone();
        in_the_background(
            move || list(&app_state, &typed),
            |shown, listed| {
                shown.is_reading.set(false);
                match listed {
                    Some(Ok(listed)) => shown.show(listed),
                    Some(Err(e)) => shown.say(&format!("The sessions cannot be listed: {e}.")),
                    None => {}
                }
                if shown.read_again.take() {
                    shown.refresh();
                }
            },
        );
    }

    fn show(&self, listed: Vec<Listed>) {
        if *self.listed.borrow() == listed {
            // It may be another that is to be selected.
            self.select();
            return;
        }
        let had_focus = self.rows.focus_child().is_some();
        while let Some(row) = self.rows.row_at_index(0) {
            self.rows.remove(&row);
        }
        for one in &listed {
            self.rows.append(&row_of(one));
        }
        self.listed.set(listed);
        self.select();
        if had_focus {
            if let Some(row) = self.rows.selected_row() {
                row.grab_focus();
            }
        }
    }

    /// Select the row of the session that was, or the first until that is listed: this list
    /// may have been read before the session was made.
    fn select(&self) {
        let key = |session: &Session| session.as_ref().map(|name| name.key().to_owned());
        let wanted = self.selected.borrow().clone();
        let at = wanted.as_ref().map(key).and_then(|wanted| {
            let listed = self.listed.borrow();
            listed.iter().position(|one| key(&one.session) == wanted)
        });
        let row = i32::try_from(at.unwrap_or(0))
            .ok()
            .and_then(|at| self.rows.row_at_index(at));
        self.rows.select_row(row.as_ref());
        if wanted.is_some() {
            // Selecting the first row has made that the choice.
            self.selected.set(wanted);
        }
        self.apply();
    }

    /// Close the chosen session, as its Quit would.
    fn close_selected(self: &Rc<Self>) {
        if let Some(chosen) = self.chosen().filter(|one| one.is_open) {
            self.change(Change::Close(chosen.session));
        }
    }

    /// Bring the chosen session forward, or start it.
    fn open_selected(self: &Rc<Self>) {
        if let Some(chosen) = self.chosen() {
            self.go_to(chosen.session, true);
        }
    }

    /// Bring `session` forward. One the reader has `chosen` is started if it is not open, and
    /// what came of it is said.
    fn go_to(self: &Rc<Self>, session: Session, chosen: bool) {
        let right = launches().and_then(|(launches, program)| {
            let right = launches.startup_notify_id(Some(&program), &[])?;
            Some((launches, right.to_string()))
        });
        let shown = Rc::downgrade(self);
        let may_start = self.may_change;
        glib::spawn_future_local(async move {
            let bus = session_bus().await;
            let base = crate::updating::APP_ID.to_owned();
            let token = right.as_ref().map(|(_, right)| right.clone());
            let token_kept = token.clone();
            let reached = sessions::reach::come_forward(bus, base, session.clone(), token).await;
            // Where nothing is started for it, nobody will say that it has: the desktop
            // would go on waiting.
            let given_up = move || {
                if let Some((launches, right)) = right {
                    launches.launch_failed(&right);
                }
            };
            let say = move |words: String| {
                if let Some(shown) = shown.upgrade().filter(|_| chosen) {
                    // What a change waits for stays, unless there is something to say.
                    if !(words.is_empty() && shown.is_working.get()) {
                        shown.say(&words);
                    }
                }
            };
            let named = format!("“{}”", called(&session));
            match reached {
                Reached::Told(_pid) => {
                    #[cfg(target_os = "macos")]
                    if let Some(pid) = _pid {
                        gtkbase::platform::mac::giveway::the_front_to(pid);
                    }
                    say(String::new());
                }
                Reached::Silent => {
                    given_up();
                    say(format!("{named} did not come forward."));
                }
                Reached::NotRunning if !chosen => given_up(),
                Reached::NotRunning if !may_start => {
                    given_up();
                    say(format!(
                        "{named} is not open. Scribobulate runs as administrator, so it cannot \
                         be opened here."
                    ));
                }
                Reached::NotRunning => {
                    say(String::new());
                    start(&session, token_kept.as_deref(), move || {
                        given_up();
                        say(format!("{named} could not be started."));
                    });
                }
            }
        });
    }
}

/// Start an editor on `session`, with the `right` to come to the front. `not_started` runs
/// if it cannot be.
fn start(session: &Session, right: Option<&str>, not_started: impl FnOnce() + 'static) {
    let name = session.as_ref().map(SessionName::shown);
    match crate::resident::editor_program() {
        Ok(editor) => sessions::manager::start_session(&editor, name, right, not_started),
        Err(e) => {
            log::warn!(target: LOG_TARGET, "the window: cannot tell where the editor is: {e}");
            not_started();
        }
    }
}

/// The session bus, whose end is not to be this process's too.
async fn session_bus() -> Option<gio::DBusConnection> {
    let bus = gio::bus_get_future(gio::BusType::Session).await.ok()?;
    bus.set_exit_on_close(false);
    Some(bus)
}

/// What starting an editor is announced through, and as what.
fn launches() -> Option<(gtk::gdk::AppLaunchContext, gio::AppInfo)> {
    let program = gio::AppInfo::create_from_commandline(
        "scribobulate",
        None,
        gio::AppInfoCreateFlags::SUPPORTS_STARTUP_NOTIFICATION,
    )
    .ok()?;
    let display = gtk::gdk::Display::default()?;
    Some((display.app_launch_context(), program))
}

fn row_of(one: &Listed) -> gtk::ListBoxRow {
    let name = gtk::Label::new(Some(one.title()));
    name.set_xalign(0.0);
    name.set_hexpand(true);
    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
    let state = gtk::Label::new(one.is_open.then_some("Open"));
    state.add_css_class("dim-label");
    let line = gtk::Box::new(gtk::Orientation::Horizontal, GAP);
    line.set_margin_top(SMALL_GAP);
    line.set_margin_bottom(SMALL_GAP);
    line.set_margin_start(GAP);
    line.set_margin_end(GAP);
    line.append(&name);
    line.append(&state);
    let row = gtk::ListBoxRow::new();
    row.set_child(Some(&line));
    let spoken = if one.is_open { "open" } else { "closed" };
    a11y::name_field(&row, &format!("{}, {spoken}", one.title()));
    row
}

/// How many documents' unsaved work the closed session `name` holds. **Reads the disk**.
fn unsaved_in(app_state: &Path, name: &SessionName) -> usize {
    contents::unsaved_documents(&store::folder(app_state, name))
}

/// Run `work` on a thread of its own and `then` with what it gave, on this one, if the
/// window is still there. `None` where it could not be run.
fn in_the_background<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
    then: impl FnOnce(&Rc<Shown>, Option<T>) + Send + 'static,
) {
    let back = move |given: Option<T>| {
        on_the_main_thread(move || with_the_window(|shown| then(shown, given)));
    };
    let spawned = std::thread::Builder::new()
        .name("window".into())
        .spawn(move || back(catch_unwind(AssertUnwindSafe(work)).ok()));
    if let Err(e) = spawned {
        log::warn!(target: LOG_TARGET, "the window: cannot look at the sessions: {e}");
    }
}

/// Where the editor beside the program `manager` is.
pub(crate) fn beside(manager: &Path) -> PathBuf {
    manager.with_file_name(if cfg!(windows) {
        "scribobulate.exe"
    } else {
        "scribobulate"
    })
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
#[allow(dead_code)] // `window_suite.rs` runs them
pub(crate) mod tests;
