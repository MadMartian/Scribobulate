//! The renumbering in an editor, one test for each way a list is edited.

use super::*;
use crate::saferizer::owned_mark::OwnedMark;
use crate::testpump::{until, Clock};
use gtk::DeleteType;

mod page;

/// The editor the application builds, holding `marked` with what stands between two `|`
/// selected, or the caret at one.
fn editor(marked: &str) -> (sourceview::Buffer, sourceview::View) {
    let (buf, view) = crate::window::build_tab_editor(&marked.replace('|', ""));
    select(&buf, marked);
    (buf, view)
}

fn select(buf: &sourceview::Buffer, marked: &str) {
    let mut at = (marked.match_indices('|').enumerate())
        .map(|(marks, (byte, _))| (marked[..byte].chars().count() - marks) as i32);
    let start = at.next().expect("a caret");
    let end = at.next().unwrap_or(start);
    buf.select_range(&buf.iter_at_offset(end), &buf.iter_at_offset(start));
}

/// The text with `|` at the caret, and at the other end of a selection.
fn shown(buf: &sourceview::Buffer) -> String {
    let mut text: Vec<char> = BufferText::of(buf).into_string().chars().collect();
    let mut ends = vec![buf.iter_at_mark(&buf.get_insert()).offset()];
    if let Some((start, end)) = buf.selection_bounds() {
        ends = vec![start.offset(), end.offset()];
    }
    for at in ends.into_iter().rev() {
        text.insert(at as usize, '|');
    }
    text.into_iter().collect()
}

fn text_of(buf: &sourceview::Buffer) -> String {
    BufferText::of(buf).into_string()
}

fn press(view: &sourceview::View, key: gdk::Key) {
    press_with(view, key, gdk::ModifierType::empty());
}

fn press_with(view: &sourceview::View, key: gdk::Key, state: gdk::ModifierType) {
    let controllers = view.observe_controllers();
    let taken = (0..controllers.n_items())
        .filter_map(|i| {
            controllers
                .item(i)
                .and_downcast::<gtk::EventControllerKey>()
        })
        .filter(|keys| keys.propagation_phase() == gtk::PropagationPhase::Capture)
        .any(|keys| keys.emit_by_name::<bool>("key-pressed", &[&key, &0u32, &state]));
    assert!(taken, "a key nobody took");
}

/// What the edit just made left is `want`; one Undo takes all of it back, caret and
/// selection included, and one Redo brings it again.
#[track_caller]
fn made_in_one_step(buf: &sourceview::Buffer, before: &str, want: &str) {
    assert_eq!(shown(buf), want);
    buf.undo();
    assert_eq!(shown(buf), before, "one Undo restores all of it");
    buf.redo();
    assert_eq!(text_of(buf), want.replace('|', ""), "Redo mirrors it");
}

/// TDD 10.29. The first case is the reported one.
#[gtktest::test]
fn enter_moves_the_items_after_the_new_one_on() {
    let _teardown = crate::window::testkit::Teardown::new();
    for (before, want) in [
        ("1. a|\n2. b\n3. c", "1. a\n2. |\n3. b\n4. c"),
        ("1. a|\n   1. x\n2. b", "1. a\n2. |\n   1. x\n3. b"),
        (
            "> 1. a\n>    1. x|\n>    2. y",
            "> 1. a\n>    1. x\n>    2. |\n>    3. y",
        ),
        ("1. a\n2. |\n3. c", "1. a\n|\n2. c"),
        ("1. a\r\n2. b|\r\n3. c", "1. a\r\n2. b\n3. |\r\n4. c"),
        // The new item and the last are both a digit wider, and so is what is in them.
        (
            "9. a|\n   - x\n10. b\n    - y",
            "9. a\n10. |\n    - x\n11. b\n    - y",
        ),
        (
            "99. a|\n100. b\n     - y",
            "99. a\n100. |\n101. b\n     - y",
        ),
        ("8. a|\n9. b\n   - y", "8. a\n9. |\n10. b\n    - y"),
        // Above the caret as well.
        ("1. a\n1. b|\n1. c", "1. a\n2. b\n3. |\n4. c"),
    ] {
        let (buf, view) = editor(before);
        press(&view, gdk::Key::Return);
        made_in_one_step(&buf, before, want);
    }
    let (buf, view) = editor("1. a|\n2. b\n3. c");
    press(&view, gdk::Key::Return);
    buf.undo();
    buf.redo();
    assert_eq!(shown(&buf), "1. a\n2. |\n3. b\n4. c", "and the caret");
}

/// TDD 10.30, by every route that deletes a selection.
#[gtktest::test]
fn deleting_items_closes_the_gap() {
    let _teardown = crate::window::testkit::Teardown::new();
    for (before, want) in [
        ("1. a\n|2. b\n|3. c", "1. a\n|2. c"),
        ("1. a|\n2. b|\n3. c", "1. a|\n2. c"),
        ("|1. a\n|2. b\n3. c", "|1. b\n2. c"),
        ("1. a\n|   1. x\n|   2. y\n2. b", "1. a\n|   1. y\n2. b"),
        ("9. a\n|10. b\n|11. c\n    - x", "9. a\n|10. c\n    - x"),
        ("1. a\n|2. b\n|10. c\n    - x", "1. a\n|2. c\n   - x"),
    ] {
        let ways: [fn(&sourceview::View); 3] = [
            |view| view.emit_backspace(),
            |view| view.emit_delete_from_cursor(DeleteType::Chars, 1),
            |view| view.emit_cut_clipboard(),
        ];
        for delete in ways {
            let (buf, view) = editor(before);
            delete(&view);
            made_in_one_step(&buf, before, want);
        }
    }
}

