//! This editor's connection to the session Manager (`sessions::messages`): joined once
//! the editor holds its session, and told when one of its windows comes to the front.
//!
//! **An editor that holds its session keeps one Manager.** It starts one and joins, for
//! [`JOIN_LIMIT`] at most. Once a Manager that has spoken to it is lost, or none is had in
//! that time, it goes on without one for the rest of its life, and `update.rs` turns off
//! what needed it.
//!
//! Nothing waits for it: joining and saying return at once, what the Manager says arrives
//! on GTK's main loop, and a Manager that takes nothing leaves the windows as they were.
//! A separate copy starts no Manager and depends on none: it joins for the time of a check
//! it was asked for, or of a version it skips.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk::prelude::*;
use sessions::messages::{Address, FromManager, Link, Say, Tell, Version, Who};

/// How long an editor tries for a Manager, from when one is first asked for.
const JOIN_LIMIT: Duration = Duration::from_secs(30);
/// A connection open for this long was not one turned away.
const LASTED: Duration = Duration::from_secs(1);
const TRY_EVERY: Duration = Duration::from_millis(250);
/// A Manager is asked for again after this many tries: one may end as another comes.
const TRIES_FOR_EACH_START: u32 = 20;

/// What the listener hears.
pub(super) enum Heard<'a> {
    From(&'a FromManager),
    /// No Manager for the rest of this process: the one it had has gone (`had_one`), or
    /// none was to be had within [`JOIN_LIMIT`].
    Over {
        had_one: bool,
    },
}

