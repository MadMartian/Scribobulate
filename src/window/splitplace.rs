//! Which place in one pane of Side by Side is the place at the top of the other (TDD 7.5h).
//!
//! A position is a CHARACTER, not a line: one buffer line can fill many screens (a
//! paragraph of soft line breaks in the preview, one long line in either pane), and a table
//! is a single line holding every row. Runs on every scroll, so each step is bounded by the
//! line or the table it is in; the editor's character-to-byte conversions alone go through
//! the document.

use crate::preview::lineanchor::LineAnchor;
use crate::preview::qdata::RenderData;
use crate::readingpos;
use crate::widgets::table::ScribTableWidget;
use gtk::prelude::*;

/// A place in the follower's buffer: a character, and how far below its row the place
/// is, which only a table's rows need.
#[derive(Clone, Copy)]
pub(super) struct Place {
    pub(super) offset: i32,
    pub(super) below: i32,
}

/// The top y of the display row `iter` is on, given `line_y`, the top of its line. The
/// line's own y for its first row, which keeps the space above the line in view.
///
/// Builds the line's display for a later row, so never call it from a snapshot or a
/// `size_allocate` (GTK4Rs/AP-22). That puts it in the view's display cache, which is safe
/// only because neither pane's buffer is ever swapped once its view is realized: a render
/// refills the preview's own buffer, `preview::render` gives a buffer only to a view it has
/// just built, and the editor keeps its own for the tab's life (GTK4Rs/AP-258).
pub(super) fn row_y(view: &gtk::TextView, iter: &gtk::TextIter, line_y: i32) -> i32 {
    if iter.starts_line() {
        return line_y;
    }
    let mut start = *iter;
    start.set_line_offset(0);
    let row = view.iter_location(iter).y();
    if row == view.iter_location(&start).y() {
        line_y
    } else {
        row
    }
}

/// The table anchored at `iter`, if there is one.
fn table_at(iter: &gtk::TextIter) -> Option<ScribTableWidget> {
    let anchor = iter.child_anchor()?;
    anchor.widgets().into_iter().find_map(|w| w.downcast().ok())
}

/// The first source line of the table anchored at buffer character `at`, as a byte offset
/// into the cleaned source.
fn table_source_start(rd: &RenderData, at: i32) -> usize {
    let byte = readingpos::buf_char_to_src_byte(&rd.waypoint_map, at).min(rd.md_owned.len());
    rd.md_owned.as_bytes()[..byte]
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |newline| newline + 1)
}

/// Where the preview goes for `top` at the editor's top edge.
pub(super) fn in_preview(
    rd: &RenderData,
    editor: &gtk::TextView,
    preview: &gtk::TextView,
    top: LineAnchor,
) -> Place {
    let original = &rd.original_owned;
    let buffer = editor.buffer();
    let top = top.iter_in(&buffer);
    let pos = readingpos::from_editor_char(original, top.offset());
    let offset = if top.starts_line() {
        // A heading's own waypoint sits after its `#`s, so a line start takes the first
        // waypoint past its first byte.
        readingpos::line_to_preview_char(&rd.waypoint_map_inv, &rd.shifts, original, pos)
    } else {
        readingpos::inside_run_to_preview_char(&rd.waypoint_map_inv, &rd.shifts, &rd.md_owned, pos)
    };
    // Every row of a table is at one buffer character: find the row by its source line.
    // The character found for a row past the header may be the one after the table.
    let coarse = readingpos::to_preview_char(&rd.waypoint_map_inv, &rd.shifts, pos);
    let buffer = preview.buffer();
    if let Some(table) = table_at(&buffer.iter_at_offset(coarse)) {
        let byte = crate::annotate::original_to_cleaned(&rd.shifts, pos.original()).raw();
        let start = table_source_start(rd, coarse);
        let line = rd
            .md_owned
            .get(start..byte)
            .map_or(0, |run| run.bytes().filter(|&b| b == b'\n').count());
        // The delimiter row under the header has no row of its own, and the blank line
        // after the table is found here too: it takes the last row.
        let row = line.saturating_sub(1).min(table.last_row());
        if let Some((below, _)) = table.row_band(row) {
            return Place {
                offset: coarse,
                below,
            };
        }
    }
    Place { offset, below: 0 }
}

/// Where the editor goes for `top` at the preview's top edge, the buffer y `top_y`.
pub(super) fn in_editor(
    rd: &RenderData,
    preview: &gtk::TextView,
    top: LineAnchor,
    top_y: i32,
) -> Place {
    let buffer = preview.buffer();
    let top = top.iter_in(&buffer);
    let pos = match table_at(&top) {
        Some(table) => {
            let into = top_y - preview.line_yrange(&top).0;
            let row = table.row_at(into.max(0));
            // Row 0 is the header, on the first line; the delimiter line follows it.
            let lines = if row == 0 { 0 } else { row + 1 };
            let start = table_source_start(rd, top.offset());
            let byte = rd.md_owned[start..]
                .match_indices('\n')
                .map(|(i, _)| start + i + 1)
                .take(lines)
                .last()
                .unwrap_or(start);
            readingpos::DocPosition::new(crate::annotate::cleaned_to_original(
                &rd.shifts,
                crate::span::CleanedByteOffset::new(byte),
            ))
        }
        None => readingpos::inside_run_from_preview_char(
            &rd.waypoint_map,
            &rd.shifts,
            &rd.md_owned,
            top.offset(),
        ),
    };
    Place {
        offset: readingpos::to_editor_char(&rd.original_owned, pos),
        below: 0,
    }
}