/// TDD 10.30: an item taken apart a character at a time is gone when its line is, and
/// not before (TDD 10.31).
#[gtktest::test]
fn an_item_backspaced_away_closes_the_gap_when_its_line_goes() {
    let _teardown = crate::window::testkit::Teardown::new();
    for (before, taken_apart, want) in [
        ("1. a\n2. b|\n3. c", "1. a\n|\n3. c", "1. a|\n2. c"),
        (
            "1. a\n   1. x\n   2. |\n   3. z",
            "1. a\n   1. x\n|\n   3. z",
            "1. a\n   1. x|\n   2. z",
        ),
        ("1. a\n2. |b\n3. c", "1. a\n|b\n3. c", "1. a|b\n2. c"),
    ] {
        let (buf, view) = editor(before);
        while shown(&buf) != taken_apart {
            assert!(shown(&buf).contains("\n3. ") || shown(&buf).contains("\n   3. "));
            view.emit_backspace();
        }
        view.emit_backspace();
        made_in_one_step(&buf, taken_apart, want);
    }
    // By Delete, from the front.
    let (buf, view) = editor("1. a\n|2. b\n3. c");
    for _ in 0..5 {
        view.emit_delete_from_cursor(DeleteType::Chars, 1);
    }
    assert_eq!(shown(&buf), "1. a\n|2. c");
}

/// Text as the input method hands it to the view, from a key or by itself.
fn commit(view: &sourceview::View, text: &str) {
    let context = input_method(view).expect("the editor's input method");
    context.emit_by_name::<()>("commit", &[&text]);
}

/// TDD 10.30: typing over items deletes them.
#[gtktest::test]
fn typing_over_items_closes_the_gap() {
    let _teardown = crate::window::testkit::Teardown::new();
    for (before, text, want) in [
        ("1. a\n|2. b\n3|. c\n4. d", "x", "1. a\nx|. c\n2. d"),
        ("1. a|\n2. b\n3. c|\n4. d", "é", "1. aé|\n2. d"),
        ("1. |a\n2. b\n3. |c\n4. d", "x", "1. x|c\n2. d"),
        // What was item 3 is text now, not an item to number.
        ("1. a\n|2. b\n|3. c\n4. d", "x", "1. a\nx|3. c\n2. d"),
        (
            "> 1. a|\n>    1. x\n> 2. b|\n> 3. c",
            "x",
            "> 1. ax|\n> 2. c",
        ),
        (
            "9. a|\n10. b|\n11. c\n    - y",
            "x",
            "9. ax|\n10. c\n    - y",
        ),
        // Two lists run together.
        ("1. a|\n# H|\n1. b\n2. c", "x", "1. ax|\n2. b\n3. c"),
        // Nothing to renumber.
        ("a|\nb|\n1. c", "x", "ax|\n1. c"),
    ] {
        let (buf, view) = editor(before);
        commit(&view, text);
        made_in_one_step(&buf, before, want);
        // The next character is typing like any other, and its own step.
        buf.undo();
        commit(&view, text);
        let steps = text_of(&buf);
        commit(&view, "y ");
        buf.undo();
        assert_eq!(text_of(&buf), steps);
    }
    // Straight after a Redo, and in overwrite mode.
    let (buf, view) = editor("1. a|q\n2. b\n3. c\n4. d");
    press(&view, gdk::Key::Return);
    buf.undo();
    buf.redo();
    view.set_overwrite(true);
    let before = "1. a\n2. q\n|3. b\n4. |c\n5. d";
    select(&buf, before);
    commit(&view, "x");
    made_in_one_step(&buf, before, "1. a\n2. q\nx|c\n3. d");
    buf.undo();
    buf.undo();
    assert_eq!(text_of(&buf), "1. aq\n2. b\n3. c\n4. d", "the redone step");
    // A line break typed over items, without the list's own continuation.
    let before = "1. a|\n2. b\n|3. c\n4. d";
    let (buf, view) = editor(before);
    press_with(&view, gdk::Key::Return, gdk::ModifierType::SHIFT_MASK);
    made_in_one_step(&buf, before, "1. a\n|2. c\n3. d");
}

/// Typing that takes no line away opens nothing of ours and changes no number.
#[gtktest::test]
fn typing_inside_a_line_never_renumbers() {
    let _teardown = crate::window::testkit::Teardown::new();
    for (before, want) in [
        ("1. a\n5. b|\n9. c", "1. a\n5. bx|\n9. c"),
        ("1. a\n|5. b|\n9. c", "1. a\nx|\n9. c"),
        ("1. a\n\n|t|\n\n1. b", "1. a\n\nx|\n\n1. b"),
    ] {
        let (buf, view) = editor(before);
        let opened = Rc::new(Cell::new(0));
        buf.connect_end_user_action(glib::clone!(
            #[strong]
            opened,
            move |_| opened.set(opened.get() + 1)
        ));
        commit(&view, "x");
        assert_eq!(shown(&buf), want);
        assert!(opened.get() <= 2, "GTK's own user actions only");
    }
}

/// TDD 10.30: what parted two lists goes, at once or a character at a time.
#[gtktest::test]
fn lists_that_run_together_count_on() {
    let _teardown = crate::window::testkit::Teardown::new();
    for (before, want) in [
        ("1. a\n\n|text\n\n|1. b\n2. c", "1. a\n\n|2. b\n3. c"),
        ("1. a\n|# H\n|1. b\n2. c", "1. a\n|2. b\n3. c"),
        ("1. a\n\n|text\n\n|1) b", "1. a\n\n|1) b"),
    ] {
        let (buf, view) = editor(before);
        view.emit_backspace();
        made_in_one_step(&buf, before, want);
    }
    let (buf, view) = editor("1. a\n# H|\n1. b");
    for _ in 0..3 {
        view.emit_backspace();
    }
    assert_eq!(shown(&buf), "1. a\n|\n1. b", "its line is still there");
    view.emit_backspace();
    made_in_one_step(&buf, "1. a\n|\n1. b", "1. a|\n2. b");
    for (key, before, want) in [
        (gdk::Key::Return, "1. a\n- |\n1. b", "1. a\n|\n2. b"),
        (gdk::Key::Tab, "1. a\n- b|\n1. c", "1. a\n   - b|\n2. c"),
    ] {
        let (buf, view) = editor(before);
        press(&view, key);
        made_in_one_step(&buf, before, want);
    }
}