enum Connection {
    None,
    /// The timer of the next try.
    Waiting(#[cfg_attr(not(test), allow(dead_code))] glib::SourceId),
    Open(Link),
    /// A separate copy's, for one check.
    ForACheck(Link),
    /// This editor goes on without a Manager: none is joined any more.
    Over,
}

type Listener = Rc<dyn Fn(Heard)>;

thread_local! {
    static STATE: RefCell<Connection> = const { RefCell::new(Connection::None) };
    static LISTENER: RefCell<Option<Listener>> = const { RefCell::new(None) };
    /// Whether the Manager of this connection has said anything. One that has not may be
    /// ending, and has not taken this editor on.
    static TAKEN_ON: Cell<bool> = const { Cell::new(false) };
    /// When the wait for a Manager is given up.
    static DEADLINE: Cell<Option<Instant>> = const { Cell::new(None) };
    /// The connection under the name this session had, until the Manager has spoken on the one
    /// that took its place.
    static LEAVING: RefCell<Option<Link>> = const { RefCell::new(None) };
    /// Counts the connections. What an earlier one still brings is not heard.
    static LATEST: Cell<u64> = const { Cell::new(0) };
    static SEPARATE_COPY: Cell<bool> = const { Cell::new(false) };
    /// The session's lock is asked for and not had: without it no Manager is depended on.
    static AWAITS_THE_LOCK: Cell<bool> = const { Cell::new(false) };
    /// Why the last try to join failed.
    static LAST_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
    /// When the connection that is open was made.
    static OPENED: Cell<Option<Instant>> = const { Cell::new(None) };
    /// A line that is not understood has been logged for this connection.
    static REFUSED: Cell<bool> = const { Cell::new(false) };
    /// A separate copy's connections that still have a skipped version to be told of.
    static SKIPPING: RefCell<Vec<(Version, Link)>> = const { RefCell::new(Vec::new()) };
    #[cfg(test)]
    static STARTS: Cell<usize> = const { Cell::new(0) };
}

/// This process was started with `--new-instance`. `NON_UNIQUE` does not say so: an editor
/// that could reach no session bus carries it too, holds its session and keeps a connection.
pub(crate) fn this_is_a_separate_copy() {
    SEPARATE_COPY.set(true);
}

/// Have `listener` hear the Manager.
pub(super) fn listen(listener: impl Fn(Heard) + 'static) {
    LISTENER.set(Some(Rc::new(listener)));
}

/// Until [`start_manager_and_join`], which is run once the session's lock is had, this is
/// an editor that keeps no connection.
pub(crate) fn await_the_lock() {
    AWAITS_THE_LOCK.set(true);
}

/// Whether this is an editor that holds a session, and so keeps a connection.
pub(super) fn keeps_one() -> bool {
    !SEPARATE_COPY.get()
        && !AWAITS_THE_LOCK.get()
        && !crate::session::is_held_elsewhere()
        && !crate::session::lent::is_ours()
}

/// See that a Manager runs, and join it. For an editor that holds its session, as it
/// starts.
pub(crate) fn start_manager_and_join() {
    AWAITS_THE_LOCK.set(false);
    if keeps_one() {
        // A check out while the lock was awaited is asked again on joining.
        end_check();
        start_manager();
        join_unless_joined();
    }
}

fn start_manager() {
    #[cfg(test)]
    STARTS.set(STARTS.get() + 1);
    sessions::manager::start_when_idle();
    // Queued behind the start and as low, so that the time is not running while a held main
    // loop keeps the Manager from being started. A later start does not put it off.
    glib::idle_add_local_once(|| {
        DEADLINE.set(DEADLINE.get().or_else(|| Some(Instant::now() + JOIN_LIMIT)));
    });
}

/// Join the Manager, unless joined or about to be tried again.
pub(super) fn join_unless_joined() {
    if STATE.with_borrow(|connection| matches!(connection, Connection::None)) {
        join(1);
    }
}

/// Whether this process was started with `--new-instance`.
pub(super) fn is_a_separate_copy() -> bool {
    SEPARATE_COPY.get()
}

/// This process has become another session: be joined under that one's name, which the
/// Manager keeps for as long as a connection lasts. To the Manager the session of the old
/// name quits and another starts, which one of any version understands. When it does, the
/// Manager gives what the old one showed to the session last in front, so by then it must know
/// the new one and that it is in front: each connection is read by itself, and only an answer
/// on the new one tells how far that is.
pub(super) fn rejoin() {
    match STATE.replace(Connection::None) {
        Connection::Open(before) => {
            // The wait for a Manager starts anew: the first one's end is long past.
            DEADLINE.set(Some(Instant::now() + JOIN_LIMIT));
            // One still being left from the time before.
            leave();
            LEAVING.set(Some(before));
            join(1);
            say(&Say::Front);
        }
        // A try yet to come joins under the name of its own moment.
        other => STATE.set(other),
    }
}

/// Quit the session this process no longer is, for the Manager.
fn leave() {
    if let Some(before) = LEAVING.take() {
        if let Err(e) = before.say(&Say::Quitting) {
            log::debug!("cannot tell the session manager that a session is left: {e}");
        }
    }
}

/// Report each window of `app` that comes to the front.
pub(crate) fn watch_windows(app: &gtk::Application) {
    app.connect_window_added(|_, window| {
        window.connect_is_active_notify(|window| {
            if window.is_active() {
                say(&Say::Front);
            }
        });
    });
}

/// Join as a separate copy, for the time of one check. False when no Manager can be
/// reached; none is started.
pub(super) fn join_for_a_check() -> bool {
    match connect(Who::Separate, hear) {
        Ok(link) => {
            STATE.set(Connection::ForACheck(link));
            true
        }
        Err(e) => {
            log::debug!("cannot join the session manager: {e}");
            false
        }
    }
}

/// The check a separate copy joined for is over.
pub(super) fn end_check() {
    STATE.with_borrow_mut(|connection| {
        if matches!(connection, Connection::ForACheck(_)) {
            *connection = Connection::None;
        }
    });
}

/// Whether this editor goes on without a Manager for the rest of its life.
pub(super) fn is_over() -> bool {
    STATE.with_borrow(|connection| matches!(connection, Connection::Over))
}

pub(super) fn is_joined() -> bool {
    STATE.with_borrow(|connection| {
        matches!(connection, Connection::Open(_) | Connection::ForACheck(_))
    })
}

/// Forget any connection, between one test and the next.
#[cfg(test)]
pub(super) fn reset_for_test() {
    if let Connection::Waiting(timer) = STATE.replace(Connection::None) {
        timer.remove();
    }
    TAKEN_ON.set(false);
    LEAVING.take();
    DEADLINE.set(None);
    OPENED.set(None);
    LAST_ERROR.take();
    AWAITS_THE_LOCK.set(false);
    SEPARATE_COPY.set(false);
    SKIPPING.take();
    STARTS.set(0);
}

#[cfg(test)]
pub(super) fn starts_for_test() -> usize {
    STARTS.get()
}

/// As [`JOIN_LIMIT`] after the first try.
#[cfg(test)]
pub(super) fn give_up_for_test() {
    DEADLINE.set(Some(Instant::now()));
}

/// Tell the Manager, if one runs, that a separate copy skips `version`: on a connection of
/// its own, since a check's ends with its answer.
pub(super) fn skip_as_a_separate_copy(version: Version) {
    let heard = move |from| {
        if matches!(from, FromManager::Gone)
            || matches!(from, FromManager::Told(Tell::Withdraw(v)) if v == version)
        {
            // Not from inside what the connection itself is calling.
            glib::idle_add_local_once(move || {
                SKIPPING.with_borrow_mut(|skipping| skipping.retain(|(v, _)| *v != version));
            });
        }
    };
    let link = connect(Who::Separate, heard).and_then(|link| {
        link.say(&Say::Skip(version))?;
        Ok(link)
    });
    match link {
        Ok(link) => SKIPPING.with_borrow_mut(|skipping| skipping.push((version, link))),
        Err(e) => log::debug!("cannot tell the session manager: {e}"),
    }
}

/// Whether a skipped version is still on its way.
#[cfg(test)]
pub(super) fn is_skipping_for_test() -> bool {
    SKIPPING.with_borrow(|skipping| !skipping.is_empty())
}

fn connect(who: Who, hear: impl FnMut(FromManager) + Send + 'static) -> std::io::Result<Link> {
    sessions::statehome::app_state_directory()
        .and_then(|state| Address::of(&state))
        .ok_or_else(|| std::io::Error::other("there is no private place to reach one in"))
        .and_then(|address| address.join(who, hear))
}

/// One try, and another later if there is no Manager to be reached. `tries` counts them.
fn join(tries: u32) {
    let who = sessions::current().map_or(Who::Everyday, |name| Who::Named(name.clone()));
    let this_one = LATEST.get() + 1;
    LATEST.set(this_one);
    let heard_while_latest = move |from| {
        if LATEST.get() == this_one {
            hear(from);
        }
    };
    match connect(who, heard_while_latest) {
        Ok(link) => {
            TAKEN_ON.set(false);
            OPENED.set(Some(Instant::now()));
            STATE.set(Connection::Open(link));
        }
        Err(e) => {
            log::debug!("cannot join the session manager: {e}");
            LAST_ERROR.set(Some(e.to_string()));
            // Looked at after a try, so that a held main loop is not taken for no Manager.
            if DEADLINE
                .get()
                .is_some_and(|deadline| Instant::now() >= deadline)
            {
                give_up();
            } else {
                join_later(tries);
            }
        }
    }
}

fn give_up() {
    let why = LAST_ERROR.take();
    let why = why.as_deref().unwrap_or("it ended each connection");
    log::warn!("no session manager could be joined: {why}");
    STATE.set(Connection::Over);
    LEAVING.take();
    heard(Heard::Over { had_one: false });
}

fn join_later(tries: u32) {
    let timer = glib::timeout_add_local_once(TRY_EVERY, move || {
        // It has run, and is not to be removed.
        STATE.set(Connection::None);
        if tries.is_multiple_of(TRIES_FOR_EACH_START) {
            start_manager();
        }
        join(tries + 1);
    });
    STATE.set(Connection::Waiting(timer));
}

/// Say `say` to the Manager. False when there is none to say it to.
pub(super) fn say(say: &Say) -> bool {
    if *say == Say::Quitting {
        leave();
    }
    let sent = STATE.with_borrow(|connection| match connection {
        Connection::Open(link) | Connection::ForACheck(link) => Some(link.say(say)),
        Connection::None | Connection::Waiting(_) | Connection::Over => None,
    });
    match sent {
        Some(Ok(())) => true,
        Some(Err(e)) => {
            log::debug!("cannot tell the session manager: {e}");
            gone();
            false
        }
        None => false,
    }
}

/// The connection is over, whichever kind it was.
fn gone() {
    let (for_a_check, open) = STATE.with_borrow(|connection| {
        (
            matches!(connection, Connection::ForACheck(_)),
            matches!(connection, Connection::Open(_)),
        )
    });
    if for_a_check {
        end_check();
    } else if !open {
        // A send that failed and the end of the same connection are one loss.
        return;
    } else if TAKEN_ON.get() {
        STATE.set(Connection::Over);
        LEAVING.take();
        // Not from inside a say: what was being done finishes first, so that the discards
        // of an update are back before recovery copies are written.
        glib::idle_add_local_once(|| heard(Heard::Over { had_one: true }));
        return;
    } else {
        // A connection that lasted was to a Manager: the wait for the next starts anew.
        // One turned away at once, as by a Manager with no room, does not put it off.
        if OPENED.take().is_some_and(|at| at.elapsed() >= LASTED) {
            DEADLINE.set(None);
        }
        join_later(1);
    }
    heard(Heard::From(&FromManager::Gone));
}

fn heard(what: Heard) {
    // Out of the cell first: what it does may come back here.
    if let Some(listener) = LISTENER.with_borrow(Clone::clone) {
        listener(what);
    }
}

/// What the Manager says, on the main loop.
fn hear(from: FromManager) {
    // Lines already read when the connection was given up.
    if is_over() {
        return;
    }
    match from {
        FromManager::Joined => {
            REFUSED.set(false);
            log::debug!("joined the session manager");
            let keeps = STATE.with_borrow(|connection| matches!(connection, Connection::Open(_)));
            let in_front = gtk::gio::Application::default()
                .and_downcast::<gtk::Application>()
                .is_some_and(|app| app.windows().iter().any(|window| window.is_active()));
            if keeps && in_front {
                say(&Say::Front);
            }
            heard(Heard::From(&FromManager::Joined));
        }
        FromManager::Told(tell) => {
            TAKEN_ON.set(true);
            leave();
            heard(Heard::From(&FromManager::Told(tell)));
        }
        FromManager::Refused => {
            TAKEN_ON.set(true);
            leave();
            if !REFUSED.replace(true) {
                log::debug!("the session manager said something that is not understood");
            }
        }
        FromManager::Gone => gone(),
    }
}

#[cfg(test)]
pub(in crate::app) mod tests {
    use super::*;
    use sessions::messages::{Editor, FromEditor, Leaving, Tell};
    use std::sync::{Arc, Mutex};

