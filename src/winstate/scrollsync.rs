//! State for the coalesced, frame-clock-driven split editor↔preview scroll sync.

use std::cell::{Cell, RefCell};

use crate::preview::lineanchor::LineAnchor;

/// Which split pane is the scroll-sync *source*; the other pane mirrors it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ScrollDriver {
    Editor,
    Preview,
}

/// State for the coalesced, frame-clock-driven split editor↔preview scroll sync,
/// modeled on GtkSourceView's `GtkSourceMap` (the canonical "synced second view").
///
/// GtkTextView validates line heights over many idle passes after `set_buffer`,
/// during which the preview adjustment's `upper` thrashes and it emits a storm of
/// `notify::upper` (every pass) and `value-changed` (on clamp). Mirroring scroll
/// synchronously on each emission mirrors half-validated garbage and oscillates
/// (GTK4Rs/AP-16). Instead every notification is *coalesced* into a single tick callback
/// that re-projects `driver → follower` once per frame (on the frame-clock UPDATE
/// phase, which runs BEFORE this frame's layout/allocate — ANTI-PATTERNS
/// deferred-work meta-pattern correction). Correctness comes from the projection
/// being idempotent and re-convergent — it re-runs each frame until the thrash
/// converges — NOT from any single post-layout read.
pub(crate) struct ScrollSync {
    /// The source pane the other mirrors. Forced to `Editor` for the duration of a
    /// programmatic preview re-render, so the preview's validation noise can never
    /// drive the editor; genuine user input on the preview switches it to `Preview`.
    pub(crate) driver: Cell<ScrollDriver>,
    /// At most one outstanding tick callback — all adjustment notifications
    /// coalesce into it so projection runs once per frame; being idempotent it
    /// re-converges across frames, so it need not (and does not) run after this
    /// frame's validation.
    pub(crate) tick: RefCell<Option<gtk::TickCallbackId>>,
    /// One-stack-frame reentrancy guard wrapping the synchronous follower
    /// `set_value`, so the resulting `value-changed` does not bounce back.
    pub(crate) guard: Cell<bool>,
    /// Last (value, upper) seen on the editor / preview adjustments — drops the
    /// redundant notifications GtkAdjustment emits during validation.
    pub(crate) ed_last: Cell<(f64, f64)>,
    pub(crate) pv_last: Cell<(f64, f64)>,
    /// An edit has just refilled the preview, and the coming layout measures the edited
    /// place. Until then no projection onto an unmeasured line may be written.
    pub(crate) awaits_measuring: Cell<bool>,
    /// The reading position last WRITTEN into a pane by a view-mode hand-off, with
    /// the pane line it was written to.
    ///
    /// A hand-off that always re-derives the position from the destination's
    /// geometry cannot be idempotent, because a restore does not land the requested
    /// line at exactly the requested pixel: the next capture reads a viewport top a
    /// little above it, maps that to the preceding waypoint, and the pair ratchets
    /// one block per trip — measured walking a settled 40-section fixture 79 → 62 →
    /// 58 → 54, upward, without bound. Remembering what was written closes the loop:
    /// if the pane has not moved since (its top line is still the line written),
    /// nothing has happened that the stored position does not already describe, so
    /// it is handed back unchanged and a round trip is exact. A user scroll changes
    /// the top line and the stored value is discarded.
    pub(crate) applied_reading: Cell<Option<(crate::readingpos::DocPosition, i32)>>,
    /// The place last read from the editor, so that a hand-off carrying it back does not
    /// scroll an editor that never left it (`window::editorstay`, TDD 7.5).
    pub(crate) editor_shows: Cell<Option<crate::readingpos::DocPosition>>,
    /// The character held at the top of the editor across changes of width
    /// (`window::editorstay`). Used only while it is still on the top row.
    pub(crate) kept_char: Cell<Option<crate::preview::lineanchor::LineAnchor>>,
    /// The wait for a layout to check that against, while one is pending
    /// (`window::editorstay`).
    pub(crate) stay_check: RefCell<Option<gtk::TickCallbackId>>,
    /// Where the reader and the caret (a character offset) were when Preview last hid the
    /// editor, so that coming straight back moves neither (`window::caretcarry`, TDD 7.34).
    pub(crate) editor_left: Cell<Option<(crate::readingpos::DocPosition, i32)>>,
    /// The wait for a layout to measure the caret against, while one is pending
    /// (`window::caretcarry`).
    pub(crate) caret_check: RefCell<Option<gtk::TickCallbackId>>,
    /// The generation of the hold suspending the sync, or `None` while it runs.
    ///
    /// A disclosure toggle in split mode holds the reader's place in the PREVIEW (the
    /// pane they clicked in) through the splice's own restore, and that restore waits
    /// for the preview to stop moving. A sync left running in that window re-projects
    /// the editor onto the preview on every settling write — throwing the reader to the
    /// editor's line, then fighting the restore when it lands. So neither pane writes
    /// the other until the hold is released; the generation keeps an older toggle's
    /// release from ending a newer toggle's hold.
    pub(crate) held: Cell<Option<u64>>,
    /// The hold that is putting the panes back where they were, with those places: a
    /// reload's, or one over a new layout of the same text (`window::panestay`).
    ///
    /// Another that starts meanwhile takes them from here: the panes themselves are still
    /// on the way. Unlike a toggle's hold, the reader's own scroll ends this one.
    pub(crate) place_hold: Cell<Option<PlaceHold>>,
    /// The text last read at the top of each pane, for a resize to put back
    /// (`window::panestay`): by the time one is noticed, the old wrap is gone.
    pub(crate) ed_top: Cell<Option<PaneTop>>,
    pub(crate) pv_top: Cell<Option<PaneTop>>,
    /// The command still taking a pane somewhere, `None` once it is there. What the panes
    /// show until then is not where the reader is going.
    pub(crate) navigating: Cell<Option<u64>>,
    /// The "Focus Here" whose place is still to be solved for again once the panes are
    /// measured; `None` once another command or the reader has taken a pane
    /// (`window::focusplace`).
    pub(crate) focusing: Cell<Option<u64>>,
    /// When the reader last scrolled the editor by hand, or it last moved by that scroll,
    /// on the monotonic clock, unless
    /// something else has been done since (`window::glide`).
    pub(crate) hand_scrolled: Cell<Option<i64>>,
    /// The preview on its way over a picture.
    pub(crate) glide: Cell<Option<Glide>>,
    /// Whether a read of the panes' tops is already queued.
    pub(crate) tops_queued: Cell<bool>,
    /// The render the preview is still catching up with the editor after, `None` once it
    /// has settled. Where the preview stands until then is not where the reader had it.
    pub(crate) following_render: Cell<Option<u64>>,
    /// Whether the reader has scrolled either pane since the place hold began, by whatever
    /// means, which tells their scroll from the restore's own writes and from GTK's.
    pub(crate) input_since_hold: Cell<bool>,
    /// Whether the reader scrolled a pane before the reload had brought it back. The restore
    /// adds that to the pane's place, so the other pane has to follow when the hold ends.
    pub(crate) scrolled_early: Cell<bool>,
    /// The last generation issued, to a hold or to a render ([`Self::following_render`])
    /// or to a command ([`Self::navigating`]).
    pub(crate) hold_gen: Cell<u64>,
}