/// TDD 10.31: what is not an item coming or going changes no number.
#[gtktest::test]
fn nothing_else_renumbers() {
    let _teardown = crate::window::testkit::Teardown::new();
    // A number edited by hand.
    let (buf, view) = editor("1. a\n2|. b\n3. c");
    view.emit_backspace();
    buf.insert_at_cursor("7");
    assert_eq!(shown(&buf), "1. a\n7|. b\n3. c");
    // A line that is taken apart, then typed on, is a line of its own.
    let (buf, view) = editor("1. a\n2. |\n3. c");
    for _ in 0..3 {
        view.emit_backspace();
    }
    buf.insert_at_cursor("x");
    view.emit_backspace();
    view.emit_backspace();
    assert_eq!(shown(&buf), "1. a|\n3. c");
    // An edit nobody made at the keyboard, a reload among them.
    let (buf, _view) = editor("1. a\n|2. b\n|3. c");
    buf.delete_selection(false, true);
    assert_eq!(text_of(&buf), "1. a\n3. c");
    buf.set_text("1. a\n3. c\n9. d");
    assert_eq!(text_of(&buf), "1. a\n3. c\n9. d");
    // Text of a code block, whose fence opens far above it.
    let code = "```\ntext\n\nmore\n\n1. a\n|2. b\n|3. c\n```";
    let (buf, view) = editor(code);
    view.emit_backspace();
    assert_eq!(text_of(&buf), "```\ntext\n\nmore\n\n1. a\n3. c\n```");
    // The same after such a block has closed.
    let (buf, view) = editor("```\nx\n\n```\n1. a\n|2. b\n|3. c");
    view.emit_backspace();
    assert_eq!(text_of(&buf), "```\nx\n\n```\n1. a\n2. c");
}

/// A Backspace at the start of the document must not cost the reader their Redo, and
/// one after a Redo is a step of its own.
#[gtktest::test]
fn a_deletion_keeps_the_history_it_should() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (buf, view) = editor("1. a|");
    buf.insert_at_cursor("b");
    buf.undo();
    buf.place_cursor(&buf.start_iter());
    view.emit_backspace();
    assert!(buf.can_redo());

    let (buf, view) = editor("1. a|\n2. b\n3. c");
    press(&view, gdk::Key::Return);
    buf.undo();
    buf.redo();
    select(&buf, "1. a\n2. \n|3. b\n|4. c");
    view.emit_backspace();
    made_in_one_step(&buf, "1. a\n2. \n|3. b\n|4. c", "1. a\n2. \n|3. c");
    buf.undo();
    buf.undo();
    assert_eq!(text_of(&buf), "1. a\n2. b\n3. c");
}

/// TDD 10.29 by Tab and Shift+Tab, and by the commands, which share it.
#[gtktest::test]
fn moving_an_item_between_levels_renumbers_both() {
    let _teardown = crate::window::testkit::Teardown::new();
    for (key, before, want) in [
        (gdk::Key::Tab, "1. a\n2. b|\n3. c", "1. a\n   1. b|\n2. c"),
        (
            gdk::Key::Tab,
            "1. a\n   1. x\n2. b|\n3. c",
            "1. a\n   1. x\n   2. b|\n2. c",
        ),
        (
            gdk::Key::ISO_Left_Tab,
            "1. a\n   1. x|\n   2. y\n2. b",
            "1. a\n2. x|\n   1. y\n3. b",
        ),
        (
            gdk::Key::ISO_Left_Tab,
            "> 1. a\n>    1. |x\n>    2. y|\n> 2. b",
            "> 1. a\n> 2. |x\n> 3. y|\n> 4. b",
        ),
        // Numbers above the moved item grow a digit too, and the caret goes along.
        (gdk::Key::Tab, "9. a\n9. b\n9. c|", "9. a\n10. b\n    1. c|"),
    ] {
        let (buf, view) = editor(before);
        press(&view, key);
        made_in_one_step(&buf, before, want);
    }
}

/// TDD 10.32, from this application's own Cut, a plain-text clipboard, and middle click.
#[gtktest::test]
fn pasted_items_take_their_place() {
    let _teardown = crate::window::testkit::Teardown::new();
    for (before, cut, to, want) in [
        // Up, down, and with what is nested in it.
        (
            "1. a\n2. b\n|3. c\n|",
            "1. a\n2. b\n",
            "1. a\n|2. b\n",
            "1. a\n2. c\n|3. b\n",
        ),
        (
            "|1. a\n|2. b\n3. c\n",
            "1. b\n2. c\n",
            "1. b\n2. c\n|",
            "1. b\n2. c\n3. a\n|",
        ),
        (
            "1. a\n|2. b\n   1. x\n   2. y\n3. c\n|4. d\n",
            "1. a\n2. d\n",
            "|1. a\n2. d\n",
            "1. b\n   1. x\n   2. y\n2. c\n|3. a\n4. d\n",
        ),
    ] {
        let (buf, view) = editor(before);
        let window = gtk::Window::new();
        window.set_child(Some(&view));
        window.present();
        until(Clock::Idle, "the window to map", || window.is_mapped());
        view.emit_cut_clipboard();
        assert_eq!(text_of(&buf), cut);
        select(&buf, to);
        view.emit_paste_clipboard();
        until(Clock::Idle, "the paste to land", || text_of(&buf) != cut);
        made_in_one_step(&buf, to, want);
    }
}