    /// Plan § Security: a separate copy starts no Manager. Mutation: the start ahead of
    /// the question.
    #[test]
    fn a_separate_copy_starts_no_manager() {
        this_is_a_separate_copy();
        start_manager_and_join();
        SEPARATE_COPY.set(false);
        assert_eq!(STARTS.get(), 0);
    }

    /// Plan § How stage 3 works. Mutations: every line logged; only the first of all
    /// connections.
    #[test]
    fn a_line_not_understood_is_logged_once_for_each_connection() {
        let capture = support::testlog::capture();
        let logged = || {
            let records = capture.records();
            let refused = records
                .iter()
                .filter(|r| r.message.contains("not understood"));
            refused.count()
        };
        for connections in 1..=2 {
            hear(FromManager::Joined);
            for _ in 0..3 {
                hear(FromManager::Refused);
            }
            assert_eq!(logged(), connections);
        }
    }

    // The tests below need a main loop and no window. Each runs headless under `cargo test`,
    // and on GTK's thread where the suite has GTK initialised, which then owns the default
    // main context. Those that use it hold the state folder's lock, one at a time.

    fn turn() {
        // Bounded: on the suite's shared thread a source may stay ready.
        for _ in 0..100 {
            if !glib::MainContext::default().iteration(false) {
                break;
            }
        }
    }

