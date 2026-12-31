//! Where inside a buffer line the reader is — the reading position every rebuild or
//! re-wrap of the preview puts back (Reading-Position Preservation CAM): a reload, a
//! zoom, a theme change and a resize alike.
//!
//! A buffer line is a paragraph, and one that fills many screens is still one line, so a
//! position held as a line alone names the paragraph's first row: a reader deep inside a
//! one-paragraph document went back to the top (TDD 3.2, 13.7). A [`LineAnchor`] adds
//! the CHARACTER at the viewport's top edge, as an offset into that line.
//!
//! **A character, not pixels or a fraction**, because it is the one depth that means the
//! same thing at every width: zoom and resize re-wrap the line, so a pixel depth names
//! other text, and a fraction of the line's height drifts by up to a row on every reload
//! that appends to the paragraph, accumulating while a log grows. A restore puts the
//! character's display row at the top, through GTK's own `scroll_to_mark`, so it is exact
//! to a row whatever the width.

use gtk::prelude::*;

/// A buffer line, and how many characters into it the viewport's top edge sits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LineAnchor {
    line: i32,
    offset: i32,
}

impl LineAnchor {
    /// The first character of `line`: the whole reading position for a caller that only
    /// knows a line (a navigation to it, the editor's own place).
    pub(crate) fn line_start(line: i32) -> Self {
        Self { line, offset: 0 }
    }

    /// The position of `iter`.
    pub(crate) fn at(iter: &gtk::TextIter) -> Self {
        Self {
            line: iter.line(),
            offset: iter.line_offset(),
        }
    }

    /// The buffer offset this names in `buffer`, clamped as [`Self::iter_in`] says.
    pub(crate) fn offset_in(self, buffer: &gtk::TextBuffer) -> i32 {
        self.iter_in(buffer).offset()
    }

    pub(crate) fn line(self) -> i32 {
        self.line
    }

    /// Whether this names a line's first character, which a restore to the line alone
    /// already reaches.
    pub(crate) fn is_line_start(self) -> bool {
        self.offset == 0
    }

    /// The `(line, offset)` this names in a buffer of `line_count` lines whose line
    /// `line` (once clamped) is `line_len` characters long, not counting its line end.
    /// A line past the end is the last line's start, since a depth into the line that
    /// was there means nothing on another; an offset past the line's end is its end.
    fn clamped(self, line_count: i32, line_len: impl Fn(i32) -> i32) -> (i32, i32) {
        let last = (line_count - 1).max(0);
        if self.line > last {
            return (last, 0);
        }
        let line = self.line.max(0);
        (line, self.offset.clamp(0, line_len(line).max(0)))
    }

    /// The iter this names in `buffer`, clamped as [`Self::clamped`] says.
    pub(crate) fn iter_in(self, buffer: &gtk::TextBuffer) -> gtk::TextIter {
        let line_len = |line: i32| {
            buffer.iter_at_line(line).map_or(0, |start| {
                let mut end = start;
                if !end.ends_line() {
                    end.forward_to_line_end();
                }
                end.line_offset()
            })
        };
        let (line, offset) = self.clamped(buffer.line_count(), line_len);
        buffer
            .iter_at_line_offset(line, offset)
            .unwrap_or_else(|| buffer.end_iter())
    }
}

/// A bare line is its first character, so a seam can take either.
impl From<i32> for LineAnchor {
    fn from(line: i32) -> Self {
        Self::line_start(line)
    }
}

/// The character at the top edge of `view`'s viewport, read now. The start of the buffer
/// when the view has no viewport yet (GTK4Rs/AP-263).
///
/// Builds the top line's display, so call it from a turn of its own or a user action —
/// never from inside `size_allocate` or a snapshot (GTK4Rs/AP-22).
pub(crate) fn viewport_anchor(view: &impl IsA<gtk::TextView>) -> LineAnchor {
    let view: &gtk::TextView = view.as_ref();
    if !crate::saferizer::viewport::has_viewport(view) {
        return LineAnchor::line_start(0);
    }
    anchor_at_y(view, view.visible_rect().y())
}

