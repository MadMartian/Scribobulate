//! Pure derivation of a collapsed disclosure's body-opening PREVIEW text (TDD 2.26) —
//! display-free, so the shortening rule is unit-tested without a live buffer
//! (`sdd/POLICY.md` § coverage gate: extract the decision core).
//!
//! Reuses [`super::BodyTexts`] rather than adding a second reduction of the same
//! body (POLICY "prefer extending an existing code path over adding a parallel one"),
//! so the preview and a find match inside the SAME collapsed body always agree about
//! what the reader would see — both skip raw HTML, both concatenate text/code runs,
//! neither ever shows a Markdown delimiter byte the reader would not.

use super::BodyTexts;

/// Maximum CHARACTERS a preview carries before its trailing ellipsis.
///
/// Chosen so the preview reads as one short fragment on the summary line at the app's
/// default zoom — long enough that a reader recognises the body's topic, short enough
/// that it cannot itself wrap the summary line onto a second row (which would push the
/// toggle affordance off the line it belongs to), and short enough that the trailing
/// ellipsis reads as a genuine truncation rather than padding on an already-short line
/// (POLICY "no magic numbers").
pub(crate) const MAX_PREVIEW_CHARS: usize = 60;

/// The short, single-line preview a collapsed disclosure's summary shows for its
/// body's **opening** text (TDD 2.26) — or `None` when there is nothing worth showing.
///
/// `plain` is the body's text as [`BodyTexts`] reads it, exactly as find reads it
/// (TDD 11.10), never the raw Markdown, which would show a `*` in every emphasised word.
///
/// Every run of whitespace the reduction emits — including the `\n` it inserts
/// between blocks — collapses to a single space, because the destination is ONE buffer
/// line: a literal newline part-way through would split the summary line in two.
/// Leading and trailing whitespace is trimmed the same way, which is also what makes an
/// all-whitespace (or otherwise textless — a bare image, a raw-HTML-only body) body
/// report `None` rather than a bare ellipsis.
///
/// The result always ends in an ellipsis when it is `Some` — a preview names a fold
/// that still hides more, whether or not this particular fragment happened to fit
/// under [`MAX_PREVIEW_CHARS`] — matching TDD 2.26's "ending in an ellipsis". It takes the
/// place of any full stop or space before it: `.…` reads as four dots.
///
/// Cuts on a `char` boundary, never a byte one, so a multi-byte or multi-codepoint
/// sequence straddling the cut is never split mid-character (see the unit tests below
/// for a body engineered to land the cut exactly there).
fn shorten(plain: &str) -> Option<String> {
    let collapsed = collapse_whitespace(plain);
    if collapsed.is_empty() {
        return None;
    }
    let mut preview: String = collapsed.chars().take(MAX_PREVIEW_CHARS).collect();
    let kept = preview.trim_end_matches([' ', '.', '…']).len();
    preview.truncate(kept);
    preview.push('…');
    Some(preview)
}

/// [`shorten`], resolved against the whole document string and the block's key, formatted
/// exactly as the caller writes it to the buffer — the precise question
/// `Renderer::emit_pending_summary` has to answer for a collapsed block, pulled out here so
/// it is proven without a live `GtkTextBuffer` (`sdd/POLICY.md` § coverage gate).
///
/// `None` for a block with no text to show, and for one `cleaned` never closes. `texts` is
/// the reader for `cleaned`, kept by the caller so that a document of many blocks is parsed
/// once.
///
/// Leading space included, so the caller can `self.insert(&preview_insert_text(...))`
/// directly onto the summary line right after its label with no punctuation of its
/// own to remember.
pub(crate) fn preview_insert_text(
    texts: &BodyTexts,
    cleaned: &str,
    key: crate::fold::FoldKey,
) -> Option<String> {
    let preview = shorten(texts.text(cleaned, key)?)?;
    Some(format!(" {preview}"))
}

