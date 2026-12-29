//! The Enter-convenience rule for list items and blockquotes: continue the marker
//! on the next line, or clear an empty item. Pure and GTK-free so the rule is
//! unit-tested without a display; the window layer (`window/editbar.rs`) maps it to
//! buffer mutations inside one undo step.

use super::list::{bullet_marker, ordered_marker, task_box};
use super::quote::quote_prefix;

/// What to do when a newline is inserted while the caret is on a list-item or
/// blockquote line (see [`line_continuation`]). Char offsets/lengths, never bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LineContinuation {
    /// The current line has content: start a fresh item/quote line below.
    /// `marker` is the full text for the new line's start — the line's own leading
    /// indentation, blockquote prefix, and (for a list) the next bullet/number and
    /// its space (e.g. `"   3. "` continuing `"   2. foo"`, or `"> - "` continuing
    /// `"> - foo"`). The caller replaces the `replace` chars straight after the caret
    /// with `"\n"` + `marker`: a list marker the reader had typed where the line now
    /// splits (`- a <caret>- b`) would otherwise follow the new one (`- - b`). The
    /// `trim` chars straight BEFORE the caret — spaces the split leaves at the end of
    /// a list item's line — go too.
    Continue {
        marker: String,
        replace: usize,
        trim: usize,
    },
    /// The current line is an empty item/quote (only indentation + markers +
    /// whitespace): the newline "exits" it instead of continuing. The caller
    /// deletes the whole line (its first `line_len` chars) and inserts nothing.
    Clear { line_len: usize },
}

/// Decide continuation behaviour for a newline inserted while the caret is on
/// `line` (the full text of the caret's line, WITHOUT its trailing `\n`) at char
/// offset `cursor_col` within that line. Covers both **list items** and
/// **blockquotes** (including a list nested inside a quote, e.g. `"> 1. x"`):
///
/// * **With content** → [`LineContinuation::Continue`] carrying the next-line
///   prefix: the leading indentation and blockquote prefix repeated verbatim, plus
///   — for a list — the same bullet (`- `/`* `/`+ `) or `n+1` with the same `.`/`)`
///   delimiter, and for a GFM task item (bulleted or numbered) a fresh box, always
///   unchecked, even continuing from `- [x]`. A list marker the reader typed straight
///   after the caret (`- a <caret>- b`) is replaced by the new item's, keeping any
///   task box it carried as written.
/// * **Empty** (only whitespace after the marker(s)) → [`LineContinuation::Clear`]:
///   the newline removes the marker(s) (clears the line) rather than adding a line.
/// * Not a list/quote line, or the caret sits inside the indentation/marker itself
///   → `None` (a normal newline).
///
/// Pure and GTK-free so the rule is unit-tested without a display; the window layer
/// maps it to buffer mutations inside one undo step (`editbar::wire_newline_edits`).
pub(crate) fn line_continuation(line: &str, cursor_col: usize) -> Option<LineContinuation> {
    let indent_len = line.chars().take_while(|&c| c == ' ' || c == '\t').count();
    let indent: String = line.chars().take(indent_len).collect();
    let after_indent: String = line.chars().skip(indent_len).collect();

    // A blockquote prefix (possibly nested), then a list marker on the remainder —
    // so `"> - foo"` continues as `"> - "` and `"> 1. foo"` as `"> 2. "`.
    // An item nested in a quoted list is indented again behind the prefix; that is part of
    // what its next item repeats. Without an item there it is the text's own.
    let mut qp = quote_prefix(&after_indent);
    let mut after_quote: String = after_indent.chars().skip(qp.chars().count()).collect();
    let inner = after_quote
        .chars()
        .take_while(|&c| c == ' ' || c == '\t')
        .count();
    let unindented: String = after_quote.chars().skip(inner).collect();
    if list_item(&unindented).is_some() {
        qp.extend(after_quote.chars().take(inner));
        after_quote = unindented;
    }

    // A task item is a bullet or a number followed by a box (`- [x] `, `1. [ ] `); its
    // continuation starts a FRESH, unchecked box (`- [ ] `), never repeating a `[x]`.
    let (marker_len, next_item, is_task) = match list_item(&after_quote) {
        Some((len, next, has_box)) => (len, next, has_box),
        None => (0, String::new(), false),
    };

    // Neither a blockquote nor a list item → a normal newline.
    if qp.is_empty() && marker_len == 0 {
        return None;
    }

    // The caret must be at or past the whole marker run (indent + quote + list
    // marker) — pressing Enter while editing inside it is a normal split.
    let prefix_len = indent_len + qp.chars().count() + marker_len;
    if cursor_col < prefix_len {
        return None;
    }

    let content: String = after_quote.chars().skip(marker_len).collect();
    if content.trim().is_empty() {
        Some(LineContinuation::Clear {
            line_len: line.chars().count(),
        })
    } else {
        // Only a list item's marker makes one after the caret redundant: in a bare
        // quote, `- b` split off onto its own quoted line is the start of a list.
        let (replace, next_item) = if marker_len == 0 {
            (0, next_item)
        } else {
            let tail: String = line.chars().skip(cursor_col).collect();
            let (replace, tail_box) = redundant_marker(&tail);
            let fresh_box = if is_task { "[ ] " } else { "" };
            let item_box = tail_box.as_deref().unwrap_or(fresh_box);
            (replace, format!("{next_item}{item_box}"))
        };
        // Spaces the split leaves ending a list item's line go, never reaching back
        // into its marker. Not in a bare quote: there, two trailing spaces before the
        // next quoted line are a hard line break.
        let trim = if marker_len == 0 {
            0
        } else {
            line.chars()
                .take(cursor_col)
                .skip(prefix_len)
                .collect::<Vec<_>>()
                .iter()
                .rev()
                .take_while(|&&c| c == ' ' || c == '\t')
                .count()
        };
        Some(LineContinuation::Continue {
            marker: format!("{indent}{qp}{next_item}"),
            replace,
            trim,
        })
    }
}

