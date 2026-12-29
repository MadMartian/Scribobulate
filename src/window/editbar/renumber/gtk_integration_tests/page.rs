//! Where the page and the caret are once a list is renumbered.

use super::*;

/// Where the character at `at` is in the view, once it is on it and nothing moves any more.
fn rests_at(view: &sourceview::View, at: &gtk::TextMark) -> i32 {
    let buf = view.buffer();
    let y = || {
        let y = view.iter_location(&buf.iter_at_mark(at)).y();
        view.buffer_to_window_coords(gtk::TextWindowType::Widget, 0, y)
            .1
    };
    let last = Cell::new((i32::MIN, 0));
    until(Clock::Frame, "the page to rest, its place on it", || {
        let (now, (y, times)) = (y(), last.get());
        last.set((now, if now == y { times + 1 } else { 0 }));
        times > 40 && (0..view.height()).contains(&now)
    });
    y()
}

/// A paste shows the caret as it does into plain text, although all the numbers above the
/// page change; and moves the page no further than that. TDD 10.32.
#[gtktest::test]
fn a_paste_shows_the_caret() {
    let _teardown = crate::window::testkit::Teardown::new();
    let list = vec!["1. item"; 2000].join("\n");
    for (pasted, id) in [(2, "pasteshort"), (300, "pastelong")] {
        let (_window, tab) = window_editing(id, &list);
        let (buf, view) = (&tab.editor_buf, &tab.editor);
        let at = buf.iter_at_line(1000).unwrap();
        buf.place_cursor(&at);
        crate::window::panescroll::editor_to_mark(
            &tab,
            &buf.get_insert(),
            crate::window::panescroll::Placement::MIDDLE,
        );
        let above = buf.create_mark(None, &buf.iter_at_line(998).unwrap(), true);
        keep_in_place(&above);
        let before = rests_at(view, &above);
        crate::clipboard::set_text(&view.clipboard(), &"1. new\n".repeat(pasted));
        view.emit_paste_clipboard();
        until(Clock::Idle, "the paste to land", || {
            text_of(buf).contains("new")
        });
        let numbered = |line: usize| format!("\n{line}. item");
        assert!(text_of(buf).ends_with(&numbered(2000 + pasted)));
        assert_eq!(
            buf.iter_at_mark(&buf.get_insert()).line(),
            1000 + pasted as i32
        );
        rests_at(view, &buf.get_insert());
        if pasted < 5 {
            assert!(
                (rests_at(view, &above) - before).abs() <= 2,
                "the page moved"
            );
        }
    }
}

/// A middle click edits where the pointer is, and the page stays there, wherever the caret.
#[gtktest::test]
fn a_paste_away_from_the_caret_leaves_the_page() {
    let _teardown = crate::window::testkit::Teardown::new();
    let list = vec!["1. item"; 2000].join("\n");
    let (_window, tab) = window_editing("pasteaway", &list);
    let (buf, view) = (&tab.editor_buf, &tab.editor);
    buf.place_cursor(&buf.start_iter());
    let place = buf.create_mark(None, &buf.iter_at_line(1000).unwrap(), true);
    keep_in_place(&place);
    crate::window::panescroll::editor_to_mark(
        &tab,
        &place,
        crate::window::panescroll::Placement::MIDDLE,
    );
    let before = rests_at(view, &place);
    let (from, source) = editor("1. new|\n");
    let other = gtk::Window::new();
    other.set_child(Some(&source));
    other.present();
    until(Clock::Frame, "the other window to map", || {
        source.is_mapped()
    });
    from.select_range(&from.start_iter(), &from.end_iter());
    until(Clock::Idle, "the selection to be offered", || {
        view.primary_clipboard()
            .formats()
            .contains_type(glib::Type::STRING)
    });
    let line = view.iter_location(&buf.iter_at_line(1001).unwrap());
    let y = line.y() + line.height() / 2;
    let (x, y) = view.buffer_to_window_coords(gtk::TextWindowType::Widget, line.x(), y);
    middle_click(view).emit_by_name::<()>("pressed", &[&1i32, &f64::from(x), &f64::from(y)]);
    until(Clock::Idle, "the paste to land", || {
        text_of(buf).contains("new")
    });
    assert!(text_of(buf).ends_with("\n2001. item"));
    assert!((rests_at(view, &place) - before).abs() <= 2);
}

/// A window editing 2,000 items all numbered 1, so that any edit rewrites those above the
/// page, with item 1000, which is `line_1000`, in the middle of it and the caret there.
fn long_list_at(
    id: &str,
    line_1000: &str,
) -> (gtk::ApplicationWindow, Rc<crate::winstate::TabState>) {
    let mut list = vec!["1. item"; 2000];
    list[1000] = line_1000;
    let (window, tab) = window_editing(id, &list.join("\n"));
    let there = tab.editor_buf.iter_at_line(1000).unwrap();
    tab.editor_buf.place_cursor(&there);
    crate::window::panescroll::editor_to_mark(
        &tab,
        &tab.editor_buf.get_insert(),
        crate::window::panescroll::Placement::MIDDLE,
    );
    rests_at(&tab.editor, &tab.editor_buf.get_insert());
    (window, tab)
}