/// Collapse every run of whitespace (spaces, tabs, the `\n`s [`BodyTexts`]
/// inserts between runs) to a single space, and trim the ends — the reduction from
/// "several block-shaped runs of text" to "one line a summary can carry".
fn collapse_whitespace(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    // Starts `true` so LEADING whitespace is trimmed for free — the first
    // non-whitespace character never sees a run to collapse against.
    let mut last_was_space = true;
    for ch in s.chars() {
        if ch.is_whitespace() {
            if !last_was_space {
                out.push(' ');
            }
            last_was_space = true;
        } else {
            out.push(ch);
            last_was_space = false;
        }
    }
    // TRAILING whitespace left exactly one space in `out` (the run before the string
    // ended) rather than none — pop it rather than special-casing the loop's last
    // iteration.
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::bodytext::in_section;
    use super::{shorten, BodyTexts, MAX_PREVIEW_CHARS};
    use crate::fold::FoldKey;

    fn body_preview(body_src: &str) -> Option<String> {
        shorten(&super::super::body_plain_text(body_src))
    }

    /// The preview of the block whose `<details>` is at byte `at` of `md`.
    fn preview_insert_text(md: &str, at: usize) -> Option<String> {
        super::preview_insert_text(&BodyTexts::default(), md, FoldKey::from_source_offset(at))
    }

    /// 2.27 — a TOML block's collapsed snippet is the metadata verbatim: no `+++`
    /// fence, and the quotes stay the straight quotes the author typed.
    #[test]
    fn a_toml_front_matter_snippet_has_no_fence_and_no_smart_quotes() {
        let md = "+++\ntitle = \"Post\"\ndraft = true\n+++\n\nBody.\n";
        let text = preview_insert_text(md, 0).expect("previews");
        assert_eq!(text, " title = \"Post\" draft = true…");
    }

    /// The YAML dialect is unchanged by it, and an authored `<details>` still reduces
    /// as Markdown (its `*` is not shown).
    #[test]
    fn yaml_front_matter_and_authored_bodies_keep_their_snippets() {
        let md = "---\nname: dev\n---\n\nBody.\n";
        assert_eq!(preview_insert_text(md, 0).as_deref(), Some(" name: dev…"));
        assert_eq!(
            preview_insert_text(&in_section("x *em* y"), 0).as_deref(),
            Some(" x em y…")
        );
    }

    #[test]
    fn an_empty_body_has_no_preview() {
        assert_eq!(body_preview(""), None);
    }

    #[test]
    fn a_whitespace_only_body_has_no_preview() {
        assert_eq!(body_preview("   \n\n\t  \n"), None);
    }

    /// A stop beside the ellipsis would read as four dots, and a space as a gap in it.
    #[test]
    fn the_ellipsis_takes_the_place_of_the_stop_or_space_before_it() {
        for (body, want) in [
            ("A sentence.", "A sentence…"),
            ("Trailing off...", "Trailing off…"),
            ("Trailing off…", "Trailing off…"),
            ("Spaced out . . .", "Spaced out…"),
            // Marks that say something of their own stay, as do stops inside the text.
            ("Really?", "Really?…"),
            ("Stop!", "Stop!…"),
            ("One. Two", "One. Two…"),
            ("...", "…"),
        ] {
            assert_eq!(shorten(body).as_deref(), Some(want), "{body:?}");
        }
        // The same where the limit makes the cut, just past a stop or a space.
        for mark in ['.', ' '] {
            let kept = "x".repeat(MAX_PREVIEW_CHARS - 1);
            assert_eq!(
                shorten(&format!("{kept}{mark}yyy")),
                Some(format!("{kept}…"))
            );
        }
    }

    #[test]
    fn a_body_shorter_than_the_limit_still_ends_in_an_ellipsis() {
        let preview = body_preview("Short body.\n").expect("a non-empty body previews");
        assert_eq!(preview, "Short body…");
    }

    #[test]
    fn a_long_body_is_cut_at_the_limit_and_ellipsised() {
        let body = "wordy".repeat(40); // far past MAX_PREVIEW_CHARS
        let preview = body_preview(&body).expect("a non-empty body previews");
        assert!(preview.ends_with('…'));
        // One char for the ellipsis itself, on top of the cut text.
        assert_eq!(preview.chars().count(), MAX_PREVIEW_CHARS + 1);
    }

    #[test]
    fn a_multi_byte_cut_point_does_not_split_a_character() {
        // Every kept character is a 4-byte emoji, so the cut sits at a CHARACTER
        // boundary that a naive BYTE slice at the same offset could never legally
        // land on — this guards `body_preview` against panicking or emitting
        // invalid UTF-8 at the cut.
        let body = "😀".repeat(MAX_PREVIEW_CHARS + 5);
        let preview = body_preview(&body).expect("a non-empty body previews");
        assert!(preview.is_char_boundary(preview.len()));
        assert_eq!(
            preview.chars().count(),
            MAX_PREVIEW_CHARS + 1,
            "cut at the character limit, not the byte one: {preview:?}"
        );
        assert!(preview.ends_with('…'));
    }

    #[test]
    fn multi_block_whitespace_collapses_to_one_line() {
        // `body_plain_text` separates block boundaries with `\n` (see its own doc
        // comment) — a preview must never carry that newline into the summary LINE.
        let preview = body_preview("First paragraph.\n\nSecond paragraph.\n")
            .expect("a non-empty body previews");
        assert!(
            !preview.contains('\n'),
            "the preview must be one line: {preview:?}"
        );
        assert!(preview.contains("First paragraph."), "{preview:?}");
        assert!(preview.contains("Second paragraph"), "{preview:?}");
    }

    #[test]
    fn a_block_the_document_never_closes_previews_nothing() {
        assert_eq!(
            preview_insert_text("<details>\n<summary>S</summary>\n\ntext\n", 0),
            None
        );
    }

    #[test]
    fn a_body_previews_with_a_leading_space() {
        let cleaned = format!("before\n\n{}", in_section("the body"));
        assert_eq!(
            preview_insert_text(&cleaned, "before\n\n".len()).as_deref(),
            Some(" the body…")
        );
    }
}
