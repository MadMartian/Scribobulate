//! The one shared main-loop pump for every `gtk-integration-tests` body (M31).
//!
//! # Why this module exists
//!
//! Before it, `grep -rn "    fn pump" src/ --include=*.rs` found ~24 hand-rolled
//! copies of "iterate the main loop until a condition holds" across 19 files, in at
//! least eight distinct signatures. `src/clipboard.rs` alone added a third shape in
//! one merge — `present()`'s inline pump, a bare `pump(ctx, budget)`, and a THIRD
//! inline loop hand-rolled inside a single test — because the module-level `pump` it
//! already had took no predicate.
//!
//! Copy-count is the cheap half of that cost. **The expensive half is that the crate
//! had learned two things about pumping a GTK main loop that the copies did not
//! share**, and a fresh copy has no way to inherit a lesson recorded in a sibling
//! file's doc comment:
//!
//! * **GTK4Rs/AP-261 ("turns are not time"):** pumping the main context N times is
//!   not the same as letting N milliseconds pass, and different work wants opposite
//!   things. Idle-driven work (`GtkTextView` line-height validation, a signal fired
//!   from a dispatched idle) wants a TIGHT pump — a sleep between turns only delays a
//!   source that is already runnable, and measurably so (a 2 ms inter-turn sleep
//!   stretched a 100 ms settle past 3 s). Frame-clock-driven work (a scroll
//!   animation, `add_tick_callback`, a CSS transition) needs WALL-CLOCK time to pass,
//!   because the frame clock advances off its own periodic redraw source and a spin
//!   that never blocks never lets that source run. Work dispatched from GLib's own
//!   private worker thread (a `gio::spawn_blocking`/thread-pool completion, a freshly
//!   attached `GFileMonitor` — GTK4Rs/AP-269) needs wall-clock time too: no number of
//!   turns substitutes for giving another thread a chance to run and post back.
//! * **GTK4Rs/AP-79:** bound a blocking pump with a timeout SOURCE installed before
//!   the loop starts, never a wall-clock check made only *between* iterations — the
//!   latter hangs forever on an idle display, because a blocking `iteration(true)`
//!   with nothing pending simply never returns for the check to run.
//!
//! `docio::settle` (`pub(crate)` under this same feature gate, and therefore already
//! reachable from every one of these call sites) is the one pre-existing helper that
//! carried both lessons correctly: a real timeout **source**, and a **blocking**
//! `iteration(true)` loop rather than a spin. This module generalises that shape
//! rather than re-deriving it, and is where `docio::settle`'s own logic now lives —
//! see [`until_or_for`].
//!
//! # The API makes the clock an explicit choice
//!
//! The mechanism below — a watchdog **source** installed before a **blocking**
//! `iteration(true)` loop — is already correct for all three clocks above: it waits
//! exactly until the next dispatchable source, whichever clock schedules it, never
//! less and never an arbitrary sleep more. So [`Clock`] does not select a different
//! algorithm. It exists because the copies this module replaces each independently
//! guessed at a shape — some avoided blocking loops entirely (a fixed turn budget
//! with a manual sleep between iterations, which is wrong for idle-driven work per
//! GTK4Rs/AP-261's own measurement), some got the blocking shape right but only for the one
//! clock they had in front of them — and nothing recorded *why* one call site's
//! choice would be wrong for another's condition. Naming the clock at every call
//! site is what stops the next author from copying the wrong shape by analogy: there
//! is no default, so a call that doesn't know what it's waiting on has to find out.
//!
//! # Running slower than the hardware: the time scale
//!
//! Every span this module waits on — a watchdog deadline, a fixed drain, an
//! [`until_stable`] quiet window — is multiplied by [`time_scale`], which is `1` unless
//! the environment variable [`TIME_SCALE_VAR`] says otherwise. `scripts/memcheck.sh`
//! sets it, and owns the number, because under Valgrind the suite runs 20 to 50 times
//! slower: a watchdog then fires on work that is merely slow, and a quiet window
//! measured in host milliseconds closes before a scroll has even started, so a
//! precondition reads the unmoved value and the case fails for the instrument's sake.
//! One factor applied in this one place keeps each wait's meaning ("this much of the
//! app's time") without loosening any of them for ordinary runs. A value that is not a
//! whole number of at least 1 panics: a scale silently ignored would let the memcheck
//! run fail on timing again with nothing saying why.
//!
//! # What this module deliberately does not absorb
//!
//! Not every pump helper in the crate fits the "run until a predicate holds" shape
//! this module expresses, and forcing one into it would change what a timing-sensitive
//! test actually waits on — worse than leaving the duplication. Left in place, each
//! with a comment naming why:
//! * `window/rename.rs::pump_for` — a fixed wall-clock SPAN with no predicate at all
//!   ("pump for 1s while the inotify worker lands its event"), not an "until" wait.
//! * `preview/render.rs::pump_until` — called BOTH as a predicate wait and as an
//!   unconditional fixed-turn drain (`pump_until(&ctx, 200, || false)`); the second
//!   use would become an unconditional block-to-deadline here, changing the test's
//!   timing rather than just its spelling.
//! * `widgets/tab/bar.rs::pump_strip` and `preview/annotate/overlay.rs::pump_find_entry`
//!   — not predicate pumps at all (a tick-counting animation-settle heuristic and a
//!   widget finder, respectively); excluded from this module's count on the same
//!   grounds the M31 finding excluded them.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gtk::glib;

