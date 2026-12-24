//! Where a switch from Preview into Edit or Side by Side leaves the caret (TDD 7.34).

use super::*;
use crate::testpump::{until, until_stable, Clock};
use std::time::Duration;

/// Sections of a heading and a paragraph that wraps to several rows, so that the lines on
/// screen are far fewer than the rows.
fn long_doc() -> String {
    (1..=80).fold(String::new(), |doc, n| {
        doc + &format!(
            "## Section {n}\n\n{}\n\n",
            "Some words to wrap. ".repeat(40)
        )
    })
}

/// A mapped window in Preview on [`long_doc`], measured to its full height.
fn open(id: &str) -> (ApplicationWindow, Rc<TabState>) {
    let app = crate::window::testkit::test_app_suffixed(&format!("caretcarry{id}"));
    let window = crate::window::new_window(&app, "IT-caretcarry", &long_doc(), None);
    window.set_default_size(1000, 700);
    window.present();
    let st = state(&window).expect("a tab");
    until(Clock::Frame, "the preview to have a scroll range", || {
        preview_adj(&st).is_some_and(|a| a.page_size() > 0.0 && a.upper() > a.page_size() * 4.0)
    });
    let height = until_stable(
        Clock::Frame,
        Duration::from_secs(8),
        Duration::from_millis(300),
        || preview_adj(&st).map(|a| a.upper() as i64),
    );
    assert!(height.converged, "the preview's height never settled");
    (window, st)
}

fn preview_adj(st: &TabState) -> Option<gtk::Adjustment> {
    st.split.preview_scroller().map(|sw| sw.vadjustment())
}

/// Scroll the preview as the reader's wheel does, not as a restore.
fn scroll_preview(st: &TabState, share: f64) {
    use gtk::subclass::prelude::*;
    let view = st.split.preview_scroller().and_then(|sw| sw.child());
    view.and_downcast::<crate::codeview::CodePreviewView>()
        .expect("a preview")
        .imp()
        .user_scrolling
        .set(true);
    let adj = preview_adj(st).expect("a preview");
    let to = (adj.upper() - adj.page_size()) * share;
    crate::saferizer::scrollpos::jump(&adj, to);
}

fn set_mode(window: &ApplicationWindow, mode: &str) {
    window.change_action_state("view-mode", &mode.to_variant());
}

fn caret(st: &TabState) -> gtk::TextIter {
    st.editor_buf.iter_at_mark(&st.editor_buf.get_insert())
}

fn put_caret(st: &TabState, line: i32) {
    let at = st.editor_buf.iter_at_line(line).expect("a line");
    st.editor_buf.place_cursor(&at);
}

fn editor_top(st: &TabState) -> i32 {
    crate::saferizer::viewport::ViewportTopIter::of(&st.editor).line()
}

/// The caret has been judged and the editor is where the switch sends it.
fn landed(st: &TabState) {
    let (_, line) = st
        .scroll
        .applied_reading
        .get()
        .expect("a place was applied");
    until(
        Clock::Frame,
        "the caret judged, the editor scrolled",
        || {
            st.scroll.caret_check.borrow().is_none()
                && crate::preview::editor_restore_in_flight(st.editor.upcast_ref()).is_none()
                && (editor_top(st) == line || editor_at_end(st))
        },
    );
}

fn editor_at_end(st: &TabState) -> bool {
    let adj = st.split.editor_scroller().vadjustment();
    adj.page_size() > 0.0 && adj.value() + 1.0 >= adj.upper() - adj.page_size()
}

fn caret_on_screen(st: &TabState) -> bool {
    let row = st.editor.iter_location(&caret(st));
    let shown = st.editor.visible_rect();
    row.y() >= shown.y() && row.y() + row.height() <= shown.y() + shown.height()
}

