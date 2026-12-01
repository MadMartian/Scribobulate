//! Bulleted and numbered list prefix/toggle. Also owns the marker parsers
//! ([`bullet_marker`], [`ordered_marker`]) shared with [`super::continuation`].
//! See [`super`] for the toggle / renumber rules.

use super::indent::carry_children;
use super::text::{self, block_span};
use super::Edit;

/// A CommonMark bullet-list marker (`-`, `*`, or `+`) followed by a space at the
/// front of `line`: returns `(bullet_char, marker_len_in_chars)` (the length
/// includes the single trailing space).
pub(super) fn bullet_marker(line: &str) -> Option<(char, usize)> {
    let mut cs = line.chars();
    match cs.next() {
        Some(c @ ('-' | '*' | '+')) if cs.next() == Some(' ') => Some((c, 2)),
        _ => None,
    }
}

/// A GFM task box — `[ ]`, `[x]` or `[X]` and a trailing space — at the front of
/// `rest`, the text straight after a list marker. Returns its length in chars (4).
pub(super) fn task_box(rest: &str) -> Option<usize> {
    let mut cs = rest.chars();
    match (cs.next(), cs.next(), cs.next(), cs.next()) {
        (Some('['), Some(' ' | 'x' | 'X'), Some(']'), Some(' ')) => Some(4),
        _ => None,
    }
}

/// An ordered-list marker (`\d+` then `.` or `)` then a space) at the front of
/// `line`: returns `(number, delimiter_char, marker_len_in_chars)`.
pub(super) fn ordered_marker(line: &str) -> Option<(u64, char, usize)> {
    let digits = line.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits == 0 {
        return None;
    }
    match line.chars().nth(digits) {
        Some(delim @ ('.' | ')')) if line.chars().nth(digits + 1) == Some(' ') => {
            // Digits are ASCII, so char count == byte count for this prefix.
            let n = line.chars().take(digits).collect::<String>().parse().ok()?;
            Some((n, delim, digits + 2))
        }
        _ => None,
    }
}

/// The three list kinds the toggle converts between.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ListKind {
    Bullet,
    Ordered,
    Task,
}

/// Which list item `line` opens, if any: its kind, the length in chars of its WHOLE
/// marker run, and whether it is numbered. The run is every bullet or number at the
/// front (`- 1. x`, `1. - x` and `1. 1. x` all stack a second marker the reader did not
/// mean to keep) and then an optional task box, which makes the item a task whether
/// it is bulleted or numbered (`1. [ ] x` is a GFM task). Reading one marker and
/// leaving the rest as text is what once turned Task List on `1. [ ] x` into
/// `- [ ] [ ] x`.
fn list_marker(line: &str) -> Option<(ListKind, usize, bool)> {
    let mut len = 0;
    let mut numbered = None;
    loop {
        let rest: String = line.chars().skip(len).collect();
        if let Some((_, l)) = bullet_marker(&rest) {
            numbered.get_or_insert(false);
            len += l;
        } else if let Some((_, _, l)) = ordered_marker(&rest) {
            numbered.get_or_insert(true);
            len += l;
        } else {
            break;
        }
    }
    let numbered = numbered?;
    let rest: String = line.chars().skip(len).collect();
    Some(match task_box(&rest) {
        Some(box_len) => (ListKind::Task, len + box_len, numbered),
        None if numbered => (ListKind::Ordered, len, true),
        None => (ListKind::Bullet, len, false),
    })
}

/// Strip a leading marker of `len` chars from `line` (chars, not bytes — markers are
/// ASCII here so this is safe, but the buffer offsets stay char-based).
fn strip_marker(line: &str, len: usize) -> String {
    line.chars().skip(len).collect()
}

// Each list transform rewrites only the line CONTENT (`text::map_content`), so a
// marker lands inside any blockquote the line sits in — `> - item`, never
// `- > item` — and the toggle-off detectors recognise a marker behind a `> `.

/// A line's leading indentation (spaces and tabs) and the rest. The indentation is
/// the item's NESTING, which a kind change must keep: Numbered List on `  - b` gives
/// `  1. b`, never `1.   - b`.
fn split_indent(content: &str) -> (&str, &str) {
    let n = content.len() - content.trim_start_matches([' ', '\t']).len();
    content.split_at(n)
}