/// The environment variable that stretches every span this module waits on (see the
/// module rustdoc, "the time scale"). Unset means `1`; `scripts/memcheck.sh` sets it.
pub(crate) const TIME_SCALE_VAR: &str = "SCRIB_TEST_TIME_SCALE";

/// The factor every wait in this module is multiplied by: `1` on an ordinary run, the
/// value of [`TIME_SCALE_VAR`] when the suite runs under an instrument that slows it.
/// Read once per process.
pub(crate) fn time_scale() -> u32 {
    static SCALE: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *SCALE.get_or_init(|| parse_time_scale(std::env::var(TIME_SCALE_VAR)))
}

/// [`time_scale`]'s decision, apart from the process environment so it is testable.
fn parse_time_scale(var: Result<String, std::env::VarError>) -> u32 {
    match var {
        Err(std::env::VarError::NotPresent) => 1,
        Ok(v) => match v.trim().parse::<u32>() {
            Ok(n) if n >= 1 => n,
            _ => panic!("{TIME_SCALE_VAR}={v:?} is not a whole number of at least 1"),
        },
        Err(e) => panic!("{TIME_SCALE_VAR} is unreadable: {e}"),
    }
}

/// `span` stretched by [`time_scale`].
pub(crate) fn scaled(span: Duration) -> Duration {
    span * time_scale()
}

/// Which clock the awaited condition actually advances on (GTK4Rs/AP-261). Purely
/// documentation plus a per-clock default deadline — see the module rustdoc for why
/// the pump mechanism itself does not branch on this — but every call site names one,
/// because "however many turns looked enough" is the shape every duplicate this
/// module replaces shared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Clock {
    /// A main-context idle/timeout source: `GtkTextView` layout/text validation, a
    /// signal fired from a dispatched idle, a `gio` async completion posted back to
    /// this context.
    Idle,
    /// A real timer a human would perceive: the GTK frame clock (a scroll animation,
    /// `add_tick_callback`, a CSS transition) or a plain `glib::timeout_add`-driven
    /// wait (a debounce, a timed notice). Both need actual wall-clock time to pass,
    /// which is what distinguishes this from [`Clock::Idle`].
    Frame,
    /// Work GLib dispatches from its own private worker thread: a
    /// `gio::spawn_blocking`/thread-pool I/O completion, a freshly attached
    /// `GFileMonitor` (GTK4Rs/AP-269). No number of turns substitutes for giving the
    /// other thread a chance to run and post back.
    Worker,
}

