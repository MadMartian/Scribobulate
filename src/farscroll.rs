//! `farscroll` — issuing a **far** scroll on a `GtkTextView` whose line heights
//! are not yet validated.
//!
//! A `GtkTextView` does not know how tall its document is until it has laid every
//! line out, and it does that lazily, in 2000-pixel chunks, from an idle. Until
//! that finishes, *every* line past the validation frontier reports the same
//! geometry — `line_yrange` gives `y` = the frontier and `h` = 0 — so a scroll
//! aimed anywhere beyond it cannot be computed, and GTK does not compute it: it
//! parks the request and only honours it if the layout happens to be valid
//! already. Nothing re-issues a parked request, so the scroll is simply lost.
//!
//! This module owns the one way the app answers that: [`after_line_heights_validated`]
//! defers work until validation has finished, and [`wire_buffer_ends_scroll`] uses
//! it to make Ctrl+Home / Ctrl+End land on the real ends of a large document.
//!
//! See GTK4Rs/AP-260 for the two GTK mechanisms involved and the measurements behind
//! the design — including the one that was prototyped and refuted.

/// The neighbouring wait: *"has GTK stopped moving the viewport?"*, which is what a
/// caller RESTORING a reading position needs, where this module's own oracle answers
/// *"is the layout valid?"*, which is what a caller ISSUING a scroll needs. Its own
/// file because the two questions have different answers and different bounds — see
/// its module docs — and because this one is already past the file-size soft limit.
mod settle;

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod place_tests;

/// A caret the reader moves mid-travel retires a buffer-ends key's scroll (TDD 9.33).
/// Its own file for the same reason as `settle`.
mod retire;

/// Whether a new width is still being measured.
mod measuring;
pub(crate) use measuring::{is_rewrapping, note_rewrap};

pub(crate) use settle::after_scroll_settles;

use gtk::glib;
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Run `f` against `view` exactly once, and only if it is still alive AND still
/// realized.
///
/// **The one place the GTK4Rs/AP-128 gate is spelled.** A zombie widget retains its last
/// allocation, so no geometry check can tell it from a live one and `is_realized()` is
/// the exact test — and every deferral in this module needs the same three steps in the
/// same order: upgrade the weak reference, take the one-shot, check realization. Two of
/// them spelled it out independently (F-DRY-A-011); a third would have been free to omit
/// the last step, which fails by running the caller's work against a destroyed view
/// rather than by not compiling.
///
/// `view` is taken already-upgraded because one caller has the upgrade in hand for its
/// own reason (the settle reads it before deciding whether to fire at all).
pub(super) fn run_once_if_live<F: FnOnce(&gtk::TextView)>(
    view: Option<gtk::TextView>,
    once: &Rc<RefCell<Option<F>>>,
) {
    if let (Some(view), Some(f)) = (view, once.borrow_mut().take()) {
        if view.is_realized() {
            f(&view);
        }
    }
}

/// Run `f` once GTK has finished validating `view`'s line heights.
///
/// **Contract.** `f` runs at most once, on the main loop, at a point where
/// `view`'s layout is fully validated — so `line_yrange`, `line_at_y`, the
/// vadjustment's `upper` and any `scroll_to_*` call report and act on real
/// geometry rather than on the validation frontier. `f` does not run at all if
/// the view has been dropped or unrealized in the meantime.
///
/// **Precondition.** None: on an already-validated view `f` runs on the next main
/// loop turn, so callers need not know whether the view is warm.
///
/// **Why this works** (source-identical in GTK 4.6.9 and 4.22.4 — both trees read;
/// the 4.6–4.12 target sits inside that range).
/// `gtk_text_view_invalidate` installs **two** idles, not one, and both outrank the
/// 200 used here:
/// - `first_validate_callback` at `GTK_PRIORITY_RESIZE - 2` = **108**
///   (gtktextview.c:4846). One-shot — it returns `FALSE` and re-arms by
///   *reinstallation*, its flush having removed the source first (:4760).
/// - `incremental_validate_callback` at `GTK_TEXT_VIEW_PRIORITY_VALIDATE` — a
///   *public* macro, `GDK_PRIORITY_REDRAW + 5` = **125** (gtktextview.h:102,
///   gtktextview.c:4854). This is the one that carries the guarantee: it validates
///   2000px per pass and returns `TRUE`, so the source stays attached *and
///   permanently ready*, flipping to `FALSE` only once `gtk_text_layout_is_valid`
///   (:4808-4826).
///
/// **The two are not interchangeable, and it matters which one carries the guarantee.**
/// On the ordinary path it is the 125 source *alone*: the 108 one dispatches once, early,
/// and is gone. They do different work, too — 108's flush routes to
/// `gtk_text_view_validate_onscreen` (the *onscreen* portion), while 125 grinds the whole
/// document to `gtk_text_layout_is_valid`. The 108 source earns its place only when a
/// *re-invalidation* lands on an already-pending oracle: `gtk_text_view_invalidate`
/// reinstalls it, and `flush_first_validate` removes itself *first* (:4760) precisely so
/// an invalidation arriving mid-flush installs a fresh one.
///
/// Do not summarise this as "both gate the oracle". That reading invites the next reader
/// to notice 108 returns `FALSE`, conclude it is redundant, and be *right on the ordinary
/// path and wrong on the re-invalidation path* — an invariant held by two mechanisms,
/// each of which reads as dead code while the other is intact.
/// GLib dispatches only
/// sources at or above the priority of the first ready one it finds — `check`
/// says so in its own comment, *"never dispatch sources with less priority than
/// the first one we choose to dispatch"* (gmain.c:4104-4105, GLib 2.72.4; the
/// floor is enforced by the `break` at :4017), with no anti-starvation escape —
/// and a `g_idle_add_full` source is unconditionally ready (`g_idle_prepare`
/// /`g_idle_check` both `return TRUE`, gmain.c:5909-5921). So "layout
/// invalid" and "a 125-priority idle is permanently ready" are the same
/// condition, which makes a 200-priority idle a *validation has finished* event —
/// the signal GTK otherwise does not expose (`GtkTextLayout` is private in GTK4).
///
/// **Not an absolute, in two ways that matter.**
/// - *Same `GMainContext` only.* A source on another thread-default context is
///   ordered against nothing here.
/// - *A nested main-loop iteration can slip past it.* `g_main_dispatch` blocks a
///   source for the duration of its own callback unless it set
///   `G_SOURCE_CAN_RECURSE` (gmain.c:3397), which `g_idle_add_full` never sets
///   (gmain.c:5997-6019 — priority and callback only), and both `prepare` and
///   `check` `continue` past blocked sources (gmain.c:3717, :4015) *before* the
///   line that raises the floor (:4104), so a blocked source cannot hold it. So
///   a main-loop iteration pumped from *inside*
///   `incremental_validate_callback`'s call stack — anchored-child allocation is
///   the realistic route in this app — can dispatch this idle with the layout
///   still invalid. That is why the callers below do not merely assume validity:
///   an early fire meets an invalid layout, `scroll_to_mark` queues instead of
///   flushing, nothing moves, and the deadline below picks it up. A silent no-op,
///   never a wrong scroll.
/// - *It says "valid now", never "final".* Validation also runs synchronously outside
///   these idles — `gtk_text_layout_validate_yrange` from
///   `gtk_text_view_allocate_children` (inside `size_allocate`), from `flush_scroll` and
///   from `validate_onscreen` — and `size_allocate` is frame-clock paced, so a later
///   layout pass can invalidate and re-validate after `f` has run. Act on the geometry
///   inside `f`; do not carry it forward as settled. No defect is known to arise from
///   this, so do not harden callers against it without a reproduction.
///
/// Note the symmetry, because it is why the deadline is *necessary* rather than
/// belt-and-braces: the guarantee is exactly as strong as "the 125 source stays
/// ready", and that is the same predicate as the starvation risk. The property
/// that makes this idle precise is the property that can starve it.
///
/// The priority is passed explicitly rather than taken from `idle_add_local_once`'s
/// default: it is the entire mechanism, so it is stated where it can be read.
///
/// **Cost of the wait.** `f` runs only when the *whole* document has been laid out,
/// which is seconds on a very large one (measured live: ~18 s for 200 000 lines).
/// That is the price of a correct answer — the document's height is not knowable
/// sooner — so use this for work that would otherwise be *wrong*, not to defer work
/// that merely wants to be late.
///
/// **The bound.** "Permanently ready until valid" is also the failure mode: a layout
/// that never converges starves the idle *by design*, on exactly the documents this
/// exists for. A second source therefore backs it, on a timer rather than an idle,
/// because `g_timeout_add` runs at `G_PRIORITY_DEFAULT` (0) — strictly *above* the
/// validate idle — and so cannot be starved by the thing the idle waits on. It
/// triggers on stalled progress rather than elapsed time, and whichever source runs
/// first wins. So `f` is guaranteed to run: promptly when validation finishes,
/// late and against partial geometry when validation never does. An unbounded hang
/// becomes a bounded degradation.
///
/// **Why `is_realized()` and not `is_mapped()`.** The validate idle is also cleared by
/// `remove_validate_idles`, whose complete set of callers is `unrealize` (:4984),
/// `dispose` (:3917) and `destroy_layout` (:7963) — and `destroy_layout` is reachable
/// only from dispose/finalize, *not* from a buffer swap (`set_buffer` calls
/// `gtk_text_layout_set_buffer` and keeps the layout). So `is_realized()` covers the
/// only case where the widget survives; the rest are teardown, where the weak ref is
/// the guard. `is_mapped()` would be wrong here as well as unnecessary — a realized
/// but unmapped background tab is a legitimate scroll target in this app.
///
/// **But `realized` does not imply "has a viewport".** `_gtk_text_view_scroll_to_iter`
/// computes against `SCREEN_HEIGHT(widget)`, which is 0 on a view that has never been
/// allocated — GTK treats that as a real case (`validate_onscreen` guards
/// `if (SCREEN_HEIGHT (widget) > 0)`, :4718) — and scrolling against a zero viewport
/// lands *wrong*, not nowhere. Scrolling callers must gate on a viewport existing;
/// [`scroll_to_mark_when_ready`] does.
pub(crate) fn after_line_heights_validated<F>(view: &gtk::TextView, f: F)
where
    F: FnOnce(&gtk::TextView) + 'static,
{
    // Weak capture: a strong one would pin the view alive as an unrooted zombie
    // after `window.destroy()` (unrealize is synchronous, finalize is not), and
    // either source below would then fire against it (GTK4Rs/AP-128). `upgrade()` is
    // liveness-only, so the realized state is gated separately.
    let weak = view.downgrade();
    // Whoever gets here first runs it; the loser finds `None` and no-ops. Neither
    // source is ever `.remove()`d — a fired one-shot's `SourceId` must not be
    // (glib 0.21.5 panics on an already-fired id), and letting the loser fire into
    // an empty slot costs one no-op turn.
    let once: Rc<RefCell<Option<F>>> = Rc::new(RefCell::new(Some(f)));
    let run = move |once: &Rc<RefCell<Option<F>>>, weak: &glib::WeakRef<gtk::TextView>| {
        run_once_if_live(weak.upgrade(), once);
    };

    // The precise path: starved until validation finishes (see the doc comment).
    {
        let (once, weak) = (Rc::clone(&once), weak.clone());
        glib::idle_add_local_full(glib::Priority::DEFAULT_IDLE, move || {
            run(&once, &weak);
            glib::ControlFlow::Break
        });
    }

    // The deadline. `g_timeout_add` runs at `G_PRIORITY_DEFAULT` (0) — strictly
    // ABOVE the validate idle at 125 — so it is immune to precisely what the idle
    // above is vulnerable to: a layout that never becomes valid starves the idle
    // forever, and cannot starve this. That inversion is the whole point; a second
    // idle would inherit the same failure.
    //
    // It fires on lack of PROGRESS, not on elapsed time. A legitimately huge
    // document takes as long as it takes (measured live: ~18 s for 200 000 lines),
    // so a fixed 5-10 s deadline would pre-empt the correct answer and re-create the
    // bug on exactly the documents that need it. The predicate is `upper` CHANGED,
    // deliberately not `upper` GREW: the range does not climb monotonically — a
    // re-wrap or a swap can shrink it (measured elsewhere in this codebase thrashing
    // 3552 → 4288 → 5014 → 2604 → 8719) — and a "grew" test would read a legitimate
    // shrink as a stall and fire mid-validation, landing the re-issue on partial
    // heights, which is the one outcome this whole design exists to avoid. Validation
    // replacing a 0-height line with a real one always CHANGES the total, so only a
    // genuinely stalled validator leaves it bit-identical across a full tick. The
    // absolute cap then bounds a range that oscillates instead of settling.
    //
    // The exact `==` on an `f64` is deliberate, not an oversight to be "modernised"
    // into an epsilon comparison: `upper` is INTEGER-derived — `gtk_text_view_set_vadjustment_values`
    // computes `MAX(screen_height, priv->height)` from two `int`s (`GtkTextViewPrivate`
    // :207-208) and widens the result — so no float arithmetic accumulates on that path
    // and there is no drift for an epsilon to absorb. An epsilon would only lose
    // information, and the granularity it would swallow is exactly the one this bug
    // operates at: GNOME/gtk#2205 is a ONE-PIXEL height nudge cancelling a scroll.
    {
        let mut last_upper = f64::NAN;
        let mut ticks = 0u32;
        glib::timeout_add_local(WATCHDOG_TICK, move || {
            let Some(view) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let upper = view.vadjustment().map(|a| a.upper()).unwrap_or(0.0);
            ticks += 1;
            let fire = watchdog_should_fire(upper, last_upper, ticks);
            last_upper = upper;
            if !fire {
                return glib::ControlFlow::Continue; // still laying out — keep waiting
            }
            run(&once, &weak);
            glib::ControlFlow::Break
        });
    }
}

