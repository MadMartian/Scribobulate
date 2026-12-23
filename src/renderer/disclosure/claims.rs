//! Which part of one raw-HTML event each disclosure on the page was written from.
//!
//! **An event is not a block.** With no blank line between them, one disclosure's
//! `</details>` and the next one's `<details>` are a single raw-HTML event, and so are
//! two whole unspaced blocks, or a block and the one nested inside it. The source map
//! needs a node per toggle, and it needs to know which source a CLOSED block hides; asked
//! once per event, both questions have one answer for several blocks. MEASURED in a
//! release build: of two closed blocks with no blank line between them, copying the
//! second gave nothing at all and copying across both gave the first one's opening tags.
//!
//! So the renderer cuts the event at every disclosure's opening and closing tag as it
//! replays them, and this turns the cuts into claims. A block that opens and closes
//! inside the event stays one claim, whatever is nested in it: its body is this event's
//! own text, and half of it would copy as unbalanced HTML.

use crate::fold::FoldKey;
use crate::sourcemap::BufSpan;
use std::ops::Range;

/// What a claim's source stands for on the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Claimant {
    /// Something drawn, or markup that draws nothing: a source map node of its own.
    /// `opens` names the disclosures whose summary lines are inside it.
    Own { opens: Vec<FoldKey> },
    /// The tail of a CLOSED disclosure, up to its `</details>`. It drew nothing, so it
    /// extends the node its summary line already has.
    Closes(FoldKey),
}

/// One stretch of a raw-HTML event, with the buffer range it wrote and the document
/// source it was written from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HtmlClaim {
    pub buf: BufSpan,
    pub src: Range<usize>,
    pub claimant: Claimant,
}

/// Where each line of an accumulated raw-HTML block came from.
///
/// The block's text is the event's lines joined, WITHOUT the `> ` or indent a container
/// puts before each of them, so an offset into it is not an offset from the event's start.
#[derive(Debug, Default)]
pub(crate) struct LineSources(Vec<(usize, Range<usize>)>);

impl LineSources {
    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }

    /// Record that the line starting at `at` in the accumulated text is `src`.
    pub(crate) fn push(&mut self, at: usize, src: Range<usize>) {
        self.0.push((at, src));
    }

    /// The source position of the accumulated text's byte `at`.
    fn start(&self, at: usize) -> usize {
        let line = self.0.partition_point(|(begins, _)| *begins <= at);
        line.checked_sub(1)
            .and_then(|i| self.0.get(i))
            .map_or(0, |(begins, src)| (src.start + (at - begins)).min(src.end))
    }

    /// The source range of `range`, measured from inside at both ends: the byte after a
    /// line's last one belongs to the next line, whose source begins past the marker.
    pub(super) fn of(&self, range: &Range<usize>) -> Range<usize> {
        let start = self.start(range.start);
        start..(self.start(range.end.saturating_sub(1)) + 1).max(start)
    }
}

/// One stretch between two cuts, still in the accumulated text's own offsets.
#[derive(Debug, Clone)]
struct Part {
    text: Range<usize>,
    buf: BufSpan,
    opens: Option<FoldKey>,
    /// The closed disclosure hiding this stretch, as it began.
    hidden_by: Option<FoldKey>,
    /// Whether the stretch ends in that disclosure's own `</details>`.
    closes: bool,
}

impl Part {
    fn new(at: usize, offset: i32, hidden_by: Option<FoldKey>) -> Self {
        Self {
            text: at..at,
            buf: BufSpan::new(offset, offset),
            opens: None,
            hidden_by,
            closes: false,
        }
    }

    fn end(&mut self, at: usize, offset: i32) {
        self.text.end = at;
        self.buf.end = offset;
    }
}

/// The cuts made in one raw-HTML event so far.
#[derive(Debug)]
pub(crate) struct EventCuts {
    done: Vec<Part>,
    current: Part,
    /// Index of the part each disclosure opened in THIS event and not yet closed begins
    /// at, innermost last.
    open: Vec<usize>,
}

impl EventCuts {
    /// Begin at the event's first byte. `hidden_by` is the closed disclosure the event
    /// arrives inside, if any, and `offset` where the renderer stands.
    pub(crate) fn new(offset: i32, hidden_by: Option<FoldKey>) -> Self {
        Self {
            done: Vec::new(),
            current: Part::new(0, offset, hidden_by),
            open: Vec::new(),
        }
    }

    fn cut(&mut self, at: usize, offset: i32, hidden_by: Option<FoldKey>) {
        let next = Part::new(at, offset, hidden_by);
        let mut ended = std::mem::replace(&mut self.current, next);
        ended.end(at, offset);
        self.done.push(ended);
    }

    /// `key`'s `<details>` begins at text byte `at`; nothing of it is written yet.
    pub(crate) fn opens(
        &mut self,
        key: FoldKey,
        at: usize,
        offset: i32,
        hidden_by: Option<FoldKey>,
    ) {
        self.cut(at, offset, hidden_by);
        self.current.opens = Some(key);
        self.open.push(self.done.len());
    }

    /// The innermost disclosure's `</details>` ends at text byte `at`. `hidden_by` is
    /// what hides the text AFTER it.
    pub(crate) fn closes(&mut self, at: usize, offset: i32, hidden_by: Option<FoldKey>) {
        let was_hidden_by = self.current.hidden_by;
        self.cut(at, offset, hidden_by);
        match self.open.pop() {
            Some(first) => {
                self.done.truncate(first + 1);
                if let Some(whole) = self.done.last_mut() {
                    whole.end(at, offset);
                }
            }
            None => {
                if let Some(ended) = self.done.last_mut() {
                    ended.closes = was_hidden_by.is_some() && was_hidden_by != hidden_by;
                }
            }
        }
    }

