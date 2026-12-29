//! Pure Markdown formatting transforms for the Format menu / toolbar / overlay.
//!
//! Everything here is GTK-free: it operates on a plain `&str` plus a char-offset
//! selection range and returns a minimal [`Edit`] (one replaced range plus the
//! post-edit selection, in char offsets).  The window layer translates char
//! offsets to `GtkTextIter`s, applies the edit inside a single user-action
//! (for one-step undo), and reselects.  Keeping the wrap/toggle rules pure makes
//! them unit-testable without a display — and the tests count toward the POLICY
//! coverage gate (this module is deliberately not in the gate's ignore list).
//!
//! ## Command semantics
//!
//! * **Inline** (Bold `**`, Italic `*`, Strikethrough `~~`, Code Span `` ` ``):
//!   wrap the selection in the marker.  If the selection is *already* wrapped —
//!   either the markers are inside the selection or immediately outside it — the
//!   command toggles them off instead.  An empty selection inserts an empty pair
//!   and parks the caret between the markers.
//! * **Heading(n)** (1..=6): a block prefix applied to every line the selection
//!   spans.  Any existing `#`-prefix is stripped first; if the first spanned line
//!   was already exactly heading `n`, the command toggles the heading off.
//! * **Code Block**: fence the spanned lines with ```` ``` ```` lines, or unwrap
//!   if they are already fenced.
//! * **Quote**: prefix every spanned line with `> `, or strip the prefix if the
//!   first spanned line is already quoted.
//! * **BulletedList / NumberedList / TaskList**: prefix every spanned line with a
//!   list marker (`- ` for bulleted; `1. `, `2. `… — renumbered from 1 — for
//!   numbered; `- [ ] ` for a GFM task/checkbox list), or strip the marker if the
//!   first spanned line is already that kind of list item.  A line that is a list item
//!   of another kind is converted — its marker replaced, never stacked.
//! * **Indent / Dedent**: nest each list item the selection touches under the item
//!   above it, or lift it to its parent's level, carrying its subtree and keeping
//!   its marker kind (see [`indent`]). Not a toggle: the two are each other's
//!   reverse. Lines that are not list items are left alone, and a span with no item
//!   in it is not changed at all.
//! * **Horizontal Rule**: insert a `---` thematic break on its own line, with a
//!   blank line above it whenever the line above holds text (`text\n---` is a setext
//!   H2 underline, not a rule).  This is an insertion, not a wrap, so it has no toggle.
//!   With a selection it never replaces the selected text: the rule goes below the
//!   last spanned line and the selection is kept.
//!
//! ## Block commands inside a container
//!
//! Every block command works on a line's **content**, not on the raw line: a
//! blockquote prefix (`> `, `>> `, `> > `) is held back by the block-span seam
//! ([`text::BlockSpan::lines`]) and re-attached afterwards.  So a marker always
//! lands *inside* the quote (`> ### Heading`, `> - item`), and the toggle-off
//! detectors still recognise a marker that sits behind one.  Quote itself is the
//! mirror case — it owns the container prefix, so it rewrites that half instead,
//! nesting (`> a` → `> > a`) or peeling one level.  See [`text`] for why the seam
//! is sealed rather than merely available.
//!
//! ## File layout
//!
//! The transforms are split by Markdown concern so each stays small and directly
//! unit-testable (the tests live beside the code they cover; every submodule is in
//! the coverage gate):
//!
//! * [`text`] — shared char-offset helpers ([`text::block_span`], the
//!   container-prefix seam [`text::map_content`] / [`text::map_prefix`],
//!   [`text::replace_block`], line-boundary lookups) reused by every block formatter.
//! * [`inline`] — the inline wrap/toggle core (`apply_inline`).
//! * [`heading`] — ATX heading prefix/toggle.
//! * [`quote`] — blockquote prefix/toggle (and the shared `quote_prefix` parser).
//! * [`list`] — bulleted and numbered list prefix/toggle (and the shared bullet /
//!   ordered marker parsers).
//! * [`indent`] — list-item indent / dedent (`list_indent`), shared by the two
//!   format commands and the editor's Tab / Shift+Tab.
//! * [`renumber`] — keeping a numbered list in sequence when an item joins or leaves
//!   it (`renumbered`), for Enter, every deletion, both indent commands and every paste.
//! * [`codeblock`] — fenced-code-block wrap/unwrap plus the Enter-convenience
//!   `code_fence_close` (and `is_in_code_block`, which the clipboard asks).
//! * [`hr`] — thematic-break insertion.
//! * [`continuation`] — the Enter-convenience list/blockquote `line_continuation`.
//! * [`insert`] — GTK-free link/image/table markup builders and their parsers,
//!   plus `link_target_at` (the destination of the link under the caret, which
//!   gates and feeds Edit ▸ Copy Link Location).
//!
//! `FormatCmd`, the [`Edit`] result type, and the [`apply`] dispatcher stay here;
//! the crate-level API (`format::apply`, `format::line_continuation`, …) is
//! re-exported so call sites are unchanged.