/// TDD 10.27 and 10.32: the paste of anything else is what it was, and one over a
/// selection renumbers what it takes items from.
#[gtktest::test]
fn other_pastes_land_as_they_are() {
    let _teardown = crate::window::testkit::Teardown::new();
    for (before, pasted, want) in [
        ("1. a|\n2. b", " 3. c", "1. a 3. c|\n2. b"),
        ("1. a\n|2. b", "x\n7. y", "1. a\nx\n7. y|2. b"),
        (
            "1. a\n\npara\n\n|",
            "3. c\n5. d\n",
            "1. a\n\npara\n\n3. c\n5. d\n|",
        ),
        ("1. a |x\n2. b\n3. |c\n4. d", "y", "1. a y|c\n2. d"),
    ] {
        let (buf, view) = editor(before);
        crate::clipboard::set_text(&view.clipboard(), pasted);
        let was = text_of(&buf);
        view.emit_paste_clipboard();
        until(Clock::Idle, "the paste to land", || text_of(&buf) != was);
        made_in_one_step(&buf, before, want);
    }
}

/// How many times a handler that comes last on `delete-range` or `insert-text`, as
/// GtkSourceView's search does, is handed a place that an earlier one made invalid.
fn count_dead_places(buf: &gtk::TextBuffer) -> Rc<Cell<u32>> {
    let dead = Rc::new(Cell::new(0));
    let expected = Rc::new(RefCell::new(Vec::new()));
    buf.connect_delete_range(glib::clone!(
        #[strong]
        expected,
        move |_, start, _| expected.borrow_mut().push(start.offset())
    ));
    buf.connect_insert_text(glib::clone!(
        #[strong]
        expected,
        move |_, at, text| {
            let after = at.offset() + text.chars().count() as i32;
            expected.borrow_mut().push(after);
        }
    ));
    let check = glib::clone!(
        #[strong]
        dead,
        move |place: &gtk::TextIter| {
            // An invalid place is at 0, whatever it was.
            if expected.borrow_mut().pop() != Some(place.offset()) {
                dead.set(dead.get() + 1);
            }
        }
    );
    let check = Rc::new(check);
    buf.connect_closure(
        "delete-range",
        true,
        glib::closure_local!(
            #[strong]
            check,
            move |_: gtk::TextBuffer, start: gtk::TextIter, _: gtk::TextIter| check(&start)
        ),
    );
    buf.connect_closure(
        "insert-text",
        true,
        glib::closure_local!(
            move |_: gtk::TextBuffer, at: gtk::TextIter, _: &str, _: i32| check(&at)
        ),
    );
    dead
}

#[gtktest::test]
fn no_edit_is_made_inside_another_ones_announcement() {
    let _teardown = crate::window::testkit::Teardown::new();
    let before = "1. a\n|2. b\n|3. c\n4. d";
    let ways: [fn(&sourceview::View); 7] = [
        |view| view.emit_backspace(),
        |view| view.emit_delete_from_cursor(DeleteType::Chars, 1),
        |view| view.emit_cut_clipboard(),
        |view| commit(view, "x\n"),
        |view| press(view, gdk::Key::Return),
        |view| press_with(view, gdk::Key::Return, gdk::ModifierType::SHIFT_MASK),
        |view| {
            let buf = view.buffer();
            let (start, end) = buf.selection_bounds().expect("a selection");
            paste_counted(
                view.upcast_ref(),
                start.offset()..end.offset(),
                "x\n",
                Shows::Caret,
            );
        },
    ];
    for (i, way) in ways.into_iter().enumerate() {
        let (buf, view) = editor(before);
        let dead = count_dead_places(buf.upcast_ref());
        way(&view);
        assert!(!text_of(&buf).contains("4. d"), "way {i} renumbers");
        assert_eq!(dead.get(), 0, "way {i}");
    }
    // The count does see such an edit.
    let (buf, _view) = editor("one |two|");
    let once = Cell::new(false);
    buf.connect_closure(
        "delete-range",
        true,
        glib::closure_local!(
            move |buf: gtk::TextBuffer, _: gtk::TextIter, _: gtk::TextIter| {
                if !once.replace(true) {
                    buf.insert(&mut buf.start_iter(), "x");
                }
            }
        ),
    );
    let dead = count_dead_places(buf.upcast_ref());
    buf.delete_selection(true, true);
    assert_eq!(dead.get(), 1);
}

