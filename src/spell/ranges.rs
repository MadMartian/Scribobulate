//! [`Ranges`]: a set of character ranges into a document that moves with its edits.
//!
//! The checker holds two across time: the text waiting to be checked, and the prose map
//! from the last parse. Both are positions in a document the reader goes on editing, so
//! every edit is applied to them as it happens ([`Ranges::inserted`],
//! [`Ranges::deleted`]); neither is ever used at offsets an edit has since moved
//! (sdd/CAM.md, Document-Reference).

use std::ops::Range;

/// Sorted, non-overlapping character ranges. Ranges that touch are one range. An EMPTY
/// range is kept: it marks a point where text was deleted, whose surroundings need
/// looking at.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Ranges(Vec<Range<usize>>);

impl Ranges {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn as_slice(&self) -> &[Range<usize>] {
        &self.0
    }

    /// Append a range that starts at or after every range already held, joining it to the
    /// last one when they touch. What a builder walking a document forwards uses.
    pub(crate) fn push(&mut self, range: Range<usize>) {
        match self.0.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => self.0.push(range),
        }
    }

    /// Add `range`, joining every range it overlaps or touches.
    pub(crate) fn add(&mut self, range: Range<usize>) {
        let from = self.0.partition_point(|r| r.end < range.start);
        let to = self.0.partition_point(|r| r.start <= range.end);
        let joined = match self.0.get(from..to) {
            Some([first, .., last]) => first.start.min(range.start)..last.end.max(range.end),
            Some([only]) => only.start.min(range.start)..only.end.max(range.end),
            _ => range,
        };
        self.0.splice(from..to, [joined]);
    }

    /// `len` characters were inserted at `at`. A range with `at` inside it grows around
    /// them; one starting there moves past them.
    pub(crate) fn inserted(&mut self, at: usize, len: usize) {
        for r in &mut self.0 {
            let empty = r.start == r.end;
            if r.start >= at {
                r.start += len;
            }
            if r.end > at || (empty && r.end == at) {
                r.end += len;
            }
        }
    }

    /// The characters of `gone` were deleted. What a range covered of them it no longer
    /// covers; a range wholly inside them is left empty at that point.
    pub(crate) fn deleted(&mut self, gone: Range<usize>) {
        let len = gone.len();
        let moved = |p: usize| {
            if p <= gone.start {
                p
            } else {
                p.max(gone.end) - len
            }
        };
        let old = std::mem::take(&mut self.0);
        for r in old {
            self.push(moved(r.start)..moved(r.end));
        }
    }

    /// Take up to `max` characters off the front.
    pub(crate) fn take_front(&mut self, max: usize) -> Option<Range<usize>> {
        let first = self.0.first_mut()?;
        if first.len() > max {
            let taken = first.start..first.start + max;
            first.start = taken.end;
            return Some(taken);
        }
        Some(self.0.remove(0))
    }

    /// Whether one range covers all of `what`.
    pub(crate) fn covers(&self, what: &Range<usize>) -> bool {
        let i = self.0.partition_point(|r| r.end < what.end);
        self.0.get(i).is_some_and(|r| r.start <= what.start)
    }

    /// The characters exactly one of `self` and `other` covers.
    pub(crate) fn differences(&self, other: &Ranges) -> Vec<Range<usize>> {
        let mut edges: Vec<usize> = [&self.0, &other.0]
            .into_iter()
            .flatten()
            .filter(|r| !r.is_empty())
            .flat_map(|r| [r.start, r.end])
            .collect();
        // Each edge flips one set's membership, so between the 1st and 2nd sorted edge
        // exactly one set holds the text, between the 2nd and 3rd both or neither do,
        // and so on.
        edges.sort_unstable();
        edges
            .chunks_exact(2)
            .filter(|pair| pair[0] < pair[1])
            .map(|pair| pair[0]..pair[1])
            .collect()
    }
}

#[cfg(test)]
#[allow(clippy::single_range_in_vec_init)] // one-range lists, not ranges to collect
mod tests {
    use super::*;

    fn of(ranges: &[Range<usize>]) -> Ranges {
        let mut out = Ranges::default();
        for r in ranges {
            out.add(r.clone());
        }
        out
    }

    #[test]
    fn added_ranges_stay_sorted_and_join_where_they_touch() {
        assert_eq!(of(&[10..20, 2..4]).as_slice(), [2..4, 10..20]);
        assert_eq!(of(&[2..4, 10..20, 4..10]).as_slice(), [2..20]);
        assert_eq!(of(&[2..4, 8..9, 20..30, 3..21]).as_slice(), [2..30]);
        assert_eq!(of(&[5..5]).as_slice(), [5..5], "a deletion point is kept");
        assert_eq!(of(&[5..5, 5..9]).as_slice(), [5..9]);
    }

    #[test]
    fn an_insertion_moves_what_follows_and_grows_what_surrounds_it() {
        let mut r = of(&[2..4, 6..10, 12..12, 20..22]);
        r.inserted(6, 3);
        assert_eq!(r.as_slice(), [2..4, 9..13, 15..15, 23..25]);
        r.inserted(10, 2);
        assert_eq!(r.as_slice(), [2..4, 9..15, 17..17, 25..27]);
        r.inserted(4, 1);
        assert_eq!(r.as_slice()[0], 2..4, "text added at its end is outside it");
        let mut point = of(&[5..5]);
        point.inserted(5, 2);
        assert_eq!(point.as_slice(), [7..7], "a point never becomes inverted");
    }

    #[test]
    fn a_deletion_pulls_back_what_follows_and_leaves_a_point_for_what_it_swallowed() {
        let mut r = of(&[2..4, 6..10, 20..22]);
        r.deleted(5..12);
        assert_eq!(r.as_slice(), [2..4, 5..5, 13..15]);
        let mut r = of(&[2..8, 10..14]);
        r.deleted(6..11);
        assert_eq!(r.as_slice(), [2..9], "the remains of both now touch");
    }

    #[test]
    fn work_is_taken_from_the_front_in_bounded_pieces() {
        let mut r = of(&[0..10, 12..12]);
        assert_eq!(r.take_front(4), Some(0..4));
        assert_eq!(r.take_front(100), Some(4..10));
        assert_eq!(r.take_front(100), Some(12..12));
        assert_eq!(r.take_front(100), None);
    }

    #[test]
    fn covering_needs_the_whole_span_inside_one_range() {
        let r = of(&[2..6, 8..12]);
        assert!(r.covers(&(2..6)));
        assert!(r.covers(&(9..10)));
        assert!(!r.covers(&(5..9)));
        assert!(!r.covers(&(6..7)));
        assert!(!r.covers(&(12..13)));
    }

    #[test]
    fn the_differences_are_the_text_only_one_side_covers() {
        let a = of(&[0..10, 20..30]);
        assert!(a.differences(&a).is_empty());
        assert_eq!(a.differences(&of(&[0..10])), [20..30]);
        assert_eq!(a.differences(&of(&[0..25])), [10..20, 25..30]);
        assert_eq!(a.differences(&of(&[5..10, 20..30])), [0..5]);
        assert_eq!(a.differences(&Ranges::default()), [0..10, 20..30]);
    }
}