mod codeblock;
mod continuation;
mod heading;
mod hr;
mod indent;
mod inline;
mod insert;
mod list;
mod quote;
mod renumber;
mod text;

pub(crate) use codeblock::{code_fence_close, is_in_code_block};
pub(crate) use continuation::{line_continuation, LineContinuation};
pub(crate) use indent::{list_indent, IndentDir, ListIndent};
pub(crate) use insert::{
    image_markup, link_markup, link_target_at, parse_image, parse_link, table_markup,
};
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) use renumber::tests::wild::odd_text;
pub(crate) use renumber::{
    all_moved, end_of_block_over, has_numbered_item, is_blank, is_whole_lines, lost_marker,
    may_hold_blocks, moved, outside_lists, renumbered, Change, Renumbered, Splice, TakenApart,
};

/// A formatting command.  `Heading` carries its tier (1..=6, validated by the
/// caller via the `win.format::h{n}` action target).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FormatCmd {
    Bold,
    Italic,
    Strikethrough,
    CodeSpan,
    Superscript,
    Subscript,
    Highlight,
    Heading(u8),
    CodeBlock,
    Quote,
    BulletedList,
    NumberedList,
    TaskList,
    Indent,
    Dedent,
    HorizontalRule,
}

impl FormatCmd {
    /// Parse the string target of the `win.format` action (e.g. `"bold"`,
    /// `"h3"`).  Returns `None` for anything unrecognised.
    pub(crate) fn from_target(target: &str) -> Option<FormatCmd> {
        Some(match target {
            "bold" => FormatCmd::Bold,
            "italic" => FormatCmd::Italic,
            "strike" => FormatCmd::Strikethrough,
            "code-span" => FormatCmd::CodeSpan,
            "sup" => FormatCmd::Superscript,
            "sub" => FormatCmd::Subscript,
            "highlight" => FormatCmd::Highlight,
            "code-block" => FormatCmd::CodeBlock,
            "quote" => FormatCmd::Quote,
            "bulleted-list" => FormatCmd::BulletedList,
            "numbered-list" => FormatCmd::NumberedList,
            "task-list" => FormatCmd::TaskList,
            "indent" => FormatCmd::Indent,
            "dedent" => FormatCmd::Dedent,
            "hr" => FormatCmd::HorizontalRule,
            _ => match target.strip_prefix('h').and_then(|n| n.parse::<u8>().ok()) {
                Some(n @ 1..=6) => FormatCmd::Heading(n),
                _ => return None,
            },
        })
    }

    /// The marker string for inline commands; `None` for block commands.
    fn inline_marker(self) -> Option<&'static str> {
        match self {
            FormatCmd::Bold => Some("**"),
            FormatCmd::Italic => Some("*"),
            FormatCmd::Strikethrough => Some("~~"),
            FormatCmd::CodeSpan => Some("`"),
            // Single-char wraps: `^x^` superscript, `~x~` subscript (pulldown-cmark
            // 0.13 ENABLE_SUPERSCRIPT/SUBSCRIPT). `~` is one tilde — `~~` stays
            // strikethrough, which the parser resolves first, so they don't collide.
            FormatCmd::Superscript => Some("^"),
            FormatCmd::Subscript => Some("~"),
            // `==highlight==` (mark). No pulldown-cmark option parses `==text==` at
            // all, so the renderer tokenises it itself in `scan_scripts`, exactly like
            // the tight scripts and `~~strike~~`. Wrap/toggle is otherwise identical to
            // every other inline marker.
            FormatCmd::Highlight => Some("=="),
            _ => None,
        }
    }
}