/// TDD 10.31: what stands in a code or HTML block is text, and what stands below one is
/// a list like any other. The first case is the reported one.
#[gtktest::test]
fn blocks_above_a_list_do_not_hide_it() {
    let _teardown = crate::window::testkit::Teardown::new();
    let blocks = [
        "Steps:\n\n```sh\nmake\n```\n\n",
        "```sh\nmake\n```\n",
        "```\nmake\n\nmore\n\n```\n\n",
        "```\n1. x\n\ntext\n\n9. y\n```\n",
        "~~~~\nmake\n\n```\n~~~\nmore\n~~~~\n\n",
        "    make\n\n    more\n\n",
        "- item\n\n  ```\n  make\n\n  more\n  ```\n\n",
        "> ```\n> make\n>\n> more\n> ```\n\n",
        "para\n\n```\none\n```\n\n```\ntwo\n\nthree\n```\n",
        "<!-- note\n\nmore\n\n-->\n\n",
        "<pre>\nmake\n\nmore\n</pre>\n\n",
        "\u{e9}\u{e9}\n\n```\n\u{e9}\n\n\u{e9}\n```\n",
    ];
    for above in blocks {
        let (buf, view) = editor(&format!("{above}1. a|\n2. b\n3. c"));
        press(&view, gdk::Key::Return);
        assert_eq!(shown(&buf), format!("{above}1. a\n2. |\n3. b\n4. c"));
        let (buf, view) = editor(&format!("{above}|1. a\n|2. b\n3. c"));
        view.emit_backspace();
        assert_eq!(text_of(&buf), format!("{above}1. b\n2. c"));
    }
    // In the same quotation as the code, and in the same item.
    for (above, before) in [
        ("> ```\n> make\n>\n> more\n> ```\n", "> "),
        ("- item\n\n  ```\n  make\n\n  more\n  ```\n\n", "  "),
    ] {
        let list = format!("{above}{before}1. a|\n{before}2. b");
        let (buf, view) = editor(&list);
        press(&view, gdk::Key::Return);
        let want = format!("{above}{before}1. a\n{before}2. |\n{before}3. b");
        assert_eq!(shown(&buf), want);
    }
}

#[gtktest::test]
fn the_text_of_a_block_is_never_numbered() {
    let _teardown = crate::window::testkit::Teardown::new();
    let list = "1. a\n|2. b\n|3. c\n4. d";
    for (open, close) in [
        ("```\n", "\n```\n"),
        ("```\ntext\n\nmore\n\n", "\n\ntext\n```\n"),
        ("~~~\ntext\n\n```\n\n", "\n~~~\n"),
        ("- x\n\n<!-- note\n\nmore\n\n", "\n\n-->\n"),
        ("<!-- note\n", "\n-->\n"),
        ("<pre>\nmake\n\nmore\n\n", "\n</pre>\n"),
        // One that a blank line ends, and what is no heading in it.
        ("<div>\n# x\n", "\n</div>\n"),
        ("<script>\nx\n\ny\n\n", "\n</script>\n"),
        // Never closed.
        ("```\ntext\n\n", ""),
    ] {
        let (buf, view) = editor(&format!("{open}{list}{close}"));
        view.emit_backspace();
        assert_eq!(text_of(&buf), format!("{open}1. a\n3. c\n4. d{close}"));
    }
}

/// TDD 10.29: an item indented further than it need be, a character taken from no line
/// but the numbers', and the caret back where it was.
#[gtktest::test]
fn wide_indentation_survives() {
    let _teardown = crate::window::testkit::Teardown::new();
    for (before, want) in [
        (
            "1. a\n    1. x|\n    2. y\n2. b",
            "1. a\n    1. x\n    2. |\n    3. y\n2. b",
        ),
        (" 1. a|\n 2. b", " 1. a\n 2. |\n 3. b"),
        (
            "1. a\n\t1. x|\n\t2. y\n2. b",
            "1. a\n\t1. x\n\t2. |\n\t3. y\n2. b",
        ),
    ] {
        let (buf, view) = editor(before);
        press(&view, gdk::Key::Return);
        made_in_one_step(&buf, before, want);
    }
}

/// Document-Reference CAM rows 15 and 19: what else is held in the text stays on its
/// characters, through Undo and Redo too.
#[gtktest::test]
fn places_held_in_a_list_stay_on_their_characters() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (buf, view) = editor("1. one|\n2. two\n3. three\n4. four\n5. five\n6. six");
    let text = text_of(&buf);
    let held: Vec<_> = [
        ("two", true),
        ("three", false),
        ("4. four", true),
        ("\n5.", false),
    ]
    .into_iter()
    .map(|(word, left)| {
        let at = text.find(word).unwrap() as i32;
        let mark = buf.create_mark(None, &buf.iter_at_offset(at), left);
        (word, OwnedMark::new(mark))
    })
    .collect();
    let check = |when: &str, renumbered: bool| {
        for (word, mark) in &held {
            let start = buf.iter_at_mark(mark.mark());
            let mut end = start;
            let word = match (*word, renumbered) {
                ("4. four", true) => "5. four",
                ("\n5.", true) => "\n6.",
                (word, _) => word,
            };
            end.forward_chars(word.chars().count() as i32);
            assert_eq!(
                BufferText::of_range(&buf, &start, &end).as_str(),
                word,
                "{when}"
            );
        }
    };
    check("at first", false);
    press(&view, gdk::Key::Return);
    assert!(text_of(&buf).ends_with("7. six"));
    check("after Enter", true);
    buf.undo();
    check("after Undo", false);
    buf.redo();
    check("after Redo", true);
}

/// TDD 31's underlines, which would otherwise be gone until the reader pauses.
#[gtktest::test]
fn misspelled_words_stay_underlined() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (buf, view) = editor("1. a|\n2. wrod\n9. b wrod c\n10. wrod");
    // The one spelling itself marks words with, which is found here by its name.
    let checked = spelling::TabSpelling::default();
    let tag = checked.tag(&buf);
    let words = |text: &str| -> Vec<i32> {
        text.match_indices("wrod")
            .flat_map(|(at, word)| [at as i32, (at + word.len()) as i32])
            .collect()
    };
    for ends in words(&text_of(&buf)).chunks_exact(2) {
        let [start, end] = [ends[0], ends[1]].map(|at| buf.iter_at_offset(at));
        buf.apply_tag(tag, &start, &end);
    }
    press(&view, gdk::Key::Return);
    let text = text_of(&buf);
    assert_eq!(text, "1. a\n2. \n3. wrod\n4. b wrod c\n5. wrod");
    let underlined =
        spelling::underlines_between(buf.upcast_ref(), &buf.start_iter(), &buf.end_iter());
    assert_eq!(underlined, words(&text));
}