impl Clock {
    /// A generous per-clock ceiling. A FAILURE bound (GTK4Rs/AP-122), never the
    /// completion signal itself — `done()` observing real state is always what ends
    /// the wait; use the `_for` variants to override it at a call site with a
    /// sharper bound of its own.
    fn default_deadline(self) -> Duration {
        match self {
            Clock::Idle => Duration::from_secs(20),
            Clock::Frame => Duration::from_secs(30),
            Clock::Worker => Duration::from_secs(30),
        }
    }
}

/// The shared mechanism: pump the default main context until `done()` is true or
/// `deadline` elapses, and report whether it converged.
///
/// GTK4Rs/AP-79: the bound is a timeout **source** installed *before* the loop, so a
/// blocking `iteration(true)` with nothing else pending is still guaranteed to
/// return by `deadline` rather than parking forever. `done()` is checked before the
/// watchdog flag on every pass, so a condition that becomes true on the very turn the
/// watchdog also fires still counts as converged, not timed out.
///
/// `deadline` is in the app's time: it is stretched by [`time_scale`] here, the one
/// place every wait in this module passes through.
fn pump(deadline: Duration, mut done: impl FnMut() -> bool) -> bool {
    let deadline = scaled(deadline);
    let ctx = glib::MainContext::default();
    let fired = Rc::new(Cell::new(false));
    let f = Rc::clone(&fired);
    let watchdog = glib::timeout_add_local_once(deadline, move || f.set(true));
    let mut watchdog = Some(watchdog);
    let converged = loop {
        if done() {
            break true;
        }
        if fired.get() {
            break false;
        }
        ctx.iteration(true);
    };
    if let Some(id) = watchdog.take() {
        if !fired.get() {
            id.remove();
        }
    }
    converged
}

/// Pump until `done()` holds, panicking with `what` if `clock`'s default deadline
/// elapses first. Prefer this over [`until_or_for`] wherever a timeout is always a
/// test bug (the common case) — a silently-ignored timeout lets the assertion that
/// follows fail for the wrong reason instead of naming what it was actually waiting
/// for.
pub(crate) fn until(clock: Clock, what: &str, done: impl FnMut() -> bool) {
    until_for(clock, clock.default_deadline(), what, done)
}

/// [`until`], with an explicit deadline instead of `clock`'s default — for a call
/// site with a sharper bound already measured (e.g. "inotify lands in ~60 ms, so 1 s
/// is generous, not a guess").
pub(crate) fn until_for(clock: Clock, deadline: Duration, what: &str, done: impl FnMut() -> bool) {
    assert!(
        pump(deadline, done),
        "pump watchdog ({:?}, {clock:?}) fired waiting for: {what}",
        scaled(deadline)
    );
}

/// Non-panicking, explicit-deadline form of [`until`]: pumps until `done()` or
/// `deadline`, and reports whether it converged. Reach for this only where a caller
/// genuinely branches on convergence rather than always treating a timeout as a bug —
/// every current call site also has its own pre-migration deadline to preserve, which
/// is why there is no bare `until_or` taking `clock`'s default: add one back the day a
/// call site actually wants it (YAGNI, not an oversight).
pub(crate) fn until_or_for(_clock: Clock, deadline: Duration, done: impl FnMut() -> bool) -> bool {
    pump(deadline, done)
}

/// Drain the main loop for a fixed SPAN, with no completion predicate at all —
/// for a call site that needs the loop to run for a while before it has any
/// observable state of its own to poll (e.g. "give the async clipboard read a
/// chance to be dispatched, then go check the buffer"). Unlike [`until`]/[`until_or`],
/// `deadline` here is not a failure bound, it IS the wait — this always consumes the
/// full span, so pick the tightest one the awaited work actually needs. The same
/// shape as `window/rename.rs::pump_for` (left there, not migrated — see the module
/// rustdoc), generalised with an explicit clock for the sites that do route through
/// this module.
pub(crate) fn drain_for(_clock: Clock, deadline: Duration) {
    pump(deadline, || false);
}

