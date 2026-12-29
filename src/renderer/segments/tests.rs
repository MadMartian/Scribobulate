//! Unit tests for the block-scope segmenter.
//!
//! The tokenizer's own rules (what a tight construct *is*) are tested in
//! [`super::super::scan`]; these are about what the BLOCK adds — a fence that
//! spans nested markup, and the four things that must not let one form.

use super::{segments_of, BlockScripts, Nesting, Seg};
use crate::renderer::scan::Script;

/// Every rendered (non-delimiter) run of `md`, in document order, as the
/// renderer would emit them: the whole document flattened through the table.
fn rendered_runs(md: &str) -> Vec<(String, Script)> {
    let table = BlockScripts::scan(md);
    let mut out = Vec::new();
    for (ev, src) in
        pulldown_cmark::Parser::new_ext(md, crate::renderer::md_options()).into_offset_iter()
    {
        if let pulldown_cmark::Event::Text(t) = &ev {
            for seg in table.segments(src.start, t) {
                if !seg.marker {
                    out.push((seg.text(t).to_string(), seg.script));
                }
            }
        }
    }
    out
}

/// The source text of every construct the table accepted.
fn outer_sources(md: &str) -> Vec<String> {
    let table = BlockScripts::scan(md);
    table
        .outers()
        .iter()
        .map(|r| md[r.clone()].to_string())
        .collect()
}

// ── the defect this module exists for ─────────────────────────────────────────

#[test]
fn strike_fence_spans_nested_markup() {
    // pulldown splits this into `"~~a "`, Strong("bold"), `" b~~"`; the fence
    // must still be recognised and the `~~` must not render.
    assert_eq!(
        rendered_runs("~~a **bold** b~~\n"),
        vec![
            ("a ".into(), Script::Strikethrough),
            ("bold".into(), Script::Strikethrough),
            (" b".into(), Script::Strikethrough),
        ],
    );
    assert_eq!(
        outer_sources("~~a **bold** b~~\n"),
        vec!["~~a **bold** b~~"]
    );
}

#[test]
fn highlight_fence_spans_nested_markup() {
    assert_eq!(
        rendered_runs("==a *em* b==\n"),
        vec![
            ("a ".into(), Script::Highlight),
            ("em".into(), Script::Highlight),
            (" b".into(), Script::Highlight),
        ],
    );
}

#[test]
fn fence_spans_a_link() {
    assert_eq!(
        rendered_runs("~~see [docs](http://x/~~y) now~~\n"),
        vec![
            ("see ".into(), Script::Strikethrough),
            ("docs".into(), Script::Strikethrough),
            (" now".into(), Script::Strikethrough),
        ],
    );
    // The `~~` inside the DESTINATION is not a delimiter: a destination is no
    // `Text` event, so it never reaches the stitch.
    assert_eq!(
        outer_sources("~~see [docs](http://x/~~y) now~~\n"),
        vec!["~~see [docs](http://x/~~y) now~~"],
    );
}

#[test]
fn plain_fence_is_unchanged_by_the_block_pass() {
    assert_eq!(
        rendered_runs("~~struck~~ and H~2~O and E=mc^2^\n"),
        vec![
            ("struck".into(), Script::Strikethrough),
            (" and H".into(), Script::None),
            ("2".into(), Script::Subscript),
            ("O and E=mc".into(), Script::None),
            ("2".into(), Script::Superscript),
        ],
    );
}

// ── what must NOT form a fence ────────────────────────────────────────────────

#[test]
fn an_interleaved_fence_is_refused() {
    // The fence closes inside a Strong that opened inside it — not a tree. The
    // markers stay literal, exactly as before this module existed.
    assert_eq!(
        rendered_runs("~~a **b~~ c**\n"),
        vec![
            ("~~a ".into(), Script::None),
            ("b~~ c".into(), Script::None)
        ],
    );
    assert!(outer_sources("~~a **b~~ c**\n").is_empty());
}

#[test]
fn a_code_span_contributes_no_delimiter() {
    // The `~~` inside the code span is code, not a fence half.
    assert_eq!(
        rendered_runs("a `x ~~ y` b~~\n"),
        vec![("a ".into(), Script::None), (" b~~".into(), Script::None)],
    );
    assert!(outer_sources("a `x ~~ y` b~~\n").is_empty());
}

#[test]
fn an_images_alt_text_contributes_no_delimiter() {
    assert!(outer_sources("~~a ![alt ~~ here](i.png) b\n").is_empty());
}

#[test]
fn a_fence_does_not_span_a_block_boundary() {
    // Two paragraphs: the opener and the closer are in different blocks.
    assert!(outer_sources("~~open here\n\nclose here~~\n").is_empty());
    // Two table cells likewise.
    assert!(outer_sources("| ~~a | b~~ |\n|---|---|\n| c | d |\n").is_empty());
}