/// The list marker at the front of `line`, if any: its length in chars (box
/// included), the marker the NEXT item takes WITHOUT a box (the same bullet, or the
/// number plus one with the same delimiter), and whether the item is a task.
fn list_item(line: &str) -> Option<(usize, String, bool)> {
    let (len, next) = if let Some((bullet, len)) = bullet_marker(line) {
        (len, format!("{bullet} "))
    } else if let Some((n, delim, len)) = ordered_marker(line) {
        (len, format!("{}{delim} ", n.saturating_add(1)))
    } else {
        return None;
    };
    let rest: String = line.chars().skip(len).collect();
    Some(match task_box(&rest) {
        Some(box_len) => (len + box_len, next, true),
        None => (len, next, false),
    })
}

/// The list markers the reader typed straight after the caret (after any spaces),
/// which the new item's own marker replaces: how many chars after the caret to remove,
/// and the task box they carried (`"[x] "`), kept as written. A whole run goes —
/// `- 1. b` or `1. - [ ] b` stacks a second marker as surely as one does. `(0, None)`
/// when the text after the caret does not start with a list marker.
fn redundant_marker(tail: &str) -> (usize, Option<String>) {
    let mut removed = 0;
    let mut item_box = None;
    loop {
        let rest: String = tail.chars().skip(removed).collect();
        let spaces = rest.chars().take_while(|&c| c == ' ' || c == '\t').count();
        let marker: String = rest.chars().skip(spaces).collect();
        let Some((len, _, has_box)) = list_item(&marker) else {
            return (removed, item_box);
        };
        if has_box {
            item_box = Some(marker.chars().skip(len - 4).take(4).collect());
        }
        removed += spaces + len;
    }
}

#[cfg(test)]
mod tests {
    use crate::format::*;

    #[test]
    fn line_continuation_bullet_repeats_the_same_marker() {
        // Caret at end of "- foo" (col 5) → next line starts "- ".
        assert_eq!(
            line_continuation("- foo", 5),
            Some(LineContinuation::Continue {
                marker: "- ".into(),
                replace: 0,
                trim: 0,
            })
        );
        // Preserves the exact bullet char.
        assert_eq!(
            line_continuation("* foo", 5),
            Some(LineContinuation::Continue {
                marker: "* ".into(),
                replace: 0,
                trim: 0,
            })
        );
    }

    #[test]
    fn line_continuation_numbered_increments() {
        assert_eq!(
            line_continuation("1. apple", 8),
            Some(LineContinuation::Continue {
                marker: "2. ".into(),
                replace: 0,
                trim: 0,
            })
        );
        // Continues from the current line's number, not always 2; preserves `)`.
        assert_eq!(
            line_continuation("7) apple", 8),
            Some(LineContinuation::Continue {
                marker: "8) ".into(),
                replace: 0,
                trim: 0,
            })
        );
    }

    #[test]
    fn line_continuation_preserves_indentation() {
        assert_eq!(
            line_continuation("   1. text", 10),
            Some(LineContinuation::Continue {
                marker: "   2. ".into(),
                replace: 0,
                trim: 0,
            })
        );
        assert_eq!(
            line_continuation("\t- text", 7),
            Some(LineContinuation::Continue {
                marker: "\t- ".into(),
                replace: 0,
                trim: 0,
            })
        );
    }