/// However long the list, what an edit costs is a few changes to the buffer, not one
/// for each number: every one of them runs all that watches the text.
#[gtktest::test]
fn a_long_list_is_renumbered_in_a_few_edits() {
    let _teardown = crate::window::testkit::Teardown::new();
    let list = |numbers: std::ops::RangeInclusive<usize>| -> String {
        numbers.map(|i| format!("\n{i}. item")).collect()
    };
    let (buf, view) = editor(&format!("1. first|{}", list(2..=3000)));
    let changes = Rc::new(Cell::new(0));
    buf.connect_changed(glib::clone!(
        #[strong]
        changes,
        move |_| changes.set(changes.get() + 1)
    ));
    press(&view, gdk::Key::Return);
    assert_eq!(text_of(&buf), format!("1. first\n2. {}", list(3..=3001)));
    assert!(changes.replace(0) < 10, "Enter");
    buf.undo();
    assert_eq!(text_of(&buf), format!("1. first{}", list(2..=3000)));
    assert!(changes.replace(0) < 10, "Undo");
    buf.redo();
    assert!(changes.replace(0) < 10, "Redo");
}

/// A window editing `text`, and its tab.
fn window_editing(id: &str, text: &str) -> (gtk::ApplicationWindow, Rc<crate::winstate::TabState>) {
    let app = crate::window::testkit::test_app_suffixed(id);
    let window = crate::window::new_window(&app, "t", text, None);
    window.present();
    window.change_action_state("view-mode", &"edit".to_variant());
    let tab = crate::winstate::state(&window).expect("a tab");
    until(Clock::Frame, "the editor to map", || tab.editor.is_mapped());
    (window, tab)
}

/// The lines on screen stay where they are when the ones above them are renumbered too,
/// and Undo comes back to the edit.
#[gtktest::test]
fn the_view_stays_put() {
    let _teardown = crate::window::testkit::Teardown::new();
    // Every number is wrong, so an item anywhere renumbers all of it.
    let list = vec!["1. item"; 2000].join("\n");
    let (window, tab) = window_editing("viewstays", &list);
    let (buf, view) = (&tab.editor_buf, &tab.editor);
    let mut at = buf.iter_at_line(1000).unwrap();
    at.forward_to_line_end();
    buf.place_cursor(&at);
    let y_of_caret = || {
        let at = buf.iter_at_mark(&buf.get_insert());
        let y = view.iter_location(&at).y();
        view.buffer_to_window_coords(gtk::TextWindowType::Widget, 0, y)
            .1
    };
    // On screen, and not moving any more.
    let rested = |what: &str| {
        let last = Cell::new((i32::MIN, 0));
        until(Clock::Frame, what, || {
            let (now, (y, times)) = (y_of_caret(), last.get());
            last.set((now, if now == y { times + 1 } else { 0 }));
            times > 40 && (0..view.height()).contains(&now)
        });
        y_of_caret()
    };
    crate::window::panescroll::editor_to_mark(
        &tab,
        &buf.get_insert(),
        crate::window::panescroll::Placement::MIDDLE,
    );
    let before = rested("the caret to come to the middle");
    let line = view.line_yrange(&buf.iter_at_mark(&buf.get_insert())).1;
    press(view, gdk::Key::Return);
    assert!(text_of(buf).ends_with("2001. item"));
    let after = rested("the view to rest after Enter");
    assert!((after - before - line).abs() <= 2, "{before} to {after}");
    window.lookup_action("undo").expect("Undo").activate(None);
    assert_eq!(text_of(buf), list);
    rested("the caret to be on screen after Undo");
}

/// The editor's own middle click.
fn middle_click(view: &sourceview::View) -> gtk::GestureClick {
    let controllers = view.observe_controllers();
    (0..controllers.n_items())
        .filter_map(|i| controllers.item(i).and_downcast::<gtk::GestureClick>())
        .find(|click| click.button() == gdk::BUTTON_MIDDLE)
        .expect("the editor's own middle click")
}

/// TDD 10.32 by a real middle click, on the gesture the editor has, from the primary
/// selection of another view.
#[gtktest::test]
fn a_middle_click_pastes_items_into_their_place() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (from, source) = editor("7. x|\n");
    let (buf, view) = editor("1. a\n2. b\n3. c|");
    let row = gtk::Box::new(gtk::Orientation::Vertical, 0);
    for view in [&source, &view] {
        view.set_vexpand(true);
        row.append(view);
    }
    let window = gtk::Window::new();
    window.set_default_size(500, 400);
    window.set_child(Some(&row));
    window.present();
    let at_second = || {
        let place = view.iter_location(&buf.iter_at_line(1).unwrap());
        (place.height() > 0).then(|| {
            let (x, y) = (place.x(), place.y() + place.height() / 2);
            view.buffer_to_window_coords(gtk::TextWindowType::Widget, x, y)
        })
    };
    until(Clock::Frame, "the text to be laid out", || {
        view.is_mapped() && view.height() > 50 && at_second().is_some_and(|(_, y)| y > 0)
    });
    source.grab_focus();
    from.select_range(&from.start_iter(), &from.end_iter());
    until(Clock::Idle, "the selection to be offered", || {
        view.primary_clipboard()
            .formats()
            .contains_type(glib::Type::STRING)
            || view
                .primary_clipboard()
                .formats()
                .contain_mime_type("text/plain")
    });
    let click = middle_click(&view);
    let was = text_of(&buf);
    let (x, y) = at_second().unwrap();
    click.emit_by_name::<()>("pressed", &[&1i32, &f64::from(x), &f64::from(y)]);
    until(Clock::Idle, "the paste to land", || text_of(&buf) != was);
    assert_eq!(text_of(&buf), "1. a\n2. x\n3. b\n4. c");
    buf.undo();
    assert_eq!(text_of(&buf), was, "one Undo takes it back");
}