/// Pump until every idle queued before this call, above the default idle priority, has
/// run. A drain for a length of time does not promise that on a busy loop.
pub(crate) fn settle_idles() {
    let ran = Rc::new(Cell::new(false));
    let marker = Rc::clone(&ran);
    glib::idle_add_local_once(move || marker.set(true));
    until(Clock::Idle, "the queued idles to run", || ran.get());
}

/// Pump until a popover closed just before this call is past the app's own hover drain
/// ([`after_hover_drain`](crate::widgets::hoverdrain::after_hover_drain)): its events are
/// handled, the tooltip timeout an enter armed has fired while its surface exists, and
/// any release the close scheduled has run.
pub(crate) fn drain_past_tooltip() {
    let display = gtk::gdk::Display::default().expect("a display");
    let past = Rc::new(Cell::new(false));
    let marker = Rc::clone(&past);
    crate::widgets::hoverdrain::after_hover_drain(&display, move || marker.set(true));
    until(Clock::Frame, "the popover hover drain", || past.get());
}

/// Destroy a test window that showed a `set_parent`ed popover, without leaving GTK's
/// tooltip timeout aimed at a destroyed surface (GTK4Rs/AP-117).
///
/// A popover that maps under the pointer receives an enter, and that arms the display's
/// tooltip timeout against the popover — even on a WM-less Xvfb, and whatever the popover
/// holds. `gtk_window_destroy` unrealizes the popover, which nulls its surface, but only a
/// `GtkWindow` clears the tooltip's reference to itself. A timeout still pending then
/// fires in whichever test next turns the loop, and the `GDK_IS_SURFACE` critical aborts
/// that innocent test. So: `close` pops the popovers down (a popdown keeps the surface),
/// [`drain_past_tooltip`] runs, and only then is the window destroyed.
pub(crate) fn destroy_after_tooltip_delay(win: &gtk::Window, close: impl FnOnce()) {
    use gtk::prelude::*;
    close();
    drain_past_tooltip();
    win.destroy();
}

/// The outcome of [`until_stable`]: whether the sampled value went quiet, and the
/// last value seen either way.
///
/// A struct rather than a tuple because BOTH fields are load-bearing and a caller
/// that reads only the value is the bug this exists to prevent — see
/// [`until_stable`]'s note on discarded convergence.
pub(crate) struct Settled<T> {
    /// `true` when the value held still for the whole quiet window; `false` when
    /// `deadline` elapsed with it still moving.
    pub(crate) converged: bool,
    /// The last sample taken, or `None` if `sample` was never called (an immediately
    /// firing deadline).
    pub(crate) value: Option<T>,
}

