//! Where inside a buffer line the reader is — the second half of the reading position a
//! rebuild of the preview restores (Reading-Position Preservation CAM).
//!
//! The restores in `scroll` take a buffer LINE, and a line is a paragraph: a paragraph
//! that fills many screens is one line however many rows it wraps to. A reader anywhere
//! inside one was restored to its first row, and when the paragraph was the whole
//! document that row is the top (TDD 3.2). A [`LineAnchor`] adds how far below the
//! line's top the viewport's top edge sat, in pixels.
//!
//! **Pixels, not a fraction of the line's height.** A reload keeps the width and the
//! zoom, so a pixel depth is exact for the commonest change under a reader in a long
//! paragraph: text appended to its end, which a fraction would turn into a drift of up to
//! a row per reload. A width change re-wraps the line, and a depth carried across one
//! (a resize joining a restore still travelling) is approximate, which is all TDD 3.2
//! asks.

use crate::codeview::CodePreviewView;
use gtk::prelude::*;

/// A buffer line and how many pixels of it are above the viewport's top edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LineAnchor {
    line: i32,
    below: i32,
}

impl LineAnchor {
    /// The top of `line`: the whole reading position whenever a line is short enough to
    /// be read from its start, and the only one a caller with no viewport can name.
    pub(crate) fn line_start(line: i32) -> Self {
        Self { line, below: 0 }
    }

    pub(crate) fn line(self) -> i32 {
        self.line
    }

    /// Whether this names the line's first row, so a restore of a line-0 anchor has
    /// nothing to do on a view that has just been built.
    pub(crate) fn is_line_start(self) -> bool {
        self.below == 0
    }

    /// The buffer y to put at the viewport's top edge, given the line's `line_y` and
    /// `line_h` as GTK has laid them out so far — or `None` while the line has no height
    /// yet and the depth therefore has nowhere to land. A line that has since grown
    /// shorter than the depth keeps its last pixel row at the top.
    pub(crate) fn top_y(self, line_y: i32, line_h: i32) -> Option<i32> {
        if self.below == 0 {
            return Some(line_y);
        }
        (line_h > 0).then(|| line_y + self.below.min(line_h - 1))
    }
}

/// The live viewport, read where the reader is: the line at the top edge, the edge's
/// buffer y, and that line's top and height.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LiveTop {
    line: i32,
    top_y: i32,
    line_y: i32,
    line_h: i32,
}

/// The anchor to capture, from the line the view TRACKS as the reader's
/// (`CodePreviewView::reading_line`), a restore still travelling on the view, and the
/// live viewport.
///
/// The tracked line decides, because it is clamp-robust where the live viewport is not
/// (a reload landing in a narrowing resize reads a transiently clamped value). So the
/// depth comes from the travelling restore when that is going to the tracked line —
/// its viewport is mid-travel — and otherwise from the live viewport only when it shows
/// that line; anything else keeps the line's start.
fn choose(tracked: i32, travelling: Option<LineAnchor>, live: Option<LiveTop>) -> LineAnchor {
    if let Some(anchor) = travelling.filter(|a| a.line == tracked) {
        return anchor;
    }
    match live.filter(|l| l.line == tracked) {
        Some(l) => LineAnchor {
            line: tracked,
            below: (l.top_y - l.line_y).clamp(0, (l.line_h - 1).max(0)),
        },
        None => LineAnchor::line_start(tracked),
    }
}

/// Where `view`'s reader is, to put back after the preview is rebuilt. Capture BEFORE
/// the rebuild, while the old layout is still valid.
pub(crate) fn reading_anchor(view: &CodePreviewView) -> LineAnchor {
    let text: &gtk::TextView = view.upcast_ref();
    let live = crate::saferizer::viewport::has_viewport(text).then(|| {
        let top_y = text.visible_rect().y();
        let (iter, line_y) = text.line_at_y(top_y);
        let (_, line_h) = text.line_yrange(&iter);
        LiveTop {
            line: iter.line(),
            top_y,
            line_y,
            line_h,
        }
    });
    choose(
        view.reading_line(),
        super::scroll::far_restore_in_flight(view),
        live,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn live(line: i32, top_y: i32, line_y: i32, line_h: i32) -> Option<LiveTop> {
        Some(LiveTop {
            line,
            top_y,
            line_y,
            line_h,
        })
    }

    #[test]
    fn a_reader_inside_the_tracked_line_keeps_their_depth_in_it() {
        assert_eq!(
            choose(3, None, live(3, 5_400, 1_000, 90_000)),
            LineAnchor {
                line: 3,
                below: 4_400
            }
        );
    }

    #[test]
    fn a_live_viewport_on_another_line_keeps_the_tracked_lines_start() {
        // A resize's clamp moved the live value; the tracked line is the reader's.
        assert_eq!(
            choose(40, None, live(2, 500, 480, 20)),
            LineAnchor::line_start(40)
        );
        assert_eq!(choose(40, None, None), LineAnchor::line_start(40));
    }

    #[test]
    fn a_restore_still_travelling_to_the_tracked_line_is_the_readers_place() {
        let travelling = LineAnchor {
            line: 0,
            below: 30_000,
        };
        assert_eq!(choose(0, Some(travelling), live(0, 0, 0, 0)), travelling);
        // One travelling elsewhere does not speak for the reader.
        assert_eq!(
            choose(5, Some(travelling), live(5, 120, 100, 40)),
            LineAnchor { line: 5, below: 20 }
        );
    }

    #[test]
    fn the_depth_stays_inside_the_line() {
        assert_eq!(choose(1, None, live(1, 90, 100, 40)).below, 0);
        assert_eq!(choose(1, None, live(1, 900, 100, 40)).below, 39);
        assert_eq!(choose(1, None, live(1, 900, 100, 0)).below, 0);
    }

    #[test]
    fn the_top_y_waits_for_a_height_only_when_there_is_a_depth_to_place() {
        let deep = LineAnchor {
            line: 0,
            below: 300,
        };
        assert_eq!(deep.top_y(1_000, 0), None);
        assert_eq!(deep.top_y(1_000, 5_000), Some(1_300));
        assert_eq!(deep.top_y(1_000, 120), Some(1_119));
        assert_eq!(LineAnchor::line_start(7).top_y(1_000, 0), Some(1_000));
        assert!(LineAnchor::line_start(7).is_line_start() && !deep.is_line_start());
    }
}
