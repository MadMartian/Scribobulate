//! Thematic-break (`---`) insertion. Unlike the block prefixers this is a pure
//! insertion on its own line — no toggle. See [`super`] for the semantics.

use super::text;
use super::Edit;

pub(super) fn apply_hr(chars: &[char], start: usize, end: usize) -> Edit {
    if start == end {
        return insert_rule_at(chars, start);
    }
    // A selection is the reader's text, not a place to put the rule: replacing it
    // deleted the selected words. The rule goes on its own line below the last
    // spanned line — a block command acts on the lines a selection spans, as Quote
    // and the lists do — and the selection is kept, untouched (TDD 10.5).
    let rule = insert_rule_at(chars, after_spanned_lines(chars, start, end));
    Edit {
        sel_start: start,
        sel_end: end,
        ..rule
    }
}

/// The end of the last line `[start, end)` spans, before its line terminator (both
/// halves of a CRLF). A selection ending just past a newline spans only the line
/// above it, as for every other block command.
fn after_spanned_lines(chars: &[char], start: usize, end: usize) -> usize {
    let line_end = text::line_end_of(chars, text::trim_trailing_newline(chars, start, end));
    if line_end > 0 && line_end < chars.len() && chars[line_end - 1] == '\r' {
        line_end - 1
    } else {
        line_end
    }
}

/// Insert the rule at the caret `start`, on a line of its own.
fn insert_rule_at(chars: &[char], start: usize) -> Edit {
    let end = start;
    let at_line_start = start == 0 || chars.get(start - 1) == Some(&'\n');
    // A `---` directly under a line of text is not a rule: CommonMark reads it as a
    // setext underline and the paragraph above turns into an H2. The rule needs a
    // blank line between it and any text above — one newline ends the line the caret
    // is on, a second leaves the blank; at the start of a line only the blank is
    // missing, and only when the line above holds text.
    // Every line ending it writes is the document's own (CRLF beside a CRLF line).
    let eol = text::eol_at(chars, start);
    let line_above_is_blank = || {
        let above = text::line_start_of(chars, start - 1);
        matches!(&chars[above..start - 1], [] | ['\r'])
    };
    let after_blank_line = start == 0 || (at_line_start && line_above_is_blank());
    let prefix = if after_blank_line {
        String::new()
    } else if at_line_start {
        eol.to_string()
    } else {
        eol.repeat(2)
    };
    let suffix = if text::at_line_end(chars, end) && end < chars.len() {
        ""
    } else {
        eol
    };
    let replacement = format!("{prefix}---{suffix}");
    let caret = start + replacement.chars().count();
    Edit {
        start,
        end,
        replacement,
        sel_start: caret,
        sel_end: caret,
    }
}

#[cfg(test)]
mod tests {
    use crate::format::*;

    #[test]
    fn horizontal_rule_inserts_on_its_own_line_midline() {
        // Cursor after "ab" on a non-empty line: a blank line must separate the rule
        // from the text, or `ab\n---` is a setext H2 and no rule is drawn (TDD 10.5).
        let (text, _s, _e) = applied(FormatCmd::HorizontalRule, "ab", 2, 2);
        assert_eq!(text, "ab\n\n---\n");
    }

    #[test]
    fn horizontal_rule_at_the_start_of_a_line_under_text_adds_the_blank_line() {
        let (text, _s, _e) = applied(FormatCmd::HorizontalRule, "ab\n", 3, 3);
        assert_eq!(text, "ab\n\n---\n");
    }

    #[test]
    fn horizontal_rule_under_a_blank_line_adds_nothing_above() {
        let (text, _s, _e) = applied(FormatCmd::HorizontalRule, "ab\n\n", 4, 4);
        assert_eq!(text, "ab\n\n---\n");
    }

    #[test]
    fn horizontal_rule_at_line_start_needs_no_leading_newline() {
        let (text, _s, _e) = applied(FormatCmd::HorizontalRule, "", 0, 0);
        assert_eq!(text, "---\n");
    }

    #[test]
    fn horizontal_rule_keeps_a_selected_word_and_goes_below_its_line() {
        // Horizontal Bar over a selected word replaced the word with the rule. The
        // word stays, still selected, and the rule lands on its own line under the
        // line the selection is on (TDD 10.5).
        let (text, s, e) = applied(FormatCmd::HorizontalRule, "one two three\nnext", 4, 7);
        assert_eq!(text, "one two three\n\n---\nnext");
        assert_eq!((s, e), (4, 7), "the selection is kept");
        let (text, s, e) = applied(FormatCmd::HorizontalRule, "one two", 7, 4);
        assert_eq!(text, "one two\n\n---\n");
        assert_eq!((s, e), (4, 7));
    }

    #[test]
    fn horizontal_rule_after_a_multi_line_selection_goes_below_the_last_spanned_line() {
        let (text, _s, _e) = applied(FormatCmd::HorizontalRule, "a\nb\nc", 0, 3);
        assert_eq!(text, "a\nb\n\n---\nc");
        // A selection ending just past a newline spans only the line above it.
        let (text, _s, _e) = applied(FormatCmd::HorizontalRule, "a\nb\nc", 0, 2);
        assert_eq!(text, "a\n\n---\nb\nc");
    }

    #[test]
    fn horizontal_rule_after_a_selection_on_a_crlf_line_keeps_the_pair_whole() {
        let (text, _s, _e) = applied(FormatCmd::HorizontalRule, "ab\r\ncd", 0, 2);
        assert_eq!(text, "ab\r\n\r\n---\r\ncd");
    }
}