/// A minimal edit: replace the original-text char range `[start, end)` with
/// `replacement`, then select `[sel_start, sel_end)` in the resulting text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Edit {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) replacement: String,
    pub(crate) sel_start: usize,
    pub(crate) sel_end: usize,
}

impl Edit {
    /// An edit that changes nothing — an empty splice. The window layer skips
    /// these so a command that does not apply leaves no undo step behind.
    pub(crate) fn is_noop(&self) -> bool {
        self.start == self.end && self.replacement.is_empty()
    }
}

/// Compute the [`Edit`] for `cmd` over `text` with the selection `[sel_start,
/// sel_end)` (char offsets; order-insensitive — a reversed range is normalised).
pub(crate) fn apply(cmd: FormatCmd, text: &str, sel_start: usize, sel_end: usize) -> Edit {
    let chars: Vec<char> = text.chars().collect();
    let (mut start, mut end) = if sel_start <= sel_end {
        (sel_start, sel_end)
    } else {
        (sel_end, sel_start)
    };
    start = start.min(chars.len());
    end = end.min(chars.len());

    match cmd {
        FormatCmd::Bold
        | FormatCmd::Italic
        | FormatCmd::Strikethrough
        | FormatCmd::CodeSpan
        | FormatCmd::Superscript
        | FormatCmd::Subscript
        | FormatCmd::Highlight => {
            inline::apply_inline(cmd.inline_marker().unwrap(), &chars, start, end)
        }
        FormatCmd::Heading(level) => heading::apply_heading(level, &chars, start, end),
        FormatCmd::CodeBlock => codeblock::apply_code_block(&chars, start, end),
        FormatCmd::Quote => quote::apply_quote(&chars, start, end),
        FormatCmd::BulletedList => list::apply_bulleted_list(&chars, start, end),
        FormatCmd::NumberedList => list::apply_numbered_list(&chars, start, end),
        FormatCmd::TaskList => list::apply_task_list(&chars, start, end),
        FormatCmd::Indent | FormatCmd::Dedent => {
            let dir = if cmd == FormatCmd::Indent {
                IndentDir::In
            } else {
                IndentDir::Out
            };
            match list_indent(text, sel_start, sel_end, dir) {
                ListIndent::Changed(edit) => edit,
                // Nothing to move: an empty splice that keeps the selection as it was.
                ListIndent::NotAList | ListIndent::Unchanged => Edit {
                    start,
                    end: start,
                    replacement: String::new(),
                    sel_start,
                    sel_end,
                },
            }
        }
        FormatCmd::HorizontalRule => hr::apply_hr(&chars, start, end),
    }
}

