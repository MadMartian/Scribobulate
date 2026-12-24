//! Keep every Pango item of a very long paragraph short enough to measure.
//!
//! **Why (measured, GTK 4.6.9 / Pango 1.50.6; the same symptom on macOS GTK 4.24.1 /
//! Pango 1.58.2).** A Markdown paragraph is one line of the preview's buffer, and a line
//! with no change of style along it is one Pango item. Pango holds an item's width as a
//! 32-bit count of 1/1024 px, so an item wider than about 2.1 million pixels wraps round:
//! a 300 000-character run of body text measures 0 wide, and a 405 000-character
//! paragraph lays out as ONE display row, unwrapped and overprinted, with the rest of the
//! pane blank. Wrapping does not help, because the item is shaped and measured whole
//! before it is broken into rows.
//!
//! **The fix is to end the item.** Pango starts a new item wherever an attribute
//! changes, so a tag over every other chunk of a long line bounds each item by the chunk.
//! The tag has to make GTK emit an attribute: GTK writes none for a value at its default
//! (`rise 0`, `scale 1.0`, an empty tag), and those were measured not to split anything.
//! It sets `rise` to 1, which is 1/1024 px. Row heights are rounded to whole pixels
//! (`gtktextlayout.c` sums `PANGO_PIXELS` of the layout height), and a pixel comparison
//! of a wrapped paragraph with and without the tag differs only in the antialiasing of
//! the first glyph after each boundary — identical for `rise` and for `letter-spacing`,
//! so it is the item boundary itself, the same as any inline style change makes. Rise
//! does not accumulate along a row the way letter spacing would.
//!
//! **Lowest priority**, so a superscript's or subscript's own rise still wins inside a
//! tagged chunk.
//!
//! The tag lives outside [`crate::tags::TagName`], like [`super::emit::MARK_COVER_TAG`]:
//! it is created only when a render holds a line long enough to need it, so the tag
//! vocabulary TDD 18.2 holds byte-identical is unchanged for every ordinary document.
//! It carries no family, foreground or margin, so nothing that reads a run's tags for
//! those (the wide-run wrap decision, the mark cover's family) sees a difference.
//!
//! **The PDF export has the same limit and the same remedy**, on a `pango::Layout` it
//! builds itself: [`split_layout_items`], with [`line_overflows`] to tell when a line is
//! past the limit all the same.

use super::Renderer;
use gtk::pango;
use gtk::prelude::*;

/// The tag that bounds a long line's Pango items.
pub(crate) const ITEM_SPLIT_TAG: &str = "item-split";

/// The longest chunk, in characters, a line is left as one item.
///
/// **Derivation.** An item overflows at 2^31 / 1024 = 2 097 152 px. The widest a
/// character plausibly draws is about 240 px: 16 px body text at the 3.0 zoom ceiling,
/// in a heading scaled 2.5, with a glyph two ems wide (a wide emoji). 4096 such
/// characters are 983 040 px, under half the limit; ordinary prose at default zoom is
/// about 25 000 px per chunk. Also the line length below which nothing is tagged, so a
/// line that is left alone is itself within the bound.
pub(crate) const CHUNK_CHARS: usize = 4096;

/// How far back from a chunk's end a boundary may move to land after whitespace: half a
/// chunk, so every chunk but the last is at least this long and the tag count stays
/// linear in the line.
const SLACK_CHARS: usize = CHUNK_CHARS / 2;

/// Whether a boundary may fall just before `next`, after `prev`, without splitting a
/// cluster Pango shapes as one: never before a combining mark, a joiner, a variation
/// selector, an emoji modifier or tag character, never after a zero-width joiner, and
/// never between the two halves of a flag.
fn breaks_cleanly(prev: char, next: char) -> bool {
    let is_regional = |c: char| ('\u{1F1E6}'..='\u{1F1FF}').contains(&c);
    let joins_previous = |c: char| {
        // SAFETY: a pure lookup in GLib's Unicode tables, defined for every code point.
        let mark = unsafe { gtk::glib::ffi::g_unichar_ismark(u32::from(c)) != 0 };
        mark || matches!(
            c,
            '\u{200C}'
                | '\u{200D}'
                | '\u{FE00}'..='\u{FE0F}'
                | '\u{1F3FB}'..='\u{1F3FF}'
                | '\u{E0020}'..='\u{E007F}'
                | '\u{E0100}'..='\u{E01EF}'
        )
    };
    prev != '\u{200D}' && !joins_previous(next) && !(is_regional(prev) && is_regional(next))
}

