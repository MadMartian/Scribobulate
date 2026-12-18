//! **A paragraph too long for one Pango item still wraps** (TDD 6.15; the renderer's `itemsplit`
//! module).
//!
//! Test-only, and carrying `gtk-integration-tests` because the observable is a laid-out
//! `GtkTextView`. Its own module because `build.rs` is far past the file-size soft limit.

use crate::renderer::itemsplit::{CHUNK_CHARS, ITEM_SPLIT_TAG};
use gtk::prelude::*;
use std::time::Duration;

/// One generated source line of plain prose, 81 characters with its soft break. No
/// real-world text.
fn line(i: usize) -> String {
    format!("{i:05} alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo lima\n")
}

/// A paragraph of `lines` soft-broken source lines.
fn paragraph(lines: usize) -> String {
    (0..lines).map(line).collect()
}

/// `md` rendered through the app's own route and presented in a pane of ordinary size.
fn presented(md: &str) -> (gtk::Window, crate::codeview::CodePreviewView) {
    let pane = crate::preview::render(
        None,
        md,
        None,
        1.0,
        false,
        &crate::fold::FoldState::default(),
    );
    let view = crate::preview::view_of(&pane).expect("the preview tree render() built");
    let window = gtk::Window::new();
    window.set_default_size(600, 400);
    window.set_child(Some(&pane));
    window.present();
    crate::testpump::until(crate::testpump::Clock::Frame, "the preview maps", || {
        view.is_mapped()
    });
    (window, view)
}

/// Every range the item-split tag covers, in order.
fn split_ranges(buf: &gtk::TextBuffer) -> Vec<(i32, i32)> {
    let Some(tag) = buf.tag_table().lookup(ITEM_SPLIT_TAG) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut iter = buf.start_iter();
    loop {
        if !iter.starts_tag(Some(&tag)) && !iter.forward_to_tag_toggle(Some(&tag)) {
            break;
        }
        if !iter.starts_tag(Some(&tag)) {
            break;
        }
        let start = iter.offset();
        iter.forward_to_tag_toggle(Some(&tag));
        out.push((start, iter.offset()));
        if iter.is_end() {
            break;
        }
    }
    out
}

/// **A paragraph of 5 000 source lines (about 405 000 characters) lays out as hundreds
/// of display rows, not one.**
///
/// The observable is the paragraph's own height once its line is laid out: unbroken, it
/// was one row (measured 18 px) because Pango's width for the run had wrapped round.
/// The line is the view's first, so it is on screen and laid out by the first frame.
#[gtktest::test]
fn a_paragraph_past_pangos_width_limit_wraps_into_rows() {
    let (window, view) = presented(&paragraph(5_000));
    let row = view.create_pango_layout(Some("0")).pixel_size().1.max(1);
    let height = || view.line_yrange(&view.buffer().start_iter()).1;
    let tall = crate::testpump::until_or_for(
        crate::testpump::Clock::Frame,
        Duration::from_secs(20),
        || height() > 1_000 * row,
    );
    let got = height();
    window.destroy();
    assert!(
        tall,
        "the 405 000-character paragraph is {got} px tall, {} rows of {row} px; it must \
         wrap into thousands",
        got / row
    );
}

/// **An ordinary document gains no tag; a long paragraph is cut into chunks within the
/// bound, each after a space.**
#[gtktest::test]
fn only_a_line_past_the_bound_is_cut_and_each_cut_follows_a_space() {
    // About 3 300 characters: a long paragraph, still one chunk.
    let ordinary = format!("# Title\n\n{}\n\nAnother paragraph.\n", paragraph(40));
    let products = crate::preview::build::build_render_products_with_theme(
        None,
        &ordinary,
        None,
        1.0,
        false,
        crate::theme::active(),
        &crate::fold::FoldState::default(),
    );
    assert!(
        products.buf.tag_table().lookup(ITEM_SPLIT_TAG).is_none(),
        "a document with no line past {CHUNK_CHARS} characters must not gain the tag"
    );

    let long = format!("# Title\n\n{}\n\nAnother paragraph.\n", paragraph(400));
    let products = crate::preview::build::build_render_products_with_theme(
        None,
        &long,
        None,
        1.0,
        false,
        crate::theme::active(),
        &crate::fold::FoldState::default(),
    );
    let buf = &products.buf;
    let table = buf.tag_table();
    let split = table
        .lookup(ITEM_SPLIT_TAG)
        .expect("the long paragraph made the tag");
    for name in [
        crate::tags::TagName::Superscript.name(),
        crate::tags::TagName::Subscript.name(),
    ] {
        let script = table.lookup(name).expect("registered by setup_tags");
        assert!(
            split.priority() < script.priority(),
            "{name}'s own rise must win inside a tagged chunk"
        );
    }
    let ranges = split_ranges(buf);
    assert!(
        ranges.len() >= 3,
        "a 32 000-character paragraph is cut into several tagged chunks, got {ranges:?}"
    );
    let mut para = buf.start_iter();
    let mut para_end;
    loop {
        para_end = para;
        if !para_end.ends_line() {
            para_end.forward_to_line_end();
        }
        if para_end.offset() - para.offset() > CHUNK_CHARS as i32 || !para.forward_line() {
            break;
        }
    }
    for &(start, end) in &ranges {
        assert!(
            start >= para.offset() && end <= para_end.offset(),
            "only the long paragraph is tagged, not {start}..{end}"
        );
        assert!(
            usize::try_from(end - start).is_ok_and(|n| n <= CHUNK_CHARS),
            "{start}..{end} is longer than one chunk"
        );
        for at in [start, end] {
            if at < para_end.offset() {
                let before = buf.iter_at_offset(at - 1).char();
                assert_eq!(before, ' ', "the cut at {at} splits a word");
            }
        }
    }
}