    fn drain_for(span: Duration) {
        let end = Instant::now() + span;
        while Instant::now() < end {
            turn();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn until(what: &str, mut done: impl FnMut() -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !done() {
            assert!(Instant::now() < end, "timed out waiting for {what}");
            drain_for(Duration::from_millis(5));
        }
    }

    /// Leaves no connection and no queued source of this thread's behind, a failed test
    /// included: a local source dispatched from another test's thread would panic.
    struct Clean;

    impl Drop for Clean {
        fn drop(&mut self) {
            reset_for_test();
            turn();
            reset_for_test();
        }
    }

    /// Run `test` as an editor that finds no Manager, in a state folder of its own.
    fn with_no_manager(test: impl FnOnce()) {
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            reset_for_test();
            let _clean = Clean;
            let listener = LISTENER.take();
            test();
            LISTENER.set(listener);
        });
    }

    type Joins = Arc<Mutex<Vec<(Who, Option<Editor>)>>>;

    /// A Manager at the other end of the real channel, which records and says what a test
    /// has it say.
    pub(in crate::app) struct Manager {
        joins: Joins,
        said: Arc<Mutex<Vec<Say>>>,
        _leaving: Leaving,
    }

    impl Manager {
        pub(in crate::app) fn listening() -> Self {
            let state = sessions::statehome::app_state_directory().expect("a state folder");
            std::fs::create_dir_all(&state).unwrap();
            let listener = Address::of(&state).unwrap().elect().unwrap().unwrap();
            let joins: Joins = Arc::default();
            let said: Arc<Mutex<Vec<Say>>> = Arc::default();
            let (joined, heard) = (Arc::clone(&joins), Arc::clone(&said));
            let leaving = listener
                .serve(
                    |_| true,
                    move |who, editor| {
                        joined.lock().unwrap().push((who, Some(editor)));
                        let heard = Arc::clone(&heard);
                        Box::new(move |from| {
                            if let FromEditor::Said(say) = from {
                                heard.lock().unwrap().push(say);
                            }
                        })
                    },
                )
                .unwrap();
            Self {
                joins,
                said,
                _leaving: leaving,
            }
        }