/// Pump until `sample()` returns the same value for `quiet` uninterrupted, or
/// `deadline` elapses. **This is the honest form of "wait until it stops moving".**
///
/// Two traps this exists to close, both MEASURED on this project's scroll-position
/// guards (`window::scrollsync`), where the hand-rolled version of this wait was
/// reporting `converged` on every call while observing nothing:
///
/// * **A turn count is not a quiet period.** "N consecutive equal samples" is
///   satisfiable in microseconds when the loop spins faster than the work it is
///   waiting on — the guard that prompted this reached its four-equal-samples bar on
///   the minimum possible five turns, every single call, on both a fast and a starved
///   run. So the bar here is a DURATION of no change, and the sampler below
///   guarantees the loop actually turns often enough to measure one. That cadence is
///   a sampling rate, not a completion signal (GTK4Rs/AP-261): what ends the wait is
///   always the observed value going quiet.
/// * **Nothing pending means nothing polled.** `pump`'s `iteration(true)` blocks
///   until some source is ready, so once the app goes idle — exactly the state being
///   waited for — a predicate that only consults the clock would never be evaluated
///   again and the wait would run to its deadline and report failure. Hence the
///   periodic sampler source, installed for the life of the wait and removed after.
///
/// **Sample the quantity that actually moves.** A wait is only as good as what it
/// polls: sampling a value that is cached, or recorded synchronously ahead of the
/// work, observes a constant and reports quiet immediately. That is not this
/// function's job to check, and it is where its caller most easily goes wrong.
///
/// The caller must inspect [`Settled::converged`]. A timeout here means the
/// precondition was never established, and any assertion made on the value after one
/// is measuring the machine rather than the code.
pub(crate) fn until_stable<T: PartialEq>(
    _clock: Clock,
    deadline: Duration,
    quiet: Duration,
    mut sample: impl FnMut() -> T,
) -> Settled<T> {
    // ~60 Hz: fast enough that `quiet` is measured with several samples rather than
    // two, slow enough not to starve the very work being waited for.
    let sampler =
        glib::timeout_add_local(Duration::from_millis(16), || glib::ControlFlow::Continue);
    let mut sampler = Some(sampler);

    // The quiet window is a span of the app's time like the deadline `pump` scales:
    // unscaled, a value that has not STARTED moving yet reads as settled.
    let quiet = scaled(quiet);
    let mut seen: Option<T> = None;
    let mut unchanged_since = std::time::Instant::now();
    let converged = pump(deadline, || {
        let cur = sample();
        if seen.as_ref() != Some(&cur) {
            seen = Some(cur);
            unchanged_since = std::time::Instant::now();
            return false;
        }
        unchanged_since.elapsed() >= quiet
    });

    if let Some(id) = sampler.take() {
        id.remove();
    }
    Settled {
        converged,
        value: seen,
    }
}

/// Pump until `started()` holds, then until `sample()` has held still for `quiet`, and
/// return the settled value; panics naming `what` if either wait reaches `deadline`.
///
/// The form for "GTK has finished doing X" where X's progress is a sampled value (a
/// vadjustment's `upper` while line heights validate). `started` is what tells a value
/// that has not begun moving from one that has finished: before validation starts,
/// `upper` sits still at a one-page value, and a quiet window alone would accept it.
///
/// Never count TURNS for the quiet part. Once the work ends nothing may be left to
/// dispatch, so a "N unchanged turns" predicate is evaluated only when some unrelated
/// source happens to fire: MEASURED under Valgrind, the validation of a 720 018 px
/// document ended with 19 of 200 turns counted, the next one 540 s later, and the 600 s
/// watchdog fired over a finished layout. [`until_stable`]'s sampler is what keeps the
/// loop turning.
pub(crate) fn until_started_then_stable<T: PartialEq + std::fmt::Debug>(
    clock: Clock,
    what: &str,
    deadline: Duration,
    started: impl FnMut() -> bool,
    quiet: Duration,
    sample: impl FnMut() -> T,
) -> T {
    until_for(clock, deadline, &format!("{what} (to start)"), started);
    let settled = until_stable(clock, deadline, quiet, sample);
    assert!(
        settled.converged,
        "pump watchdog ({:?}, {clock:?}) fired waiting for: {what} (still moving at {:?})",
        scaled(deadline),
        settled.value
    );
    settled
        .value
        .expect("a converged wait sampled at least once")
}

#[cfg(test)]
mod tests {
    use super::parse_time_scale;
    use std::env::VarError;

    #[test]
    fn an_unset_scale_is_one_and_a_set_one_is_taken() {
        assert_eq!(parse_time_scale(Err(VarError::NotPresent)), 1);
        assert_eq!(parse_time_scale(Ok("20".into())), 20);
        assert_eq!(parse_time_scale(Ok(" 3\n".into())), 3);
    }

    #[test]
    #[should_panic(expected = "not a whole number of at least 1")]
    fn a_zero_scale_is_refused_rather_than_shortening_every_wait() {
        parse_time_scale(Ok("0".into()));
    }

    #[test]
    #[should_panic(expected = "not a whole number of at least 1")]
    fn a_malformed_scale_is_refused_rather_than_ignored() {
        parse_time_scale(Ok("x20".into()));
    }
}