#[test]
fn a_line_break_still_closes_a_tight_script() {
    // A soft break is whitespace, so `~x~` cannot span it — but a `~~` fence,
    // whose content may contain spaces, can.
    assert!(outer_sources("a~b\nc~d\n").is_empty());
    assert_eq!(outer_sources("~~a\nb~~\n"), vec!["~~a\nb~~"]);
}

#[test]
fn a_fence_inside_markup_is_accepted() {
    // Proper nesting the other way round: the construct sits inside the Strong.
    assert_eq!(
        rendered_runs("**bold ~~struck~~**\n"),
        vec![
            ("bold ".into(), Script::None),
            ("struck".into(), Script::Strikethrough),
        ],
    );
}

#[test]
fn a_fence_wrapping_a_bare_link_is_accepted() {
    // Minimal repro: `~~[label](url)~~` with NOTHING else in the paragraph, so
    // the opening `~~` is its own Text event, distinct from the link's label.
    assert_eq!(
        rendered_runs("~~[label](http://x/y)~~\n"),
        vec![("label".into(), Script::Strikethrough)],
    );
    assert_eq!(
        outer_sources("~~[label](http://x/y)~~\n"),
        vec!["~~[label](http://x/y)~~"]
    );
}

#[test]
fn a_fence_wrapping_bold_alone_is_accepted() {
    // Same shape as the bare-link wrap, swapping Link for Strong: confirms the
    // fix is general — "delimiter alone in its own Text event" is not link-specific.
    assert_eq!(
        rendered_runs("~~**bold**~~\n"),
        vec![("bold".into(), Script::Strikethrough)],
    );
}

#[test]
fn a_fence_inside_a_link_label_is_accepted() {
    // `[~~label~~](url)`: the whole label, delimiters included, is ONE Text
    // event inside the Link, so it should behave like `a_fence_inside_markup_is_accepted`.
    assert_eq!(
        rendered_runs("[~~label~~](http://x/y)\n"),
        vec![("label".into(), Script::Strikethrough)],
    );
}

// ── segment partitioning ──────────────────────────────────────────────────────

#[test]
fn segments_partition_the_event_completely() {
    // Concatenating EVERY segment (markers included) must rebuild the run —
    // this is the invariant `sourcemap` reconstructs an event's source from.
    for text in ["plain", "~~x~~", "E=mc^2^", "a ==b c== d", "H~2~O"] {
        let rebuilt: String = segments_of(text)
            .iter()
            .map(|s| s.text(text))
            .collect::<Vec<_>>()
            .concat();
        assert_eq!(rebuilt, text, "segments must partition {text:?}");
    }
}

#[test]
fn segments_carry_the_delimiters_on_the_right_events() {
    let md = "~~a **bold** b~~\n";
    let table = BlockScripts::scan(md);
    // Event 1 opens the fence; event 3 closes it; the nested run carries neither.
    let opener: Vec<Seg> = table.segments(0, "~~a ");
    assert_eq!(opener.first().map(|s| s.marker), Some(true));
    assert_eq!(opener.first().map(|s| s.text("~~a ")), Some("~~"));
    assert_eq!(opener.last().map(|s| s.script), Some(Script::Strikethrough));

    let nested: Vec<Seg> = table.segments(6, "bold");
    assert_eq!(nested.len(), 1);
    assert!(!nested[0].marker);
    assert_eq!(nested[0].script, Script::Strikethrough);

    let closer: Vec<Seg> = table.segments(12, " b~~");
    assert_eq!(closer.last().map(|s| s.marker), Some(true));
    assert_eq!(closer.last().map(|s| s.text(" b~~")), Some("~~"));
}

#[test]
fn an_unknown_event_falls_back_to_a_standalone_scan() {
    // The documented degradation: a src offset from a different parse still
    // segments correctly for constructs wholly inside the run.
    let table = BlockScripts::scan("unrelated\n");
    assert_eq!(
        table.segments(9_999, "~~x~~"),
        segments_of("~~x~~"),
        "an unknown event must degrade to the single-run scan",
    );
}