/// The one list toggle, parameterised by the kind it makes.
///
/// **One function, not three** (QA round 5, L-2): the shared part is a TOGGLE RULE, and
/// a rule written three times has to be right three times with nothing to fail if it
/// were changed in only two.
///
/// The rule: if the FIRST spanned line is already `kind`, the whole block is un-listed
/// (every line loses whatever list marker it has). Otherwise every line becomes a
/// `kind` item, and a line that is already a list item of ANOTHER kind has that marker
/// REPLACED, not prefixed — Task List on `- a` gives `- [ ] a`, never `- [ ] - a`; the
/// same holds for every pairing of the three kinds. Either way each line keeps its
/// indentation, so nesting survives both a kind change and an un-list.
///
/// A conversion also carries the items' children (see [`carry_children`]): a marker
/// of a different width moves the column children nest at, so they move with it,
/// whether or not the selection reaches them. An un-list moves nothing.
///
/// `prefix` builds the marker from the line's ordinal AT ITS OWN LEVEL and whether the
/// line was numbered (so Task List keeps a numbered list's order), because
/// ordered lists renumber from 1: a nested run is a list of its own, counted apart
/// from its parent's, and a parent-level line resumes its own count.
fn apply_list(
    chars: &[char],
    start: usize,
    end: usize,
    kind: ListKind,
    prefix: impl Fn(usize, bool) -> String,
) -> Edit {
    let span = block_span(chars, start, end);
    // Direction is decided ONCE, from the first line, so a block is converted or
    // un-listed as a whole rather than each line deciding for itself.
    let (_, first) = split_indent(span.first_line().content);
    let toggle_off = matches!(list_marker(first), Some((k, _, _)) if k == kind);

    // (indentation, count so far) per open level, shallowest first.
    let mut levels: Vec<(usize, usize)> = Vec::new();
    let edit = text::map_content(&span, |_, content| {
        let (indent, rest) = split_indent(content);
        let (bare, numbered) = match list_marker(rest) {
            Some((_, len, numbered)) => (strip_marker(rest, len), numbered),
            None => (rest.to_string(), false),
        };
        if toggle_off {
            return format!("{indent}{bare}");
        }
        let width = indent.chars().count();
        levels.retain(|&(w, _)| w <= width);
        let ordinal = match levels.last_mut() {
            Some((w, n)) if *w == width => {
                *n += 1;
                *n
            }
            _ => {
                levels.push((width, 0));
                0
            }
        };
        format!("{indent}{}{bare}", prefix(ordinal, numbered))
    });
    if toggle_off {
        edit
    } else {
        carry_nesting(chars, edit)
    }
}

/// Extend a line-for-line list conversion so every child keeps its parent (see
/// [`carry_children`]). The selection still covers exactly the converted lines.
fn carry_nesting(chars: &[char], edit: Edit) -> Edit {
    let text: String = chars.iter().collect();
    let old_rows: Vec<&str> = text.split('\n').collect();
    let first = chars[..edit.start].iter().filter(|&&c| c == '\n').count();
    let mut new_rows: Vec<String> = old_rows.iter().map(|r| (*r).to_string()).collect();
    let mut last = first;
    for (k, row) in edit.replacement.split('\n').enumerate() {
        last = first + k;
        new_rows[last] = row.to_string();
    }
    let touched = carry_children(&old_rows, &mut new_rows, first, last);
    let count = |rows: &[String]| rows.join("\n").chars().count();
    let old_len = old_rows[first..=touched].join("\n").chars().count();
    Edit {
        start: edit.start,
        end: edit.start + old_len,
        replacement: new_rows[first..=touched].join("\n"),
        sel_start: edit.start,
        sel_end: edit.start + count(&new_rows[first..=last]),
    }
}

pub(super) fn apply_bulleted_list(chars: &[char], start: usize, end: usize) -> Edit {
    apply_list(chars, start, end, ListKind::Bullet, |_, _| "- ".to_string())
}

pub(super) fn apply_numbered_list(chars: &[char], start: usize, end: usize) -> Edit {
    // Renumber from 1 on toggle-on so a multi-line selection reads `1.`, `2.`, `3.`…
    apply_list(chars, start, end, ListKind::Ordered, |i, _| {
        format!("{}. ", i + 1)
    })
}

/// A numbered item becomes a numbered task (`1. [ ] a`), keeping the order the reader
/// gave it; anything else a bulleted one.
pub(super) fn apply_task_list(chars: &[char], start: usize, end: usize) -> Edit {
    apply_list(chars, start, end, ListKind::Task, |i, numbered| {
        if numbered {
            format!("{}. [ ] ", i + 1)
        } else {
            "- [ ] ".to_string()
        }
    })
}

#[cfg(test)]
mod tests {
    use crate::format::*;

