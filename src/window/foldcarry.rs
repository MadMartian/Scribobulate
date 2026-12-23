//! Where a place in the preview goes when the whole pane is emptied and refilled because
//! folds opened or closed. The refill deletes every mark with the text, so the place is
//! carried by comparing the text before with the text after: a fold changes one stretch,
//! and everything on either side of it is the same characters.

use gtk::prelude::*;

/// The preview's text before a refill.
pub(super) struct TextBefore(Vec<char>);

/// The text before a refill and after it, and how much of each end they share.
pub(super) struct Moved {
    before: usize,
    after: usize,
    same_start: usize,
    same_end: usize,
}

/// A place carried across a refill.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Carried {
    /// Its buffer char offset now.
    pub(super) at: i32,
    /// `false` when the text it was in is no longer drawn: `at` is where the change
    /// starts, which for a closed block is its summary line.
    pub(super) kept: bool,
}

impl TextBefore {
    pub(super) fn of(buf: &gtk::TextBuffer) -> Self {
        Self(chars_of(buf))
    }

    pub(super) fn changed_into(&self, buf: &gtk::TextBuffer) -> Moved {
        Moved::between(&self.0, &chars_of(buf))
    }
}

/// `slice`, so an anchored child counts as the one character it occupies (GTK4Rs/AP-5).
fn chars_of(buf: &gtk::TextBuffer) -> Vec<char> {
    buf.slice(&buf.start_iter(), &buf.end_iter(), true)
        .chars()
        .collect()
}

impl Moved {
    fn between(old: &[char], new: &[char]) -> Self {
        let same_start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
        // Counted only in what the start did not take, or text repeated at both ends of
        // the change is matched twice.
        let same_end = old[same_start..]
            .iter()
            .rev()
            .zip(new[same_start..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        Self {
            before: old.len(),
            after: new.len(),
            same_start,
            same_end,
        }
    }

    pub(super) fn carry(&self, at: i32) -> Carried {
        let at = usize::try_from(at).unwrap_or(0).min(self.before);
        let (at, kept) = if at <= self.same_start {
            (at, true)
        } else if at >= self.before - self.same_end {
            (self.after - (self.before - at), true)
        } else {
            (self.same_start, false)
        };
        Carried {
            at: i32::try_from(at).unwrap_or(i32::MAX),
            kept,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn carried(old: &str, new: &str) -> Vec<(i32, bool)> {
        let chars = |s: &str| s.chars().collect::<Vec<_>>();
        let moved = Moved::between(&chars(old), &chars(new));
        (0..=old.chars().count() as i32)
            .map(|at| moved.carry(at))
            .map(|c| (c.at, c.kept))
            .collect()
    }

    /// Opening a block of `éé` puts text between `ab` and `cd`; closing it takes it away.
    #[test]
    fn a_place_moves_only_with_the_text_that_moved_it() {
        assert_eq!(
            carried("abcd", "abéécd"),
            [(0, true), (1, true), (2, true), (5, true), (6, true)]
        );
        assert_eq!(
            carried("abéécd", "abcd"),
            [
                (0, true),
                (1, true),
                (2, true),
                (2, false),
                (2, true),
                (3, true),
                (4, true)
            ]
        );
    }

    #[test]
    fn repeated_text_is_not_counted_from_both_ends() {
        assert_eq!(carried("aa", "aaaa"), [(0, true), (1, true), (2, true)]);
        assert_eq!(
            carried("aaaa", "aa"),
            [(0, true), (1, true), (2, true), (2, false), (2, true)]
        );
    }

    #[test]
    fn unchanged_text_moves_nothing() {
        assert_eq!(carried("ab", "ab"), [(0, true), (1, true), (2, true)]);
        assert_eq!(carried("", "ab"), [(0, true)]);
    }
}