/// The caret comes back to the page from wherever above it a paste, Cut or Delete was made.
#[gtktest::test]
fn an_edit_above_the_page_shows_the_caret() {
    let _teardown = crate::window::testkit::Teardown::new();
    for edit in ["paste", "cut", "delete"] {
        let (_window, tab) = long_list_at(&format!("above{edit}"), "1. item");
        let (buf, view) = (&tab.editor_buf, &tab.editor);
        let line = |line: i32| buf.iter_at_line(line).unwrap();
        buf.select_range(&line(500), &line(503));
        let lines = match edit {
            "paste" => {
                buf.place_cursor(&line(500));
                crate::clipboard::set_text(&view.clipboard(), "1. new\n1. new\n");
                view.emit_paste_clipboard();
                2002
            }
            "cut" => {
                view.emit_cut_clipboard();
                1997
            }
            _ => {
                view.emit_delete_from_cursor(gtk::DeleteType::Chars, 1);
                1997
            }
        };
        until(Clock::Idle, "the edit to be made", || {
            text_of(buf).ends_with(&format!("\n{lines}. item"))
        });
        rests_at(view, &buf.get_insert());
    }
}

/// Enter in an item that the top of the page cuts leaves the page where it is, for the
/// caret is on it already.
#[gtktest::test]
fn enter_in_an_item_cut_by_the_top_of_the_page_keeps_the_page() {
    let _teardown = crate::window::testkit::Teardown::new();
    for (words, back, id) in [
        (400, 400, "cutmiddle"),
        (400, 0, "cutend"),
        (6000, 9000, "cuttall"),
    ] {
        let long = format!("1. {}end", "word ".repeat(words));
        let (_window, tab) = long_list_at(id, &long);
        let (buf, view) = (&tab.editor_buf, &tab.editor);
        let adjustment = view.vadjustment().expect("scrolls");
        let row = view.iter_location(&buf.iter_at_line(999).unwrap()).height();
        // Two rows and a half of it above the page.
        let top = view.iter_location(&buf.iter_at_line(1000).unwrap()).y();
        crate::saferizer::scrollpos::jump(
            &adjustment,
            f64::from(top + row * 5 / 2) + adjustment.value() - f64::from(view.visible_rect().y()),
        );
        let mut caret = buf.iter_at_line(1000).unwrap();
        caret.forward_to_line_end();
        caret.backward_chars(back);
        if words > 1000 {
            // In what the page shows of it.
            let shown = view.visible_rect();
            caret = view
                .iter_at_location(shown.x() + 60, shown.y() + shown.height() / 2)
                .expect("text there");
        }
        buf.place_cursor(&caret);
        let mark = buf.create_mark(None, &caret, true);
        keep_in_place(&mark);
        let before = rests_at(view, &mark);
        press(view, gdk::Key::Return);
        assert!(text_of(buf).ends_with("\n2001. item"));
        let after = rests_at(view, &mark);
        assert!((after - before).abs() <= 1, "{id}: {before}, then {after}");
        rests_at(view, &buf.get_insert());
    }
}

/// So does Enter further down, when that item is one row, half of it cut.
#[gtktest::test]
fn enter_below_a_cut_row_keeps_the_page() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (_window, tab) = long_list_at("cutrow", "1. item");
    let (buf, view) = (&tab.editor_buf, &tab.editor);
    let mut caret = buf.iter_at_line(1000).unwrap();
    caret.forward_to_line_end();
    buf.place_cursor(&caret);
    let mark = buf.create_mark(None, &caret, true);
    keep_in_place(&mark);
    let adjustment = view.vadjustment().expect("scrolls");
    let (page, row) = (view.visible_rect().y(), view.iter_location(&caret).height());
    let half = row / 2 - page.rem_euclid(row);
    crate::saferizer::scrollpos::jump(&adjustment, adjustment.value() + f64::from(half));
    let before = rests_at(view, &mark);
    press(view, gdk::Key::Return);
    assert!(text_of(buf).ends_with("\n2001. item"));
    let after = rests_at(view, &mark);
    assert!((after - before).abs() <= 1, "{before}, then {after}");
}

/// And Enter in the rows of it above the page brings the page to the caret.
#[gtktest::test]
fn enter_just_above_the_page_shows_the_caret() {
    let _teardown = crate::window::testkit::Teardown::new();
    for column in [8, 200] {
        let long = format!("1. {}end", "word ".repeat(400));
        let (_window, tab) = long_list_at(&format!("justabove{column}"), &long);
        let (buf, view) = (&tab.editor_buf, &tab.editor);
        let caret = buf.iter_at_line_offset(1000, column).unwrap();
        buf.place_cursor(&caret);
        let row = view.iter_location(&caret);
        let adjustment = view.vadjustment().expect("scrolls");
        let down = f64::from(row.y() + row.height() * 5 / 2 - view.visible_rect().y());
        crate::saferizer::scrollpos::jump(&adjustment, adjustment.value() + down);
        assert!(view.visible_rect().y() > row.y() + row.height());
        press(view, gdk::Key::Return);
        assert!(text_of(buf).ends_with("\n2001. item"));
        rests_at(view, &buf.get_insert());
    }
}