/// Where a line of `chars` is cut into items: the character offsets of every boundary
/// strictly inside it, ascending. Empty for a line of at most [`CHUNK_CHARS`].
///
/// Each cut lands just after whitespace where there is any in the last [`SLACK_CHARS`] of
/// the chunk, so no word is split across two items; otherwise at the last place in that
/// window that splits no cluster; otherwise at the chunk's end.
pub(crate) fn cuts(chars: &[char]) -> Vec<usize> {
    let mut out = Vec::new();
    let mut from = 0;
    while chars.len() - from > CHUNK_CHARS {
        let end = from + CHUNK_CHARS;
        let window = (from + SLACK_CHARS + 1)..=end;
        let after_space = window
            .clone()
            .rev()
            .find(|&at| chars[at - 1].is_whitespace());
        let clean = || {
            window
                .clone()
                .rev()
                .find(|&at| breaks_cleanly(chars[at - 1], chars[at]))
        };
        let at = after_space.or_else(clean).unwrap_or(end);
        out.push(at);
        from = at;
    }
    out
}

/// The `[start, end)` character ranges of a line that take the tag: every other chunk,
/// starting with the second, so the first chunk of every line is left as it was.
pub(crate) fn tagged_ranges(len: usize, cuts: &[usize]) -> Vec<(usize, usize)> {
    let ends = cuts.iter().copied().chain(std::iter::once(len));
    cuts.iter().copied().zip(ends.skip(1)).step_by(2).collect()
}

/// Bound the Pango items of a layout whose text and attributes are already set, the way
/// [`Renderer::split_long_lines`] bounds a buffer's. The text stays one paragraph in one
/// layout, so it wraps, justifies and reorders as it would without the cuts.
///
/// The attribute is `fallback = true`, Pango's default, so it changes nothing it covers.
/// Pango ends an item where it starts all the same (measured, 1.50.6); GTK would not emit
/// it, which is why the buffer uses `rise`. Not `rise` here: an attribute that starts
/// inside a superscript overrides the superscript's own. Not letter spacing: Pango drops
/// ligatures under it whatever its value (measured: `office fluffy affine` goes from 14
/// glyphs to 20 at spacing 0).
pub(crate) fn split_layout_items(layout: &pango::Layout) {
    let text = layout.text();
    if text.len() <= CHUNK_CHARS {
        return;
    }
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    let mut line_start = 0;
    for line in text.split_inclusive('\n') {
        if line.len() > CHUNK_CHARS {
            let (bytes, chars): (Vec<usize>, Vec<char>) = line.char_indices().unzip();
            let byte = |at: usize| line_start + bytes.get(at).copied().unwrap_or(line.len());
            ranges.extend(
                tagged_ranges(chars.len(), &cuts(&chars))
                    .into_iter()
                    .map(|(a, b)| (byte(a), byte(b))),
            );
        }
        line_start += line.len();
    }
    if ranges.is_empty() {
        return;
    }
    // A copy: `set_attributes` with the layout's own list keeps the stale items.
    let attrs = layout
        .attributes()
        .and_then(|own| own.copy())
        .unwrap_or_default();
    for (start, end) in ranges {
        let (Ok(start), Ok(end)) = (u32::try_from(start), u32::try_from(end)) else {
            continue;
        };
        let mut split = pango::AttrInt::new_fallback(true);
        split.set_start_index(start);
        split.set_end_index(end);
        attrs.insert(split);
    }
    layout.set_attributes(Some(&attrs));
}

/// A line's width in Pango units, added up in 64 bits: Pango's own total is a 32-bit
/// number, and past about 2.1 million pixels it reports a wrong one.
pub(crate) fn line_width(line: &pango::LayoutLine) -> i64 {
    line.runs()
        .iter()
        .flat_map(|run| {
            let glyphs = run.glyph_string();
            glyphs
                .glyph_info()
                .iter()
                .map(|glyph| i64::from(glyph.geometry().width()))
                .collect::<Vec<_>>()
        })
        .sum()
}

/// Whether a line is wider than Pango can measure. It was then broken by a wrong width,
/// so some of its text lies beyond the edge it was meant to wrap at.
pub(crate) fn line_overflows(line: &pango::LayoutLine) -> bool {
    line_width(line) > i64::from(i32::MAX)
}