/// How often the deadline checks whether layout validation is still making
/// progress. Long enough that a healthy document is never judged on one slow tick.
const WATCHDOG_TICK: std::time::Duration = std::time::Duration::from_secs(5);

/// Absolute bound on the deadline, for a layout whose height oscillates rather than
/// settling (which would otherwise extend the progress check forever).
const WATCHDOG_MAX_TICKS: u32 = 12;

/// Whether the deadline should give up waiting on this tick.
///
/// Split out from the timer closure so the two subtleties above are pinned by tests
/// rather than only by prose — both are the kind of thing a later "cleanup" reverses:
///
/// * The predicate is `upper` **CHANGED**, deliberately not `upper` **GREW**. The range
///   does not climb monotonically, so a "grew" test would read a legitimate shrink as a
///   stall and fire mid-validation — landing the re-issue on partial heights, the one
///   outcome this design exists to avoid.
/// * The comparison is an exact `==` on an `f64` **on purpose**, because `upper` is
///   integer-derived and no float arithmetic accumulates on that path. An epsilon would
///   swallow exactly the granularity this bug operates at (a one-pixel nudge).
///
/// The first tick passes `f64::NAN` as `last_upper`, and `NAN == NAN` is false — so a
/// fresh watchdog never reads its own uninitialised state as a stall. That is load-bearing,
/// not incidental, which is why it has a test of its own.
fn watchdog_should_fire(upper: f64, last_upper: f64, ticks: u32) -> bool {
    let stalled = upper == last_upper;
    stalled || ticks >= WATCHDOG_MAX_TICKS
}

/// Whether the caret is still at the end the keystroke asked for.
///
/// The caret *is* the generation token for a pending re-issue (see
/// [`wire_buffer_ends_scroll`]): if the reader has moved since, the re-issue is stale and
/// must be abandoned rather than yanking them back. Split out so that rule is testable
/// without a buffer.
fn caret_still_at_requested_end(to_end: bool, iter_is_end: bool, iter_offset: i32) -> bool {
    if to_end {
        iter_is_end
    } else {
        iter_offset == 0
    }
}

/// What a buffer-ends key's re-issue scrolls to, once the layout is valid.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Reissue {
    /// The caret: GTK moved it to the requested end.
    Caret,
    /// The buffer's requested end itself: the caret is hidden, GTK scrolled only the
    /// viewport, and the reader has done nothing since.
    BufferEnd,
    /// Nothing: the reader has moved on.
    StandDown,
}

/// The state a buffer-ends key's re-issue is decided from. `*_at_key` fields are
/// read in the `move-cursor` handler, which runs BEFORE GTK's own (the signal is
/// run-last), so they are what GTK's viewport travel was computed from.
struct ReissueInputs {
    to_end: bool,
    /// A later key took the reader back, or to an end of its own.
    superseded: bool,
    caret_visible: bool,
    caret_at_requested_end: bool,
    caret_offset: i32,
    caret_offset_at_key: i32,
    value: f64,
    value_at_key: f64,
    /// How much longer the page has become since the key.
    grown: f64,
    /// The furthest down the viewport has been since a Ctrl+End (its high-water value).
    furthest_since_key: f64,
}

/// Decide the re-issue (see [`wire_buffer_ends_scroll`]). The hidden-caret half is
/// GTK4Rs/AP-396.
///
/// With the caret hidden — the markdown preview — and the `gtk-keynav-use-caret`
/// setting off (GTK's default), `gtk_text_view_move_cursor` moves only the viewport on
/// Ctrl+Home / Ctrl+End and leaves the insert mark where it was, so the caret cannot
/// be the generation token there. The token becomes the
/// caret NOT having moved (a click moves it) plus the viewport not having been
/// scrolled back against the travel. For Ctrl+End that is a value short of the
/// furthest the viewport has reached since the key: nothing GTK does while laying
/// out moves the value up the document (lines above only gain height, and the
/// re-anchor keeps the top paragraph in place), while GTK's own travel can be cut
/// short anywhere, even at the top — so "short of where GTK's travel was aimed"
/// would misread a cancelled travel as the reader. For Ctrl+Home, a value below
/// where the key was pressed means the reader scrolled down, unless the page has grown by
/// as much since: GTK moves the page down by what the lines above it gain, which cuts its
/// own travel short (MEASURED on GTK 4.6.9 just after a zoom: 61 px below the key's place,
/// and the view stayed there). A scroll by hand retires the key itself ([`forget_ends_key`]). With the setting on, GTK moves the hidden caret like a shown one,
/// and the caret branch applies. Both hold on every GTK from 4.6 (the setting dates
/// from 2016). The 1 px slack is the adjustment's rounding, not a tolerance for movement.
///
/// Where the viewport is does not show a key that has only just begun to scroll it back, so
/// with a hidden caret such a key counts for itself (`superseded`). Without that, a Page Down
/// some 60 ms after a Ctrl+Home was undone when the re-issue came after it. The re-issue is an
/// idle, and where a frame takes longer to paint than the display leaves for it, GTK gets to
/// no idle until the travel ends (MEASURED on GTK 4.6.9 in a window of 5100 by 2800: some
/// 350 ms after the first key, and 3 of 12 presses lost).
fn decide_reissue(i: &ReissueInputs) -> Reissue {
    if i.superseded && !i.caret_visible {
        return Reissue::StandDown;
    }
    // A hidden caret that was at that end already has not been moved by the key: a page
    // rebuilt in place leaves it at the very end. A scroll to it stops a margin short.
    let caret_moved = i.caret_offset != i.caret_offset_at_key;
    if i.caret_at_requested_end && (i.caret_visible || caret_moved) {
        return Reissue::Caret;
    }
    if i.caret_visible || caret_moved {
        return Reissue::StandDown;
    }
    let not_scrolled_back = if i.to_end {
        i.value >= i.furthest_since_key - 1.0
    } else {
        i.value <= i.value_at_key + i.grown.max(0.0) + 1.0
    };
    if not_scrolled_back {
        Reissue::BufferEnd
    } else {
        Reissue::StandDown
    }
}