/// Scroll `tab`'s editor so that `down` pixels of the row at `at` are above the page.
fn cut_row(tab: &crate::winstate::TabState, at: &gtk::TextIter, down: i32) {
    let view = &tab.editor;
    let adjustment = view.vadjustment().expect("scrolls");
    let by = view.iter_location(at).y() + down - view.visible_rect().y();
    crate::saferizer::scrollpos::jump(&adjustment, adjustment.value() + f64::from(by));
}

/// `item` 400 times in `tab`'s editor, all numbered 1 and `apart` from each other, the
/// caret at the end of line 200 and the page resting there.
fn show_line_200(tab: &Rc<crate::winstate::TabState>, item: &str, apart: &str) {
    let (buf, view) = (&tab.editor_buf, &tab.editor);
    buf.set_text(&vec![item; 400].join(apart));
    let mut caret = buf.iter_at_line(200).unwrap();
    caret.forward_to_line_end();
    buf.place_cursor(&caret);
    let measured = Rc::new(Cell::new(false));
    let is_measured = Rc::clone(&measured);
    crate::farscroll::after_line_heights_validated(view.upcast_ref(), move |_| {
        is_measured.set(true);
    });
    until(Clock::Frame, "the text to be measured", || measured.get());
    crate::window::panescroll::editor_to_mark(
        tab,
        &buf.get_insert(),
        crate::window::panescroll::Placement::MIDDLE,
    );
    rests_at(view, &buf.get_insert());
}

/// The page keeps still whatever the item at its top is: in a quotation, further in than it
/// need be, wrapped, or the blank line between two.
#[gtktest::test]
fn the_page_keeps_still_under_any_line() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (_window, tab) = window_editing("still", "");
    let (buf, view) = (&tab.editor_buf, &tab.editor);
    let wrapped = format!("1. item {}", "word ".repeat(100));
    for indent in ["", "> ", "   "] {
        for (item, apart, top) in [
            ("1. item", "\n", 197),
            ("1. item", "\n\n", 197),
            (&wrapped, "\n", 199),
        ] {
            let row = view.iter_location(&buf.start_iter()).height();
            // Half of a row, which leaves the next at the top; none; and a row besides.
            let cuts = match (item == wrapped, apart) {
                (true, _) => &[3][..],
                (_, "\n") => &[1],
                _ => &[0, 1],
            };
            for cut in cuts.iter().map(|halves| halves * row / 2) {
                let apart = apart.replace("\n\n", &format!("\n{}\n", indent.trim_end()));
                show_line_200(&tab, &format!("{indent}{item}"), &apart);
                cut_row(&tab, &buf.iter_at_line(top).unwrap(), cut);
                let caret = buf.iter_at_mark(&buf.get_insert());
                let mark = buf.create_mark(None, &caret, true);
                keep_in_place(&mark);
                let before = rests_at(view, &mark);
                press(view, gdk::Key::Return);
                let after = rests_at(view, &mark);
                assert!(
                    (after - before).abs() <= 1,
                    "{indent:?}{item:.9} {apart:?}, {cut}: {before}, then {after}"
                );
                buf.delete_mark(&mark);
            }
        }
    }
}

/// The caret is on the page as a whole when Enter puts it just past the bottom edge, or
/// half over it, whatever the top edge cuts and however the lines between are wrapped.
#[gtktest::test]
fn the_caret_is_never_cut_by_the_bottom_of_the_page() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (_window, tab) = window_editing("bottom", "");
    let (buf, view) = (&tab.editor_buf, &tab.editor);
    let row = view.iter_location(&buf.start_iter()).height();
    for words in [0, 40] {
        let item = format!("1. item {}", "word ".repeat(words));
        for cut in [1, row / 3, row * 2 / 3, row - 1] {
            // The last line that starts on the page, or the one before it.
            for up in 0..2 {
                show_line_200(&tab, &item, "\n");
                cut_row(&tab, &buf.iter_at_line(195).unwrap(), cut);
                let page = view.visible_rect();
                let (mut caret, _) = view.line_at_y(page.y() + page.height() - 1);
                caret.backward_lines(up);
                caret.forward_to_line_end();
                buf.place_cursor(&caret);
                press(view, gdk::Key::Return);
                rests_at(view, &buf.get_insert());
                let page = view.visible_rect();
                let caret = view.iter_location(&buf.iter_at_mark(&buf.get_insert()));
                let above = caret.y() - page.y();
                let below = page.y() + page.height() - caret.y() - caret.height();
                assert!(
                    above >= 0 && below >= 0,
                    "{words} words, {cut}, {up}: {above} and {below} left"
                );
            }
        }
    }
}