        pub(in crate::app) fn joined(&self) -> Vec<Who> {
            let joins = self.joins.lock().unwrap();
            joins.iter().map(|(who, _)| who.clone()).collect()
        }

        /// To the editor that joined last.
        pub(in crate::app) fn tells(&self, tell: Tell) {
            until("an editor to have joined", || !self.joined().is_empty());
            let joins = self.joins.lock().unwrap();
            let editor = joins.last().and_then(|(_, editor)| editor.as_ref());
            editor.expect("connected").tell(&tell).unwrap();
        }

        pub(in crate::app) fn drops_the_connection(&self) {
            self.joins.lock().unwrap().last_mut().unwrap().1 = None;
        }

        pub(in crate::app) fn drops_the_first_connection(&self) {
            self.joins.lock().unwrap().first_mut().unwrap().1 = None;
        }

        /// What was said, less the news that a window came to the front, which the display
        /// decides.
        pub(in crate::app) fn heard(&self) -> Vec<Say> {
            let said = self.said.lock().unwrap();
            said.iter()
                .filter(|say| **say != Say::Front)
                .cloned()
                .collect()
        }

        pub(in crate::app) fn heard_front(&self) -> bool {
            self.said.lock().unwrap().contains(&Say::Front)
        }

        /// Wait until `say` has been said `times` times.
        pub(in crate::app) fn hears(&self, say: Say, times: usize) {
            until(&format!("{say:?}"), || {
                self.heard().iter().filter(|s| **s == say).count() >= times
            });
        }
    }

    /// What the listener was given, in words.
    fn recording() -> Rc<RefCell<Vec<String>>> {
        let heard: Rc<RefCell<Vec<String>>> = Rc::default();
        let into = Rc::clone(&heard);
        listen(move |what| {
            into.borrow_mut().push(match what {
                Heard::From(from) => format!("{from:?}"),
                Heard::Over { had_one } => format!("over {had_one}"),
            });
        });
        heard
    }

    /// TDD 33.18: 30 seconds from when a Manager is first asked for, however many tries and
    /// starts that is. Mutations: the time counted from the first try, ahead of the start;
    /// from the last try or start, so that an editor with no Manager never gives up.
    #[cfg_attr(not(feature = "gtk-integration-tests"), test)]
    #[cfg_attr(feature = "gtk-integration-tests", gtktest::test)]
    fn the_time_limit_runs_from_when_a_manager_is_first_asked_for() {
        with_no_manager(|| {
            start_manager_and_join();
            assert_eq!(DEADLINE.get(), None, "nothing is asked for yet");
            until("the start", || DEADLINE.get().is_some());
            let deadline = DEADLINE.get();
            start_manager();
            drain_for(TRY_EVERY * 5);
            assert!(!is_joined(), "the control");
            assert_eq!(DEADLINE.get(), deadline);
        });
    }