/// The generation of the render a buffer holds: how many times its text has been
/// rebuilt in place (`preview::build::reset_buffer_for_render`).
///
/// A pending re-issue ([`scroll_to_mark_when_ready`]) outlives the render it was aimed
/// at when the rebuild happens in the SAME buffer object: the caret has not moved and the
/// buffer was not swapped, so neither of the other two supersession tests sees it, yet
/// the mark it carries has been dragged to the start of the emptied buffer
/// (GTK4Rs/AP-172: "am I still current?", never "is the slot empty?").
const RENDER_GENERATION: crate::saferizer::qdata_key::QdataKey<u64> =
    crate::saferizer::qdata_key::QdataKey::new("scrib-render-generation");

/// The render generation `buffer` is on; `0` before its first in-place rebuild.
pub(crate) fn render_generation(buffer: &gtk::TextBuffer) -> u64 {
    RENDER_GENERATION.get(buffer).unwrap_or(0)
}

/// Record that `buffer`'s text is being rebuilt in place, retiring every navigation
/// that was aimed at the previous render.
pub(crate) fn note_buffer_rebuilt(buffer: &gtk::TextBuffer) {
    RENDER_GENERATION.set(buffer, render_generation(buffer).wrapping_add(1));
}

/// Whether a re-issue captured at (`caret_at_call`, `generation_at_call`) still means
/// what it meant: the reader has not moved the caret AND the buffer has not been rebuilt
/// under it. Split out so the rule is testable without a buffer.
fn reissue_still_current(
    caret_at_call: i32,
    caret_now: i32,
    generation_at_call: u64,
    generation_now: u64,
) -> bool {
    caret_at_call == caret_now && generation_at_call == generation_now
}

/// Where the reader was when a deferred scroll was issued: the caret, and the render the
/// buffer held. Every deferred scroll checks it before it runs and stands down if it no
/// longer holds (TDD 9.33).
///
/// **Why a deferred scroll needs it.** One deferred to an idle at `DEFAULT_IDLE` or
/// later cannot run until GTK has laid the whole document out, and on a large document
/// on a slow platform that is seconds (MEASURED on Windows: 2.6-3.7 s for
/// `large-doc.md`). The reader acts in the meantime — Ctrl+End, a click, Go To Line —
/// and a scroll issued for where they WERE then lands over where they are: the editor
/// restore a switch into Edit issues took the view to line 1 under a caret the reader
/// had just put mid-document. A newer scroll of the same kind already retires an older
/// one; this retires it on anything the reader does with the caret.
///
/// The caret is the token because every route a reader moves through — a click, a key,
/// a navigation — sets it. The render generation covers an in-place rebuild, which drags
/// marks without touching the caret ([`note_buffer_rebuilt`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct ReaderPlace {
    caret: i32,
    generation: u64,
}

impl ReaderPlace {
    /// The reader's place in `view` now.
    pub(crate) fn of(view: &gtk::TextView) -> Self {
        let buffer = view.buffer();
        Self {
            caret: buffer.iter_at_mark(&buffer.get_insert()).offset(),
            generation: render_generation(&buffer),
        }
    }

    /// Whether the text has not been rebuilt between the two.
    pub(crate) fn same_render(self, other: Self) -> bool {
        self.generation == other.generation
    }

    /// Whether the reader is still where they were when this was taken: a deferred
    /// scroll that captured it may still run.
    pub(crate) fn still_holds(self, view: &gtk::TextView) -> bool {
        let now = Self::of(view);
        reissue_still_current(self.caret, now.caret, self.generation, now.generation)
    }
}

/// Whether `view` has a viewport to scroll *within*.
///
/// A realized view that has never been allocated has a zero-height text window, and
/// GTK scrolls against that height rather than refusing — so the result is a wrong
/// position, not a no-op. `page_size` is this codebase's established proxy for "the
/// scrollable range is real yet" (GTK4Rs/AP-13); zero means the view is not yet on screen
/// and the caller should leave the position alone.
fn has_viewport(view: &gtk::TextView) -> bool {
    viewport_is_real(view.vadjustment().map(|a| a.page_size()))
}

/// The decision behind [`has_viewport`], over the page size alone.
///
/// Split out so the rule is stated once and testable without a display: a view with
/// no vadjustment at all and one whose adjustment is still a draft (`page_size` 0)
/// are the same answer — not on screen yet, leave the position alone.
fn viewport_is_real(page_size: Option<f64>) -> bool {
    page_size.is_some_and(|p| p > 0.0)
}

thread_local! {
    /// Set while a re-issue presses a buffer-ends key itself ([`Reissue::BufferEnd`]),
    /// so the handler does not take its own press for the reader's. The emission is
    /// synchronous, so a flag around it is exact.
    static REISSUING: Cell<bool> = const { Cell::new(false) };
}

/// A press of a buffer-ends key.
#[derive(Clone, Copy, PartialEq, Eq)]
struct EndsKey {
    to_end: bool,
    /// Tells one press from the next.
    number: u64,
}

/// The newest buffer-ends key on a view, unless a key has taken the reader back since.
const ENDS_KEY: crate::saferizer::qdata_key::QdataKey<EndsKey> =
    crate::saferizer::qdata_key::QdataKey::new("scrib-buffer-ends-key");

fn next_ends_key() -> u64 {
    thread_local! {
        static KEYS: Cell<u64> = const { Cell::new(0) };
    }
    KEYS.with(|keys| {
        keys.set(keys.get().wrapping_add(1));
        keys.get()
    })
}

/// Whether `step`, which moves a shown caret, scrolls the page up or down where the caret is
/// hidden (`gtk_text_view_move_cursor`).
fn scrolls_a_hidden_caret_page(step: gtk::MovementStep) -> bool {
    matches!(
        step,
        gtk::MovementStep::Pages
            | gtk::MovementStep::DisplayLines
            | gtk::MovementStep::Paragraphs
            | gtk::MovementStep::ParagraphEnds
    )
}

/// Make Ctrl+Home / Ctrl+End reach the real ends of a large document in `view`.
///
/// Whether the `move-cursor` being emitted is a buffer-ends key pressed again on GTK's
/// behalf ([`wire_buffer_ends_scroll`]), not one of the reader's.
pub(crate) fn is_reissuing_buffer_ends() -> bool {
    REISSUING.with(Cell::get)
}

/// Wire this once per text view, at the view's construction site. It observes
/// `move-cursor` and, for the buffer-ends step only, re-issues the scroll from
/// [`after_line_heights_validated`], so the request is honoured against the
/// document's true height rather than against however much of it GTK had laid
/// out when the key was pressed.
///
/// The re-issue is skipped if the caret is no longer where the keystroke put it
/// — the caret *is* the generation token, so a later navigation (or the opposite
/// key) supersedes an earlier pending re-issue without any bookkeeping, and a
/// stale one can never yank the reader somewhere they have since left. Skipping the
/// re-issue does not stop a scroll already in flight, so a caret the reader puts on
/// screen mid-travel also ends the travel there ([`retire`]).
///
/// GTK's own cursor movement and its own (doomed) scroll attempt are left
/// untouched: on a warm document they already do the right thing and this adds
/// one redundant, identical scroll.
///
/// Wire this on **every** `GtkTextView` the user can put a caret in — both panes.
/// The preview is read-only, but a read-only view still carries GTK's buffer-ends
/// key bindings and still moves its insert mark, so it has the same defect.
pub(crate) fn wire_buffer_ends_scroll(view: &gtk::TextView) {
    // The emitter is the handler's first argument — never captured, so this
    // closure closes no reference cycle over the view (GTK4Rs/AP-63).
    view.connect_move_cursor(|view, step, count, _extend_selection| {
        if step == gtk::MovementStep::Pages {
            retire::disarm(view); // a page key scrolls for itself, from where a travel leads
        }
        let to_end = count > 0;
        if scrolls_a_hidden_caret_page(step)
            && ENDS_KEY.get(view).is_some_and(|key| key.to_end != to_end)
        {
            ENDS_KEY.steal(view); // the reader goes back: the end is not wanted any more
        }
        if step != gtk::MovementStep::BufferEnds || REISSUING.with(Cell::get) {
            // Every other step moves within or beside the viewport, which is
            // validated by definition — only the buffer ends can be beyond the
            // frontier.
            return;
        }
        let key = EndsKey {
            to_end,
            number: next_ends_key(),
        };
        ENDS_KEY.set(view, key);
        // Read before GTK's own handler runs (`move-cursor` is run-last): the caret and
        // the range GTK's viewport travel is computed from.
        let caret_offset_at_key = {
            let buffer = view.buffer();
            buffer.iter_at_mark(&buffer.get_insert()).offset()
        };
        let adjustment = view.vadjustment();
        let value_at_key = adjustment.as_ref().map_or(0.0, |a| a.value());
        let upper_at_key = adjustment.as_ref().map_or(0.0, |a| a.upper());
        // The high-water value since a Ctrl+End on a hidden caret ([`decide_reissue`]).
        // One compare per emission (Hot-path CAM row 1); disconnected by the re-issue.
        let furthest = Rc::new(Cell::new(value_at_key));
        let watch = (to_end && !view.is_cursor_visible())
            .then(|| adjustment.clone())
            .flatten()
            .map(|adjustment| {
                let furthest = furthest.clone();
                let id = adjustment.connect_value_changed(move |a| {
                    if a.value() > furthest.get() {
                        furthest.set(a.value());
                    }
                });
                (adjustment, id)
            });
        // A click during the travel must end it where the reader clicked; nothing in
        // GTK retires a scroll animation in flight when the caret moves.
        retire::arm(view, to_end);
        after_line_heights_validated(view, move |view| {
            if let Some((adjustment, id)) = watch {
                adjustment.disconnect(id);
            }
            if !has_viewport(view) {
                return;
            }
            let buffer = view.buffer();
            let insert = buffer.get_insert();
            let iter = buffer.iter_at_mark(&insert);
            let decision = decide_reissue(&ReissueInputs {
                to_end,
                superseded: ENDS_KEY.get(view) != Some(key),
                caret_visible: view.is_cursor_visible(),
                caret_at_requested_end: caret_still_at_requested_end(
                    to_end,
                    iter.is_end(),
                    iter.offset(),
                ),
                caret_offset: iter.offset(),
                caret_offset_at_key,
                value: view.vadjustment().map_or(0.0, |a| a.value()),
                value_at_key,
                grown: view.vadjustment().map_or(0.0, |a| a.upper() - upper_at_key),
                furthest_since_key: furthest.get(),
            });
            // `scroll_to_mark`, never `scroll_to_iter`: it schedules rather than
            // forcing validation from wherever it is called (GTK4Rs/AP-22). By now the
            // layout is valid, so it takes GTK's own immediate-flush fast path
            // (gtktextview.c:2790-2795) and GTK computes the destination itself.
            match decision {
                Reissue::StandDown => {}
                Reissue::Caret => {
                    #[expect(clippy::disallowed_methods)]
                    view.scroll_to_mark(&insert, 0.0, false, 0.0, 0.0);
                }
                Reissue::BufferEnd => {
                    // Press the key again, on GTK's behalf: with the caret hidden and
                    // the layout now valid, GTK's own viewport travel aims at the true
                    // `upper - page_size`, so the view rests exactly where a Ctrl+End on
                    // a rendered document does, bottom margin included. A scroll to a
                    // mark at the end would stop with the last line at the bottom edge,
                    // short of that margin. The guard keeps this handler out of it.
                    REISSUING.with(|r| r.set(true));
                    view.emit_move_cursor(
                        gtk::MovementStep::BufferEnds,
                        if to_end { 1 } else { -1 },
                        false,
                    );
                    REISSUING.with(|r| r.set(false));
                }
            }
        });
    });
}