impl Renderer {
    /// Bound the Pango items of every line in `[from, to)` longer than [`CHUNK_CHARS`]
    /// (see the module docs). Run by both render routes once the buffer holds the final
    /// text, from the start of the line `from` falls in: a region render can rewrite part
    /// of a long line, so each line it touches is cut again as a whole.
    pub(crate) fn split_long_lines(&self, from: i32, to: i32) {
        let buf = self.buf();
        let table = buf.tag_table();
        let mut tag = table.lookup(ITEM_SPLIT_TAG);
        let mut line = buf.iter_at_offset(from);
        line.set_line_offset(0);
        while line.offset() < to {
            let mut end = line;
            if !end.ends_line() {
                end.forward_to_line_end();
            }
            let (start, stop) = (line.offset(), end.offset());
            if let Some(stale) = &tag {
                buf.remove_tag(stale, &line, &end);
            }
            if usize::try_from(stop - start).is_ok_and(|len| len > CHUNK_CHARS) {
                // `slice`, which keeps a U+FFFC per anchored child, so a char index into
                // it is an offset from the line's start (ScrAP-74).
                let chars: Vec<char> = buf.slice(&line, &end, true).chars().collect();
                let ranges = tagged_ranges(chars.len(), &cuts(&chars));
                let tag = tag.get_or_insert_with(|| {
                    let made = gtk::TextTag::new(Some(ITEM_SPLIT_TAG));
                    made.set_rise(1);
                    table.add(&made);
                    made.set_priority(0);
                    made
                });
                for (a, b) in ranges {
                    // Offsets, not one walked iter: applying a tag invalidates iters.
                    let at = |c: usize| buf.iter_at_offset(start + c as i32);
                    buf.apply_tag(tag, &at(a), &at(b));
                }
            }
            line = buf.iter_at_offset(stop);
            if !line.forward_line() {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(n: usize) -> Vec<char> {
        (0..n)
            .map(|i| format!("w{:04} ", i % 10_000))
            .collect::<String>()
            .chars()
            .collect()
    }

    #[test]
    fn a_line_within_the_bound_is_not_cut() {
        assert!(cuts(&vec!['a'; CHUNK_CHARS]).is_empty());
        assert!(cuts(&[]).is_empty());
    }

    #[test]
    fn every_chunk_is_within_the_bound_and_ends_after_whitespace() {
        let line = words(10_000);
        let cut = cuts(&line);
        assert!(!cut.is_empty());
        let mut prev = 0;
        for &at in cut.iter().chain(std::iter::once(&line.len())) {
            assert!(at - prev <= CHUNK_CHARS, "chunk {prev}..{at} too long");
            prev = at;
        }
        for &at in &cut {
            assert!(line[at - 1].is_whitespace(), "cut at {at} splits a word");
            assert!(at % 6 == 0, "cut at {at} is not at a word start");
        }
    }

    #[test]
    fn chunks_other_than_the_last_are_at_least_half_the_bound() {
        let line = words(10_000);
        let cut = cuts(&line);
        let mut prev = 0;
        for &at in &cut {
            assert!(at - prev > SLACK_CHARS, "chunk {prev}..{at} too short");
            prev = at;
        }
    }

    #[test]
    fn a_line_with_no_whitespace_is_cut_between_clusters() {
        // Every letter carries a combining acute, so only every other position is clean.
        let line: Vec<char> = "e\u{301}".repeat(CHUNK_CHARS).chars().collect();
        let cut = cuts(&line);
        assert!(!cut.is_empty());
        for &at in &cut {
            assert_eq!(
                line[at], 'e',
                "cut at {at} separates a mark from its letter"
            );
        }
    }

    #[test]
    fn a_line_of_flags_is_never_cut_inside_one() {
        let line: Vec<char> = "\u{1F1EB}\u{1F1F7}".repeat(CHUNK_CHARS).chars().collect();
        for at in cuts(&line) {
            assert_eq!(at % 2, 0, "cut at {at} splits a flag");
        }
    }

    #[test]
    fn a_zwj_sequence_is_never_cut_after_its_joiner() {
        let line: Vec<char> = "\u{1F469}\u{200D}\u{1F4BB}"
            .repeat(CHUNK_CHARS)
            .chars()
            .collect();
        for at in cuts(&line) {
            assert_eq!(at % 3, 0, "cut at {at} splits a joined emoji");
        }
    }

    #[test]
    fn a_line_with_no_clean_place_is_cut_at_the_bound() {
        let line: Vec<char> = std::iter::once('a')
            .chain(std::iter::repeat_n('\u{301}', CHUNK_CHARS * 2))
            .collect();
        assert_eq!(cuts(&line)[0], CHUNK_CHARS);
    }

    #[test]
    fn every_other_chunk_from_the_second_is_tagged() {
        assert_eq!(tagged_ranges(10, &[]), vec![]);
        assert_eq!(tagged_ranges(10, &[4]), vec![(4, 10)]);
        assert_eq!(tagged_ranges(10, &[3, 6]), vec![(3, 6)]);
        assert_eq!(tagged_ranges(10, &[2, 4, 6]), vec![(2, 4), (6, 10)]);
    }
}