/// The reported case, both ways in. The caret moves in the same turn as the switch, so a
/// key pressed at once is already typed there, and no undo step is made.
#[gtktest::test]
fn a_caret_left_off_screen_goes_to_the_first_line_shown() {
    let _teardown = crate::window::testkit::Teardown::new();
    for mode in ["edit", "split"] {
        let (window, st) = open(mode);
        scroll_preview(&st, 0.5);
        set_mode(&window, mode);
        let at_once = caret(&st).offset();
        landed(&st);
        assert_eq!(caret(&st).line(), editor_top(&st), "{mode}: the first line");
        assert!(editor_top(&st) > 20, "precondition: {mode}: scrolled");
        assert_eq!(
            caret(&st).offset(),
            at_once,
            "{mode}: moved in the same turn"
        );
        assert!(caret(&st).starts_line(), "{mode}: at the start of the line");
        assert!(!st.editor_buf.can_undo(), "{mode}: no undo step");
    }
}

/// Typing before the editor has reached the reader's line does not leave it short of that:
/// the caret is on the line, and the line goes to the top all the same.
#[gtktest::test]
fn typing_straight_after_the_switch_leaves_the_line_at_the_top() {
    let _motion = crate::testmotion::AnimatedScrolls::pin();
    let _teardown = crate::window::testkit::Teardown::new();
    for mode in ["edit", "split"] {
        // At once, and at some frames on the way there.
        for frames in [0, 1, 3, 6] {
            let (window, st) = open(&format!("typing{mode}{frames}"));
            scroll_preview(&st, 0.5);
            set_mode(&window, mode);
            for _ in 0..frames {
                crate::testpump::drain_for(Clock::Frame, Duration::from_millis(16));
            }
            for _ in 0..3 {
                super::typingview::type_for_test(&st.editor);
                glib::MainContext::default().iteration(true);
            }
            let line = caret(&st).line();
            landed(&st);
            assert_eq!(editor_top(&st), line, "{mode}, {frames} frames on");
        }
    }
}

/// A few lines below the top, but further than the wrapped paragraphs leave room for: only
/// the laid-out text can say so. And one really on screen stays.
#[gtktest::test]
fn a_caret_a_few_lines_below_moves_only_when_the_wrapping_puts_it_off_screen() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open("wrap");
    for (below, stays) in [(4, true), (28, false)] {
        scroll_preview(&st, 0.5);
        set_mode(&window, "edit");
        landed(&st);
        let top = editor_top(&st);
        set_mode(&window, "preview");
        put_caret(&st, top + below);
        set_mode(&window, "edit");
        assert!(
            st.scroll.caret_check.borrow().is_some(),
            "precondition: {below} lines below is not certain without a layout"
        );
        landed(&st);
        assert!(caret_on_screen(&st), "{below} lines below: on screen after");
        let want = if stays { top + below } else { top };
        assert_eq!(caret(&st).line(), want, "{below} lines below the top");
        assert_eq!(editor_top(&st), top, "{below}: the place is kept");
        set_mode(&window, "preview");
    }
}

/// Near the end the editor cannot scroll the reader's line to the top, so a caret above
/// that line can still be on screen.
#[gtktest::test]
fn a_caret_above_the_place_stays_when_the_document_ends_too_soon_to_hide_it() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open("end");
    let last = st.editor_buf.line_count() - 1;
    st.editor_buf.place_cursor(&st.editor_buf.end_iter());
    put_caret(&st, last - 4);
    let text = st.editor_text();
    let near_end = crate::readingpos::from_editor_char(
        &text,
        st.editor_buf
            .iter_at_line(last - 1)
            .expect("a line")
            .offset(),
    );
    set_mode(&window, "edit");
    landed(&st);
    put_caret(&st, last - 4);
    st.scroll.editor_left.set(None);
    super::caretcarry::carry_caret(&st, near_end);
    until(Clock::Frame, "the caret to be judged", || {
        st.scroll.caret_check.borrow().is_none()
    });
    assert_eq!(caret(&st).line(), last - 4);
}