    /// TDD 33.18: a lock that comes while a check is out still joins. Mutation: the check's
    /// connection left in its place.
    #[cfg_attr(not(feature = "gtk-integration-tests"), test)]
    #[cfg_attr(feature = "gtk-integration-tests", gtktest::test)]
    fn a_lock_had_while_a_check_is_out_still_joins() {
        with_no_manager(|| {
            let _manager = Manager::listening();
            await_the_lock();
            assert!(join_for_a_check(), "the control");
            start_manager_and_join();
            until("the session's own connection", || {
                STATE.with_borrow(|state| matches!(state, Connection::Open(_)))
            });
        });
    }

    /// TDD 33.18. The Manager asked for may have ended as another came. Mutations: asked
    /// for once and never again; an editor that starts asks for none.
    #[cfg_attr(not(feature = "gtk-integration-tests"), test)]
    #[cfg_attr(feature = "gtk-integration-tests", gtktest::test)]
    fn a_manager_is_asked_for_at_the_start_and_again_after_some_tries() {
        with_no_manager(|| {
            start_manager_and_join();
            assert_eq!(starts_for_test(), 1);
            reset_for_test();
            join_later(TRIES_FOR_EACH_START - 1);
            until("another start", || starts_for_test() == 1);
        });
    }

    /// TDD 33.18: an editor whose session's lock another process still holds depends on no
    /// Manager until it has it. Mutation: its start not saying that the lock is awaited, so
    /// that a check made meanwhile ties it to one.
    #[cfg_attr(not(feature = "gtk-integration-tests"), test)]
    #[cfg_attr(feature = "gtk-integration-tests", gtktest::test)]
    fn an_editor_still_waiting_for_its_lock_keeps_no_connection() {
        with_no_manager(|| {
            assert!(keeps_one(), "the control");
            crate::session::tell_the_manager();
            assert!(!keeps_one());
            assert_eq!(starts_for_test(), 0);
            // What waits for the lock goes with it.
            sessions::lock::release();
        });
    }

    /// TDD 33.18: a Manager that was joined for a while and went without a word starts the
    /// wait for the next anew; one that turns each join away at once does not. Mutations:
    /// the limit of the first join left standing; begun anew by every connection, so that an
    /// editor never gives up; the time of the join not noted.
    #[cfg_attr(not(feature = "gtk-integration-tests"), test)]
    #[cfg_attr(feature = "gtk-integration-tests", gtktest::test)]
    fn the_time_limit_starts_anew_after_a_connection_that_lasted() {
        with_no_manager(|| {
            let state = sessions::statehome::app_state_directory().unwrap();
            std::fs::create_dir_all(&state).unwrap();
            let listener = Address::of(&state).unwrap().elect().unwrap().unwrap();
            let _leaving = listener.serve(|_| true, |_, _| Box::new(|_| {})).unwrap();
            for (lasted, anew) in [(Duration::ZERO, false), (LASTED, true)] {
                join_unless_joined();
                until("the control", is_joined);
                // As the start of a Manager sets it.
                let first = Instant::now() + JOIN_LIMIT;
                DEADLINE.set(Some(first));
                let at = OPENED.get().expect("when it was joined");
                OPENED.set(at.checked_sub(lasted));
                gone();
                assert!(STATE.with_borrow(|state| matches!(state, Connection::Waiting(_))));
                assert_eq!(DEADLINE.get() != Some(first), anew);
                reset_for_test();
            }
        });
    }

    /// TDD 33.18: none is joined or started again, even where one is there to join.
    /// Mutations: given up and joined all the same; a Manager asked for again.
    #[cfg_attr(not(feature = "gtk-integration-tests"), test)]
    #[cfg_attr(feature = "gtk-integration-tests", gtktest::test)]
    fn an_editor_that_gave_up_joins_no_more() {
        with_no_manager(|| {
            let given_up = Rc::new(Cell::new(0));
            let count = Rc::clone(&given_up);
            listen(move |what| {
                if matches!(what, Heard::Over { .. }) {
                    count.set(count.get() + 1);
                }
            });
            join_unless_joined();
            give_up_for_test();
            until("it to give up", || given_up.get() == 1);
            let _manager = Manager::listening();
            let starts = starts_for_test();
            join_unless_joined();
            drain_for(TRY_EVERY * 5);
            assert!(is_over());
            assert_eq!(starts_for_test(), starts);
        });
    }

