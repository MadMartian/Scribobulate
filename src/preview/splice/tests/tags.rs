//! The splice's TAG equality with a full render — the half [`super`]'s text oracle
//! cannot see.
//!
//! `assert_splice_matches_full_render` compares buffer TEXT, and text is most of the
//! correctness claim. It is not all of it: a `GtkTextTag` carries the decoration, and a
//! spliced region whose text is byte-identical can still be styled differently, with no
//! assertion anywhere in the tree able to tell. That gap was not hypothetical —
//! `Renderer::write_seeded_summary_tail` re-wrote the collapsed preview fragment and
//! did not re-ink it, so a collapse left the preview un-inked on the drawn summary band
//! (TDD 18.49), silently, on exactly the themes that state `disclosure_fg`.
//!
//! Its own file rather than more of `tests.rs`, which is at the file-size soft limit,
//! and because the shape is different: a tag-range comparison rather than a text one.

use crate::fold::FoldState;
use gtk::prelude::*;

/// Every contiguous range carrying the tag `name`, as `(start, end)` char offsets.
///
/// Walked character by character rather than through `forward_to_tag_toggle`: the
/// fixtures here are a few hundred characters, and a toggle walk has to get its own
/// start/end pairing right, which is a second thing to be wrong about in a test whose
/// whole job is to be more trustworthy than the code it checks.
fn tag_ranges(buf: &gtk::TextBuffer, name: &str) -> Vec<(i32, i32)> {
    let Some(tag) = buf.tag_table().lookup(name) else {
        return Vec::new();
    };
    let count = buf.char_count();
    let mut out: Vec<(i32, i32)> = Vec::new();
    let mut run: Option<i32> = None;
    for offset in 0..count {
        match (buf.iter_at_offset(offset).has_tag(&tag), run) {
            (true, None) => run = Some(offset),
            (false, Some(start)) => {
                out.push((start, offset));
                run = None;
            }
            _ => {}
        }
    }
    if let Some(start) = run {
        out.push((start, count));
    }
    out
}

/// Every paragraph switched to character wrapping, as its first character's offset and the
/// tag's name, which states the pane width the paragraph needs.
fn wrap_marks(buf: &gtk::TextBuffer) -> Vec<(i32, String)> {
    let marks = |offset| {
        let tags = buf.iter_at_offset(offset).tags().into_iter();
        tags.filter_map(|t| t.name())
            .filter(|n| crate::tags::is_wrap_char(n))
            .map(move |n| (offset, n.to_string()))
    };
    (0..buf.char_count()).flat_map(marks).collect()
}

/// One tag's ranges, as the SPLICE produced them and as a fresh full render of the
/// same fold state produces them. Named rather than a bare tuple so the two are never
/// read in the wrong order — the spliced side is the subject and the fresh side is the
/// oracle, and a transposed comparison would still be an equality that passes.
struct BothWays<T = Vec<(i32, i32)>> {
    spliced: T,
    fresh: T,
}

/// Splice `md` from `before` to `after` and report `name`'s ranges either way.
fn ranges_both_ways(md: &str, before: &FoldState, after: &FoldState, name: &str) -> BothWays {
    read_both_ways(md, before, after, |buf| tag_ranges(buf, name))
}

/// Splice `md` from `before` to `after` and report what `read` finds either way.
fn read_both_ways<T>(
    md: &str,
    before: &FoldState,
    after: &FoldState,
    read: impl Fn(&gtk::TextBuffer) -> T,
) -> BothWays<T> {
    let starting = crate::preview::build::build_render_products_with_theme(
        None,
        md,
        None,
        1.0,
        false,
        crate::theme::active(),
        before,
    );
    let key = crate::renderer::disclosure::scan_document(
        md,
        crate::renderer::frontmatter::Show::AsDisclosure,
    )[0]
    .fold_key();
    crate::preview::splice::splice(
        &starting.buf,
        None,
        &starting.anchored,
        &starting.maps.disclosure_extents,
        &crate::preview::build::Prepared::new(
            None,
            md,
            None,
            1.0,
            false,
            crate::theme::active(),
            after,
        ),
        key,
    )
    .expect("the toggled block was drawn in the starting render");

    let full = crate::preview::build::build_render_products_with_theme(
        None,
        md,
        None,
        1.0,
        false,
        crate::theme::active(),
        after,
    );
    BothWays {
        spliced: read(&starting.buf),
        fresh: read(&full.buf),
    }
}

const INK: &str = "disclosure-ink";
const PREVIEW: &str = "disclosure-preview";