    #[test]
    fn bulleted_list_prefixes_every_spanned_line() {
        let (text, _s, _e) = applied(FormatCmd::BulletedList, "one\ntwo", 0, 7);
        assert_eq!(text, "- one\n- two");
    }

    #[test]
    fn bulleted_list_toggles_off_when_already_a_bullet() {
        // Accepts any CommonMark bullet marker; strips per-line.
        let (text, _s, _e) = applied(FormatCmd::BulletedList, "- one\n* two", 0, 11);
        assert_eq!(text, "one\ntwo");
    }

    #[test]
    fn numbered_list_renumbers_from_one() {
        let (text, _s, _e) = applied(FormatCmd::NumberedList, "one\ntwo\nthree", 0, 13);
        assert_eq!(text, "1. one\n2. two\n3. three");
    }

    #[test]
    fn numbered_list_toggles_off_when_already_ordered() {
        // Both `.` and `)` delimiters count as ordered items.
        let (text, _s, _e) = applied(FormatCmd::NumberedList, "1. one\n2) two", 0, 13);
        assert_eq!(text, "one\ntwo");
    }

    #[test]
    fn task_list_prefixes_every_spanned_line() {
        let (text, _s, _e) = applied(FormatCmd::TaskList, "one\ntwo", 0, 7);
        assert_eq!(text, "- [ ] one\n- [ ] two");
    }

    #[test]
    fn task_list_toggles_off_when_already_a_task_list() {
        // Strips the whole task marker per line; accepts checked and unchecked boxes
        // (and any CommonMark bullet char), leaving the bare content behind.
        let (text, _s, _e) = applied(FormatCmd::TaskList, "- [ ] one\n* [x] two", 0, 19);
        assert_eq!(text, "one\ntwo");
    }

    #[test]
    fn every_list_kind_lands_inside_a_blockquote() {
        // `- > item` is a bullet containing a quote, not a quoted bullet.
        let (text, _s, _e) = applied(FormatCmd::BulletedList, "> item", 3, 3);
        assert_eq!(text, "> - item");
        let (text, _s, _e) = applied(FormatCmd::NumberedList, "> item", 3, 3);
        assert_eq!(text, "> 1. item");
        let (text, _s, _e) = applied(FormatCmd::TaskList, "> item", 3, 3);
        assert_eq!(text, "> - [ ] item");
        // Nested quoting is re-attached verbatim.
        let (text, _s, _e) = applied(FormatCmd::BulletedList, "> > item", 5, 5);
        assert_eq!(text, "> > - item");
    }

    #[test]
    fn every_list_kind_toggles_off_inside_a_blockquote() {
        // The marker detectors read the CONTENT, so a quoted item is recognised.
        let (text, _s, _e) = applied(FormatCmd::BulletedList, "> - item", 5, 5);
        assert_eq!(text, "> item");
        let (text, _s, _e) = applied(FormatCmd::NumberedList, "> 1. item", 6, 6);
        assert_eq!(text, "> item");
        let (text, _s, _e) = applied(FormatCmd::TaskList, "> - [x] item", 9, 9);
        assert_eq!(text, "> item");
    }

    #[test]
    fn numbered_list_renumbers_across_a_quoted_selection() {
        let (text, _s, _e) = applied(FormatCmd::NumberedList, "> one\n> two", 0, 11);
        assert_eq!(text, "> 1. one\n> 2. two");
    }

    #[test]
    fn task_list_is_not_toggled_off_by_a_bare_bullet() {
        // A bullet WITHOUT a checkbox is not a task item, so the first line drives
        // toggle-ON — and the bullet is replaced by the task marker, not kept.
        let (text, _s, _e) = applied(FormatCmd::TaskList, "- one", 0, 5);
        assert_eq!(text, "- [ ] one");
    }

    #[test]
    fn every_list_kind_converts_every_other_kind_in_place() {
        // Each (target, source) pairing replaces the marker rather than stacking one.
        let cases = [
            (FormatCmd::TaskList, "- one\n* two", "- [ ] one\n- [ ] two"),
            // A numbered list becomes a numbered task list, keeping its order.
            (
                FormatCmd::TaskList,
                "1. one\n2) two",
                "1. [ ] one\n2. [ ] two",
            ),
            (
                FormatCmd::BulletedList,
                "- [ ] one\n* [x] two",
                "- one\n- two",
            ),
            (FormatCmd::BulletedList, "1. one\n2. two", "- one\n- two"),
            (FormatCmd::NumberedList, "- one\n+ two", "1. one\n2. two"),
            (
                FormatCmd::NumberedList,
                "- [x] one\n- [ ] two",
                "1. one\n2. two",
            ),
        ];
        for (cmd, src, want) in cases {
            let len = src.chars().count();
            let (text, _s, _e) = applied(cmd, src, 0, len);
            assert_eq!(text, want, "{cmd:?} on {src:?}");
        }
    }