    /// TDD 33.4: a session saved under another name is known to the Manager by that one,
    /// and only the old name quits, once the Manager has the new one and knows that it is in
    /// front. Mutations: still joined under the old name; the old connection ended without a
    /// word, or before the Manager has spoken; its end taken for a Manager lost; the front not
    /// told of.
    #[cfg_attr(not(feature = "gtk-integration-tests"), test)]
    #[cfg_attr(feature = "gtk-integration-tests", gtktest::test)]
    fn a_session_saved_as_another_is_joined_under_the_new_name() {
        with_no_manager(|| {
            let manager = Manager::listening();
            let over = Rc::new(Cell::new(false));
            let told = Rc::clone(&over);
            listen(move |what| told.set(told.get() || matches!(what, Heard::Over { .. })));
            join_unless_joined();
            until("the control", || manager.joined().len() == 1);
            // As once the Manager has spoken: a loss from then on is for good.
            TAKEN_ON.set(true);
            DEADLINE.set(Some(Instant::now()));
            let name = sessions::SessionName::parse("Vet notes").unwrap();
            sessions::set_current(Some(name.clone()));
            rejoin();
            sessions::set_current(None);
            until("the new name", || manager.joined().len() == 2);
            assert_eq!(manager.joined(), [Who::Everyday, Who::Named(name)]);
            until("the front", || manager.heard_front());
            drain_for(TRY_EVERY);
            assert!(
                !manager.heard().contains(&Say::Quitting),
                "not answered yet"
            );
            manager.tells(Tell::Automatic(sessions::messages::Consent::Unasked));
            manager.hears(Say::Quitting, 1);
            drain_for(TRY_EVERY * 2);
            assert!(is_joined() && !over.get());
        });
    }

    /// TDD 33.4: the old name's connection lost before the Manager has spoken on the new one
    /// is no loss of the Manager. Mutation: what an earlier connection brings heard.
    #[cfg_attr(not(feature = "gtk-integration-tests"), test)]
    #[cfg_attr(feature = "gtk-integration-tests", gtktest::test)]
    fn the_end_of_the_connection_being_left_is_not_heard() {
        with_no_manager(|| {
            let manager = Manager::listening();
            join_unless_joined();
            until("the control", || manager.joined().len() == 1);
            rejoin();
            until("the new one", || manager.joined().len() == 2);
            manager.drops_the_first_connection();
            drain_for(TRY_EVERY * 3);
            assert_eq!(manager.joined().len(), 2, "joined once more");
            assert!(is_joined());
        });
    }

    /// TDD 33.4: with the Manager gone that very moment, one is waited for as at the start.
    /// Mutation: the first wait's end left standing, which gives up at once.
    #[cfg_attr(not(feature = "gtk-integration-tests"), test)]
    #[cfg_attr(feature = "gtk-integration-tests", gtktest::test)]
    fn a_session_saved_as_another_waits_anew_for_a_manager() {
        with_no_manager(|| {
            let _manager = Manager::listening();
            join_unless_joined();
            until("the control", is_joined);
            DEADLINE.set(Some(Instant::now()));
            // None is met there. The caller holds the lock on this, and restores it.
            let elsewhere = tempfile::tempdir().unwrap();
            std::env::set_var("XDG_STATE_HOME", elsewhere.path());
            rejoin();
            assert!(!is_over());
            assert!(STATE.with_borrow(|state| matches!(state, Connection::Waiting(_))));
        });
    }

