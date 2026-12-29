//! macOS: windows restored in full screen, put there one at a time (GTK4Rs/AP-405).
//!
//! AppKit runs one enter-full-screen transition at a time. A window asked to go full
//! screen while another window's transition is still running is left as it was:
//! MEASURED (GTK 4.24.1, macOS 26), restoring three windows saved in full screen put the
//! first in its own Space and left the other two as plain windows on the desktop, 4 of 4
//! runs. On another machine the same restore left windows full screen but black and dead
//! to input.
//!
//! So a window is asked only once the previous window's transition has finished, which
//! AppKit announces with `NSWindowDidEnterFullScreenNotification`. GTK's own
//! `notify::fullscreened` is too early to use: MEASURED, it fires ~30 ms after the
//! request, while the transition is still running (and at once, for a window not yet
//! presented); handing on there put the third of three windows on the desktop 5 of 5.
//! A window closed during its turn hands on too. So does a turn with no announcement:
//! `TRANSITION_WATCHDOG` after AppKit says the transition is starting
//! (`NSWindowWillEnterFullScreenNotification`), or `START_WATCHDOG` after the request if
//! it never starts — AppKit refused it, or the window was hidden or minimised first — so
//! one lost notification cannot leave every later window windowed. No public
//! notification reports a refused transition, hence timers; a normal transition takes
//! well under a second. The transition clock starts at "will enter" rather than at the
//! request because a restore that holds the main loop (a slow disk, a large session)
//! would otherwise spend the whole allowance before the transition began, and the next
//! window would be asked mid-transition: MEASURED with a 4 s block during restore, the
//! request-armed 3 s watchdog fired 3 of 3.

use super::ffi::gdk_macos_surface_get_native_window;
use gtk::glib;
use gtk::prelude::*;
use std::cell::RefCell;
use std::ffi::c_void;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringCreateWithBytes(
        alloc: *const c_void,
        bytes: *const u8,
        num_bytes: isize,
        encoding: u32,
        is_external_representation: u8,
    ) -> *const c_void;
    /// The same centre as `+[NSNotificationCenter defaultCenter]`, reachable with a
    /// plain C callback.
    fn CFNotificationCenterGetLocalCenter() -> *const c_void;
    fn CFNotificationCenterAddObserver(
        center: *const c_void,
        observer: *const c_void,
        callback: extern "C" fn(
            *const c_void,
            *mut c_void,
            *const c_void,
            *const c_void,
            *const c_void,
        ),
        name: *const c_void,
        object: *const c_void,
        suspension_behavior: isize,
    );
}

unsafe extern "C" {
    /// `dispatch_get_main_queue()` is a macro over this symbol (libSystem).
    static _dispatch_main_q: c_void;
    fn dispatch_async_f(
        queue: *const c_void,
        context: *mut c_void,
        work: extern "C" fn(*mut c_void),
    );
}

type Waiting = (glib::WeakRef<gtk::Window>, Option<gtk::gdk::Monitor>);

