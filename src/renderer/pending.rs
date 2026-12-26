//! The text run the renderer has accepted but not yet written: neighbouring
//! [`Renderer::insert`] pieces that carry the same tags, gathered so a paragraph
//! reaches the buffer as one insertion instead of one per source line.
//!
//! **Why gather at all (measured on GTK 4.6.9).** A paragraph is one line of
//! the preview's buffer, and text inserted beside untagged text of the same tags joins
//! one character segment of GTK's text btree. Every insertion then converts its byte
//! index back to a character offset inside that segment (`_gtk_text_btree_insert`
//! walks the end iter forward with `gtk_text_iter_forward_chars`, which counts with
//! `g_utf8_strlen` from the segment's start), so the Nth insertion into a paragraph
//! costs O(N) and the paragraph O(N²). A gdb sample of a 12 000-line paragraph had
//! every stack in `g_utf8_strlen` under the buffer's own `insert-text` handler; a bare
//! `TextBuffer` took 12.9 s for 16 000 such insertions and 6 ms for the same text as
//! one. The renderer's own offset queries were never the cost (µs at 16 000 calls).
//!
//! **Why this is exact.** Nothing changes what reaches the buffer, only when:
//! - [`Renderer::end_offset`] answers from the run (its start plus the characters
//!   gathered), which is the offset a write-as-you-go render would have reported, so
//!   every map `preview::build` keys on it is unchanged;
//! - every read or write of the buffer goes through [`Renderer::buf`], which writes the
//!   run first, so no code can observe the buffer without it. The field itself is named
//!   `sink` so that a direct use reads as the bypass it is;
//! - a tag applied over one range or over the adjacent pieces of it marks the same
//!   characters, and `cover_marks` is still taken per piece, in order, because it reads
//!   only its own range.

use super::Renderer;
use crate::tags::TagName;
use gtk::prelude::*;

/// Gathered pieces that share one set of tags. See the module docs.
pub(super) struct PendingRun {
    /// The buffer offset the run will be written at.
    start: i32,
    /// Characters gathered so far, in GTK's count (Unicode scalar values).
    chars: i32,
    text: String,
    /// Every tag each piece would have taken: the inline tags, then the heading's.
    tags: Vec<TagName>,
    /// Where each piece after the first begins, so `cover_marks` sees the same ranges
    /// it did when each piece was written on its own.
    piece_starts: Vec<i32>,
}

impl PendingRun {
    /// Offset just past the run — where the renderer will write next.
    fn end(&self) -> i32 {
        self.start + self.chars
    }

    /// Each piece's `[from, to)`, in order.
    fn pieces(&self) -> impl Iterator<Item = (i32, i32)> + '_ {
        let starts = std::iter::once(self.start).chain(self.piece_starts.iter().copied());
        let ends = self
            .piece_starts
            .iter()
            .copied()
            .chain(std::iter::once(self.end()));
        starts.zip(ends)
    }
}

impl Renderer {
    /// The buffer, with any gathered run written first. **The one way this renderer
    /// reaches its buffer**, so nothing can read or write around a run still pending.
    pub(super) fn buf(&self) -> &gtk::TextBuffer {
        self.flush();
        &self.sink
    }

    /// The tags a piece inserted now takes: the active inline tags, then the heading's.
    fn run_tags(&self) -> Vec<TagName> {
        let mut tags = self.inter.inline_tags.clone();
        if let Some(level) = self.heading {
            tags.push(super::emit::heading_tag(level));
        }
        tags
    }