    #[test]
    fn conversion_keeps_the_quote_and_mixes_with_plain_lines() {
        let (text, _s, _e) = applied(FormatCmd::TaskList, "> - one\n> two", 0, 13);
        assert_eq!(text, "> - [ ] one\n> - [ ] two");
        // A plain first line drives toggle-on; a later item of another kind converts.
        let (text, _s, _e) = applied(FormatCmd::NumberedList, "one\n- two", 0, 9);
        assert_eq!(text, "1. one\n2. two");
    }

    #[test]
    fn a_kind_change_keeps_every_items_nesting() {
        let src = "- a\n  - b\n    - c\n- d";
        let len = src.chars().count();
        let (text, _s, _e) = applied(FormatCmd::NumberedList, src, 0, len);
        assert_eq!(
            text, "1. a\n   1. b\n      1. c\n2. d",
            "each level counts apart, and each child moves to its parent's new text column"
        );
        // And back: the narrower marker pulls the children in with it.
        let len = text.chars().count();
        let (back, _s, _e) = applied(FormatCmd::BulletedList, &text, 0, len);
        assert_eq!(back, src);
        let (text, _s, _e) = applied(FormatCmd::TaskList, "- a\n\t* b", 0, 9);
        assert_eq!(text, "- [ ] a\n\t- [ ] b", "a tab indent is kept verbatim");
        // A nested item alone: the caret on `  - b` converts it in place.
        let (text, _s, _e) = applied(FormatCmd::NumberedList, "- a\n  - b", 8, 8);
        assert_eq!(text, "- a\n  1. b");
        // A parent alone: its unselected child still follows it.
        let (text, s, e) = applied(FormatCmd::NumberedList, "- a\n  - b\nc", 1, 1);
        assert_eq!(text, "1. a\n   - b\nc");
        assert_eq!(
            (s, e),
            (0, 4),
            "the selection covers the converted line only"
        );
        // A task's checkbox sits in its content, so Task List moves nothing.
        let (text, _s, _e) = applied(FormatCmd::TaskList, "- a\n  - b", 1, 1);
        assert_eq!(text, "- [ ] a\n  - b");
        let (text, _s, _e) = applied(FormatCmd::BulletedList, "> - a\n>   1. b", 13, 13);
        assert_eq!(text, "> - a\n>   - b", "nesting inside a quote is kept too");
    }

    #[test]
    fn un_listing_a_nested_item_keeps_its_indentation() {
        let (text, _s, _e) = applied(FormatCmd::BulletedList, "- a\n  - b", 8, 8);
        assert_eq!(text, "- a\n  b");
    }

    #[test]
    fn toggle_off_strips_every_kind_of_marker_in_the_block() {
        // The first line decides "un-list"; a mixed run is un-listed as a whole.
        let (text, _s, _e) = applied(FormatCmd::BulletedList, "- one\n1. two\n- [x] three", 0, 23);
        assert_eq!(text, "one\ntwo\nthree");
    }

    /// TDD 10.23 and 10.24. A numbered task (`1. [ ] x`) and a stacked marker run (`- 1. x`, `1. - x`,
    /// `1. 1. x`) are each ONE marker: every command replaces or removes the whole run,
    /// never leaving part of it behind as text.
    #[test]
    fn a_numbered_task_or_a_stacked_run_is_one_marker() {
        let cases = [
            // Task List on a task takes it off; the others convert it.
            ("1. [ ] t", "t", "1. t", "- t"),
            // The run's FIRST marker says what the line is.
            ("- 1. bn", "- [ ] bn", "1. bn", "bn"),
            ("1. - nb", "1. [ ] nb", "nb", "- nb"),
            ("1. 1. x", "1. [ ] x", "x", "- x"),
        ];
        for (src, task, numbered, bulleted) in cases {
            for (cmd, want) in [
                (FormatCmd::TaskList, task),
                (FormatCmd::NumberedList, numbered),
                (FormatCmd::BulletedList, bulleted),
            ] {
                let len = src.chars().count();
                let (text, _s, _e) = applied(cmd, src, 0, len);
                assert_eq!(text, want, "{cmd:?} on {src:?}");
            }
        }
    }
}