    #[test]
    fn line_continuation_empty_item_clears_the_line() {
        // "1. " with only whitespace after the marker → clear the whole line.
        assert_eq!(
            line_continuation("1. ", 3),
            Some(LineContinuation::Clear { line_len: 3 })
        );
        // Trailing whitespace still counts as empty; indented empty item clears fully.
        assert_eq!(
            line_continuation("- \t ", 4),
            Some(LineContinuation::Clear { line_len: 4 })
        );
        assert_eq!(
            line_continuation("   2) ", 6),
            Some(LineContinuation::Clear { line_len: 6 })
        );
    }

    #[test]
    fn line_continuation_repeats_a_blockquote() {
        // A plain blockquote continues with "> ".
        assert_eq!(
            line_continuation("> quoted", 8),
            Some(LineContinuation::Continue {
                marker: "> ".into(),
                replace: 0,
                trim: 0,
            })
        );
        // Nested quote prefix is repeated verbatim.
        assert_eq!(
            line_continuation("> > deep", 8),
            Some(LineContinuation::Continue {
                marker: "> > ".into(),
                replace: 0,
                trim: 0,
            })
        );
        // An empty quote line clears (exits the quote).
        assert_eq!(
            line_continuation("> ", 2),
            Some(LineContinuation::Clear { line_len: 2 })
        );
    }

    #[test]
    fn line_continuation_list_inside_a_blockquote() {
        // A list nested in a quote continues both: quote prefix + next number.
        assert_eq!(
            line_continuation("> 1. item", 9),
            Some(LineContinuation::Continue {
                marker: "> 2. ".into(),
                replace: 0,
                trim: 0,
            })
        );
        assert_eq!(
            line_continuation("> - item", 8),
            Some(LineContinuation::Continue {
                marker: "> - ".into(),
                replace: 0,
                trim: 0,
            })
        );
        // So does one nested in that list, at its own indentation.
        assert_eq!(
            line_continuation(">    1. item", 12),
            Some(LineContinuation::Continue {
                marker: ">    2. ".into(),
                replace: 0,
                trim: 0,
            })
        );
        // Indented text that is no item keeps only the quote's prefix.
        assert_eq!(
            line_continuation(">    text", 9),
            Some(LineContinuation::Continue {
                marker: "> ".into(),
                replace: 0,
                trim: 0,
            })
        );
        // Empty nested item clears the whole line.
        assert_eq!(
            line_continuation("> - ", 4),
            Some(LineContinuation::Clear { line_len: 4 })
        );
    }

    #[test]
    fn line_continuation_task_item_repeats_a_fresh_unchecked_box() {
        // Caret at end of "- [ ] task" (col 10) → next line starts "- [ ] ".
        assert_eq!(
            line_continuation("- [ ] task", 10),
            Some(LineContinuation::Continue {
                marker: "- [ ] ".into(),
                replace: 0,
                trim: 0,
            })
        );
        // Continuing a CHECKED item starts a fresh UNCHECKED box, not "- [x] ".
        assert_eq!(
            line_continuation("- [x] done", 10),
            Some(LineContinuation::Continue {
                marker: "- [ ] ".into(),
                replace: 0,
                trim: 0,
            })
        );
    }

    #[test]
    fn line_continuation_empty_task_item_clears_the_line() {
        // "- [ ] " with no content → clear the whole line (exits the task list).
        assert_eq!(
            line_continuation("- [ ] ", 6),
            Some(LineContinuation::Clear { line_len: 6 })
        );
    }

    #[test]
    fn line_continuation_task_item_inside_a_blockquote() {
        // A task nested in a quote continues both: quote prefix + fresh box.
        assert_eq!(
            line_continuation("> - [ ] x", 9),
            Some(LineContinuation::Continue {
                marker: "> - [ ] ".into(),
                replace: 0,
                trim: 0,
            })
        );
        // Empty nested task item clears the whole line.
        assert_eq!(
            line_continuation("> - [ ] ", 8),
            Some(LineContinuation::Clear { line_len: 8 })
        );
    }

    /// TDD 10.31: an escaped marker is text.
    #[test]
    fn line_continuation_ignores_an_escaped_marker() {
        for line in [r"3\. text", r"   3\) text"] {
            assert_eq!(line_continuation(line, line.chars().count()), None);
        }
    }

    #[test]
    fn line_continuation_ignores_non_list_and_caret_inside_marker() {
        assert_eq!(line_continuation("plain text", 5), None);
        // Caret inside the marker ("1|. x") → normal split, not a continuation.
        assert_eq!(line_continuation("1. x", 1), None);
        // A dash without the required space is not a list marker.
        assert_eq!(line_continuation("-nodash", 7), None);
    }