/// A body long enough that collapsing it writes a real preview fragment — a body
/// inside the preview limit renders to the same length either way and would leave the
/// re-inked range indistinguishable from the label's own.
const MD: &str = concat!(
    "# Title\n\nintro paragraph\n\n",
    "<details open>\n<summary>A summary label</summary>\n\n",
    "hidden body that runs on well past the preview limit so that collapsing the ",
    "block genuinely writes a preview fragment onto the summary line",
    "\n\n</details>\n\n",
    "## After\n\ntail paragraph\n"
);

/// **Collapsing through the splice inks the summary line exactly as a full render
/// does.**
///
/// This is the direction that writes a preview fragment, so it is the one the gap was
/// in. The full render's ranges are the oracle rather than a literal: the extent
/// depends on the label and the preview's character limit, and pinning either here
/// would make this a test of the fixture.
#[gtktest::test]
fn a_spliced_collapse_inks_the_summary_line_the_way_a_full_render_does() {
    let key = crate::renderer::disclosure::scan_document(
        MD,
        crate::renderer::frontmatter::Show::AsDisclosure,
    )[0]
    .fold_key();
    // The source says `open`; toggling the reader's state closes it.
    let mut closed = FoldState::default();
    closed.toggle(key);

    let BothWays { spliced, fresh } = ranges_both_ways(MD, &FoldState::default(), &closed, INK);
    assert!(
        !fresh.is_empty(),
        "the oracle is dead: a full collapsed render inked nothing at all, so the \
         comparison below would be satisfied by a splice that inked nothing either"
    );
    assert_eq!(
        spliced, fresh,
        "the spliced summary line must carry `disclosure-ink` over the same extent a \
         full render gives it — the label AND the collapsed preview, because both sit \
         on the drawn summary band and both have to stay legible on it (TDD 18.49)"
    );

    // The preview's own dimming, over the same fragment. Distinct from the ink and
    // registered later so a theme stating both still dims it, so they are asserted
    // separately rather than assumed to travel together.
    let BothWays { spliced, fresh } = ranges_both_ways(MD, &FoldState::default(), &closed, PREVIEW);
    assert!(
        !fresh.is_empty(),
        "the oracle is dead: a full collapsed render marked no preview fragment"
    );
    assert_eq!(
        spliced, fresh,
        "the spliced collapsed preview must carry `disclosure-preview` over the same \
         fragment a full render gives it"
    );
}

/// **And expanding leaves the ink over the label alone**, rather than over a preview
/// that is no longer there.
///
/// The opposite direction, asserted separately: an apply that works while its undo does
/// not still passes a one-way test, and here the two are genuinely different code paths
/// — one writes a fragment and re-inks over it, the other writes none and must not
/// widen the range it inherited.
#[gtktest::test]
fn a_spliced_expand_leaves_the_ink_over_the_label_alone() {
    let md = MD.replace("<details open>", "<details>");
    let key = crate::renderer::disclosure::scan_document(
        &md,
        crate::renderer::frontmatter::Show::AsDisclosure,
    )[0]
    .fold_key();
    let mut opened = FoldState::default();
    opened.toggle(key);

    let BothWays { spliced, fresh } = ranges_both_ways(&md, &FoldState::default(), &opened, INK);
    assert!(!fresh.is_empty(), "the oracle is dead");
    assert_eq!(
        spliced, fresh,
        "an expanded summary line's ink covers its label and nothing more"
    );

    assert_eq!(
        tag_ranges(
            &crate::preview::build::build_render_products_with_theme(
                None,
                &md,
                None,
                1.0,
                false,
                crate::theme::active(),
                &opened,
            )
            .buf,
            PREVIEW,
        ),
        Vec::new(),
        "sanity: an expanded block has no preview fragment at all, which is what makes \
         the ink extent above the label's own"
    );
}