/// Reconstruct the full post-edit document, so assertions across the submodules'
/// tests can read naturally (shared by every `apply`-based test module).
#[cfg(test)]
pub(crate) fn applied(cmd: FormatCmd, text: &str, s: usize, e: usize) -> (String, usize, usize) {
    let edit = apply(cmd, text, s, e);
    let chars: Vec<char> = text.chars().collect();
    let mut out: String = chars[..edit.start].iter().collect();
    out.push_str(&edit.replacement);
    out.extend(&chars[edit.end..]);
    (out, edit.sel_start, edit.sel_end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_target_parses_every_command_and_rejects_junk() {
        assert_eq!(FormatCmd::from_target("bold"), Some(FormatCmd::Bold));
        assert_eq!(
            FormatCmd::from_target("code-block"),
            Some(FormatCmd::CodeBlock)
        );
        assert_eq!(
            FormatCmd::from_target("hr"),
            Some(FormatCmd::HorizontalRule)
        );
        assert_eq!(FormatCmd::from_target("quote"), Some(FormatCmd::Quote));
        assert_eq!(
            FormatCmd::from_target("bulleted-list"),
            Some(FormatCmd::BulletedList)
        );
        assert_eq!(
            FormatCmd::from_target("numbered-list"),
            Some(FormatCmd::NumberedList)
        );
        assert_eq!(
            FormatCmd::from_target("task-list"),
            Some(FormatCmd::TaskList)
        );
        assert_eq!(FormatCmd::from_target("indent"), Some(FormatCmd::Indent));
        assert_eq!(FormatCmd::from_target("dedent"), Some(FormatCmd::Dedent));
        assert_eq!(FormatCmd::from_target("sup"), Some(FormatCmd::Superscript));
        assert_eq!(FormatCmd::from_target("sub"), Some(FormatCmd::Subscript));
        assert_eq!(
            FormatCmd::from_target("highlight"),
            Some(FormatCmd::Highlight)
        );
        assert_eq!(FormatCmd::from_target("h1"), Some(FormatCmd::Heading(1)));
        assert_eq!(FormatCmd::from_target("h6"), Some(FormatCmd::Heading(6)));
        assert_eq!(FormatCmd::from_target("h0"), None);
        assert_eq!(FormatCmd::from_target("h7"), None);
        assert_eq!(FormatCmd::from_target("nope"), None);
    }

    #[test]
    fn indent_and_dedent_round_trip_and_leave_a_plain_line_alone() {
        let (text, _s, _e) = applied(FormatCmd::Indent, "- a\n- b", 6, 6);
        assert_eq!(text, "- a\n  - b");
        let (text, _s, _e) = applied(FormatCmd::Dedent, &text, 8, 8);
        assert_eq!(text, "- a\n- b");
        let edit = apply(FormatCmd::Indent, "plain", 4, 2);
        assert!(edit.is_noop(), "a plain line is not touched: {edit:?}");
        assert_eq!(
            (edit.sel_start, edit.sel_end),
            (4, 2),
            "selection kept as given"
        );
    }

    /// TDD 10.5: every block command gives a CRLF document exactly the result it
    /// gives the LF twin, CRLF throughout — splicing as the editor buffer does, whose
    /// insert hook repairs a lone `\r` judged in place (`lineendings::repair_insertion`).
    /// A mixed document keeps each line's own ending.
    #[test]
    fn block_commands_keep_the_documents_line_endings() {
        let through_buffer = |cmd: FormatCmd, text: &str, s: usize, e: usize| -> String {
            let edit = apply(cmd, text, s, e);
            let chars: Vec<char> = text.chars().collect();
            let followed_by_lf = chars.get(edit.end) == Some(&'\n');
            let mut out: String = chars[..edit.start].iter().collect();
            out.push_str(&crate::lineendings::repair_insertion(
                &edit.replacement,
                followed_by_lf,
            ));
            out.extend(&chars[edit.end..]);
            out
        };
        // The caret one character into `line` (0-based), or at its start when it
        // is empty — never between a CRLF's two halves, where no caret can sit.
        let caret = |text: &str, line: usize| -> usize {
            let mut rows = text.split_inclusive('\n');
            let before: usize = rows.by_ref().take(line).map(|r| r.chars().count()).sum();
            let row = rows.next().unwrap_or("");
            before + usize::from(!row.trim_end_matches(['\r', '\n']).is_empty())
        };
        let cmds = [
            FormatCmd::Heading(1),
            FormatCmd::Heading(3),
            FormatCmd::Quote,
            FormatCmd::BulletedList,
            FormatCmd::NumberedList,
            FormatCmd::TaskList,
            FormatCmd::CodeBlock,
            FormatCmd::HorizontalRule,
            FormatCmd::Indent,
            FormatCmd::Dedent,
        ];
        let docs = [
            "first line\nsecond line here\nthird\nfourth\n",
            "- a\n- b\n  - c\n- d\n",
            "# a\n# b\n> c\nd",
            "```\ncode\n```\n",
            "a\n\n",
            "x\n```\ny\n```",
        ];
        for lf in docs {
            let crlf = lf.replace('\n', "\r\n");
            for cmd in cmds {
                for extend in [0, 1] {
                    let (s, e) = (caret(lf, 1), caret(lf, 1 + extend));
                    let want = through_buffer(cmd, lf, s, e).replace('\n', "\r\n");
                    let (s, e) = (caret(&crlf, 1), caret(&crlf, 1 + extend));
                    let got = through_buffer(cmd, &crlf, s, e);
                    assert_eq!(got, want, "{cmd:?} (+{extend} lines) on {crlf:?}");
                }
            }
        }
        let mixed = "one\ntwo\r\nthree\n";
        for cmd in &cmds[..6] {
            let out = through_buffer(*cmd, mixed, 5, 5);
            assert_eq!(out.matches("\r\n").count(), 1, "{cmd:?}: {out:?}");
            assert_eq!(out.matches('\n').count(), 3, "{cmd:?}: {out:?}");
        }
    }

    #[test]
    fn reversed_selection_range_is_normalised() {
        let (text, _s, _e) = applied(FormatCmd::Bold, "hello world", 11, 6);
        assert_eq!(text, "hello **world**");
    }
}