/// [`viewport_anchor`] for a buffer y `top_y` that need not be where the view is.
pub(crate) fn anchor_at_y(view: &impl IsA<gtk::TextView>, top_y: i32) -> LineAnchor {
    let view = view.as_ref();
    let (line_start, _) = view.line_at_y(top_y);
    // The x of the line's first character: every row of a paragraph starts at the
    // paragraph's margin, so this hits the first character of the row at the edge. A
    // miss (the edge in the space above the first row) keeps the line's start.
    let x = view.iter_location(&line_start).x();
    match view.iter_at_location(x, top_y) {
        Some(iter) if iter.line() == line_start.line() => {
            // Rows are not whole pixels tall, so the pixel a row is said to start on can
            // still hit the one above it: nearly half the rows put flush with the edge read as
            // the row before (190 of 400, MEASURED, GTK 4.6.9).
            let mut next = iter;
            if view.forward_display_line(&mut next)
                && next.line() == iter.line()
                && view.iter_location(&next).y() <= top_y
            {
                return LineAnchor::at(&next);
            }
            LineAnchor::at(&iter)
        }
        _ => LineAnchor::at(&line_start),
    }
}

/// Whether the character `at` is in the row at the top edge of `view`, so that putting it
/// there would change nothing a reader sees. Builds a line's display, as
/// [`viewport_anchor`] does.
///
/// Asked of the character's own row, not by comparing with the character read at the edge:
/// one kept over a change of width can be in the middle of its row. The pixel of slack is
/// for rows that are not whole pixels tall; a row showing no more than that still counts
/// when the edge reads as `at` itself, and so does the space above a line's first row.
pub(crate) fn is_on_top_row(view: &gtk::TextView, at: LineAnchor) -> bool {
    let edge = view.visible_rect().y() + 1;
    let row = view.iter_location(&at.iter_in(&view.buffer()));
    (row.y() <= edge && edge < row.y() + row.height()) || viewport_anchor(view) == at
}