    /// TDD 33.18: what the Manager tells is heard and what is said reaches it; once it has
    /// spoken, its loss is for good, and nothing more is heard or said. Mutations: a loss
    /// after that tried again; a line read late still passed on.
    #[cfg_attr(not(feature = "gtk-integration-tests"), test)]
    #[cfg_attr(feature = "gtk-integration-tests", gtktest::test)]
    fn a_manager_that_has_spoken_and_goes_is_gone_for_good() {
        with_no_manager(|| {
            let manager = Manager::listening();
            let heard = recording();
            assert!(!say(&Say::Check), "nobody to say it to");
            join_unless_joined();
            until("the join", || heard.borrow().contains(&"Joined".to_owned()));
            assert!(say(&Say::Check));
            manager.hears(Say::Check, 1);
            manager.tells(Tell::Close);
            until("what it tells", || {
                heard.borrow().contains(&"Told(Close)".to_owned())
            });
            manager.drops_the_connection();
            until("it to be over", || {
                heard.borrow().contains(&"over true".to_owned())
            });
            assert!(is_over() && !is_joined());
            let before = heard.borrow().len();
            hear(FromManager::Joined);
            assert_eq!(heard.borrow().len(), before);
            assert!(!say(&Say::Check));
        });
    }

    /// TDD 33.18: a Manager that goes before it has spoken is waited for again, and saying
    /// something into a connection that has ended counts as its loss, once. Mutations: taken
    /// for good; a failed send that leaves the connection in place.
    #[cfg_attr(not(feature = "gtk-integration-tests"), test)]
    #[cfg_attr(feature = "gtk-integration-tests", gtktest::test)]
    fn a_say_that_fails_loses_the_connection() {
        with_no_manager(|| {
            let manager = Manager::listening();
            let heard = recording();
            join_unless_joined();
            until("the join", || heard.borrow().contains(&"Joined".to_owned()));
            manager.drops_the_connection();
            until("the send to fail", || {
                // Without a turn of the loop, so that the send is what finds out.
                std::thread::sleep(Duration::from_millis(5));
                !say(&Say::Check)
            });
            assert!(STATE.with_borrow(|state| matches!(state, Connection::Waiting(_))));
            gone();
            let lost = heard.borrow().iter().filter(|h| *h == "Gone").count();
            assert_eq!(lost, 1);
            until("another join", || manager.joined().len() == 2);
        });
    }

    /// TDD 33.18: a separate copy joins for one check, and neither starts a Manager nor
    /// waits for one. Mutations: its loss tried again; the check's end not ending it.
    #[cfg_attr(not(feature = "gtk-integration-tests"), test)]
    #[cfg_attr(feature = "gtk-integration-tests", gtktest::test)]
    fn a_separate_copys_connection_is_for_one_check() {
        with_no_manager(|| {
            assert!(!join_for_a_check(), "none runs");
            let manager = Manager::listening();
            let heard = recording();
            assert!(join_for_a_check());
            until("the join", || manager.joined().len() == 1);
            assert_eq!(manager.joined(), [Who::Separate]);
            assert!(is_joined());
            end_check();
            assert!(!is_joined());
            assert!(join_for_a_check());
            until("the second", || manager.joined().len() == 2);
            manager.drops_the_connection();
            until("its end", || heard.borrow().contains(&"Gone".to_owned()));
            assert!(STATE.with_borrow(|state| matches!(state, Connection::None)));
            assert_eq!(starts_for_test(), 0);
        });
    }

    /// TDD 33.18: a separate copy's skipped version is told on a connection of its own, kept
    /// until the Manager withdraws that version. Mutations: dropped at once; kept after the
    /// withdrawal; dropped by the withdrawal of another.
    #[cfg_attr(not(feature = "gtk-integration-tests"), test)]
    #[cfg_attr(feature = "gtk-integration-tests", gtktest::test)]
    fn a_skipped_version_is_kept_until_it_is_withdrawn() {
        with_no_manager(|| {
            let version = |patch| Version {
                major: 9,
                minor: 0,
                patch,
            };
            skip_as_a_separate_copy(version(1));
            assert!(!is_skipping_for_test(), "nobody to tell");
            let manager = Manager::listening();
            skip_as_a_separate_copy(version(1));
            manager.hears(Say::Skip(version(1)), 1);
            manager.tells(Tell::Withdraw(version(2)));
            drain_for(TRY_EVERY);
            assert!(is_skipping_for_test());
            manager.tells(Tell::Withdraw(version(1)));
            until("it to be done with", || !is_skipping_for_test());
        });
    }
}