/// The reader has scrolled `view` by hand: a Ctrl+Home or Ctrl+End still waiting for the
/// page to be measured is over.
pub(crate) fn forget_ends_key(view: &gtk::TextView) {
    ENDS_KEY.steal(view);
}

/// Scroll `view` so that `mark` is on screen — now, and again once GTK is able to
/// compute where that actually is.
///
/// **Use this for any navigation to a target the reader is not already looking at**
/// (go to line, a find hit, an outline entry, a link destination). A bare
/// [`TextViewExt::scroll_to_mark`] is banned crate-wide for exactly this reason and
/// `clippy.toml` names this function as the route.
///
/// **Contract.** The scroll is issued immediately, so a laid-out document responds
/// in the same turn and nothing about the warm path changes. If GTK cannot honour
/// it yet — the document is large and still being laid out — the request is
/// *silently discarded* by GTK rather than deferred (GTK4Rs/AP-260), so it is issued a
/// second time from [`after_line_heights_validated`], when it can be computed
/// correctly.
///
/// **Supersession.** The re-issue is abandoned if the caret has moved since, which
/// is the same "does this navigation still mean what it meant?" test
/// [`wire_buffer_ends_scroll`] uses. Every caller here moves the caret to its
/// target, so a later navigation retires an earlier pending re-issue with no
/// generation bookkeeping — and a re-issue can never drag the reader somewhere they
/// have already left. It is ALSO abandoned when the buffer was rebuilt in place since
/// ([`note_buffer_rebuilt`]), which drags the target mark to the start of the emptied
/// buffer without touching the caret. The target mark is carried through
/// [`BufferMark`](crate::saferizer::buffer_mark::BufferMark), so a `set_buffer`
/// swap in the meantime yields `None` rather than the GTK4Rs/AP-89 abort.
///
/// The alignment arguments are GTK's own, passed through unchanged.
pub(crate) fn scroll_to_mark_when_ready(
    view: &gtk::TextView,
    mark: &gtk::TextMark,
    within_margin: f64,
    use_align: bool,
    xalign: f64,
    yalign: f64,
) {
    let buffer = view.buffer();
    let place = ReaderPlace::of(view);
    let target = crate::saferizer::buffer_mark::BufferMark::new(mark.clone(), &buffer);
    stop_kinetic_glide(view);

    // The immediate attempt: correct and sufficient whenever the layout is valid.
    #[expect(clippy::disallowed_methods)]
    view.scroll_to_mark(mark, within_margin, use_align, xalign, yalign);

    after_line_heights_validated(view, move |view| {
        if !place.still_holds(view) {
            return; // superseded — the reader has moved on, or the render was rebuilt
        }
        let buffer = view.buffer();
        if !has_viewport(view) {
            return; // no viewport to scroll within; see `has_viewport`
        }
        let Some(mark) = target.scroll_mark(&buffer) else {
            return; // the buffer was swapped; a fresh render owns the position now
        };
        #[expect(clippy::disallowed_methods)]
        view.scroll_to_mark(mark, within_margin, use_align, xalign, yalign);
    });
}

/// Put `view`, whose text was just replaced, at a place in it before the next frame is
/// painted, so that no frame shows another. `target` names the place by its character
/// offset, and `None` when it no longer matters; `place` then writes the position, and runs
/// whether or not there still is a target. Returns `false`, having arranged nothing, for a
/// view that is not on screen.
///
/// GTK has measured none of the new lines, and a position written over them lands wherever
/// the measuring has got to. So the frame's layout does this:
///
/// 1. GTK's own layout, which measures the line of every embedded table and image wherever
///    it is. The view is still at the top then. Scrolled in, it would be moved once for each
///    of those above it: slow in a long document, and short by its top margin each time on
///    GTK 4.6 (GTK4Rs/AP-321).
/// 2. A second layout, which measures the lines around the place ([`measure_around`]): a few
///    screens, however long the document is.
/// 3. `place`.
///
/// The measuring scrolls both ways, and `place` writes only the vertical position, so the
/// horizontal one is put back first. That also ends the glide towards the measured text's x,
/// which would otherwise shift a wrapped page sideways for good (GTK4Rs/AP-354).
///
/// The frame clock repeats its layout phase for as long as a layout asks for another (up to
/// four times), so all of it happens in the one frame. Lines above the place are measured
/// afterwards, and the caller has to hold the position while they are.
pub(crate) fn place_before_paint(
    view: &gtk::TextView,
    target: impl Fn(&gtk::TextView) -> Option<i32> + 'static,
    place: impl FnOnce() + 'static,
) -> bool {
    let Some(clock) = view.frame_clock() else {
        return false;
    };
    view.queue_resize();
    let view = view.downgrade();
    let measuring = Cell::new(false);
    let across = Cell::new(None);
    let place = Cell::new(Some(place));
    let handler = Rc::new(Cell::new(None));
    let this = Rc::clone(&handler);
    let id = clock.connect_layout(move |clock| {
        if !measuring.replace(true) {
            if let Some(view) = view.upgrade() {
                if let Some(offset) = target(&view) {
                    across.set(view.hadjustment().map(|adj| (adj.value(), adj)));
                    measure_around(&view, offset);
                    view.queue_resize();
                    return;
                }
            }
        }
        if let Some(id) = this.take() {
            clock.disconnect(id);
        }
        if let Some((value, adj)) = across.take() {
            crate::saferizer::scrollpos::jump(&adj, value);
        }
        if let Some(place) = place.take() {
            place();
        }
    });
    handler.set(Some(id));
    true
}

/// The mark, and the tag, [`measure_around`] uses.
const MEASURE_AROUND: &str = "scrib-measure-around";

/// Have GTK measure the lines within two screens of `offset`, ahead of the lines before
/// them, in `view`'s next allocation.
///
/// There is no public call for that. A pending `scroll_to_mark` is the one thing GTK does
/// it for (`gtk_text_view_flush_scroll`, the same in 4.6.9 and 4.22.4), and an allocation
/// attends to it only if something was invalidated since the last scroll
/// (`gtk_text_view_flush_first_validate`), so a tag that counts as changing sizes is put
/// on one character and taken off again.
///
/// The scroll GTK goes on to animate is not wanted: the caller must follow with a plain
/// write of each position, which ends it (GTK4Rs/AP-260).
fn measure_around(view: &gtk::TextView, offset: i32) {
    let buffer = view.buffer();
    let mut start = buffer.iter_at_offset(offset);
    let mark = crate::codeview::move_or_create_mark(&buffer, MEASURE_AROUND, &start);
    #[expect(clippy::disallowed_methods)]
    view.scroll_to_mark(&mark, 0.0, true, 0.0, 0.0);

    let table = buffer.tag_table();
    let tag = table.lookup(MEASURE_AROUND).unwrap_or_else(|| {
        let tag = gtk::TextTag::builder().name(MEASURE_AROUND).rise(0).build();
        table.add(&tag);
        tag
    });
    let mut end = start;
    if !end.forward_char() {
        start.backward_char();
    }
    buffer.apply_tag(&tag, &start, &end);
    buffer.remove_tag(&tag, &start, &end);
}

/// End any kinetic glide the parent `GtkScrolledWindow` of `view` is still running, so
/// the scroll about to be issued is not undone by it. Called by every navigation that
/// scrolls a text pane: [`scroll_to_mark_when_ready`] (the editor's jumps) and the
/// preview's own scroll idle.
///
/// After a wheel burst the scroller decelerates on a frame-clock tick that
/// `set_value`s the adjustment for most of a second, and a plain `set_value` ends a
/// running `animate_to_value` (GTK4Rs/AP-260, GTK4Rs/AP-361): a link or outline jump
/// issued in that window was cancelled in its first frame, so the first click after a
/// wheel scroll did nothing. The deceleration is not gated on `kinetic-scrolling` (it
/// runs from the capture-phase scroll controller's `decelerate`), and GTK has no public
/// cancel. The setter's `else` branch is the only route to `cancel_deceleration`
/// (`gtkscrolledwindow.c:2611`, GTK 4.6.9), and it early-returns on an unchanged value,
/// hence the toggle; the property ends where it started. The toggle also re-phases the
/// scroller's drag/swipe/long-press gestures, harmless here because a programmatic
/// scroll never runs inside a touch drag (GTK4Rs/AP-326).
pub(crate) fn stop_kinetic_glide(view: &impl IsA<gtk::Widget>) {
    let Some(sw) = view.parent().and_downcast::<gtk::ScrolledWindow>() else {
        return;
    };
    let kinetic = sw.is_kinetic_scrolling();
    sw.set_kinetic_scrolling(!kinetic);
    sw.set_kinetic_scrolling(kinetic);
}