/// **The CONTAINER tags, which the two assertions above do not reach at all.**
///
/// `disclosure-ink` and `disclosure-preview` are written by the summary line itself,
/// inside the region. Every other tag a spliced region inherits — a blockquote's
/// margin, a list item's hanging indent, a code block's inset, a heading's — is applied
/// at a `TagEnd` the region walk may never reach, because the walk stops the moment
/// `key`'s own frame pops. That is a different failure mode from an ink extent and it
/// had no assertion of any kind (F-AP2-006).
///
/// Driven over both container fixtures, and over every tag family the region can carry.
/// A family the fixture does not produce is skipped LOUDLY rather than silently
/// compared as two empty vectors: the whole hazard here is a check that passes because
/// it found nothing.
#[gtktest::test]
fn a_spliced_region_carries_the_same_container_tags_a_full_render_does() {
    // `li-1-cont` and `bq-1` are the families a disclosure inside a container actually
    // inherits; `code-block` and `h2` cover the two the region's own body writes.
    const FAMILIES: [&str; 6] = ["bq-1", "li-1", "li-1-cont", "code-block", "h1", "h2"];

    for (name, md) in [
        ("blockquote", super::IN_BLOCKQUOTE),
        ("list item", super::IN_LIST_ITEM),
    ] {
        let key = crate::renderer::disclosure::scan_document(
            md,
            crate::renderer::frontmatter::Show::AsDisclosure,
        )[0]
        .fold_key();
        let mut opened = FoldState::default();
        opened.toggle(key);

        let mut seen = 0usize;
        for family in FAMILIES {
            let BothWays { spliced, fresh } =
                ranges_both_ways(md, &FoldState::default(), &opened, family);
            if fresh.is_empty() && spliced.is_empty() {
                continue;
            }
            seen += 1;
            assert_eq!(
                spliced, fresh,
                "{name}: `{family}`'s ranges after a splice must be the ones a full \
                 render of the same fold state produces — a container tag applied at a \
                 TagEnd the region walk never reaches is how a spliced pane keeps a \
                 correct buffer and a wrong indent"
            );
        }
        assert!(
            seen >= 2,
            "{name}: only {seen} of the tag families were present in either render, so \
             this sweep is close to vacuous — the fixture no longer contains the \
             containers it is named for"
        );
    }
}

// ── strikethrough over/inside a link (real render path) ─────────────────────

/// `[~~label~~](url)`: the fence is wholly inside the link's label, one `Text`
/// event, so the real render gives "label" BOTH the `link` and `strike` tags over
/// the identical range. This nesting always worked; it is the control for the one
/// below.
#[gtktest::test]
fn strike_inside_a_link_label_carries_both_tags() {
    let md = "[~~label~~](http://x/y)\n";
    let rp = crate::preview::build::build_render_products_with_theme(
        None,
        md,
        None,
        1.0,
        false,
        crate::theme::active(),
        &FoldState::default(),
    );
    let link = tag_ranges(&rp.buf, "link");
    let strike = tag_ranges(&rp.buf, "strike");
    assert_eq!(
        link,
        vec![(0, 5)],
        "link should cover the whole rendered label"
    );
    assert_eq!(
        strike,
        vec![(0, 5)],
        "strike must cover the SAME range as link for the strikethrough to show"
    );
}

/// `~~[label](url)~~`: the fence WRAPS the link, opening/closing delimiters each
/// their own `Text` event. Fixed in `segments::markers_abut_content`: the delimiters
/// are no longer required to share a chunk with the content they delimit, only to
/// each land in a real (non-filler) chunk.
#[gtktest::test]
fn strike_wrapping_a_bare_link_carries_both_tags() {
    let md = "~~[label](http://x/y)~~\n";
    let rp = crate::preview::build::build_render_products_with_theme(
        None,
        md,
        None,
        1.0,
        false,
        crate::theme::active(),
        &FoldState::default(),
    );
    let link = tag_ranges(&rp.buf, "link");
    let strike = tag_ranges(&rp.buf, "strike");
    // The `~~` delimiters are now recognised as markers and dropped from the
    // rendered buffer, so the label alone remains, struck.
    assert_eq!(link, vec![(0, 5)], "link covers the whole rendered label");
    assert_eq!(
        strike,
        vec![(0, 5)],
        "FIXED: strike now covers the same range as link"
    );
}

// ── an annotation's highlight inside a toggled body ─────────────────────────

