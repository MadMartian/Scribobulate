//! **A long paragraph renders in time linear in its length, and gathering its pieces
//! changes nothing a render produces** (TDD 6.14; the renderer's `pending` module).
//! The counted cost of quotes that write nothing is guarded here too.
//!
//! Test-only, and carrying `gtk-integration-tests` because a render needs a
//! `GtkTextBuffer`. Its own module because `build.rs` is far past the file-size soft
//! limit.
//!
//! The cost guard counts the buffer's `insert-text` emissions, not seconds: GTK's
//! cost per insertion grows with the paragraph already in the buffer, so the number of
//! insertions a paragraph takes is the quadratic term itself, and it is the same number
//! on every runner however slow.

use super::build::{build_products, build_render_products, Prepared, RenderProducts};
use crate::renderer::pending::writing_each_piece;
use gtk::prelude::*;

/// One generated source line of plain prose. No real-world text.
fn line(i: usize) -> String {
    format!("{i:05} alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo")
}

/// A paragraph of `lines` soft-broken source lines.
fn paragraph(lines: usize) -> String {
    (0..lines).map(|i| line(i) + "\n").collect()
}

/// Every `insert-text` the buffer sees while `md` renders into it.
fn insertions(md: &str) -> usize {
    let buf = gtk::TextBuffer::new(None::<&gtk::TextTagTable>);
    let count = std::rc::Rc::new(std::cell::Cell::new(0usize));
    let seen = count.clone();
    let handler = buf.connect_insert_text(move |_, _, _| seen.set(seen.get() + 1));
    let prepared = Prepared::new(
        None,
        md,
        None,
        1.0,
        false,
        crate::theme::active(),
        &crate::fold::FoldState::default(),
    );
    let products = build_products(&buf, &prepared);
    buf.disconnect(handler);
    assert!(
        products.buf.char_count() > md.len() as i32 / 2,
        "the render wrote the paragraph"
    );
    count.get()
}

/// **A paragraph's buffer insertions do not grow with its length.**
///
/// The positive control is the same paragraph written piece by piece, as the renderer
/// did before it gathered runs: two insertions per source line, which is what made a
/// 40 000-line paragraph take five minutes.
#[gtktest::test]
fn a_paragraph_takes_the_same_insertions_however_long_it_is() {
    let short = insertions(&paragraph(20));
    let long = insertions(&paragraph(400));
    assert_eq!(
        short, long,
        "a 400-line paragraph took {long} insertions to a 20-line one's {short}"
    );
    let each = writing_each_piece(|| insertions(&paragraph(400)));
    assert!(
        each >= 2 * 400 - 1,
        "positive control: written piece by piece, 400 lines take one insertion per \
         line and per soft break, got {each}"
    );
}

/// **A paragraph reads its text back for combining marks only where it has some.**
///
/// The cover that keeps a combining mark on its letter (Windows only) read each piece back
/// from the buffer, and on one long line every read walks the line from its start: a
/// 40 000-line paragraph took six and a half minutes to open there with insertions
/// already gathered. Off Windows nothing reads, so this holds trivially; the positive
/// control runs where the cover does.
#[gtktest::test]
fn a_paragraph_reads_back_for_combining_marks_only_where_it_has_them() {
    use crate::renderer::COVER_READS;
    let reads = |md: &str| {
        COVER_READS.with(|reads| reads.set(0));
        insertions(md);
        COVER_READS.with(std::cell::Cell::get)
    };
    let plain = reads(&paragraph(400));
    assert_eq!(
        plain, 0,
        "a paragraph with no combining mark read back {plain} times"
    );
    if crate::platform::mark_fallback_family().is_some() {
        let marked: String = (0..400).map(|i| line(i) + " cafe\u{301}\n").collect();
        let marked = reads(&marked);
        assert!(
            marked >= 400,
            "positive control: a mark on every line is read back per line, got {marked}"
        );
    }
}