/// Start a kinetic glide on `sw` the way a wheel does, for a test: `#[gtktest::test]`
/// cannot synthesise a wheel event, so emit the sequence the scroller's own controllers
/// see. GTK 4.22 glides only inside a smooth-scroll sequence: its `decelerate` handler
/// returns early unless the bubble controller's `scroll` has set the private `scrolling`
/// flag, which takes a `scroll-begin` first (gtkscrolledwindow.c,
/// `scroll_controller_decelerate` / `scroll_controller_scroll`, 4.22.4). 4.6.9 has no
/// such gate. So: begin, one step, then the release's `decelerate` on the capture-phase
/// controller.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) fn start_kinetic_glide_for_test(sw: &gtk::ScrolledWindow) {
    let scroll_ctl = |phase| {
        sw.observe_controllers()
            .into_iter()
            .filter_map(|c| c.ok().and_downcast::<gtk::EventControllerScroll>())
            .find(|c| c.propagation_phase() == phase)
            .expect("the scroller carries a kinetic scroll controller in each phase")
    };
    let bubble = scroll_ctl(gtk::PropagationPhase::Bubble);
    let capture = scroll_ctl(gtk::PropagationPhase::Capture);
    bubble.emit_by_name::<()>("scroll-begin", &[]);
    bubble.emit_by_name::<bool>("scroll", &[&0.0f64, &1.0f64]);
    capture.emit_by_name::<()>("decelerate", &[&0.0f64, &4_000.0f64]);
}

#[cfg(test)]
mod decision_tests {
    use super::*;

    // ---- watchdog_should_fire ------------------------------------------------------
    //
    // These pin the two rules the timer closure's prose argues for. Both are reversible
    // by a plausible "cleanup" (== into >, == into an epsilon compare), and neither is
    // observable from the integration tests, which exercise the healthy path where the
    // watchdog never fires at all.

    #[test]
    fn a_fresh_watchdog_does_not_read_its_own_uninitialised_state_as_a_stall() {
        // The first tick compares against NAN, and NAN == NAN is false. If this ever
        // became true the deadline would fire on tick 1 of every wait, defeating the
        // whole design by re-issuing against partial heights immediately.
        assert!(!watchdog_should_fire(1000.0, f64::NAN, 1));
    }

    #[test]
    fn an_unchanged_range_is_a_stall_and_fires() {
        assert!(watchdog_should_fire(4288.0, 4288.0, 3));
    }

    #[test]
    fn a_growing_range_is_progress_and_keeps_waiting() {
        assert!(!watchdog_should_fire(5014.0, 4288.0, 3));
    }

    #[test]
    fn a_shrinking_range_is_progress_too_and_must_not_be_read_as_a_stall() {
        // CHANGED, not GREW. A re-wrap or swap legitimately shrinks the range (measured
        // in this codebase thrashing 3552 -> 4288 -> 5014 -> 2604 -> 8719). A "grew"
        // predicate would call this a stall and fire mid-validation.
        assert!(!watchdog_should_fire(2604.0, 5014.0, 3));
    }

    #[test]
    fn a_one_pixel_change_still_counts_as_progress() {
        // The exact `==` is deliberate: an epsilon comparison would swallow precisely
        // this granularity, and a one-pixel height nudge cancelling a scroll is the
        // upstream defect this module exists for.
        assert!(!watchdog_should_fire(4288.0, 4287.0, 3));
    }

    #[test]
    fn the_tick_cap_fires_even_while_the_range_is_still_changing() {
        // A range that oscillates instead of settling would extend the progress check
        // forever; the absolute cap bounds it.
        assert!(watchdog_should_fire(8719.0, 2604.0, WATCHDOG_MAX_TICKS));
    }

    #[test]
    fn the_tick_cap_is_a_floor_not_an_equality() {
        // Guards against a `==` that a stray extra tick would step straight over.
        assert!(watchdog_should_fire(8719.0, 2604.0, WATCHDOG_MAX_TICKS + 1));
    }

    // ---- viewport_is_real ----------------------------------------------------------

    #[test]
    fn a_view_with_no_adjustment_has_no_viewport() {
        assert!(!viewport_is_real(None));
    }

    #[test]
    fn a_draft_adjustment_with_zero_page_size_has_no_viewport() {
        // GTK4Rs/AP-13: page_size is this codebase's proxy for "the scrollable range is real
        // yet". Scrolling against a zero viewport lands WRONG, not nowhere.
        assert!(!viewport_is_real(Some(0.0)));
    }

    #[test]
    fn a_positive_page_size_is_a_real_viewport() {
        assert!(viewport_is_real(Some(600.0)));
    }

    // ---- decide_reissue ---------------------------------------------------------------

    /// Ctrl+End pressed on a hidden caret at offset 40, from the top, with 9 000 px laid out.
    fn hidden_end() -> ReissueInputs {
        ReissueInputs {
            to_end: true,
            superseded: false,
            caret_visible: false,
            caret_at_requested_end: false,
            caret_offset: 40,
            caret_offset_at_key: 40,
            value: 9_000.0,
            value_at_key: 0.0,
            grown: 0.0,
            furthest_since_key: 9_000.0,
        }
    }

    #[test]
    fn a_caret_at_the_requested_end_is_scrolled_to_whether_shown_or_hidden() {
        for caret_visible in [true, false] {
            let i = ReissueInputs {
                caret_visible,
                caret_at_requested_end: true,
                caret_offset: 41,
                ..hidden_end()
            };
            assert_eq!(decide_reissue(&i), Reissue::Caret);
        }
    }

    #[test]
    fn a_hidden_caret_already_at_the_end_is_left_and_the_end_key_pressed_again() {
        let i = ReissueInputs {
            caret_at_requested_end: true,
            ..hidden_end()
        };
        assert_eq!(decide_reissue(&i), Reissue::BufferEnd);
    }

    #[test]
    fn a_shown_caret_moved_away_stands_down_however_still_the_viewport_is() {
        let i = ReissueInputs {
            caret_visible: true,
            ..hidden_end()
        };
        assert_eq!(decide_reissue(&i), Reissue::StandDown);
    }

    #[test]
    fn a_hidden_caret_left_alone_after_the_travel_scrolls_to_the_real_end() {
        assert_eq!(decide_reissue(&hidden_end()), Reissue::BufferEnd);
    }

    #[test]
    fn a_key_back_since_the_ends_key_stands_down_wherever_the_page_is() {
        for caret_at_requested_end in [true, false] {
            let i = ReissueInputs {
                superseded: true,
                caret_at_requested_end,
                ..hidden_end()
            };
            assert_eq!(decide_reissue(&i), Reissue::StandDown);
        }
        // A shown caret at the end says that the end is still wanted.
        let i = ReissueInputs {
            superseded: true,
            caret_visible: true,
            caret_at_requested_end: true,
            ..hidden_end()
        };
        assert_eq!(decide_reissue(&i), Reissue::Caret);
    }

    #[test]
    fn a_hidden_caret_moved_by_a_click_stands_down() {
        let i = ReissueInputs {
            caret_offset: 41,
            ..hidden_end()
        };
        assert_eq!(decide_reissue(&i), Reissue::StandDown);
    }

    #[test]
    fn a_reader_who_scrolled_back_up_after_ctrl_end_is_not_yanked_down() {
        let i = ReissueInputs {
            value: 8_000.0,
            ..hidden_end()
        };
        assert_eq!(decide_reissue(&i), Reissue::StandDown);
        let i = ReissueInputs {
            value: 8_999.5,
            ..hidden_end()
        };
        assert_eq!(
            decide_reissue(&i),
            Reissue::BufferEnd,
            "rounding is not a scroll"
        );
    }

    #[test]
    fn a_travel_gtk_cut_short_at_the_top_is_not_mistaken_for_the_reader() {
        // Measured: layout work ended GTK's own travel before it left the top.
        let i = ReissueInputs {
            value: 0.0,
            furthest_since_key: 0.0,
            ..hidden_end()
        };
        assert_eq!(decide_reissue(&i), Reissue::BufferEnd);
    }

    #[test]
    fn ctrl_home_cut_short_by_the_page_growing_is_pressed_again() {
        let grown = ReissueInputs {
            to_end: false,
            caret_visible: false,
            value_at_key: 1_739.0,
            value: 1_799.0,
            grown: 10_819.0,
            ..hidden_end()
        };
        assert!(matches!(decide_reissue(&grown), Reissue::BufferEnd));
    }

    #[test]
    fn a_reader_who_scrolled_back_down_after_ctrl_home_is_not_yanked_up() {
        let home = ReissueInputs {
            to_end: false,
            value: 0.0,
            value_at_key: 5_000.0,
            ..hidden_end()
        };
        assert_eq!(decide_reissue(&home), Reissue::BufferEnd);
        let i = ReissueInputs {
            value: 6_000.0,
            ..home
        };
        assert_eq!(decide_reissue(&i), Reissue::StandDown);
    }

    // ---- caret_still_at_requested_end ----------------------------------------------

    #[test]
    fn a_caret_left_at_the_buffer_end_still_wants_its_end_scroll() {
        assert!(caret_still_at_requested_end(true, true, 12_345));
    }