/// **A highlighted claim inside a disclosure's body keeps its `annotation-highlight`
/// tag across a fold and expand made through the splice.**
///
/// The full render applies that tag AFTER its walk (`build::apply_highlight_tags`),
/// not as the walk writes, so a region render — which is a walk and nothing after it —
/// writes the body back untagged. Two splices on ONE buffer, closed then open, because
/// that is the reader's gesture and because the second splice's input is the first
/// one's output: the extents and anchors it is handed are the ones a live pane would
/// hold after the first toggle.
#[gtktest::test]
fn a_highlight_inside_a_body_survives_a_spliced_fold_and_expand() {
    const ANNOTATED: &str = concat!(
        "# Title\n\nintro paragraph\n\n",
        "<details open>\n<summary>A summary label</summary>\n\n",
        "body text with {==the claim==}{>>a reader's note<<} in the middle of it, long ",
        "enough to run past the collapsed preview limit",
        "\n\n</details>\n\n",
        "## After\n\ntail paragraph\n"
    );
    let hl = crate::tags::TagName::AnnotationHighlight.name();
    let key = crate::renderer::disclosure::scan_document(
        ANNOTATED,
        crate::renderer::frontmatter::Show::AsDisclosure,
    )[0]
    .fold_key();
    let open = FoldState::default();
    let mut closed = FoldState::default();
    closed.toggle(key);
    let prepared = |folds: &FoldState| {
        crate::preview::build::Prepared::new(
            None,
            ANNOTATED,
            None,
            1.0,
            false,
            crate::theme::active(),
            folds,
        )
    };

    let starting = crate::preview::build::build_render_products_with_theme(
        None,
        ANNOTATED,
        None,
        1.0,
        false,
        crate::theme::active(),
        &open,
    );
    let before = tag_ranges(&starting.buf, hl);
    assert_eq!(
        before.len(),
        1,
        "the oracle is dead: the starting render did not tag exactly the one claim"
    );
    let (claim_start, claim_end) = before[0];
    let claim: String = starting
        .buf
        .slice(
            &starting.buf.iter_at_offset(claim_start),
            &starting.buf.iter_at_offset(claim_end),
            true,
        )
        .into();
    assert_eq!(
        claim, "the claim",
        "the tag covers the annotated characters"
    );

    let folded = crate::preview::splice::splice(
        &starting.buf,
        None,
        &starting.anchored,
        &starting.maps.disclosure_extents,
        &prepared(&closed),
        key,
    )
    .expect("the open block was drawn in the starting render");
    let _expanded = crate::preview::splice::splice(
        &starting.buf,
        None,
        &folded.merged_anchored,
        &folded.products.maps.disclosure_extents,
        &prepared(&open),
        key,
    )
    .expect("the folded block was drawn by the first splice");

    assert_eq!(
        tag_ranges(&starting.buf, hl),
        before,
        "after a spliced fold and expand the claim must carry `annotation-highlight` \
         over exactly the characters it covered before the fold"
    );
}

/// **A spliced region decides each paragraph's wrap mode the way a full render does**
/// (TDD 2.2·wrap). Below GTK 4.7 a paragraph holding a run too wide to fit is switched to
/// character wrapping by a `wrap-char` tag naming the width it needs; expanding a block must give its paragraphs
/// the same answer a fresh render gives them, and a body that gains a long run must flip
/// from none to some.
#[gtktest::test]
fn a_spliced_expand_switches_exactly_the_paragraphs_a_full_render_does() {
    let policy = crate::tags::wrap_policy();
    let render = |body: &str| {
        let md = format!(
            "intro paragraph\n\n<details>\n<summary>label</summary>\n\n{body}\n\n</details>\n\ntail\n"
        );
        let key = crate::renderer::disclosure::scan_document(
            &md,
            crate::renderer::frontmatter::Show::AsDisclosure,
        )[0]
        .fold_key();
        let mut opened = FoldState::default();
        opened.toggle(key);
        read_both_ways(&md, &FoldState::default(), &opened, wrap_marks)
    };

    let prose = render("an ordinary sentence of short words only");
    assert_eq!(prose.spliced, prose.fresh);
    assert!(
        prose.spliced.is_empty(),
        "a paragraph with no wide run must keep word wrapping: {:?}",
        prose.spliced
    );

    // One run some pane can hold, and one that no pane can.
    for length in [60, 2000] {
        let wide = render(&format!("before {} after", "b".repeat(length)));
        assert_eq!(
            wide.spliced, wide.fresh,
            "the splice must mark the paragraph a full render marks"
        );
        assert_eq!(
            !wide.spliced.is_empty(),
            policy.char_for_wide_runs,
            "a body gaining a {length}-character run is marked below GTK 4.7, and from \
             4.7 stays untouched (policy {policy:?})"
        );
    }
}

/// **Expanding a block whose body holds a paragraph too long for one Pango item cuts it
/// exactly as a full render does** (the renderer's `itemsplit` module).
///
/// A region render writes the body itself, so the cut has to happen on that route too or
/// the expanded paragraph draws as one unwrapped row until the next full render.
#[gtktest::test]
fn a_spliced_expand_cuts_a_long_paragraph_the_way_a_full_render_does() {
    let body: String = (0..300)
        .map(|i| format!("{i:05} alpha bravo charlie delta echo foxtrot golf hotel india\n"))
        .collect();
    let md =
        format!("# Title\n\n<details>\n<summary>Long</summary>\n\n{body}\n</details>\n\ntail\n");
    let key = crate::renderer::disclosure::scan_document(
        &md,
        crate::renderer::frontmatter::Show::AsDisclosure,
    )[0]
    .fold_key();
    let mut opened = FoldState::default();
    opened.toggle(key);

    let name = crate::renderer::itemsplit::ITEM_SPLIT_TAG;
    let BothWays { spliced, fresh } = ranges_both_ways(&md, &FoldState::default(), &opened, name);
    assert!(
        fresh.len() >= 2,
        "the oracle is dead: a full render of the expanded block cut nothing, got {fresh:?}"
    );
    assert_eq!(
        spliced, fresh,
        "the spliced body is cut where a full render cuts it"
    );
}