    /// `line` split at `needle`: the caret sits where `needle` starts.
    fn split_at(line: &str, needle: &str) -> Option<LineContinuation> {
        let at = line[..line.find(needle).expect("needle in line")]
            .chars()
            .count();
        line_continuation(line, at)
    }

    fn cont(marker: &str, replace: usize) -> Option<LineContinuation> {
        cont_trim(marker, replace, 0)
    }

    fn cont_trim(marker: &str, replace: usize, trim: usize) -> Option<LineContinuation> {
        Some(LineContinuation::Continue {
            marker: marker.into(),
            replace,
            trim,
        })
    }

    #[test]
    fn a_list_marker_after_the_caret_is_replaced_by_the_new_items() {
        // `- a <caret>- b` → `- a ` / `- b`, never `- - b`.
        assert_eq!(
            split_at("- Here's first bullet - with more", "- with"),
            cont_trim("- ", 2, 1)
        );
        // Spaces before it go with it.
        assert_eq!(split_at("- first  - second", "  - second"), cont("- ", 4));
        // Any kind of marker, each replaced by the line's own.
        assert_eq!(
            split_at("- [ ] task - more", "- more"),
            cont_trim("- [ ] ", 2, 1)
        );
        assert_eq!(
            split_at("3) step 7. more", "7. more"),
            cont_trim("4) ", 3, 1)
        );
        assert_eq!(
            split_at("  * item + more", "+ more"),
            cont_trim("  * ", 2, 1)
        );
        assert_eq!(
            split_at("> 1. quoted - more", "- more"),
            cont_trim("> 2. ", 2, 1)
        );
        // A stacked run goes whole.
        assert_eq!(split_at("1. a - 1. b", "- 1."), cont_trim("2. ", 5, 1));
        assert_eq!(split_at("- a 1. 1. b", "1. 1."), cont_trim("- ", 6, 1));
        assert_eq!(
            split_at("1. a 1. - [x] b", "1. -"),
            cont_trim("2. [x] ", 9, 1)
        );
    }

    #[test]
    fn a_task_box_after_the_caret_is_kept_as_written() {
        // The box carried by the redundant marker survives, tick and all, so a plain
        // item split before a task becomes a task.
        assert_eq!(
            split_at("1. step - [ ] task", "- [ ]"),
            cont_trim("2. [ ] ", 6, 1)
        );
        assert_eq!(
            split_at("- note - [x] done", "- [x]"),
            cont_trim("- [x] ", 6, 1)
        );
        assert_eq!(
            split_at("- [ ] open - [x] done", "- [x]"),
            cont_trim("- [x] ", 6, 1)
        );
        assert_eq!(
            split_at("1. [ ] open 2. [X] done", "2. [X]"),
            cont_trim("2. [X] ", 7, 1)
        );
    }

    #[test]
    fn text_after_the_caret_that_is_not_a_marker_is_left_alone() {
        assert_eq!(split_at("- a -b", "-b"), cont_trim("- ", 0, 1));
        assert_eq!(split_at("- a 2.5 b", "2.5"), cont_trim("- ", 0, 1));
        assert_eq!(split_at("- a [ ] b", "[ ]"), cont_trim("- ", 0, 1));
        // In a bare quote, `- b` split onto its own quoted line starts a list.
        assert_eq!(split_at("> a - b", "- b"), cont("> ", 0));
    }

    #[test]
    fn a_numbered_task_and_any_bullets_task_keep_their_marker() {
        // A numbered item can be a task (GFM): it continues numbered, with a fresh box.
        assert_eq!(line_continuation("1. [x] done", 11), cont("2. [ ] ", 0));
        assert_eq!(line_continuation("9) [ ] todo", 11), cont("10) [ ] ", 0));
        // A task keeps its bullet character.
        assert_eq!(line_continuation("* [ ] todo", 10), cont("* [ ] ", 0));
        // An empty numbered task ends the list like any empty item.
        assert_eq!(
            line_continuation("1. [ ] ", 7),
            Some(LineContinuation::Clear { line_len: 7 })
        );
    }

    #[test]
    fn spaces_the_split_leaves_ending_a_list_item_go() {
        // Trimmed back to the content, never into the marker.
        assert_eq!(split_at("- a  b", "b"), cont_trim("- ", 0, 2));
        assert_eq!(split_at("1. [ ] a\t b", "b"), cont_trim("2. [ ] ", 0, 2));
        assert_eq!(line_continuation("- a  ", 5), cont_trim("- ", 0, 2));
        assert_eq!(split_at("-  a", "a"), cont_trim("- ", 0, 1));
        // A bare quote keeps them: two trailing spaces there are a hard line break.
        assert_eq!(line_continuation("> a  ", 5), cont("> ", 0));
    }
}