    #[test]
    fn a_caret_moved_away_from_the_end_supersedes_the_pending_re_issue() {
        assert!(!caret_still_at_requested_end(true, false, 12_345));
    }

    #[test]
    fn a_caret_left_at_offset_zero_still_wants_its_start_scroll() {
        assert!(caret_still_at_requested_end(false, false, 0));
    }

    #[test]
    fn a_caret_moved_away_from_the_start_supersedes_the_pending_re_issue() {
        assert!(!caret_still_at_requested_end(false, false, 1));
    }

    #[test]
    fn the_two_directions_are_judged_by_different_tests_not_one_shared_one() {
        // A caret at the end of an EMPTY buffer is both is_end() and offset 0, so a
        // single shared predicate would answer the same for opposite requests. This
        // pins that each direction reads its own field.
        assert!(caret_still_at_requested_end(true, true, 0));
        assert!(caret_still_at_requested_end(false, true, 0));
        // ...and that a non-empty end position is NOT accepted as a start position.
        assert!(!caret_still_at_requested_end(false, true, 500));
    }

    // ---- reissue_still_current -----------------------------------------------------

    #[test]
    fn a_reissue_is_current_only_while_both_the_caret_and_the_render_are_unchanged() {
        assert!(reissue_still_current(40, 40, 3, 3));
        // The reader moved the caret: the long-standing supersession test.
        assert!(!reissue_still_current(40, 41, 3, 3));
        // The buffer was rebuilt in place under an unmoved caret: the case the caret
        // alone cannot see, because the rebuild moves the target MARK, not the caret.
        assert!(!reissue_still_current(40, 40, 3, 4));
    }
}