    /// Insert `text` at the write position with every active inline tag (plus the
    /// heading's), gathered with the previous piece when the tags match.
    pub(super) fn insert(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let tags = self.run_tags();
        let joins = self
            .pending
            .borrow()
            .as_ref()
            .is_some_and(|run| run.tags == tags);
        if !joins {
            self.flush();
            let start = self.end_offset();
            *self.pending.borrow_mut() = Some(PendingRun {
                start,
                chars: 0,
                text: String::new(),
                tags,
                piece_starts: Vec::new(),
            });
        }
        if let Some(run) = self.pending.borrow_mut().as_mut() {
            if run.chars > 0 {
                let at = run.end();
                run.piece_starts.push(at);
            }
            run.text.push_str(text);
            run.chars += text.chars().count() as i32;
        }
        #[cfg(test)]
        if WRITE_EACH_PIECE.with(std::cell::Cell::get) {
            self.flush();
        }
        self.inter.trailing_newlines = 0;
        self.inter.at_start = false;
    }

    /// The gathered run's end, if one is pending.
    pub(super) fn pending_end(&self) -> Option<i32> {
        self.pending.borrow().as_ref().map(PendingRun::end)
    }

    /// Write the gathered run, if any: one insertion, each tag over the whole run, then
    /// the combining-mark cover per piece. A no-op when nothing is pending, so every
    /// buffer access can afford to call it.
    ///
    /// **A caller that reads the buffer itself, rather than through this renderer, calls
    /// this first** — until then the last run may exist only here.
    pub(crate) fn flush(&self) {
        let Some(run) = self.pending.borrow_mut().take() else {
            return;
        };
        let mut iter = self.tip();
        self.sink.insert(&mut iter, &run.text);
        for tag in &run.tags {
            // Fresh iters per tag: applying a tag invalidates the buffer's iters.
            let si = self.sink.iter_at_offset(run.start);
            let ei = self.tip();
            self.apply(*tag, &si, &ei);
        }
        // After the tags, because they decide the face each cluster is set in. A piece
        // with no combining mark is skipped here, from the run's own text: `cover_marks`
        // would decide the same by reading the buffer, and on one long line every such
        // read walks the line from its start, which made a long paragraph quadratic on
        // the platform that covers marks (Windows).
        if crate::platform::mark_fallback_family().is_some() {
            let mut rest = run.text.as_str();
            for (from, to) in run.pieces() {
                let len = (to - from) as usize;
                let split = rest
                    .char_indices()
                    .nth(len)
                    .map_or(rest.len(), |(at, _)| at);
                let (piece, tail) = rest.split_at(split);
                rest = tail;
                if crate::pangospan::has_combining_mark(piece) {
                    self.cover_marks(from, to);
                }
            }
        }
    }
}

#[cfg(test)]
thread_local! {
    /// Test-only: write every piece as it arrives, which is the renderer as it was
    /// before runs were gathered — the oracle the equivalence tests compare against.
    static WRITE_EACH_PIECE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Test-only: run `f` with every piece written as it arrives (the ungathered renderer),
/// restoring the default afterwards, a panic included.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) fn writing_each_piece<R>(f: impl FnOnce() -> R) -> R {
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            WRITE_EACH_PIECE.with(|w| w.set(false));
        }
    }
    WRITE_EACH_PIECE.with(|w| w.set(true));
    let _restore = Restore;
    f()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(start: i32, pieces: &[&str]) -> PendingRun {
        let mut r = PendingRun {
            start,
            chars: 0,
            text: String::new(),
            tags: Vec::new(),
            piece_starts: Vec::new(),
        };
        for p in pieces {
            if r.chars > 0 {
                r.piece_starts.push(r.end());
            }
            r.text.push_str(p);
            r.chars += p.chars().count() as i32;
        }
        r
    }

    #[test]
    fn pieces_are_the_ranges_each_insert_covered() {
        let r = run(10, &["ab", " ", "çé\u{301}"]);
        assert_eq!(r.end(), 16);
        assert_eq!(
            r.pieces().collect::<Vec<_>>(),
            [(10, 12), (12, 13), (13, 16)]
        );
    }

    #[test]
    fn a_single_piece_is_one_range() {
        let r = run(0, &["x"]);
        assert_eq!(r.pieces().collect::<Vec<_>>(), [(0, 1)]);
    }
}