    /// The claims, in document order. `html` is the accumulated text, `event` its source
    /// range and `offset` where the renderer stands now.
    pub(crate) fn finish(
        mut self,
        html: &str,
        lines: &LineSources,
        event: &Range<usize>,
        offset: i32,
    ) -> Vec<HtmlClaim> {
        self.current.end(html.len(), offset);
        self.done.push(self.current);
        // Blank text between two tags is left to the gap between their claims.
        self.done.retain(|part| {
            part.buf.start != part.buf.end || !html[part.text.clone()].trim().is_empty()
        });
        let last = self.done.len().saturating_sub(1);
        let claim = |(i, part): (usize, &Part)| {
            let text = &html[part.text.clone()];
            let start = part.text.start + (text.len() - text.trim_start().len());
            let trimmed = start..start + text.trim().len();
            let mut src = lines.of(&trimmed);
            // The event's own edges are kept whole, so an event holding one claim makes
            // exactly the node the event itself would.
            if i == 0 {
                src.start = event.start;
            }
            if i == last {
                src.end = event.end;
            }
            let claimant = match part.hidden_by {
                None => Claimant::Own {
                    opens: part.opens.into_iter().collect(),
                },
                Some(key) if part.closes => Claimant::Closes(key),
                Some(_) => return None,
            };
            Some(HtmlClaim {
                buf: part.buf,
                src,
                claimant,
            })
        };
        self.done.iter().enumerate().filter_map(claim).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: usize = 1000;
    const B: usize = 2000;

    fn key(at: usize) -> FoldKey {
        FoldKey::from_source_offset(at)
    }

    /// `html` as the whole of an event at source byte 100, in one line.
    fn finish(cuts: EventCuts, html: &str, offset: i32) -> Vec<HtmlClaim> {
        let event = 100..100 + html.len();
        let mut lines = LineSources::default();
        lines.push(0, event.clone());
        cuts.finish(html, &lines, &event, offset)
    }

    fn own(buf: (i32, i32), src: Range<usize>, opens: &[usize]) -> HtmlClaim {
        let (start, end) = buf;
        HtmlClaim {
            buf: BufSpan::new(start, end),
            src,
            claimant: Claimant::Own {
                opens: opens.iter().map(|&k| key(k)).collect(),
            },
        }
    }

    #[test]
    fn an_event_with_no_tag_is_one_claim_over_all_of_it() {
        let cuts = EventCuts::new(5, None);
        assert_eq!(finish(cuts, "<div>\n", 5), [own((5, 5), 100..106, &[])]);
    }

    #[test]
    fn an_event_inside_a_closed_block_claims_nothing() {
        let cuts = EventCuts::new(5, Some(key(A)));
        assert_eq!(finish(cuts, "<div>\n", 5), []);
    }

    /// The defect: hidden as it arrives, hidden as it leaves, and two blocks' worth of
    /// claims in between.
    #[test]
    fn a_close_and_an_opening_between_two_closed_blocks_are_a_claim_each() {
        // `</details>` is 0..10 and `<details>` begins at 11.
        let html = "</details>\n<details>\n";
        let mut cuts = EventCuts::new(5, Some(key(A)));
        cuts.closes(10, 5, None);
        cuts.opens(key(B), 11, 5, None);
        assert_eq!(
            finish(cuts, html, 9),
            [
                HtmlClaim {
                    buf: BufSpan::new(5, 5),
                    src: 100..110,
                    claimant: Claimant::Closes(key(A)),
                },
                own((5, 9), 111..121, &[B]),
            ]
        );
    }

    #[test]
    fn a_nested_blocks_close_does_not_close_the_block_hiding_it() {
        let mut cuts = EventCuts::new(5, Some(key(A)));
        cuts.closes(10, 5, Some(key(A)));
        assert_eq!(finish(cuts, "</details>\n", 5), []);
    }

    #[test]
    fn a_block_wholly_inside_the_event_is_one_claim_nesting_and_all() {
        let html = "<details>a<details>b</details>c</details>x";
        let mut cuts = EventCuts::new(0, None);
        cuts.opens(key(A), 0, 0, None);
        cuts.opens(key(B), 10, 3, None);
        cuts.closes(30, 6, None);
        cuts.closes(41, 8, None);
        assert_eq!(
            finish(cuts, html, 9),
            [own((0, 8), 100..141, &[A]), own((8, 9), 141..142, &[])]
        );
    }

    /// Whatever a block draws is written between its own cuts, so two whole blocks in one
    /// event are a claim each.
    #[test]
    fn two_whole_blocks_in_one_event_are_a_claim_each() {
        let html = "<details><img></details><details></details>";
        let mut cuts = EventCuts::new(0, None);
        cuts.opens(key(A), 0, 0, None);
        cuts.closes(24, 4, None);
        cuts.opens(key(B), 24, 4, None);
        cuts.closes(43, 7, None);
        assert_eq!(
            finish(cuts, html, 7),
            [own((0, 4), 100..124, &[A]), own((4, 7), 124..143, &[B])]
        );
    }

    /// `> </details>` / `> <details>`: the accumulated text has no markers in it.
    #[test]
    fn offsets_step_over_a_containers_line_markers() {
        let html = "</details>\n<details>\n";
        let mut lines = LineSources::default();
        lines.push(0, 102..113);
        lines.push(11, 115..125);
        let mut cuts = EventCuts::new(5, None);
        cuts.closes(10, 5, None);
        cuts.opens(key(B), 11, 5, None);
        assert_eq!(
            cuts.finish(html, &lines, &(102..125), 9),
            [own((5, 5), 102..112, &[]), own((5, 9), 115..125, &[B])]
        );
    }
}