/// `view` in a scroller, in a window of the tests' usual size, presented.
#[cfg(all(test, feature = "gtk-integration-tests"))]
fn windowed(view: &impl IsA<gtk::Widget>) -> (gtk::ScrolledWindow, gtk::Window) {
    let scroller = gtk::ScrolledWindow::new();
    scroller.set_child(Some(view));
    let window = gtk::Window::new();
    window.set_default_size(800, 600);
    window.set_child(Some(&scroller));
    window.present();
    (scroller, window)
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;

    #[gtktest::test]
    fn an_in_place_rebuild_advances_the_buffers_render_generation() {
        let buffer = gtk::TextBuffer::new(None);
        assert_eq!(render_generation(&buffer), 0);
        note_buffer_rebuilt(&buffer);
        note_buffer_rebuilt(&buffer);
        assert_eq!(render_generation(&buffer), 2);
        // Per buffer, never process-wide.
        assert_eq!(render_generation(&gtk::TextBuffer::new(None)), 0);
    }
    use crate::window::build_tab_editor;

    /// Big enough that GTK is still validating line heights when the key is
    /// pressed — the whole precondition of the defect. At 8 000 lines validation
    /// finishes inside the first frames and every assertion here passes with the
    /// fix removed (verified), so a smaller fixture would be a vacuous test.
    const LINES: usize = 20_000;

    /// Where the supersession test parks the caret: far enough down that scrolling
    /// to it is unmistakable in the viewport.
    const FAR_LINE: i32 = 15_000;

    /// A presented editor over a `LINES`-line document, pumped only far enough to
    /// allocate. NOT pumped to a settled layout: a harness that lets validation
    /// finish first removes the precondition and the test passes on broken code
    /// (GTK4Rs/AP-78).
    pub(super) fn cold_editor() -> (
        sourceview::Buffer,
        sourceview::View,
        gtk::ScrolledWindow,
        gtk::Window,
    ) {
        let body: String = (0..LINES)
            .map(|i| format!("Line {i} — {}\n", "lorem ipsum dolor sit amet ".repeat(4)))
            .collect();
        let (buffer, view) = build_tab_editor(&body);
        let (scroller, window) = windowed(&view);
        pump_until_sized(&scroller);
        (buffer, view, scroller, window)
    }

    /// How long `upper` must hold one value before the layout counts as validated: a
    /// span of time, not of turns (`testpump::until_started_then_stable` says why).
    /// Validation chunks run back to back, so the gap between two changes is a frame
    /// or less natively (MEASURED at most 211 ms under Valgrind, against this span
    /// stretched twentyfold there).
    const SETTLED_QUIET: std::time::Duration = std::time::Duration::from_millis(250);

    /// Pump until GTK has finished validating line heights, judged by the vadjustment's
    /// range CONVERGING rather than by crossing a pixel threshold.
    ///
    /// **This exists because the obvious version is a portability bug.** It was
    /// `pump_until(.., || adjustment.upper() > 600_000.0)`, and that passed only on the
    /// platform it was calibrated on. Measured settled `upper` for this fixture:
    ///
    /// | platform | settled `upper` | `> 600_000`? |
    /// |---|---|---|
    /// | Linux / X11 | 702 018 px | yes |
    /// | Windows, macOS | 540 014 px | **no — unsatisfiable** |
    ///
    /// The constant sat *between* the platforms. Validation completed on all three
    /// (measured: 267 chunks, converged) and the predicate stayed false on two, so the
    /// only reachable outcome there was `pump_until`'s 30 s watchdog — a green test
    /// where it was written and a guaranteed timeout everywhere else. A document's
    /// settled height is a font-metric question, so **no constant can stand in for
    /// "laid out"**; only convergence can. Eight of this module's nine pump sites
    /// already used relative oracles and none of them failed — the one absolute site was
    /// the one that broke, which was visible in the file before anyone measured
    /// anything.
    ///
    /// Two details that are load-bearing rather than incidental:
    /// * The predicate is `upper` **unchanged in VALUE**, not "no longer notifying".
    ///   `upper` emits at least one further *same-value* `notify` after validation
    ///   finishes (measured +8–10 ms, GTK 4.22.4), so an oracle counting notifications
    ///   reports a false "still validating".
    /// * It waits for a change **first**. Otherwise the initial pre-validation value —
    ///   momentarily stable while nothing has been laid out yet — would satisfy a bare
    ///   stability test and report a cold view as settled. `cold_editor` deliberately
    ///   stops pumping the moment a viewport exists (GTK4Rs/AP-78), so the range really is
    ///   still tiny at that point: 567 px against a settled 540 014.
    ///
    /// Callers take this helper rather than writing a predicate, so a second absolute
    /// threshold cannot reappear one test at a time.
    pub(super) fn pump_until_layout_validated(adjustment: &gtk::Adjustment) {
        let initial = adjustment.upper();
        crate::testpump::until_started_then_stable(
            crate::testpump::Clock::Idle,
            "layout validation to finish",
            std::time::Duration::from_secs(30),
            || adjustment.upper() != initial,
            SETTLED_QUIET,
            || adjustment.upper(),
        );
    }

    /// A few turns of the loop, until the scroller has a viewport.
    fn pump_until_sized(scroller: &gtk::ScrolledWindow) {
        let ctx = glib::MainContext::default();
        for _ in 0..200 {
            ctx.iteration(false);
            if scroller.vadjustment().page_size() > 0.0 {
                break;
            }
        }
    }

    /// Pump until `done()`, or panic naming `what`. `crate::testpump::until_for`
    /// under `Clock::Idle` with this module's own 30s deadline (M31) — the
    /// deadline is kept explicit rather than `Idle`'s 20s default so this
    /// module's nine call sites keep their original margin unchanged.
    fn pump_until(what: &str, done: impl FnMut() -> bool) {
        crate::testpump::until_for(
            crate::testpump::Clock::Idle,
            std::time::Duration::from_secs(30),
            what,
            done,
        );
    }

    /// **Ctrl+End reaches the last line of a document GTK has not finished
    /// laying out.**
    ///
    /// The bottom of the document is `upper - page_size`, and `upper` is not
    /// known until every line height is validated. Pre-fix this asserts the
    /// measured defect: the viewport does not move at all (`value` stays 0) while
    /// `upper` climbs past it, because GTK parked the scroll request and nothing
    /// ever re-issued it.
    #[gtktest::test]
    fn ctrl_end_reaches_the_bottom_of_a_document_still_being_laid_out() {
        let _motion = crate::testmotion::AnimatedScrolls::pin();
        let (_buffer, view, scroller, window) = cold_editor();
        let adjustment = scroller.vadjustment();
        assert!(
            adjustment.upper() < 20_000.0,
            "precondition: the layout must still be unvalidated when the key is \
             pressed — upper was already {:.0}, so this fixture no longer exercises \
             the defect (GTK4Rs/AP-78)",
            adjustment.upper()
        );

        view.emit_move_cursor(gtk::MovementStep::BufferEnds, 1, false);

        let bottom = || (adjustment.upper() - adjustment.page_size()).max(0.0);
        pump_until("the viewport to reach the bottom", || {
            adjustment.value() >= bottom() - 1.0
        });

        assert!(
            adjustment.value() >= bottom() - 1.0,
            "Ctrl+End must land on the last line: value {:.0}, bottom {:.0} \
             (upper {:.0}, page {:.0})",
            adjustment.value(),
            bottom(),
            adjustment.upper(),
            adjustment.page_size()
        );
        window.destroy();
    }

    /// **Ctrl+Home reaches the first line of a document GTK has not finished
    /// laying out.**
    ///
    /// The top needs no geometry at all — it is 0 — yet pre-fix this also fails,
    /// by the *other* GTK mechanism: `scroll_to_mark` scrolls by animating the
    /// adjustment, and the validation idle's own `set_value` re-anchor cancels a
    /// running animation, so the viewport stops a fraction of the way up
    /// (measured 30 000 → 23 107 of a target 0) and stays there.
    #[gtktest::test]
    fn ctrl_home_reaches_the_top_of_a_document_still_being_laid_out() {
        let _motion = crate::testmotion::AnimatedScrolls::pin();
        let (_buffer, view, scroller, window) = cold_editor();
        let adjustment = scroller.vadjustment();
        pump_until("a scrollable range to exist", || {
            adjustment.upper() - adjustment.page_size() > 30_000.0
        });
        crate::saferizer::scrollpos::jump(&adjustment, 30_000.0);

        view.emit_move_cursor(gtk::MovementStep::BufferEnds, -1, false);

        pump_until("the viewport to reach the top", || {
            adjustment.value() <= 0.0
        });
        assert_eq!(
            adjustment.value(),
            0.0,
            "Ctrl+Home must land on the first line, not part of the way there"
        );
        window.destroy();
    }

    /// **A far navigation reaches its target on a document still being laid out.**
    ///
    /// This is Go To Line / a find hit / an outline entry, not the buffer ends —
    /// the same root cause with an interior target. Pre-fix, a cold 40 000-line
    /// document sent Go To Line 30 000 to line 177 and left it there.
    #[gtktest::test]
    fn a_far_navigation_reaches_its_target_on_a_document_still_being_laid_out() {
        let _motion = crate::testmotion::AnimatedScrolls::pin();
        let (buffer, view, scroller, window) = cold_editor();
        let adjustment = scroller.vadjustment();
        assert!(
            adjustment.upper() < 20_000.0,
            "precondition: the layout must still be unvalidated (GTK4Rs/AP-78)"
        );

        let target = buffer
            .iter_at_line(FAR_LINE)
            .expect("the fixture is that long");
        buffer.place_cursor(&target);
        let mark = buffer.create_mark(None, &target, true);
        #[expect(
            clippy::disallowed_methods,
            reason = "this module's own test of the call itself"
        )]
        scroll_to_mark_when_ready(view.upcast_ref(), &mark, 0.0, true, 0.0, 0.5);

        pump_until("the viewport to reach the target line", || {
            let (top, _) = view.line_at_y(adjustment.value() as i32);
            (top.line() - FAR_LINE).abs() < 40
        });

        let (top, _) = view.line_at_y(adjustment.value() as i32);
        assert!(
            (top.line() - FAR_LINE).abs() < 40,
            "a navigation to line {FAR_LINE} must arrive there, not stop where the \
             layout happened to have got to — the viewport is showing line {}",
            top.line()
        );
        window.destroy();
    }

    /// **The read-only preview pane has the same keys and the same defect.**
    ///
    /// Read-only does not exempt a `GtkTextView`: GTK's buffer-ends bindings live on
    /// the view, not on editability. Wiring one pane and not the other is exactly
    /// the surface-shaped gap GEP-10 records.
    #[gtktest::test]
    fn ctrl_end_reaches_the_bottom_of_the_preview_pane_too() {
        let _motion = crate::testmotion::AnimatedScrolls::pin();
        let view = crate::codeview::CodePreviewView::new();
        let body: String = (0..LINES)
            .map(|i| format!("Line {i} — {}\n", "lorem ipsum dolor sit amet ".repeat(4)))
            .collect();
        view.buffer().set_text(&body);
        let (scroller, window) = windowed(&view);
        pump_until_sized(&scroller);
        let adjustment = scroller.vadjustment();

        view.emit_move_cursor(gtk::MovementStep::BufferEnds, 1, false);

        let bottom = || (adjustment.upper() - adjustment.page_size()).max(0.0);
        pump_until("the preview viewport to reach the bottom", || {
            adjustment.value() >= bottom() - 1.0
        });
        assert!(
            adjustment.value() >= bottom() - 1.0,
            "Ctrl+End in the preview must land on the last line: value {:.0}, bottom {:.0}",
            adjustment.value(),
            bottom()
        );
        window.destroy();
    }

    /// **Ctrl+End reaches the bottom of a view whose caret is hidden.**
    ///
    /// The markdown preview hides its caret (`preview/render.rs`). With the caret
    /// hidden, GTK's buffer-ends binding scrolls the viewport and leaves the insert
    /// mark where it was, so the re-issue cannot use the caret as its token: it
    /// stood down every time, and the view stopped at the bottom of whatever GTK had
    /// laid out at the keypress (measured on Windows: about a tenth of the document).
    ///
    /// The caret is placed at the top before the key: `set_text` leaves it at the end
    /// (the insert mark has right gravity), which would make the caret look as if GTK
    /// had moved it there.
    #[gtktest::test]
    fn ctrl_end_reaches_the_bottom_of_a_view_whose_caret_is_hidden() {
        let _motion = crate::testmotion::AnimatedScrolls::pin();
        let view = gtk::TextView::new();
        view.set_editable(false);
        view.set_cursor_visible(false);
        // The preview has padding below its last line; a re-issue that stops with the
        // last line at the bottom edge would rest this far short of the true bottom.
        view.set_bottom_margin(16);
        view.set_wrap_mode(gtk::WrapMode::WordChar);
        wire_buffer_ends_scroll(&view);
        let body: String = (0..LINES)
            .map(|i| format!("Line {i} — {}\n", "lorem ipsum dolor sit amet ".repeat(4)))
            .collect();
        view.buffer().set_text(&body);
        view.buffer().place_cursor(&view.buffer().start_iter());
        let (scroller, window) = windowed(&view);
        pump_until_sized(&scroller);
        let adjustment = scroller.vadjustment();
        assert!(
            adjustment.upper() < 20_000.0,
            "precondition: the layout must still be unvalidated when the key is \
             pressed — upper was already {:.0}",
            adjustment.upper()
        );

        view.emit_move_cursor(gtk::MovementStep::BufferEnds, 1, false);

        // With the caret hidden, GTK may animate to the bottom of the PARTIAL layout
        // at once, so "at the bottom" alone can hold mid-validation. Require it to hold
        // with `upper` unchanged for a full second of wall time.
        let bottom = || (adjustment.upper() - adjustment.page_size()).max(0.0);
        {
            let adjustment = adjustment.clone();
            let mut since: Option<(std::time::Instant, f64)> = None;
            pump_until(
                "the hidden-caret viewport to rest at the final bottom",
                move || {
                    let upper = adjustment.upper();
                    let at_bottom =
                        adjustment.value() >= (upper - adjustment.page_size()).max(0.0) - 1.0;
                    match since {
                        Some((t, u)) if at_bottom && u == upper => {
                            t.elapsed() >= std::time::Duration::from_secs(1)
                        }
                        _ => {
                            since = at_bottom.then(|| (std::time::Instant::now(), upper));
                            false
                        }
                    }
                },
            );
        }
        assert!(
            adjustment.value() >= bottom() - 1.0,
            "Ctrl+End with the caret hidden must land on the last line: value {:.0}, bottom {:.0}",
            adjustment.value(),
            bottom()
        );
        window.destroy();
    }

    /// **A queued scroll survives an adjustment write into its own view.**
    ///
    /// `gtk_text_view_value_changed` **destroys** `first_validate_idle`
    /// (gtktextview.c:8437-8443), the only thing that ever consumes a `GtkTextView`'s
    /// pending scroll — so any write to a view's adjustment orphans a scroll *that
    /// view* had queued. Per-view, which is the detail that decides how to aim this:
    /// an earlier version of this test wrote into a second view over the same buffer
    /// and therefore exercised nothing.
    ///
    /// This app writes adjustments from split-pane sync, reading-position restore and
    /// outline navigation, so the collision is reachable in ordinary use. It passes
    /// because the re-issue does not depend on GTK's pending scroll surviving — the
    /// property that makes the fix robust to every adjustment write in the app, and
    /// the reason it sidesteps GNOME/gtk#7507 and #2205 rather than working around them.
    /// [`gtk_own_pending_scroll_is_destroyed_by_a_write_to_its_view`] is the control
    /// showing GTK alone does not survive it.
    #[gtktest::test]
    fn a_queued_scroll_survives_a_write_into_its_own_view() {
        let _motion = crate::testmotion::AnimatedScrolls::pin();
        let (_buffer, view, scroller, window) = cold_editor();
        let adjustment = scroller.vadjustment();

        view.emit_move_cursor(gtk::MovementStep::BufferEnds, 1, false);
        // Land the write while the scroll is still pending — the collision itself.
        for _ in 0..30 {
            glib::MainContext::default().iteration(false);
        }
        crate::saferizer::scrollpos::jump(&adjustment, 250.0);

        let bottom = || (adjustment.upper() - adjustment.page_size()).max(0.0);
        pump_until("the scroll to arrive despite the write", || {
            adjustment.value() >= bottom() - 1.0
        });
        assert!(
            adjustment.value() >= bottom() - 1.0,
            "an adjustment write must not orphan this view's own queued Ctrl+End: \
             value {:.0} of a bottom {:.0}",
            adjustment.value(),
            bottom()
        );
        window.destroy();
    }

    /// **Control: GTK's own pending scroll does NOT survive that write.**
    ///
    /// A bare `GtkTextView` — no wiring from this module — on a **fully laid out**
    /// document, so that GTK's own `scroll_to_mark` arrives unaided and the write is
    /// the only variable. A cold view is the wrong fixture here: it fails to arrive
    /// for the *other* reason (the request is never flushed at all), so the write
    /// would evidence nothing. Warm, the scroll takes GTK's immediate-flush path and
    /// what the write destroys is the ~200 ms animation carrying it — GNOME/gtk#2205.
    ///
    /// Without the write the view reaches the end; with it, it does not. That is the
    /// characterisation of the GTK defect itself, and the evidence that applications
    /// lose scrolls through their own ordinary adjustment writes and not merely
    /// through GTK's internal ones.
    #[gtktest::test]
    fn gtk_own_pending_scroll_is_destroyed_by_a_write_to_its_view() {
        let _motion = crate::testmotion::AnimatedScrolls::pin();
        /// Big enough that the end is far off screen (so arriving is a real event),
        /// small enough to lay out fully in the settle below.
        const SMALL: usize = 4_000;

        let build = || {
            let view = gtk::TextView::new();
            view.set_wrap_mode(gtk::WrapMode::Word);
            let body: String = (0..SMALL)
                .map(|i| format!("Line {i} — {}\n", "lorem ipsum dolor sit amet ".repeat(4)))
                .collect();
            view.buffer().set_text(&body);
            let (scroller, window) = windowed(&view);
            // Pump until layout validation has FINISHED — the same starved-idle
            // signal this module is built on, used here to establish the fixture.
            let done = std::rc::Rc::new(std::cell::Cell::new(false));
            let d = std::rc::Rc::clone(&done);
            glib::idle_add_local_full(glib::Priority::DEFAULT_IDLE, move || {
                d.set(true);
                glib::ControlFlow::Break
            });
            let ctx = glib::MainContext::default();
            for _ in 0..20000 {
                ctx.iteration(false);
                if done.get() {
                    break;
                }
            }
            (view, scroller, window)
        };
        // The scroll is carried by a ~200 ms frame-clock ANIMATION, so this has to
        // pass real time, not just turns: `iteration(false)` in a tight loop never
        // advances the frame clock's timer source and the animation cannot progress.
        let settle = |adjustment: &gtk::Adjustment| {
            let ctx = glib::MainContext::default();
            let t0 = std::time::Instant::now();
            while t0.elapsed() < std::time::Duration::from_millis(1200) {
                ctx.iteration(false);
                std::thread::sleep(std::time::Duration::from_millis(4));
            }
            adjustment.value() >= (adjustment.upper() - adjustment.page_size()).max(0.0) - 1.0
        };

        // Positive control: unaided, it arrives. Without this the test could pass
        // because nothing ever worked, which would evidence nothing (GEP-12).
        let (view, scroller, window) = build();
        view.emit_move_cursor(gtk::MovementStep::BufferEnds, 1, false);
        let arrived_unaided = settle(&scroller.vadjustment());
        window.destroy();
        assert!(
            arrived_unaided,
            "precondition: at {SMALL} lines a bare GtkTextView must reach the end on \
             its own, or this fixture cannot isolate the write's effect"
        );

        // Same again, with one adjustment write landing while the scroll is pending.
        let (view, scroller, window) = build();
        let adjustment = scroller.vadjustment();
        let start = adjustment.value();
        view.emit_move_cursor(gtk::MovementStep::BufferEnds, 1, false);
        // Write at the scroll's FIRST visible step, not after a fixed number of turns. A
        // turn count is not a duration (GTK4Rs/AP-261): on the Windows runner 30 turns
        // outlasted the ~200 ms animation, the scroll had arrived, and the write merely
        // moved a finished scroll away — the assertion below passed with nothing
        // destroyed. Real time has to pass for the frame clock to tick.
        let ctx = glib::MainContext::default();
        let t0 = std::time::Instant::now();
        while adjustment.value() == start && t0.elapsed() < std::time::Duration::from_secs(2) {
            ctx.iteration(false);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        // The write must land while the scroll is under way: moved, not arrived. Under
        // reduced motion (GTK >= 4.24) the first step IS the arrival, because the scroll
        // jumps. The pin above prevents that; this says so if it ever fails to.
        let (before_write, bottom_before_write) = (
            adjustment.value(),
            adjustment.upper() - adjustment.page_size(),
        );
        assert!(
            before_write > start && before_write < bottom_before_write - 1.0,
            "precondition: the scroll must be in flight when the write lands — moved off \
             {start:.0} and short of {bottom_before_write:.0} — but it reads \
             {before_write:.0}, so it did not animate and this run cannot evidence what a \
             write does to one"
        );
        crate::saferizer::scrollpos::jump(&scroller.vadjustment(), 250.0);
        let arrived_after_write = settle(&scroller.vadjustment());
        let (value, bottom) = (
            scroller.vadjustment().value(),
            scroller.vadjustment().upper() - scroller.vadjustment().page_size(),
        );
        window.destroy();

        assert!(
            !arrived_after_write,
            "GTK's own pending scroll is expected to be DESTROYED by a write to its \
             view (value {value:.0} of {bottom:.0}). If this now arrives, GTK has \
             fixed #7507/#2205 — verify against the current GTK and, if so, this \
             module's re-issue may be reducible. Do not simply delete this test."
        );
    }

    /// **A pending re-issue never yanks a reader who has since navigated away.**
    ///
    /// The deferred scroll can sit for seconds on a large document. Its licence to
    /// act is the caret still being where the keystroke put it, so moving the
    /// caret in the meantime must silently retire it — otherwise the re-issue
    /// would drag the reader off to wherever the caret has since gone, seconds
    /// after they stopped asking for it.
    ///
    /// The caret is moved somewhere FAR, not somewhere near: the two outcomes have
    /// to be distinguishable. Parked near the top, "the gate held" and "the gate
    /// was skipped and scrolled to the caret" produce the same viewport, and the
    /// test passes with the gate deleted — which is what an earlier version of it
    /// did.
    ///
    /// **So the assertion is "the caret's line is not on screen", never "the viewport
    /// did not move".** The keystroke also queues GTK's OWN scroll, against a copy of the
    /// end position taken when the key was pressed, and moving the caret afterwards
    /// does not retarget it. Whether that scroll arrives is GTK's business, not this
    /// module's: GTK animates it, and the animation dies on the first chunk of
    /// validation (value stays near the top), unless the reduced-motion setting is on.
    /// From GTK 4.24 `gtk_adjustment_animate_to_value` jumps instead of animating when
    /// it is, and the view then follows the end down as validation grows the range
    /// (measured on the GitHub macOS runner, whose image has Reduce Motion on: value
    /// 559 414 of 560 014, top line 19 979). Both resting places are legitimate; the
    /// only illegitimate one is the caret's line, which is where the gate-less re-issue
    /// lands under either setting (measured: top line 14 979 and 15 000).
    /// That is why this test, alone in this module, does not pin reduced motion off
    /// ([`crate::testmotion`]): it does not depend on GTK's scroll animating.
    #[gtktest::test]
    fn a_superseded_buffer_ends_scroll_is_abandoned() {
        let (buffer, view, scroller, window) = cold_editor();
        let adjustment = scroller.vadjustment();

        view.emit_move_cursor(gtk::MovementStep::BufferEnds, 1, false);
        // Same turn: the caret goes somewhere far away before the deferred
        // re-issue can run.
        let elsewhere = buffer
            .iter_at_line(FAR_LINE)
            .expect("the fixture has that many lines");
        buffer.place_cursor(&elsewhere);

        pump_until_layout_validated(&adjustment);
        // Run the loop on, so a re-issue would have had every chance. A span of time, not
        // a count of turns: with the layout settled nothing may be left to dispatch, and
        // a count then waits on whatever unrelated source fires next (MEASURED under
        // Valgrind: fewer than 200 turns in the whole 600 s watchdog).
        crate::testpump::drain_for(crate::testpump::Clock::Idle, SETTLED_QUIET * 2);

        let caret_line = buffer
            .iter_at_line(FAR_LINE)
            .expect("the fixture has that many lines");
        let (line_y, line_height) = view.line_yrange(&caret_line);
        let (shown_from, shown_to) = (
            adjustment.value(),
            adjustment.value() + adjustment.page_size(),
        );
        let caret_line_on_screen =
            f64::from(line_y) < shown_to && f64::from(line_y + line_height) > shown_from;
        let (top, _) = view.line_at_y(shown_from as i32);
        assert!(
            !caret_line_on_screen,
            "a Ctrl+End whose caret has moved on must not scroll to the caret — the \
             viewport is showing line {} (value {shown_from:.0}), and line {FAR_LINE} is \
             where the caret went, so the deferred scroll ran when it had no licence to",
            top.line(),
        );
        window.destroy();
    }

    /// **An editor jump issued while the scroller is still gliding lands** (TDD 2.17,
    /// an outline jump in Edit mode). The editor's jumps come through
    /// [`scroll_to_mark_when_ready`], so the glide stop has to live there as well as in
    /// the preview's scroll idle, or a wheel glide cancels the jump's animation in its
    /// first frame. The in-body control asserts the glide really moved the adjustment.
    ///
    /// Mutation check: removing the `stop_kinetic_glide` call from
    /// `scroll_to_mark_when_ready` fails the landing assertion here.
    #[gtktest::test]
    fn an_editor_jump_issued_during_a_kinetic_glide_still_lands() {
        use crate::testpump::{drain_for, until, Clock};
        use std::time::Duration;
        let _motion = crate::testmotion::AnimatedScrolls::pin();
        let body: String = (0..2_000).map(|i| format!("Line {i}\n")).collect();
        let (buffer, view) = build_tab_editor(&body);
        let (scroller, window) = windowed(&view);
        let vadj = scroller.vadjustment();
        {
            let vadj = vadj.clone();
            until(Clock::Frame, "the document's height to settle", move || {
                vadj.page_size() > 0.0 && vadj.upper() > vadj.page_size() * 20.0
            });
        }
        crate::saferizer::scrollpos::jump(&vadj, vadj.upper() / 2.0);
        drain_for(Clock::Frame, Duration::from_millis(300));

        let before_glide = vadj.value();
        crate::farscroll::start_kinetic_glide_for_test(&scroller);
        drain_for(Clock::Frame, Duration::from_millis(60));
        let glided = vadj.value() - before_glide;

        let target_line = 200;
        let target = buffer.iter_at_line(target_line).expect("line 200 exists");
        buffer.place_cursor(&target);
        #[expect(
            clippy::disallowed_methods,
            reason = "the function under test; a bare editor has no split sync to lead"
        )]
        scroll_to_mark_when_ready(view.upcast_ref(), &buffer.get_insert(), 0.0, true, 0.0, 0.0);
        drain_for(Clock::Frame, Duration::from_millis(2_000));
        let (top, _) = view.line_at_y(view.visible_rect().y());
        let top_line = top.line();
        window.destroy();
        assert!(
            glided > 0.0,
            "precondition: the emitted deceleration must move the adjustment (moved {glided})"
        );
        assert!(
            (top_line - target_line).abs() <= 1,
            "a jump issued mid-glide must land on line {target_line}, the editor shows line {top_line}"
        );
    }
}