/// TDD 10.30 by Edit > Delete: the window's own action.
#[gtktest::test]
fn the_delete_command_closes_the_gap() {
    let _teardown = crate::window::testkit::Teardown::new();
    let before = "1. a\n|2. b\n|3. c";
    let (window, tab) = window_editing("deletecommand", &before.replace('|', ""));
    select(&tab.editor_buf, before);
    let delete = window.lookup_action("delete").expect("the Delete command");
    until(Clock::Idle, "Delete to be offered", || delete.is_enabled());
    delete.activate(None);
    made_in_one_step(&tab.editor_buf, before, "1. a\n|2. c");
}

/// Document-Reference CAM rows 15 and 19, for what else in the program holds a place while
/// a list is renumbered: Go To Line's scroll and the glow over the line it went to.
#[gtktest::test]
fn a_line_gone_to_keeps_its_scroll_and_its_glow() {
    let _teardown = crate::window::testkit::Teardown::new();
    let _motion = crate::widgets::spotlight::MotionOverride::set(true);
    let list = "1. one\n2. two\n3. three\n4. four\n5. five";
    let (window, tab) = window_editing("heldplaces", list);
    let (buf, view) = (&tab.editor_buf, &tab.editor);
    until(Clock::Frame, "the editor to be laid out", || {
        view.visible_rect().height() > 0
    });
    super::super::go_to_line(&window);
    let form = crate::window::frontmost_tests::dialog::<gtk::Window>(&window, "Go To Line")
        .expect("the form");
    crate::window::frontmost_tests::confirm_form(&form, &["4"]);
    let gone_to = buf.mark("scrib-go-to-line").expect("the scroll's own mark");
    let line = |line: i32| {
        let start = buf.iter_at_line(line).unwrap();
        let mut end = start;
        end.forward_to_line_end();
        (start.offset(), end.offset())
    };
    let held = |(start, end): (i32, i32)| {
        let mut held = places_held(buf.upcast_ref());
        held.sort_unstable();
        held == [start, start, end]
    };
    assert!(held(line(3)), "the scroll, and both ends of the glow");
    let mut at = buf.iter_at_line(0).unwrap();
    at.forward_to_line_end();
    buf.place_cursor(&at);
    press(view, gdk::Key::Return);
    assert_eq!(
        text_of(buf),
        "1. one\n2. \n3. two\n4. three\n5. four\n6. five"
    );
    assert_eq!(buf.iter_at_mark(&gone_to).offset(), line(4).0);
    assert!(held(line(4)));
}

/// The same for a paste whose text is still on its way: it lands where it was asked for.
#[gtktest::test]
fn a_paste_on_its_way_lands_where_it_was_asked_for() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (buf, view) = editor("1. one\n2. two\n3. three\n4. fo|ur\n5. five");
    let window = gtk::Window::new();
    window.set_child(Some(&view));
    window.present();
    until(Clock::Frame, "the text to be laid out", || {
        view.is_mapped() && view.height() > 50 && view.iter_location(&buf.end_iter()).y() > 0
    });
    let enter_in_first = || {
        let mut at = buf.iter_at_line(0).unwrap();
        at.forward_to_line_end();
        buf.place_cursor(&at);
        press(&view, gdk::Key::Return);
        assert!(!text_of(&buf).contains('X'), "the paste has landed already");
    };
    crate::clipboard::set_text(&view.clipboard(), "X");
    view.emit_paste_clipboard();
    enter_in_first();
    until(Clock::Idle, "the paste to land", || {
        text_of(&buf).contains('X')
    });
    let want = "1. one\n2. \n3. two\n4. three\n5. foXur\n6. five";
    assert_eq!(text_of(&buf), want);

    // By a middle click, while the caret is elsewhere.
    let (from, source) = editor("X|");
    let other = gtk::Window::new();
    other.set_child(Some(&source));
    other.present();
    until(Clock::Frame, "the other window to map", || {
        source.is_mapped()
    });
    buf.set_text("1. one\n2. two\n3. three\n4. four\n5. five");
    from.select_range(&from.start_iter(), &from.end_iter());
    until(Clock::Idle, "the selection to be offered", || {
        view.primary_clipboard()
            .formats()
            .contains_type(glib::Type::STRING)
    });
    let spot = buf.iter_at_offset(text_of(&buf).find("ur").unwrap() as i32);
    let middle_of = |at: &gtk::TextIter| {
        let place = view.iter_location(at);
        let y = place.y() + place.height() / 2;
        view.buffer_to_window_coords(gtk::TextWindowType::Widget, place.x(), y)
    };
    until(Clock::Frame, "the text to be laid out again", || {
        // Where the click would go is where the word is: not while lines have no height.
        let (x, y) = middle_of(&spot);
        let (x, y) = view.window_to_buffer_coords(gtk::TextWindowType::Widget, x, y);
        let hit = view.iter_at_location(x, y);
        let below = view.iter_location(&buf.end_iter()).y();
        hit == Some(spot) && below > view.iter_location(&spot).y()
    });
    let (x, y) = middle_of(&spot);
    middle_click(&view).emit_by_name::<()>("pressed", &[&1i32, &f64::from(x), &f64::from(y)]);
    enter_in_first();
    until(Clock::Idle, "the paste to land", || {
        text_of(&buf).contains('X')
    });
    assert_eq!(text_of(&buf), want);
}

/// Pseudo-random numbers below what is asked for.
fn dice() -> impl FnMut(usize) -> usize {
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    move |below| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    }
}

