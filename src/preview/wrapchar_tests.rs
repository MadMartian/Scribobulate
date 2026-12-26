//! **The preview wraps prose at spaces and never overflows the pane** (TDD 2.2·wrap),
//! on whichever GTK this runs on.
//!
//! Test-only, and carrying `gtk-integration-tests` for the reason
//! `preview::altsuppression` gives: laying a paragraph out needs a realized view. Both
//! paths are asserted, neither is skipped: below GTK 4.7 the paragraph holding the wide
//! run must carry a `wrap-char` tag and the prose must not; from 4.7 no paragraph carries one
//! and `WordChar` does the work. The layout assertions are the same on both, which is
//! the contract: lines end at spaces, and nothing is wider than the pane.

use crate::codeview::CodePreviewView;
use crate::testpump::{drain_for, until, Clock};
use gtk::prelude::*;
use std::time::Duration;

const PROSE: &str = "The quick brown fox jumps over the lazy dog and keeps on running \
through the long meadow until the evening falls softly over the distant hills again.";

/// How many prose paragraphs the fixture holds, each opening with a word one character
/// longer than the last. Where a line fills is a matter of luck against word lengths, so
/// one paragraph can break at a space under character wrapping by chance; staggering the
/// opening word moves every later break, and no staggering lets them all land on spaces.
const PROSE_PARAGRAPHS: usize = 8;

/// A fixture in a pane at the window's width floor: [`PROSE_PARAGRAPHS`] prose
/// paragraphs, then a 200-character run with no break opportunity in it.
fn narrow_preview() -> (gtk::Window, CodePreviewView, String) {
    let wide = "a".repeat(200);
    let mut md = String::new();
    for k in 1..=PROSE_PARAGRAPHS {
        md.push_str(&format!("{} {PROSE}\n\n", "w".repeat(k)));
    }
    md.push_str(&format!("{wide}\n"));
    let pane = crate::preview::render(
        None,
        &md,
        None,
        1.0,
        false,
        &crate::fold::FoldState::default(),
    );
    let view = crate::preview::view_of(&pane).expect("the preview tree render() built");
    let window = gtk::Window::new();
    window.set_default_size(crate::window::MIN_WINDOW_WIDTH, 500);
    window.set_child(Some(&pane));
    window.present();
    // Allocated, not merely mapped: on macOS the first allocation lands after a 400 ms
    // drain that starts at map, and an unallocated view has no width to wrap at.
    until(Clock::Frame, "the preview is allocated", || {
        view.width() > 0
    });
    drain_for(Clock::Frame, Duration::from_millis(400));
    (window, view, wide)
}

/// The start offsets of every display line of the paragraph that starts at `start`.
fn display_line_starts(view: &CodePreviewView, start: i32) -> Vec<i32> {
    let buf = view.buffer();
    let mut it = buf.iter_at_offset(start);
    let mut para_end = it;
    para_end.forward_to_line_end();
    let mut starts = vec![start];
    while view.forward_display_line(&mut it) && it.offset() < para_end.offset() {
        starts.push(it.offset());
    }
    starts
}

#[gtktest::test]
fn prose_breaks_at_spaces_and_a_wide_run_stays_inside_the_pane() {
    let (_window, view, wide) = narrow_preview();
    let buf = view.buffer();
    let policy = crate::tags::wrap_policy();

    // Which path this GTK takes, asserted rather than assumed.
    assert_eq!(view.wrap_mode(), policy.mode);
    let text = buf.slice(&buf.start_iter(), &buf.end_iter(), true);
    let wide_start = text
        .find(&wide)
        .map(|byte| text[..byte].chars().count() as i32)
        .expect("the wide run is in the buffer");
    let has_tag = |offset: i32| {
        let tags = buf.iter_at_offset(offset).tags();
        let mut names = tags.iter().filter_map(|t| t.name());
        names.any(|n| crate::tags::is_wrap_char(&n))
    };
    assert_eq!(
        has_tag(wide_start),
        policy.char_for_wide_runs,
        "below GTK 4.7 the paragraph holding the 200-character run is switched to \
         character wrapping, and from 4.7 nothing is (policy {policy:?})"
    );

    // Prose: no paragraph is switched, and every display line but the last ends at a
    // space.
    let mut prose_lines = 0;
    for line in 0..buf.line_count() {
        let start = buf
            .iter_at_line(line)
            .expect("a line of the buffer")
            .offset();
        if start >= wide_start || buf.iter_at_offset(start).char() != 'w' {
            continue;
        }
        assert!(
            !has_tag(start),
            "a paragraph with no run too wide to fit must keep word wrapping (line {line})"
        );
        let starts = display_line_starts(&view, start);
        assert!(
            starts.len() >= 3,
            "precondition: the prose must wrap at a {}px pane, got display lines at {starts:?}",
            crate::window::MIN_WINDOW_WIDTH
        );
        for &s in &starts[1..] {
            let before = buf.iter_at_offset(s - 1).char();
            assert_eq!(
                before,
                ' ',
                "a display line broke mid-word: it ends with {before:?} before offset {s}, in \
                 {:?}",
                buf.slice(
                    &buf.iter_at_offset(s - 12),
                    &buf.iter_at_offset(s + 6),
                    false
                )
            );
        }
        prose_lines += 1;
    }
    assert_eq!(
        prose_lines, PROSE_PARAGRAPHS,
        "every prose paragraph was checked"
    );

    // The wide run: wraps, and no character lies past the pane's edge.
    let lines = display_line_starts(&view, wide_start);
    assert!(
        lines.len() >= 2,
        "precondition: a 200-character run cannot fit one line of a {}px pane",
        crate::window::MIN_WINDOW_WIDTH
    );
    let pane_w = view.width();
    assert!(pane_w > 0, "the view has no width: nothing was laid out");
    for i in 0..wide.chars().count() as i32 {
        let r = view.iter_location(&buf.iter_at_offset(wide_start + i));
        assert!(
            r.x() + r.width() <= pane_w,
            "character {i} of the wide run ends at x={} past the {pane_w}px pane",
            r.x() + r.width()
        );
    }
}