/// **F-AP2-008: the two halves of the inline/block split must agree.**
///
/// `disclosure::body_plain_text` carried the close list as a second `TagEnd` match, free
/// to disagree with the open one. The failure is silent in both directions: a boundary
/// treated as a block emits a newline, so a search for `foobar` misses `foo*bar*`; one
/// treated as inline joins two runs the reader sees apart and claims a match the page
/// does not have.
#[test]
fn the_inline_predicate_agrees_with_itself_across_open_and_close() {
    use pulldown_cmark::{CodeBlockKind, HeadingLevel, LinkType, Tag};

    let link = |t| Tag::Link {
        link_type: t,
        dest_url: "".into(),
        title: "".into(),
        id: "".into(),
    };
    let image = Tag::Image {
        link_type: LinkType::Inline,
        dest_url: "".into(),
        title: "".into(),
        id: "".into(),
    };
    let cases: Vec<Tag<'static>> = vec![
        Tag::Emphasis,
        Tag::Strong,
        Tag::Strikethrough,
        Tag::Superscript,
        Tag::Subscript,
        link(LinkType::Inline),
        image,
        Tag::Paragraph,
        Tag::Heading {
            level: HeadingLevel::H1,
            id: None,
            classes: Vec::new(),
            attrs: Vec::new(),
        },
        Tag::BlockQuote(None),
        Tag::CodeBlock(CodeBlockKind::Indented),
        Tag::List(None),
        Tag::Item,
        Tag::Table(Vec::new()),
        Tag::TableHead,
        Tag::TableRow,
        Tag::TableCell,
        Tag::HtmlBlock,
    ];
    let (mut inline, mut block) = (0usize, 0usize);
    for tag in cases {
        let open = super::is_inline_tag(&tag);
        let close = super::is_inline_tag_end(&tag.to_end());
        assert_eq!(
            open,
            close,
            "{tag:?} is {} on the way in and {} on the way out",
            if open { "inline" } else { "block" },
            if close { "inline" } else { "block" }
        );
        if open {
            inline += 1;
        } else {
            block += 1;
        }
    }
    // Both sides non-empty, so a predicate answering one value for everything — which
    // agrees with itself perfectly — cannot satisfy this.
    assert!(inline >= 7 && block >= 7, "{inline} inline, {block} block");
}

// ── escaped delimiters ────────────────────────────────────────────────────────

/// A backslash before a delimiter makes it text, as it does for every delimiter
/// CommonMark owns. Mutation: make `starts_escaped` answer `false` and each case below
/// becomes a construct.
#[test]
fn an_escaped_delimiter_opens_and_closes_nothing() {
    for md in [
        "\\~a\\~",
        "\\^a\\^",
        "\\~\\~a b\\~\\~",
        "\\=\\=a b\\=\\=",
        "=\\=a b=\\=",
        "~a\\~",
    ] {
        assert_eq!(outer_sources(md), Vec::<String>::new(), "{md}");
        let shown: String = rendered_runs(md).into_iter().map(|(t, _)| t).collect();
        assert_eq!(shown, md.replace('\\', ""), "{md}");
    }
}

/// An escaped delimiter inside a construct is part of its content, and an escaped
/// backslash does not escape the delimiter after it.
#[test]
fn an_escape_reaches_exactly_one_character() {
    assert_eq!(outer_sources("~~a\\~b~~"), vec!["~~a\\~b~~"]);
    assert_eq!(outer_sources("\\\\ ~a~"), vec!["~a~"]);
}

/// The ordered lookup gives the answer that asking every construct gives.
#[test]
fn nesting_is_judged_as_if_every_construct_were_asked() {
    let mut seed = 7_usize;
    let mut roll = |sides: usize| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345) & 0x7FFF_FFFF;
        (seed >> 8) % sides
    };
    let (mut clean, mut crossed) = (0, 0);
    for _ in 0..5_000 {
        let mut range = || {
            let start = roll(12);
            start..start + roll(6)
        };
        let inline: Vec<_> = (0..4).map(|_| range()).collect();
        let span = range();
        if span.is_empty() {
            continue;
        }
        let expected = inline.iter().all(|r| {
            let disjoint = r.end <= span.start || span.end <= r.start;
            let inside = span.start >= r.start && span.end <= r.end;
            let outside = r.start >= span.start && r.end <= span.end;
            disjoint || inside || outside
        });
        assert_eq!(
            Nesting::of(&inline).is_clean(&span),
            expected,
            "{span:?} in {inline:?}"
        );
        *if expected { &mut clean } else { &mut crossed } += 1;
    }
    assert!(
        clean > 500 && crossed > 500,
        "{clean} clean, {crossed} crossed"
    );
}

/// The size is one that took a minute when every span looked at every construct. Judged
/// by work counted, not time, so load cannot change the verdict.
#[test]
fn one_paragraph_of_many_constructs_is_scanned_at_once() {
    const PER_BYTE: usize = 3;
    for unit in ["^a^ *b* ", "~~a~~ [^1] ", "==a== `b` "] {
        let md = unit.repeat(60_000);
        let _ = htmlmark::work::within(PER_BYTE * md.len(), || BlockScripts::scan(&md));
    }
}