/// Every tag's ranges, as `name: [(start, end), …]` lines in name order.
fn tag_ranges(buf: &gtk::TextBuffer) -> String {
    let mut tags: Vec<gtk::TextTag> = Vec::new();
    buf.tag_table().foreach(|t| tags.push(t.clone()));
    let mut lines: Vec<String> = tags
        .iter()
        .map(|tag| {
            let mut ranges = Vec::new();
            let mut iter = buf.start_iter();
            if !iter.starts_tag(Some(tag)) {
                iter.forward_to_tag_toggle(Some(tag));
            }
            while !iter.is_end() || iter.starts_tag(Some(tag)) {
                if !iter.starts_tag(Some(tag)) {
                    break;
                }
                let start = iter.offset();
                iter.forward_to_tag_toggle(Some(tag));
                ranges.push((start, iter.offset()));
                if !iter.forward_to_tag_toggle(Some(tag)) {
                    break;
                }
            }
            format!("{}: {ranges:?}", tag.name().unwrap_or_default())
        })
        .collect();
    lines.sort();
    lines.join("\n")
}

/// Everything a render produced that is keyed on buffer offsets.
///
/// The source map and the heading map are compared as values rather than printed: each
/// holds a hash map whose `Debug` order differs between two renders of one document.
#[derive(Debug, PartialEq)]
struct Fingerprint {
    printed: String,
    sourcemap: crate::sourcemap::SourceMap,
    heading_map: crate::anchors::HeadingAnchors<i32>,
}

fn fingerprint(p: &RenderProducts) -> Fingerprint {
    let buf = &p.buf;
    let m = &p.maps;
    let printed = format!(
        "text: {:?}\ntags:\n{}\nwaypoints: {:?}\nlinks: {:?}\n\
         headings: {:?}\ncollapsed: {:?}\nextents: {:?}\n\
         highlights: {:?}\nmarkers: {}\nanchors: {:?}",
        buf.slice(&buf.start_iter(), &buf.end_iter(), true),
        tag_ranges(buf),
        m.waypoint_map,
        m.links,
        m.heading_sites,
        m.collapsed_blocks,
        m.disclosure_extents,
        p.highlight_ranges,
        p.markers.len(),
        p.anchored
            .iter()
            .map(|(a, _)| buf.iter_at_child_anchor(a).offset())
            .collect::<Vec<_>>(),
    );
    Fingerprint {
        printed,
        sourcemap: m.sourcemap.clone(),
        heading_map: m.heading_map.clone(),
    }
}

/// Documents that exercise every way a paragraph is cut into pieces. Generated text
/// only.
const CORPUS: &[&str] = &[
    "plain one\nplain two\nplain three\n",
    "a *soft\nbroken* **strong\nrun** and ***both***\nthen `code\nspan` after\n",
    "hard break  \nnext line\\\nlast line\n",
    "a [link with\nbreak](https://example.invalid/x) and <https://example.invalid/y>\nend\n",
    "an image ![alt *text*](missing.png) inline\nand ![two](also-missing.png)\n",
    "a note[^1] with a reference\n\n[^1]: the footnote body\n",
    "# Heading one\nbody\n\nSetext heading\nover two lines\n==============\n",
    "- item one\n  continues\n- item **two**\n  - nested `code`\n\n> quoted\n> lines *em*\n",
    "| a | b |\n|---|---|\n| *x* | `y` |\n\ntext after the table\n",
    "~~struck\nthrough~~ ==marked\ntext== H~2~O x^2^ and {++added++} {--gone--}\n",
    "cafe\u{301} na\u{ef}ve \u{65e5}\u{672c}\u{8a9e}\nand e\u{301}\u{301} more\n",
    "<details open>\n<summary>Sum *mary*</summary>\n\nbody line one\nbody line two\n\n</details>\n\ntail\n",
    "```rust\nfn main() {}\n```\n\nafter code\n",
];