/// Put the row holding the character `at` at the top edge of `view`, or as near as the
/// document's end lets it. At once and without an animation, so for a place GTK has laid
/// out; the text above it may still be measured afterwards.
pub(crate) fn put_on_top_row(view: &gtk::TextView, at: LineAnchor) {
    let Some(adj) = view.vadjustment() else {
        return;
    };
    let iter = at.iter_in(&view.buffer());
    let y = if at.is_line_start() {
        view.line_yrange(&iter).0
    } else {
        view.iter_location(&iter).y()
    };
    let value = crate::saferizer::viewport::ViewportTopIter::value_for_top_y(view, y);
    let max = (adj.upper() - adj.page_size()).max(0.0);
    crate::saferizer::scrollpos::jump(&adj, value.clamp(0.0, max));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn anchor(line: i32, offset: i32) -> LineAnchor {
        LineAnchor { line, offset }
    }

    #[test]
    fn a_position_inside_the_buffer_is_kept() {
        assert_eq!(anchor(3, 4_400).clamped(10, |_| 90_000), (3, 4_400));
    }

    #[test]
    fn an_offset_past_the_lines_end_is_its_end() {
        assert_eq!(anchor(2, 500).clamped(10, |_| 40), (2, 40));
    }

    #[test]
    fn a_line_past_the_end_is_the_last_lines_start() {
        assert_eq!(anchor(12, 30).clamped(10, |_| 40), (9, 0));
        assert_eq!(anchor(0, 30).clamped(0, |_| 0), (0, 0));
    }

    #[test]
    fn only_the_first_character_is_the_line_start() {
        assert!(LineAnchor::line_start(7).is_line_start());
        assert!(!anchor(7, 1).is_line_start());
        assert_eq!(LineAnchor::line_start(7).line(), 7);
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;

    /// A restore puts a row flush with the top edge, and the place read back is that row, not
    /// the one above it. Every row of a wrapped paragraph, at several font sizes, because the
    /// error came from the fraction of a pixel in a row's height.
    #[gtktest::test]
    fn a_row_flush_with_the_top_edge_is_the_row_read_there() {
        let buffer = gtk::TextBuffer::new(None::<&gtk::TextTagTable>);
        buffer.set_text(&"Some words that wrap. ".repeat(400));
        let view = gtk::TextView::with_buffer(&buffer);
        view.set_wrap_mode(gtk::WrapMode::Word);
        let sw = gtk::ScrolledWindow::builder().child(&view).build();
        let win = gtk::Window::builder()
            .default_width(400)
            .default_height(300)
            .child(&sw)
            .build();
        win.present();
        let (mut wrong, mut read) = (Vec::new(), 0);
        const ROWS: usize = 100;
        for size in [9.0, 10.0, 11.0, 13.0] {
            let tag = gtk::TextTag::builder().size_points(size).build();
            buffer.tag_table().add(&tag);
            buffer.apply_tag(&tag, &buffer.start_iter(), &buffer.end_iter());
            let height = crate::testpump::until_stable(
                crate::testpump::Clock::Frame,
                std::time::Duration::from_secs(8),
                std::time::Duration::from_millis(200),
                || sw.vadjustment().upper() as i64,
            );
            assert!(height.converged && sw.vadjustment().page_size() > 0.0);
            let mut row = buffer.start_iter();
            for _ in 0..ROWS {
                if !view.forward_display_line(&mut row) {
                    break;
                }
                let y = f64::from(view.iter_location(&row).y());
                if y > sw.vadjustment().upper() - sw.vadjustment().page_size() {
                    break;
                }
                crate::saferizer::scrollpos::jump(&sw.vadjustment(), y);
                read += 1;
                let got = viewport_anchor(&view);
                if got != LineAnchor::at(&row) {
                    wrong.push((size, row.line_offset(), got));
                }
            }
        }
        win.destroy();
        assert!(read > ROWS, "precondition: only {read} rows were read");
        assert!(
            wrong.is_empty(),
            "{} of {read} rows: {:?}",
            wrong.len(),
            &wrong[..wrong.len().min(4)]
        );
    }

    /// Where the edge is against a row that is not its line's first: the row is the top one
    /// from flush with the edge until none of it shows, and not when it is wholly above or
    /// starts further down, by a character at its start or in its middle.
    #[gtktest::test]
    fn a_row_is_the_top_one_only_while_it_is_at_the_edge() {
        let buffer = gtk::TextBuffer::new(None::<&gtk::TextTagTable>);
        buffer.set_text(&"Some words that wrap. ".repeat(400));
        let view = gtk::TextView::with_buffer(&buffer);
        view.set_wrap_mode(gtk::WrapMode::Word);
        let sw = gtk::ScrolledWindow::builder().child(&view).build();
        let win = gtk::Window::builder()
            .default_width(400)
            .default_height(300)
            .child(&sw)
            .build();
        win.present();
        let adj = sw.vadjustment();
        crate::testpump::until(crate::testpump::Clock::Frame, "the text's height", || {
            adj.upper() > 4.0 * adj.page_size() && adj.page_size() > 0.0
        });
        let mut start = buffer.start_iter();
        for _ in 0..20 {
            assert!(view.forward_display_line(&mut start), "precondition: rows");
        }
        let mut middle = start;
        middle.forward_chars(5);
        let row = view.iter_location(&start);
        assert_eq!(view.iter_location(&middle).y(), row.y(), "one row");
        assert!(row.height() > 6, "precondition: a row of text");
        for (what, edge, on_top) in [
            ("a row's height below the edge", -row.height(), false),
            ("two pixels below it", -2, false),
            ("flush with it", 0, true),
            ("cut by it", row.height() / 2, true),
            ("showing three pixels", row.height() - 3, true),
            ("just above it, none of it showing", row.height(), false),
            ("a row's height above it", 2 * row.height(), false),
        ] {
            crate::saferizer::scrollpos::jump(&adj, f64::from(row.y() + edge));
            let now = view.visible_rect().y();
            assert_eq!(now, row.y() + edge, "precondition: the edge is there");
            for (whose, at) in [("first", start), ("a middle", middle)] {
                assert_eq!(
                    is_on_top_row(&view, LineAnchor::at(&at)),
                    on_top,
                    "the row is {what}, asked by {whose} character"
                );
            }
        }
        win.destroy();
    }
}