/// Away and straight back moves nothing, even a caret the reader had scrolled out of view;
/// scrolling the page in between makes it a new place.
#[gtktest::test]
fn a_switch_away_and_straight_back_leaves_the_caret() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open("back");
    scroll_preview(&st, 0.5);
    set_mode(&window, "edit");
    landed(&st);
    put_caret(&st, 3);
    for mode in ["split", "edit"] {
        set_mode(&window, "preview");
        set_mode(&window, mode);
        landed(&st);
        assert_eq!(caret(&st).line(), 3, "{mode}: not scrolled in between");
    }
    set_mode(&window, "preview");
    until(Clock::Frame, "the new preview to have its range", || {
        preview_adj(&st).is_some_and(|a| a.page_size() > 0.0 && a.upper() > a.page_size() * 4.0)
            && preview_adj(&st).is_some_and(|a| a.value() > 0.0)
    });
    scroll_preview(&st, 0.8);
    set_mode(&window, "edit");
    landed(&st);
    assert!(caret(&st).line() > 3, "scrolled in between");
}

/// Leaving before the layout the caret was to be measured against does not count as having
/// left it settled there.
#[gtktest::test]
fn a_caret_not_yet_measured_is_judged_on_the_next_switch() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open("quick");
    scroll_preview(&st, 0.5);
    set_mode(&window, "edit");
    landed(&st);
    let top = editor_top(&st);
    set_mode(&window, "preview");
    put_caret(&st, top + 28);
    set_mode(&window, "edit");
    set_mode(&window, "preview");
    set_mode(&window, "edit");
    landed(&st);
    assert_eq!(caret(&st).line(), top);
}

/// Moving the caret would drop the reader's selection, so it stays.
#[gtktest::test]
fn a_selection_in_the_editor_is_kept() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open("sel");
    let word = (
        st.editor_buf.iter_at_offset(3),
        st.editor_buf.iter_at_offset(10),
    );
    st.editor_buf.select_range(&word.0, &word.1);
    scroll_preview(&st, 0.5);
    set_mode(&window, "edit");
    landed(&st);
    let kept = st
        .editor_buf
        .selection_bounds()
        .map(|(a, b)| (a.offset(), b.offset()));
    assert_eq!(kept, Some((3, 10)));
}

/// A caret on the last line shown stays there in a font whose metrics say its rows are
/// taller than they are, as wherever the reader's language takes a second face (TDD 7.34).
/// The editor is given such a language.
///
/// Mutation: with a row's height read off `PangoFontMetrics` alone, the caret goes to line 1.
#[gtktest::test]
fn a_caret_on_the_last_line_shown_stays_whatever_the_fonts_metrics_say() {
    let _teardown = crate::window::testkit::Teardown::new();
    let app = crate::window::testkit::test_app_suffixed("caretcarryrows");
    let window = crate::window::new_window(&app, "IT-caretcarry", &"H  \n".repeat(400), None);
    window.set_default_size(1000, 700);
    let st = state(&window).expect("a tab");
    let context = st.editor.pango_context();
    let row = |language: &str| {
        context.set_language(Some(&gtk::pango::Language::from_string(language)));
        let metrics = context.metrics(None, None);
        let (_, drawn) = st.editor.create_pango_layout(Some("H")).size();
        (metrics.ascent() + metrics.descent(), drawn)
    };
    let languages = [
        "ja", "zh-cn", "ko", "th", "ar", "hi", "my", "km", "bo", "ur",
    ];
    let most = languages.into_iter().max_by_key(|language| {
        let (said, drawn) = row(language);
        said - drawn
    });
    let (said, drawn) = row(most.expect("there are languages"));
    if said < drawn + drawn / 5 {
        println!("SKIPPED [TDD 7.34 second face]: no installed face has far taller rows");
        return;
    }
    window.present();
    set_mode(&window, "edit");
    until(Clock::Frame, "the editor to be laid out", || {
        st.scroll.caret_check.borrow().is_none() && st.editor.visible_rect().height() > 0
    });
    let range = crate::saferizer::viewport::ViewportRange::of(&st.editor);
    let mut last = range.bottom.line();
    put_caret(&st, last);
    while !caret_on_screen(&st) {
        last -= 1;
        put_caret(&st, last);
    }
    set_mode(&window, "preview");
    // Not a straight return, which judges no caret.
    st.scroll.editor_left.set(None);
    set_mode(&window, "edit");
    until(Clock::Frame, "the caret to be judged", || {
        st.scroll.caret_check.borrow().is_none()
    });
    assert_eq!(caret(&st).line(), last);
}