thread_local! {
    /// The windows still waiting for their turn, oldest first, with the monitor each
    /// asked for.
    static FULLSCREEN_QUEUE: RefCell<std::collections::VecDeque<Waiting>> =
        const { RefCell::new(std::collections::VecDeque::new()) };
    /// The window whose transition is running, if any.
    static IN_FLIGHT: RefCell<Option<glib::WeakRef<gtk::Window>>> = const { RefCell::new(None) };
    /// What waits for the last transition to end ([`after_all`]).
    static AFTER_ALL: RefCell<Vec<Box<dyn FnOnce()>>> = const { RefCell::new(Vec::new()) };
    static OBSERVING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Counts turns, so a watchdog or a deferred hand-on can tell whether its turn is
    /// still the running one.
    static TURN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// Every `NSWindowDidEnterFullScreenNotification` seen, for a test to wait on.
    #[cfg(feature = "test-support")]
    static ENTERED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// How many enter transitions AppKit has finished since observing began.
#[cfg(feature = "test-support")]
pub(super) fn entered() -> u64 {
    ENTERED.get()
}

/// How long a started transition may run before the next window is asked anyway.
const TRANSITION_WATCHDOG: std::time::Duration = std::time::Duration::from_secs(3);
/// How much longer it may when no window waits for its turn, only [`after_all`]: what that
/// runs is undone by a transition that ends after it.
const LAST_TRANSITION_WATCHDOG: std::time::Duration = std::time::Duration::from_secs(10);
/// How long a request may go without its transition starting.
const START_WATCHDOG: std::time::Duration = std::time::Duration::from_secs(10);

/// What [`TRANSITION_WATCHDOG`] and [`LAST_TRANSITION_WATCHDOG`] wait for, in the log.
const END: &str = "end";
const LATE_END: &str = "late end";

/// Put `window` in full screen on `monitor` once no other window's transition is
/// running. With none running it is asked at once, before it is presented, as before.
pub(super) fn in_turn(window: &gtk::Window, monitor: Option<gtk::gdk::Monitor>) {
    observe_did_enter();
    // Anyone already waiting goes first, so windows are asked in the order restored.
    let busy = IN_FLIGHT.with(|f| f.borrow().as_ref().is_some_and(|w| w.upgrade().is_some()))
        || FULLSCREEN_QUEUE.with(|q| !q.borrow().is_empty());
    if busy {
        log::info!(
            "macOS full screen: \"{}\" waits for the window ahead of it",
            window.title().unwrap_or_default()
        );
        FULLSCREEN_QUEUE.with(|q| q.borrow_mut().push_back((window.downgrade(), monitor)));
    } else {
        ask(window, monitor.as_ref());
    }
}

/// Run `then` once no window waits for full screen or is on its way there; at once if none
/// does now.
pub(super) fn after_all(then: Box<dyn FnOnce()>) {
    let busy = IN_FLIGHT.with(|f| f.borrow().is_some());
    if busy {
        AFTER_ALL.with_borrow_mut(|waiting| waiting.push(then));
    } else {
        then();
    }
}

fn ask(window: &gtk::Window, monitor: Option<&gtk::gdk::Monitor>) {
    IN_FLIGHT.with(|f| *f.borrow_mut() = Some(window.downgrade()));
    let turn = TURN.with(|t| {
        t.set(t.get() + 1);
        t.get()
    });
    arm_watchdog(turn, START_WATCHDOG, "start");
    // Closed during its turn: the turn passes on. A handler left on a window that has
    // already had its turn finds it no longer in flight and does nothing.
    window.connect_destroy(|window| {
        if is_in_flight(|w| w == window) {
            hand_on();
        }
    });
    match monitor {
        Some(m) => window.fullscreen_on_monitor(m),
        None => window.fullscreen(),
    }
}

fn is_in_flight(test: impl Fn(&gtk::Window) -> bool) -> bool {
    IN_FLIGHT.with(|f| {
        f.borrow()
            .as_ref()
            .and_then(|w| w.upgrade())
            .is_some_and(|w| test(&w))
    })
}

/// After `after`, hand on if `turn` is still the running one. One-shot and never
/// removed: once its turn has ended it finds a later turn number and does nothing.
///
/// Time the main loop spent blocked does not count: a transition cannot advance while
/// the loop is held, and "will enter" is posted as the window is presented, which can
/// be before restore finishes building the rest. So a watchdog that fires more than
/// `LATE` after it was due waits its full span again instead of handing on. MEASURED
/// with a 4 s block during restore: without this, the transition watchdog fired 3 of 3.
fn arm_watchdog(turn: u64, after: std::time::Duration, what: &'static str) {
    const LATE: std::time::Duration = std::time::Duration::from_secs(1);
    let due = std::time::Instant::now() + after;
    glib::timeout_add_local_once(after, move || {
        if TURN.with(|t| t.get()) != turn || IN_FLIGHT.with(|f| f.borrow().is_none()) {
            return;
        }
        if std::time::Instant::now() > due + LATE {
            log::debug!("macOS full screen: main loop was held; the {what} watchdog waits again");
            arm_watchdog(turn, after, what);
            return;
        }
        if what == END && FULLSCREEN_QUEUE.with_borrow(|q| q.is_empty()) {
            arm_watchdog(turn, LAST_TRANSITION_WATCHDOG, LATE_END);
            return;
        }
        let title = IN_FLIGHT
            .with(|f| f.borrow().as_ref().and_then(|w| w.upgrade()))
            .and_then(|w| w.title())
            .unwrap_or_default();
        log::warn!(
            "macOS full screen: no {what} of the transition for \"{title}\" after {}s; \
             asking the next window anyway",
            after.as_secs()
        );
        hand_on();
    });
}

/// Whether `object` (an `NSWindow*` from a notification) is the in-flight window's.
fn is_in_flight_native(object: *const c_void) -> bool {
    is_in_flight(|w| {
        w.surface().is_some_and(|s| {
            // SAFETY: `s` is a live `GdkMacosSurface`; NULL without a native window.
            let ns = unsafe { gdk_macos_surface_get_native_window(s.as_ptr().cast()) };
            !ns.is_null() && ns.cast_const() == object
        })
    })
}

/// End the running turn and ask the next waiting window that still exists.
fn hand_on() {
    IN_FLIGHT.with(|f| *f.borrow_mut() = None);
    while let Some((weak, monitor)) = FULLSCREEN_QUEUE.with(|q| q.borrow_mut().pop_front()) {
        if let Some(window) = weak.upgrade() {
            ask(&window, monitor.as_ref());
            return;
        }
    }
    let waiting = AFTER_ALL.take();
    if !waiting.is_empty() {
        // Not inside a closing window's `destroy`, nor asleep in a native callback's poll.
        glib::idle_add_local_once(move || waiting.into_iter().for_each(|then| then()));
        glib::MainContext::default().wakeup();
    }
}

/// Install the `NSWindowWillEnterFullScreenNotification` and
/// `NSWindowDidEnterFullScreenNotification` observers, on first use.
fn observe_did_enter() {
    if OBSERVING.with(|o| o.replace(true)) {
        return;
    }
    type Callback =
        extern "C" fn(*const c_void, *mut c_void, *const c_void, *const c_void, *const c_void);
    for (name, callback) in [
        (
            "NSWindowWillEnterFullScreenNotification",
            on_will_enter as Callback,
        ),
        (
            "NSWindowDidEnterFullScreenNotification",
            on_did_enter as Callback,
        ),
    ] {
        // SAFETY: `name` is a live string of its true byte length; UTF-8 encoding.
        let cf_name = unsafe {
            CFStringCreateWithBytes(
                std::ptr::null(),
                name.as_ptr(),
                name.len() as isize,
                0x0800_0100,
                0,
            )
        };
        if cf_name.is_null() {
            log::warn!("macOS full screen: cannot observe {name}; the watchdogs decide each turn");
            continue;
        }
        // SAFETY: the centre is a process singleton, the callback has the signature CF
        // expects, and null observer/object mean "no context, any window". `cf_name` is
        // never released, matching an observer that is never removed.
        unsafe {
            CFNotificationCenterAddObserver(
                CFNotificationCenterGetLocalCenter(),
                std::ptr::null(),
                callback,
                cf_name,
                std::ptr::null(),
                4, // deliver immediately; ignored by the local centre
            );
        }
    }
}

/// AppKit is starting the in-flight window's transition: from now it has
/// `TRANSITION_WATCHDOG` to finish.
extern "C" fn on_will_enter(
    _center: *const c_void,
    _observer: *mut c_void,
    _name: *const c_void,
    object: *const c_void,
    _info: *const c_void,
) {
    let _ = std::panic::catch_unwind(|| {
        if is_in_flight_native(object) {
            arm_watchdog(TURN.with(|t| t.get()), TRANSITION_WATCHDOG, END);
        }
    });
}

/// AppKit finished a window's enter transition. If it is the one in flight, hand the
/// turn on from the next main-queue turn, after every other observer (GDK's delegate
/// among them) has run. The turn travels with the hop, so a hand-on that arrives after
/// a watchdog already moved on does nothing.
extern "C" fn on_did_enter(
    _center: *const c_void,
    _observer: *mut c_void,
    _name: *const c_void,
    object: *const c_void,
    _info: *const c_void,
) {
    let _ = std::panic::catch_unwind(|| {
        #[cfg(feature = "test-support")]
        ENTERED.set(ENTERED.get() + 1);
        if is_in_flight_native(object) {
            let turn = TURN.with(|t| t.get()) as usize;
            // SAFETY: the main queue is a process singleton; the context is the turn
            // number carried as a plain integer, never dereferenced.
            unsafe {
                dispatch_async_f(
                    &raw const _dispatch_main_q,
                    turn as *mut c_void,
                    run_hand_on,
                )
            };
        }
    });
}

extern "C" fn run_hand_on(context: *mut c_void) {
    let turn = context as usize as u64;
    let _ = std::panic::catch_unwind(|| {
        if TURN.with(|t| t.get()) == turn {
            hand_on();
        }
    });
}