/// The line at the top of the editor's viewport, and how many pixels of it are above the
/// edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EditorTop {
    pub(crate) line: i32,
    pub(crate) into: i32,
}

/// Where both panes of a split were when a reload replaced the text under them.
///
/// Each pane has its own: the two are not at the same place whenever the leading one is
/// nearer the end of the document than the other can scroll.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SplitPlace {
    pub(crate) editor: EditorTop,
    pub(crate) preview: PreviewPlace,
}

/// The preview's place, held against the source so that it means the same in the new
/// render, whose buffer lines may be others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PreviewPlace {
    /// The source line the top of the viewport belongs to.
    pub(crate) source_line: usize,
    /// How many buffer lines below that source line's own the top one is.
    pub(crate) lines_below: i32,
    /// How many pixels of the top line are above the viewport's edge; negative when the
    /// page's top margin shows instead.
    pub(crate) into: i32,
}

/// The text at the top of a pane, and the scroll position it was read at: while the pane
/// is still there, the text is too.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PaneTop {
    pub(crate) at: LineAnchor,
    pub(crate) value: f64,
}

/// The preview gliding to `target`, from `window::glide`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Glide {
    /// Which glide this is, so that a frame callback left from another does nothing.
    pub(crate) generation: u64,
    pub(crate) target: f64,
    /// The text `target` puts at the top, which is the preview's place while it is on the way.
    pub(crate) bound_for: LineAnchor,
    /// The adjustment's value as last written: any other means someone else has moved it.
    pub(crate) written: f64,
    pub(crate) frame: i64,
    pub(crate) left: i64,
}

/// Where the panes are in text that is only laid out anew: by the character, because a
/// zoom or another width puts other text at the same pixel. `None` for a pane that has no
/// place of its own to keep.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PaneTops {
    pub(crate) editor: Option<LineAnchor>,
    pub(crate) preview: Option<LineAnchor>,
}

/// What a [`PlaceHold`] is putting the panes back to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HeldPlace {
    /// Across a reload, which may change the text.
    Reload(SplitPlace),
    /// Across a new layout of the same text.
    SameText(PaneTops),
}

/// See [`ScrollSync::place_hold`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PlaceHold {
    pub(crate) generation: u64,
    pub(crate) place: HeldPlace,
}

impl Default for ScrollSync {
    fn default() -> Self {
        Self {
            driver: Cell::new(ScrollDriver::Editor),
            tick: RefCell::new(None),
            guard: Cell::new(false),
            ed_last: Cell::new((-1.0, -1.0)),
            pv_last: Cell::new((-1.0, -1.0)),
            awaits_measuring: Cell::new(false),
            applied_reading: Cell::new(None),
            editor_shows: Cell::new(None),
            kept_char: Cell::new(None),
            stay_check: RefCell::new(None),
            editor_left: Cell::new(None),
            caret_check: RefCell::new(None),
            held: Cell::new(None),
            place_hold: Cell::new(None),
            ed_top: Cell::new(None),
            pv_top: Cell::new(None),
            navigating: Cell::new(None),
            focusing: Cell::new(None),
            hand_scrolled: Cell::new(None),
            glide: Cell::new(None),
            tops_queued: Cell::new(false),
            following_render: Cell::new(None),
            input_since_hold: Cell::new(false),
            scrolled_early: Cell::new(false),
            hold_gen: Cell::new(0),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::winstate::*;

    #[test]
    fn scroll_sync_defaults_to_editor_driver() {
        let s = ScrollSync::default();
        assert_eq!(s.driver.get(), ScrollDriver::Editor);
        assert!(!s.guard.get());
        assert!(s.tick.borrow().is_none());
        assert!(s.held.get().is_none());
    }
}
