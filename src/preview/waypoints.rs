//! Selection → Markdown source mapping (display-free, unit-tested).
//!
//! The render loop records a sparse `(buffer_char_offset, source_byte_offset)`
//! waypoint per event; these helpers pick the right source anchor per event,
//! finalize the forward map, and build the inverse index the split scroll-sync
//! binary-searches.

use pulldown_cmark::{Event, Tag, TagEnd};
use std::ops::Range;

/// Source-offset waypoint to record for an event spanning `range`.
///
/// `Start`/`Text`/inline events anchor at the element's source *start* — the
/// glyphs they emit begin there.  `End` events must anchor at the source *end*:
/// their `range` spans the whole element (e.g. `0..10` for a heading), so
/// recording `range.start` points the waypoint *backwards* to the block start.
/// That makes the (buf_offset, src_offset) map non-monotonic, and a selection
/// confined to one block collapses to an empty source slice — the
/// copy-a-lone-heading regression.
pub(super) fn waypoint_src_offset(ev: &Event, range: &Range<usize>) -> usize {
    if matches!(ev, Event::End(_)) {
        range.end
    } else {
        range.start
    }
}

/// The waypoint of each event of one render walk.
///
/// A code block writes all its text at its `End` event, so its `Text` events would all sit
/// on the block's first buffer offset. Each of their lines is recorded as far past that
/// offset as the text before it is long, which is where it will be written: without that,
/// every line of the block maps to the block's start.
#[derive(Default)]
pub(super) struct Waypoints {
    /// Characters of the open code block's text seen so far.
    code: Option<i32>,
}

impl Waypoints {
    pub(super) fn observe(
        &mut self,
        map: &mut Vec<(i32, usize)>,
        before: i32,
        ev: &Event,
        range: &Range<usize>,
    ) {
        match (ev, self.code.as_mut()) {
            (Event::Start(Tag::CodeBlock(_)), _) => {
                self.code = Some(0);
                map.push((before, waypoint_src_offset(ev, range)));
            }
            (Event::Text(text), Some(chars)) => {
                // One event can hold many lines, verbatim from the source.
                let mut byte = range.start;
                for line in text.split_inclusive('\n') {
                    map.push((before + *chars, byte));
                    *chars += line.chars().count() as i32;
                    byte += line.len();
                }
            }
            // Its offset is the block's first, which the entries above have passed.
            (Event::End(TagEnd::CodeBlock), Some(_)) => self.code = None,
            // dispatch-selector: every other event records a position, whatever it renders
            _ => map.push((before, waypoint_src_offset(ev, range))),
        }
    }
}

/// Build the source→buffer inverse index from a `(buffer_char, source_byte)` map:
/// swap the columns and sort by source byte, so a source offset can be
/// binary-searched to its buffer offset (the split scroll-sync).
pub(crate) fn invert_waypoint_map(waypoint_map: &[(i32, usize)]) -> Vec<(usize, i32)> {
    let mut inv: Vec<(usize, i32)> = waypoint_map.iter().map(|&(bc, sb)| (sb, bc)).collect();
    inv.sort_unstable_by_key(|&(sb, _)| sb);
    inv
}

/// Append the end sentinel and collapse to one waypoint per buffer offset.
pub(super) fn finalize_waypoint_map(
    mut map: Vec<(i32, usize)>,
    end_buf: i32,
    md_len: usize,
) -> Vec<(i32, usize)> {
    map.push((end_buf, md_len)); // sentinel at end
    map.dedup_by_key(|e| e.0); // one entry per buf offset
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_blocks_lines_are_recorded_where_they_will_be_written() {
        let md = "```\nab\nc\n```\n";
        let mut map = Vec::new();
        let mut waypoints = Waypoints::default();
        for (ev, range) in pulldown_cmark::Parser::new(md).into_offset_iter() {
            waypoints.observe(&mut map, 5, &ev, &range);
        }
        // The second line is 3 characters into the block, at source byte 7.
        assert!(map.contains(&(8, 7)), "{map:?}");
        assert!(map.windows(2).all(|w| w[0].0 <= w[1].0), "{map:?}");
    }

    #[test]
    fn waypoint_anchors_end_events_at_the_source_end() {
        // An End event spans the whole element; anchoring at `range.start` would
        // point the waypoint backwards to the block start (the lone-heading copy
        // regression), so it must record `range.end`.
        let end = Event::End(TagEnd::Heading(pulldown_cmark::HeadingLevel::H1));
        assert_eq!(waypoint_src_offset(&end, &(0..10)), 10);
        // Every non-End event anchors at the source start (where its glyphs begin).
        assert_eq!(waypoint_src_offset(&Event::Text("x".into()), &(3..7)), 3);
        assert_eq!(waypoint_src_offset(&Event::SoftBreak, &(5..6)), 5);
    }

    #[test]
    fn invert_swaps_columns_and_sorts_by_source_byte() {
        // Forward map is sorted by buffer offset; the source column is only
        // near-monotonic, so the inverse must sort by source byte for binary search.
        let fwd = vec![(0, 10), (5, 2), (9, 20), (12, 2)];
        let inv = invert_waypoint_map(&fwd);
        assert_eq!(inv, vec![(2, 5), (2, 12), (10, 0), (20, 9)]);
        // Sorted ascending by the source-byte key.
        assert!(inv.windows(2).all(|w| w[0].0 <= w[1].0));
    }

    #[test]
    fn invert_of_empty_is_empty() {
        assert!(invert_waypoint_map(&[]).is_empty());
    }

    #[test]
    fn finalize_appends_sentinel_and_dedups_by_buffer_offset() {
        // Two waypoints at the same buffer offset collapse to the first; the end
        // sentinel `(end_buf, md_len)` is appended.
        let map = vec![(0, 0), (0, 3), (4, 5)];
        assert_eq!(
            finalize_waypoint_map(map, 10, 42),
            vec![(0, 0), (4, 5), (10, 42)]
        );
    }

    #[test]
    fn finalize_on_empty_map_is_just_the_sentinel() {
        assert_eq!(finalize_waypoint_map(Vec::new(), 7, 99), vec![(7, 99)]);
    }
}