/// `text` without what a renumbering may change anywhere.
fn but_for_digits(text: &str) -> String {
    let keeps = |c: &char| !(c.is_ascii_digit() || matches!(c, ' ' | '\t'));
    text.chars().filter(keeps).collect()
}

/// Whatever is pasted wherever, it arrives, nothing else but numbers and indentation
/// changes, the caret's place is after it, and one Undo takes it all back.
#[gtktest::test]
fn a_paste_of_anything_arrives() {
    let mut roll = dice();
    let mut texts = vec![("1. a\n2. b\n".to_string(), "\r1.\n1.".to_string(), 10, 10)];
    for _ in 0..1500 {
        let (count, more) = (1 + roll(12), 1 + roll(8));
        let middle = format::odd_text(&mut roll, count).replace('\0', "");
        let text = crate::lineendings::normalize_lone_cr(&format!("1. a\n2. b\n{middle}\n3. c\n"))
            .into_owned();
        let len = text.chars().count();
        let from = roll(len + 1);
        let to = if roll(2) == 0 {
            from
        } else {
            from + roll(len + 1 - from)
        };
        let pasted = format::odd_text(&mut roll, more);
        // GTK lets no caret between the two of a line break, and warns of one there.
        let is_inside = |at: usize| {
            let mut around = text.chars().skip(at.saturating_sub(1));
            at > 0 && around.next() == Some('\r') && around.next() == Some('\n')
        };
        let [from, to] = [from, to].map(|at| at - usize::from(is_inside(at)));
        texts.push((text, pasted, from as i32, to as i32));
    }
    let (mut counted, mut completed) = (0, 0);
    for (text, pasted, from, to) in texts {
        let (buf, view) = editor(&format!("{text}|"));
        let what = format!("{pasted:?} at {from}..{to} of {text:?}");
        let chars = |range: Range<i32>| -> String {
            let chars = text.chars().skip(range.start as usize);
            chars.take(range.len()).collect()
        };
        let after = chars(to..i32::MAX);
        let arrives = pasted.replace('\0', "\u{fffd}");
        let arrives = crate::lineendings::repair_insertion(&arrives, after.starts_with('\n'));
        let asked = format!("{}{arrives}{after}", chars(0..from));

        let caret = paste_counted(view.upcast_ref(), from..to, &pasted, Shows::Caret);
        let done = text_of(&buf);
        assert_eq!(but_for_digits(&done), but_for_digits(&asked), "{what}");
        // To the character, line breaks too: past the one that what was pasted completes.
        let rest: String = done.chars().skip(caret as usize).collect();
        let past = match arrives.ends_with('\r') {
            true => after
                .strip_prefix('\n')
                .expect("the rest of the line break"),
            false => &after,
        };
        assert_eq!(but_for_digits(&rest), but_for_digits(past), "{what}");
        completed += usize::from(arrives.ends_with('\r'));
        counted += usize::from(done != asked);
        if from != to || !pasted.is_empty() {
            buf.undo();
            assert_eq!(text_of(&buf), text, "{what}");
        }
    }
    assert!(
        counted > 100 && completed > 10,
        "{counted} counted, {completed} ending within a line break"
    );
}

/// A paste that ends in the first half of a line break whose second half is there leaves the
/// caret after both, by the real paste, beside a list and inside a line of one.
#[gtktest::test]
fn a_paste_that_completes_a_line_break_ends_after_it() {
    for (marked, pasted, want) in [
        ("1. a\n|\n2. c", "1. b\r", "1. a\n2. b\r\nx3. c"),
        ("1. a|\n2. b", "c\r", "1. ac\r\nx2. b"),
    ] {
        let (buf, view) = editor(marked);
        crate::clipboard::set_text(&view.clipboard(), pasted);
        view.emit_paste_clipboard();
        until(Clock::Idle, "the paste to land", || {
            text_of(&buf).contains('\r')
        });
        buf.insert_at_cursor("x");
        assert_eq!(text_of(&buf), want);
        assert!(!crate::lineendings::has_lone_cr(&text_of(&buf)));
    }
}

/// A fault in the counting costs the numbers, and neither the edit nor the program.
#[gtktest::test]
fn a_fault_in_the_counting_leaves_the_edit() {
    let (buf, view) = editor("1. a|\n2. b\n3. c");
    super::COUNTING_FAILS.set(true);
    press(&view, gdk::Key::Return);
    assert_eq!(text_of(&buf), "1. a\n2. \n2. b\n3. c");
    buf.undo();
    let line = |line: i32| buf.iter_at_line(line).unwrap();
    buf.select_range(&line(1), &line(2));
    view.emit_delete_from_cursor(gtk::DeleteType::Chars, 1);
    assert_eq!(text_of(&buf), "1. a\n3. c");
    buf.undo();
    paste_counted(view.upcast_ref(), 5..5, "7. x\n", Shows::Caret);
    assert_eq!(text_of(&buf), "1. a\n7. x\n2. b\n3. c");
    super::COUNTING_FAILS.set(false);
}

/// Items parted by carriage returns alone are items once pasted, and count like any.
#[gtktest::test]
fn items_parted_by_carriage_returns_count() {
    for (marked, pasted, want) in [
        ("1. a\n2. b|", "\r7. c\r9. d", "1. a\n2. b\n3. c\n4. d"),
        ("1. a\n2. b\n|", "\r1.\n1.", "1. a\n2. b\n\n3.\n4."),
    ] {
        let (buf, view) = editor(marked);
        let at = buf.char_count();
        let caret = paste_counted(view.upcast_ref(), at..at, pasted, Shows::Caret);
        assert_eq!(text_of(&buf), want);
        assert_eq!(caret, buf.char_count());
    }
}