/// An ordinary word, long enough that a heading holding it cannot be sure of fitting the
/// narrowest pane.
const LONG_WORD: &str = "internationalization";

/// Wait for `window`'s preview to be laid out for a window `width` wide, less what a
/// scrollbar takes.
fn resize(window: &gtk::Window, view: &CodePreviewView, width: i32) {
    // Not `set_default_size`, which leaves a mapped window's size alone on Windows.
    crate::window::testkit::resize_mapped_window(window, width, 500);
    until(Clock::Frame, "the preview takes the window's width", || {
        (width - 40..=width).contains(&view.width())
    });
    drain_for(Clock::Frame, Duration::from_millis(100));
}

/// TDD 2.2·wrap: a paragraph breaks inside words only in a pane too narrow for its longest
/// word, in any theme and at any zoom, and the answer follows the pane as it is resized both ways.
///
/// At 175% because that is where the limit derived from the narrowest pane is shortest: a
/// heading with one ten-letter word used to break mid-word however wide the window was.
#[gtktest::test]
fn a_heading_breaks_inside_a_word_only_where_its_longest_word_cannot_fit() {
    let mut themes = crate::theme::themes();
    // A reader's own theme, in a face wider than any the shipped ones name.
    themes.merge_over_for_test(
        "[themes.wide]\nfont_family = \"monospace\"\nheading_font = \"monospace\"\n\
         heading_scale_h1 = 1.8\n",
    );
    for id in ["system", "candy", "pixelquest", "wide"] {
        words_stay_whole_where_they_fit(id, themes.resolve(id));
    }
}

fn words_stay_whole_where_they_fit(id: &str, theme: crate::theme::Theme) {
    const ZOOM: f64 = 1.75;
    let text = format!(
        "How every {LONG_WORD} of these headings lines up with the bars that stand beside \
         them in all of the themes"
    );
    let _in_force = crate::window::testkit::ThemeInForce::new(theme);
    let md = format!("# {text}\n\n## {text}\n\n{text}\n\n- {text}\n\n> {text}\n");
    let pane = crate::preview::render(
        None,
        &md,
        None,
        ZOOM,
        false,
        &crate::fold::FoldState::default(),
    );
    let view = crate::preview::view_of(&pane).expect("the preview tree render() built");
    // The reader's zoom is a style sheet's font size (`window::zoom`).
    let zoomed = gtk::CssProvider::new();
    zoomed.load_from_data(&format!("textview {{ font-size: {ZOOM}em; }}"));
    #[allow(deprecated)]
    view.style_context()
        .add_provider(&zoomed, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    let window = gtk::Window::new();
    window.set_default_size(900, 500);
    window.set_child(Some(&pane));
    window.present();
    until(Clock::Frame, "the preview is allocated", || {
        view.width() > 0
    });

    let buf = view.buffer();
    // Paragraphs with a break inside a word, after checking none leaves the pane.
    let broken = || {
        let width = view.width();
        let mut broken = 0;
        for line in 0..buf.line_count() {
            let start = buf.iter_at_line(line).expect("a line of the buffer");
            if start.ends_line() {
                continue;
            }
            let starts = display_line_starts(&view, start.offset());
            assert!(
                starts.len() >= 2,
                "precondition: {id} line {line} wraps at {width}px"
            );
            let mid_word = |&s: &i32| !buf.iter_at_offset(s - 1).char().is_whitespace();
            broken += i32::from(starts[1..].iter().any(mid_word));
            let mut it = start;
            while !it.ends_line() {
                let r = view.iter_location(&it);
                assert!(
                    it.char().is_whitespace() || r.x() + r.width() <= width,
                    "{id}: {:?} on line {line} ends at x={} past the {width}px pane",
                    it.char(),
                    r.x() + r.width()
                );
                it.forward_char();
            }
        }
        broken
    };

    resize(&window, &view, 900);
    assert_eq!(broken(), 0, "{id}: every word fits a line of a 900px pane");
    // A pane with little more than the room the first heading's longest word takes in the
    // face this machine has: where only DejaVu is installed, some words need over 680px.
    let (word, word_end) = buf
        .start_iter()
        .forward_search(LONG_WORD, gtk::TextSearchFlags::empty(), None)
        .expect("the first heading holds the long word");
    let margin = view.iter_location(&buf.start_iter()).x();
    let word_px = view.iter_location(&word_end).x() - view.iter_location(&word).x();
    // 40 for what `resize` allows a scrollbar, 20 for advances rounded up below GTK 4.7.
    let snug = 2 * margin + word_px + 40 + 20;
    assert!(
        snug < 900,
        "precondition: {id} is narrowed, not to {snug}px"
    );
    resize(&window, &view, snug);
    assert_eq!(
        broken(),
        0,
        "{id}: every word fits a line of a {snug}px pane"
    );
    let floor = crate::window::MIN_WINDOW_WIDTH;
    resize(&window, &view, floor);
    assert!(
        broken() >= 1,
        "precondition: {id}'s first heading's longest word is wider than a {floor}px pane"
    );
    resize(&window, &view, 900);
    assert_eq!(broken(), 0, "{id}: widening the pane mends the words again");
}