/// **Gathering pieces changes nothing a full render produces**: the buffer text, every
/// tag's ranges, and every map keyed on buffer offsets are what writing each piece as it
/// arrived produced.
#[gtktest::test]
fn gathering_pieces_renders_exactly_what_writing_each_piece_did() {
    let mut doc: String = CORPUS.join("\n");
    doc.push_str(&paragraph(30));
    for md in CORPUS.iter().copied().chain([doc.as_str()]) {
        let gathered = fingerprint(&build_render_products(md, None, 1.0, false));
        let each = writing_each_piece(|| fingerprint(&build_render_products(md, None, 1.0, false)));
        assert_eq!(gathered, each, "{md:?}");
    }
}

/// **A region render (a disclosure toggled in place) is unchanged too**: it writes at a
/// mark in the middle of the buffer rather than at its end, so its runs are gathered
/// against a different position.
#[gtktest::test]
fn gathering_pieces_leaves_a_region_render_unchanged() {
    // A body far past the collapsed preview's length, so expanding it writes more than
    // the collapsed line held.
    let md = format!(
        "intro *para\ngraph* text\n\n<details open>\n<summary>Fold label</summary>\n\n\
         body one\nbody `two`\nbody [three](https://example.invalid/)  \nfour\n{}\n\
         </details>\n\ntail line\nafter\n",
        paragraph(12)
    );
    let md = md.as_str();
    let splice_open = || {
        let key = crate::renderer::disclosure::scan_document(
            md,
            crate::renderer::frontmatter::Show::AsDisclosure,
        )[0]
        .fold_key();
        // Drawn collapsed, then expanded through the splice: the direction that writes
        // the body's paragraphs into the region.
        let mut collapsed = crate::fold::FoldState::default();
        collapsed.toggle(key);
        let starting = crate::preview::build::build_render_products_with_theme(
            None,
            md,
            None,
            1.0,
            false,
            crate::theme::active(),
            &collapsed,
        );
        let open = crate::fold::FoldState::default();
        let before = starting.buf.char_count();
        crate::preview::splice::splice(
            &starting.buf,
            None,
            &starting.anchored,
            &starting.maps.disclosure_extents,
            &Prepared::new(None, md, None, 1.0, false, crate::theme::active(), &open),
            key,
        )
        .expect("the toggled block was drawn in the starting render");
        assert!(
            starting.buf.char_count() > before,
            "the region render wrote the body"
        );
        let buf = &starting.buf;
        format!(
            "{:?}\n{}",
            buf.slice(&buf.start_iter(), &buf.end_iter(), true),
            tag_ranges(buf)
        )
    };
    let gathered = splice_open();
    let each = writing_each_piece(splice_open);
    assert_eq!(gathered, each);
}

/// **A quote that writes nothing tags nothing**, so many of them after a long quote cost
/// no more than the long quote does. Counted in lines tagged: an empty quote, or one a
/// closed section hides, used to re-ink the long quote ahead of it.
#[gtktest::test]
fn a_quote_that_writes_nothing_tags_no_earlier_quote() {
    use crate::renderer::TAGGED_LINES;
    const LINES: usize = 200;
    let long = "> a\\\n".repeat(LINES) + "> a\n\n";
    let empty = long.clone() + &">\n\n".repeat(LINES);
    let hidden = format!("{long}<details>\n\n{}</details>\n", "> q\n\n".repeat(LINES));
    for md in [empty, hidden] {
        TAGGED_LINES.with(|lines| lines.set(0));
        build_products(
            &gtk::TextBuffer::new(None::<&gtk::TextTagTable>),
            &Prepared::new(
                None,
                &md,
                None,
                1.0,
                false,
                crate::theme::active(),
                &crate::fold::FoldState::default(),
            ),
        );
        let tagged = TAGGED_LINES.with(std::cell::Cell::get);
        // The long quote's lines twice over: its margin and its ink.
        assert!(tagged <= 3 * (LINES + 1), "{tagged} lines tagged");
    }
}
