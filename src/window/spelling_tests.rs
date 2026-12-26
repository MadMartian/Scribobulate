//! Spell checking in a real window (TDD §31). Every test checks against the few words of
//! [`dictionary::testing::small`], never a dictionary this host happens to have.

use super::spelling::{self, underlined, CHARS_CHECKED};
use super::*;
use crate::spell::dictionary;
use crate::testpump::{until, until_for, Clock};
use crate::window::testkit::{test_app_suffixed, Teardown};
use crate::winstate::TabState;
use std::time::Duration;

/// Turns checking off and forgets ignored words however the test ends: the dictionary in
/// use and the lists are one per process.
struct Off;

impl Drop for Off {
    fn drop(&mut self) {
        dictionary::set_in_use(None);
        crate::spell::ignore::reset_for_test();
    }
}

/// Deletes a file now and however the test ends: every test of a run, and the next run,
/// reads the same config directory.
struct RemoveFile(std::path::PathBuf);

impl RemoveFile {
    fn new(file: std::path::PathBuf) -> Self {
        let _ = std::fs::remove_file(&file);
        Self(file)
    }
}

impl Drop for RemoveFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Run `body` on a presented window editing `md`, with checking on, under a state home of
/// its own.
fn checked(id: &str, md: &str, body: impl FnOnce(&Application, &ApplicationWindow, &Rc<TabState>)) {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = Teardown::new();
        let _off = Off;
        crate::spell::ignore::load();
        let app = test_app_suffixed(&format!("spelling{id}"));
        let window = new_window(&app, "spelling", md, None);
        show(&window, "edit");
        window.present();
        let tab = state(&window).expect("a tab");
        until(Clock::Frame, "the editor to lay out", || {
            tab.editor.height() > 0
        });
        turn_on(&app);
        settle(&tab);
        body(&app, &window, &tab);
    });
}

fn show(window: &ApplicationWindow, mode: &str) {
    change_action_state(window, "view-mode", &mode.to_variant());
}

fn turn_on(app: &Application) {
    spelling::use_dictionary(app, Some(dictionary::testing::small()));
}

fn settle(tab: &TabState) {
    until(Clock::Frame, "the check to finish", || {
        tab.spelling.is_settled()
    });
}

fn words(tab: &TabState) -> Vec<String> {
    underlined(tab).into_iter().map(|(_, word)| word).collect()
}

fn insert(tab: &TabState, at: i32, text: &str) {
    let mut at = tab.editor_buf.iter_at_offset(at);
    tab.editor_buf.insert(&mut at, text);
}

fn delete(tab: &TabState, from: i32, to: i32) {
    let buffer = &tab.editor_buf;
    buffer.delete(
        &mut buffer.iter_at_offset(from),
        &mut buffer.iter_at_offset(to),
    );
}

/// What a typing pause does, without waiting for one.
fn pause(window: &ApplicationWindow, tab: &TabState) {
    spelling::refresh(window);
    settle(tab);
}

/// TDD 31.1, 31.2, 31.11, 31.23.
#[gtktest::test]
fn misspelled_prose_is_underlined_and_turning_off_leaves_nothing() {
    let md = "# helo world\n\nthe wrld `zzcode` don't [kat](zzz.md)\n\n```\nzzfence\n```\n";
    checked("marks", md, |app, _window, tab| {
        assert_eq!(words(tab), ["helo", "wrld", "kat"]);
        assert!(!tab.is_dirty(), "underlining is not an edit");
        assert!(!tab.editor_buf.can_undo(), "nor an undo step");

        // GtkSourceView re-tags what it highlights; the underlines are not its to remove.
        let (start, end) = tab.editor_buf.bounds();
        tab.editor_buf.ensure_highlight(&start, &end);
        assert_eq!(words(tab), ["helo", "wrld", "kat"]);

        let held = Rc::downgrade(&dictionary::in_use().unwrap());
        spelling::use_dictionary(app, None);
        assert!(words(tab).is_empty());
        assert!(tab.spelling.is_powered_down());
        assert!(held.upgrade().is_none(), "the dictionary is freed");
    });
}

/// TDD 31.7, 31.8: the real route, from the buffer through the typing pause. Nothing is
/// marked by the edit itself.
#[gtktest::test]
fn a_typed_word_is_checked_once_typing_pauses() {
    checked("typed", "hello \n", |_app, window, tab| {
        insert(tab, 6, "wrld");
        tab.editor_buf
            .place_cursor(&tab.editor_buf.iter_at_offset(10));
        assert!(words(tab).is_empty(), "still typing");
        until_for(
            Clock::Frame,
            Duration::from_secs(5),
            "the pause to check the word",
            || words(tab) == ["wrld"],
        );
        assert!(
            window
                .lookup_action("spell-ignore-available")
                .unwrap()
                .is_enabled(),
            "the caret is in the word just marked"
        );
    });
}

/// TDD 31.10: the word each edit produced is judged, with everything around it.
#[gtktest::test]
fn an_edit_rechecks_the_words_it_produced() {
    checked("edits", "hello world the cat\n", |_app, window, tab| {
        delete(tab, 5, 6); // "helloworld": two words joined into one
        pause(window, tab);
        assert_eq!(words(tab), ["helloworld"]);
        tab.editor_buf.undo();
        pause(window, tab);
        assert!(words(tab).is_empty());

        insert(tab, 8, " zz "); // "wo zz rld": one word split in two
        pause(window, tab);
        assert_eq!(words(tab), ["wo", "zz", "rld"]);

        // Text whose KIND changed, without a character of it being edited.
        insert(tab, 0, "```\n");
        pause(window, tab);
        assert!(words(tab).is_empty(), "now all code");
        delete(tab, 0, 4);
        pause(window, tab);
        assert_eq!(words(tab), ["wo", "zz", "rld"], "prose again");
    });
}

/// TDD 31.7, 31.9, 31.10: after any run of edits, the underlines kept up incrementally are
/// exactly those a check of the whole document from nothing draws.
#[gtktest::test]
fn incremental_checking_agrees_with_a_check_from_nothing() {
    let pieces = [
        "helo ",
        "the",
        " ",
        "\n",
        "\n\n",
        "`",
        "```\n",
        "don't",
        "'",
        "-",
        "é",
        "😀",
        "[cat](zz)",
        "<b>",
        "www.zz.com ",
        "&amp;",
        "wrld",
        "- ",
        "    ",
    ];
    checked("random", "# hello helo\n\nthe cat\n", |app, window, tab| {
        // A fixed linear congruence: the same edits every run.
        let mut seed = 20_261_219_u32;
        let mut roll = |below: usize| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as usize % below.max(1)
        };
        for round in 0..150 {
            for _ in 0..=roll(3) {
                let len = tab.editor_buf.char_count() as usize;
                let at = roll(len + 1);
                match roll(5) {
                    0 | 1 => delete(tab, at as i32, (at + roll(12)).min(len) as i32),
                    2 => tab.editor_buf.undo(),
                    _ => insert(tab, at as i32, pieces[roll(pieces.len())]),
                }
            }
            pause(window, tab);
            let kept = underlined(tab);
            turn_on(app); // a new dictionary: checked afresh
            settle(tab);
            assert_eq!(
                kept,
                underlined(tab),
                "round {round}: {:?}",
                tab.editor_text()
            );
        }
    });
}

/// TDD 31.9, 31.24: a keystroke in a large document costs a word, not the document, and
/// the first check of it is spread over idles.
#[gtktest::test]
fn only_what_changed_is_checked_again() {
    let md = "the hello world is a well known helo cat\n\n".repeat(5_000);
    checked("large", &md, |app, window, tab| {
        assert_eq!(words(tab).len(), 5_000);
        CHARS_CHECKED.set(0);
        insert(tab, 5, "x");
        pause(window, tab);
        assert_eq!(words(tab).len(), 5_001);
        let checked = CHARS_CHECKED.get();
        assert!((1..=20).contains(&checked), "{checked} characters");

        turn_on(app);
        assert!(!tab.spelling.is_settled(), "the rest is left to idles");
        settle(tab);
    });
}

/// TDD 31.3, 31.5: nothing is checked while no editor shows, and showing one catches up.
#[gtktest::test]
fn a_tab_is_checked_when_its_editor_is_shown() {
    checked("shown", "helo\n", |app, window, first| {
        show(window, "preview");
        spelling::use_dictionary(app, None);
        turn_on(app);
        assert!(words(first).is_empty(), "no editor on screen to check");
        show(window, "edit");
        settle(first);
        assert_eq!(words(first), ["helo"]);

        let id = create_tab_in_window(window, "wrld\n", None, false, false).expect("a tab");
        let second = winstate::tabs_for_window(window)
            .into_iter()
            .find(|t| t.id == id)
            .unwrap();
        let tabs = window_tabs(window);
        tabs.focus_page(&second.content_box);
        show(window, "edit");
        settle(&second);
        assert_eq!(words(&second), ["wrld"]);

        spelling::use_dictionary(app, None);
        assert!(words(&second).is_empty(), "on screen: cleared at once");
        assert!(
            first.spelling.is_powered_down(),
            "not on screen: idle already"
        );
        tabs.focus_page(&first.content_box);
        assert!(words(first).is_empty(), "and cleared by being shown");
        turn_on(app);
        settle(first);
        tabs.focus_page(&second.content_box);
        settle(&second);
        assert_eq!(words(&second), ["wrld"]);
        CHARS_CHECKED.set(0);
        tabs.focus_page(&first.content_box);
        settle(first);
        assert_eq!(CHARS_CHECKED.get(), 0, "already current");
    });
}

/// TDD 31.7: a tab moved to a window of its own arrives marked, an edit still waiting for
/// its typing pause included, and goes on being checked there.
#[gtktest::test]
fn a_tab_moved_to_another_window_stays_checked() {
    checked("moved", "fine words\n", |app, window, _first| {
        let id = create_tab_in_window(window, "helo\n", None, false, false).expect("a tab");
        let moved = winstate::tabs_for_window(window)
            .into_iter()
            .find(|t| t.id == id)
            .unwrap();
        window_tabs(window).focus_page(&moved.content_box);
        show(window, "edit");
        settle(&moved);
        insert(&moved, 0, "wrld ");
        gtk::prelude::WidgetExt::activate_action(window, "win.move-tab-new-window", None).unwrap();
        until(Clock::Frame, "the new window", || app.windows().len() == 2);
        let there = window_of_content_box(&moved.content_box).expect("its new window");
        assert_ne!(&there, window);
        until(Clock::Frame, "the moved tab's words", || {
            words(&moved) == ["wrld", "helo"]
        });
        insert(&moved, 0, "helo ");
        pause(&there, &moved);
        assert_eq!(words(&moved), ["helo", "wrld", "helo"]);
        spelling::use_dictionary(app, None);
        assert!(words(&moved).is_empty(), "a setting reaches it there");
    });
}

fn window_tabs(window: &ApplicationWindow) -> crate::widgets::tab::TabView {
    winstate::chrome(window).unwrap().tabs.clone()
}

/// TDD 31.16, 31.17, 31.18, and 31.4's last clause.
#[gtktest::test]
fn ignore_word_acts_on_the_flagged_word_at_the_caret() {
    checked("ignore", "helo cat helo\n\nwrld\n", |app, window, tab| {
        let other = new_window(app, "other", "Helo\n", None);
        show(&other, "edit");
        let other_tab = state(&other).unwrap();
        settle(&other_tab);
        assert_eq!(words(&other_tab), ["Helo"]);

        let buffer = &tab.editor_buf;
        let available = || {
            [
                "spell-ignore-available",
                "spell-ignore-global",
                "spell-ignore-instance",
            ]
            .map(|name| window.lookup_action(name).unwrap().is_enabled())
        };
        let select = |a, b| {
            buffer.select_range(&buffer.iter_at_offset(a), &buffer.iter_at_offset(b));
        };
        for (a, b, expected) in [
            (6, 6, false), // in "cat"
            (2, 2, true),
            (4, 4, true), // touching its end
            (0, 4, true),
            (0, 5, true), // a trailing space aside
            (0, 3, false),
            (0, 8, false),
        ] {
            select(a, b);
            assert_eq!(available(), [expected; 3], "{a}..{b}");
        }
        select(2, 2);
        gtk::prelude::ActionGroupExt::activate_action(window, "spell-ignore-instance", None);
        assert_eq!(words(tab), ["wrld"], "both of them, at once");
        assert!(words(&other_tab).is_empty(), "in every window");
        assert_eq!(available(), [false; 3], "no longer flagged");

        turn_on(app);
        settle(tab);
        assert_eq!(words(tab), ["wrld"], "and it stays ignored");
    });
}

/// TDD 31.13, 31.14.
#[gtktest::test]
fn a_correction_is_one_undo_step_and_never_lands_on_changed_text() {
    checked("correct", "cat helo world\n", |_app, window, tab| {
        let buffer = &tab.editor_buf;
        let word = || spelling::word_for_test(tab, 5);
        insert(tab, 14, "x"); // an edit of the reader's own, just before
        buffer.select_range(&buffer.iter_at_offset(0), &buffer.iter_at_offset(3));
        spelling::correct(tab, &word(), "hello");
        assert_eq!(tab.editor_text(), "cat hello worldx\n");
        let (a, b) = buffer.selection_bounds().expect("the selection is kept");
        assert_eq!((a.offset(), b.offset()), (0, 3));
        buffer.undo();
        assert_eq!(
            tab.editor_text(),
            "cat helo worldx\n",
            "only the correction"
        );

        pause(window, tab);

        // A selection that ends where the word begins does not grow over the correction.
        buffer.select_range(&buffer.iter_at_offset(4), &buffer.iter_at_offset(0));
        spelling::correct(tab, &word(), "hello");
        let (a, b) = buffer.selection_bounds().expect("the selection is kept");
        assert_eq!((a.offset(), b.offset()), (0, 4));
        assert_eq!(buffer.iter_at_mark(&buffer.get_insert()).offset(), 4);
        buffer.undo();
        pause(window, tab);

        for (edit, why) in [
            (&(|| insert(tab, 0, "zz ")) as &dyn Fn(), "moved"),
            (&|| insert(tab, 8, "x"), "longer"),
            (
                &|| insert(tab, 8, "-world"),
                "joined to another by a hyphen",
            ),
            (&|| delete(tab, 2, 15), "gone"),
        ] {
            let stale = word();
            edit();
            let before = tab.editor_text();
            spelling::correct(tab, &stale, "hello");
            assert_eq!(tab.editor_text(), before, "{why}");
            buffer.undo();
            pause(window, tab);
        }
    });
}

/// Right-click `offset` in the editor and return the menu's main page.
fn right_click(window: &ApplicationWindow, tab: &TabState, (x, y): (i32, i32)) -> gtk::Popover {
    let press = tab
        .editor
        .observe_controllers()
        .into_iter()
        .filter_map(|c| c.ok().and_downcast::<GestureClick>())
        .find(|g| g.button() == 3)
        .expect("the editor carries the right-click gesture");
    press.emit_by_name::<()>("pressed", &[&1i32, &f64::from(x), &f64::from(y)]);
    let menu = find(window.upcast_ref(), &|w| {
        w.downcast_ref::<gtk::Popover>()
            .is_some_and(|p| p.is_visible())
    })
    .and_downcast::<gtk::Popover>()
    .expect("the menu opened");
    until(Clock::Frame, "the menu to map", || menu.is_mapped());
    menu
}

/// The middle of the character at `offset`, in the editor's coordinates.
fn middle_of(tab: &TabState, offset: i32) -> (i32, i32) {
    let r = tab
        .editor
        .iter_location(&tab.editor_buf.iter_at_offset(offset));
    tab.editor.buffer_to_window_coords(
        gtk::TextWindowType::Widget,
        r.x() + r.width() / 2,
        r.y() + r.height() / 2,
    )
}

fn find(root: &gtk::Widget, pick: &dyn Fn(&gtk::Widget) -> bool) -> Option<gtk::Widget> {
    if pick(root) {
        return Some(root.clone());
    }
    let mut child = root.first_child();
    while let Some(c) = child {
        if let Some(found) = find(&c, pick) {
            return Some(found);
        }
        child = c.next_sibling();
    }
    None
}

/// The text of every label under `root` on a page of the menu, in order.
fn labels(root: &gtk::Widget) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(label) = root.downcast_ref::<Label>() {
        out.push(label.text().to_string());
    }
    let mut child = root.first_child();
    while let Some(c) = child {
        out.extend(labels(&c));
        child = c.next_sibling();
    }
    out
}

fn stack_of(menu: &gtk::Popover) -> gtk::Stack {
    find(menu.upcast_ref(), &|w| w.is::<gtk::Stack>())
        .and_downcast()
        .expect("the menu's pages")
}

fn page(menu: &gtk::Popover, name: &str) -> gtk::Widget {
    stack_of(menu).child_by_name(name).expect("the page")
}

fn row(root: &gtk::Widget, text: &str) -> gtk::Widget {
    find(root, &|w| {
        (w.is::<gtk::Button>() || w.is::<gtk::CheckButton>())
            && labels(w).first().is_some_and(|l| l == text)
    })
    .unwrap_or_else(|| panic!("no row {text:?} among {:?}", labels(root)))
}

/// Press the row reading `text` as its access key does, once its page shows.
fn press(page: &gtk::Widget, text: &str) {
    let row = row(page, text);
    until(Clock::Frame, "the row's page to show", || row.is_mapped());
    assert!(row.activate(), "{text:?} is greyed");
}

fn close(menu: gtk::Popover) {
    let gone = menu.downgrade();
    menu.popdown();
    drop(menu);
    until_for(
        Clock::Frame,
        Duration::from_secs(5),
        "the menu to be released",
        || gone.upgrade().is_none_or(|m| m.parent().is_none()),
    );
}

/// TDD 31.12, 31.13, 31.15, 31.18.
#[gtktest::test]
fn the_context_menu_corrects_and_ignores_the_word_under_the_pointer() {
    checked("menu", "helo cat\n", |_app, window, tab| {
        let ignore = window.lookup_action("spell-ignore-instance").unwrap();
        tab.editor_buf
            .place_cursor(&tab.editor_buf.iter_at_offset(8));

        let menu = right_click(window, tab, middle_of(tab, 1));
        let offered = labels(&page(&menu, "main"));
        assert_eq!(offered[0], "hello", "{offered:?}");
        let copy = offered
            .iter()
            .position(|l| l == "Copy")
            .expect("the menu's own rows");
        assert!(
            copy <= 5 + 4,
            "at most five corrections above them: {offered:?}"
        );
        assert!(ignore.is_enabled(), "armed by the pointer, not the caret");
        press(&page(&menu, "main"), "hello");
        until(Clock::Frame, "the correction", || {
            tab.editor_text() == "hello cat\n"
        });
        close(menu);
        tab.editor_buf.undo();
        pause(window, tab);
        assert_eq!(words(tab), ["helo"]);

        // With the caret IN the flagged word, a right-click elsewhere offers nothing.
        tab.editor_buf
            .place_cursor(&tab.editor_buf.iter_at_offset(2));
        assert!(ignore.is_enabled());
        let (last, y) = middle_of(tab, 3);
        let menu = right_click(window, tab, (last + 2, y));
        assert_eq!(
            labels(&page(&menu, "main"))[0],
            "hello",
            "the right half of the word's last letter"
        );
        close(menu);

        let (x, y) = middle_of(tab, 6);
        let past_the_end = (tab.editor.width() - 20, y);
        for at in [(x, y), past_the_end, (2, middle_of(tab, 0).1)] {
            let menu = right_click(window, tab, at);
            assert!(!labels(&page(&menu, "main")).contains(&"hello".to_owned()));
            assert!(!ignore.is_enabled(), "at {at:?}");
            close(menu);
            assert!(ignore.is_enabled(), "the caret's word again");
        }

        let menu = right_click(window, tab, middle_of(tab, 1));
        tab.editor_buf
            .place_cursor(&tab.editor_buf.iter_at_offset(7));
        press(&page(&menu, "main"), "Spell Checker \u{25b8}");
        press(&page(&menu, "spell"), "Ignore Word \u{25b8}");
        press(&page(&menu, "spell/Ignore Word"), "Default instance");
        until(Clock::Frame, "the word to be ignored", || {
            words(tab).is_empty()
        });
        close(menu);
        assert!(!ignore.is_enabled());
    });
}

/// TDD 31.22: the two surfaces offer one menu, and the context menu's pages lead back the
/// way they were opened.
#[gtktest::test]
fn the_context_menu_offers_the_spell_checker_menu() {
    checked("submenu", "helo\n", |app, window, tab| {
        app.add_action(&gtk::gio::SimpleAction::new_stateful(
            crate::app::spellmenu::ENABLED,
            None,
            &true.to_variant(),
        ));
        let menu = right_click(window, tab, middle_of(tab, 1));
        let stack = stack_of(&menu);
        press(&page(&menu, "main"), "Spell Checker \u{25b8}");
        until(Clock::Frame, "the Spell Checker page", || {
            stack.visible_child_name().as_deref() == Some("spell")
        });
        assert_eq!(
            stack.first_child(),
            stack.child_by_name("main"),
            "the first page, so that every other slides in from the right"
        );
        let spell = page(&menu, "spell");
        assert_eq!(
            labels(&spell),
            [
                "\u{25c0} Back",
                "Enabled",
                "Ignore Word \u{25b8}",
                "Language \u{25b8}"
            ]
        );
        let enabled = row(&spell, "Enabled")
            .downcast::<gtk::CheckButton>()
            .unwrap();
        assert!(enabled.is_active(), "it shows the action's state");
        press(&spell, "Ignore Word \u{25b8}");
        until(Clock::Frame, "the Ignore Word page", || {
            stack.visible_child_name().as_deref() == Some("spell/Ignore Word")
        });
        press(&page(&menu, "spell/Ignore Word"), "\u{25c0} Back");
        until(Clock::Frame, "its parent", || {
            stack.visible_child_name().as_deref() == Some("spell")
        });
        assert!(menu.is_visible(), "showing the tick is not a toggle");
        enabled.activate();
        until(Clock::Frame, "the toggle", || {
            app.action_state("spell-check").unwrap() == false.to_variant()
        });
        drop(stack);
        close(menu);
    });
}

/// TDD 31.7: text that arrives from disk.
#[gtktest::test]
fn a_reloaded_document_is_checked() {
    checked("preload", "helo\n", |_app, window, tab| {
        super::reload::apply_external_reload(window, "cat wrld\n");
        settle(tab);
        assert_eq!(words(tab), ["wrld"]);
    });
}

/// TDD 31.7: text that arrives from crash recovery.
#[gtktest::test]
fn recovered_text_is_checked() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = Teardown::new();
        let _off = Off;
        crate::spell::ignore::load();
        let app = test_app_suffixed("spellingprec");
        let window = new_window(&app, "IT", "helo\n", None);
        show(&window, "edit");
        turn_on(&app);
        let tab = state(&window).unwrap();
        settle(&tab);
        assert_eq!(words(&tab), ["helo"]);
        let id = crate::swapfile::DocId::generate();
        tab.adopt_doc_id(id.clone());
        let header = crate::swapfile::SwapHeader {
            doc_id: id,
            path: None,
            untitled: true,
            baseline_digest: crate::swapfile::content_digest(b"helo\n"),
            on_disk: None,
            written_at: 1_754_000_000,
            owner_pid: 999_999,
            app_version: "0.1.0".to_string(),
        };
        let swap = dir.path().join("scribobulate").join("swap");
        std::fs::create_dir_all(&swap).unwrap();
        std::fs::write(
            swap.join(crate::swapfile::swap_file_name(None, &header.doc_id)),
            crate::swapfile::encode(&header, "cat wrld\n").unwrap(),
        )
        .unwrap();
        glib::MainContext::default().block_on(crate::window::recover_after_restore(&app));
        assert_eq!(tab.editor_text(), "cat wrld\n");
        settle(&tab);
        assert_eq!(words(&tab), ["wrld"]);
    });
}

/// TDD 31.8: a check in progress stops for an edit, and the pause resumes it.
#[gtktest::test]
fn nothing_is_marked_while_the_reader_types() {
    let md = "the hello world is a well known helo cat\n\n".repeat(5_000);
    checked("pidle", &md, |app, window, tab| {
        turn_on(app);
        assert!(!tab.spelling.is_settled());
        insert(tab, 0, "zzq ");
        let checked = CHARS_CHECKED.get();
        for _ in 0..20 {
            glib::MainContext::default().iteration(false);
        }
        assert_eq!(CHARS_CHECKED.get(), checked, "the check waits");
        assert!(!words(tab).contains(&"zzq".to_owned()), "still typing");
        pause(window, tab);
        assert!(words(tab).contains(&"zzq".to_owned()), "and then a pause");
    });
}

/// TDD 31.18, for a word a later slice marks.
#[gtktest::test]
fn ignore_word_is_offered_once_its_word_is_marked() {
    let mut md = "the hello world is a well known cat\n\n".repeat(5_000);
    md.push_str("helo");
    checked("pslice", &md, |app, window, tab| {
        spelling::use_dictionary(app, None);
        tab.editor_buf.place_cursor(&tab.editor_buf.end_iter());
        turn_on(app);
        assert!(!tab.spelling.is_settled());
        let a = window.lookup_action("spell-ignore-available").unwrap();
        assert!(!a.is_enabled());
        settle(tab);
        assert!(a.is_enabled());
    });
}

/// TDD 31.19, from the context menu.
#[gtktest::test]
fn a_language_row_chooses_its_language() {
    let folder = crate::config::user_config_dir()
        .unwrap()
        .join("scribobulate/dictionaries");
    let _removed = ["qqz.aff", "qqz.dic"].map(|f| RemoveFile::new(folder.join(f)));
    dictionary::testing::write_small(&folder, "qqz");
    checked("pradio", "helo\n", |app, window, tab| {
        crate::app::spellmenu::add_actions(app);
        until(Clock::Idle, "the menu", || {
            let menu = right_click(window, tab, middle_of(tab, 6));
            let has = labels(&page(&menu, "spell/Language")).contains(&"qqz".to_owned());
            close(menu);
            has
        });
        let menu = right_click(window, tab, middle_of(tab, 6));
        press(&page(&menu, "main"), "Spell Checker \u{25b8}");
        press(&page(&menu, "spell"), "Language \u{25b8}");
        press(&page(&menu, "spell/Language"), "qqz");
        until_for(Clock::Frame, Duration::from_secs(5), "the choice", || {
            app.action_state("spell-language").unwrap() == "qqz".to_variant()
        });
        close(menu);
    });
}

/// TDD 31.15.
#[gtktest::test]
fn beside_a_misspelled_word_is_not_on_it() {
    checked("pbeside", "helo\n\ncat helo\n", |_app, _window, tab| {
        let (_, y) = middle_of(tab, 1);
        let (last, _) = middle_of(tab, 3);
        let hit = |x: i32, y: i32| spelling::menu_opening(tab, f64::from(x), f64::from(y));
        assert!(hit(last, y).is_some(), "control");
        for x in [2, last + 12, last + 60, tab.editor.width() - 20] {
            assert!(hit(x, y).is_none(), "x {x}");
        }
        assert!(
            hit(last, tab.editor.height() - 5).is_none(),
            "below the text"
        );
        spelling::menu_closed(tab);
    });
}

/// TDD 31.4, 31.18.
#[gtktest::test]
fn a_setting_reaches_every_window() {
    checked("pevery", "helo\n", |app, window, tab| {
        let other = new_window(app, "other", "wrld\n", None);
        show(&other, "edit");
        let there = state(&other).unwrap();
        settle(&there);
        assert_eq!(words(&there), ["wrld"]);
        spelling::use_dictionary(app, None);
        assert!(words(tab).is_empty() && words(&there).is_empty());
        turn_on(app);
        assert_eq!(words(tab), ["helo"], "at once");
        assert_eq!(words(&there), ["wrld"], "at once");
        tab.editor_buf.place_cursor(&tab.editor_buf.start_iter());
        let a = window.lookup_action("spell-ignore-available").unwrap();
        assert!(a.is_enabled());
        show(window, "preview");
        assert!(!a.is_enabled(), "no editor on screen");
    });
}

/// TDD 31.16: a word ignored globally goes on the list every instance reads, and one that
/// is running takes it in when the reader comes to it. So does a word taken off the list.
#[gtktest::test]
fn a_word_ignored_globally_reaches_another_running_instance() {
    let file = crate::config::user_config_dir()
        .unwrap()
        .join("scribobulate/ignored-words.toml");
    let _removed = RemoveFile::new(file.clone());
    checked("global", "helo wrld\n", |app, window, tab| {
        tab.editor_buf
            .place_cursor(&tab.editor_buf.iter_at_offset(2));
        gtk::prelude::ActionGroupExt::activate_action(window, "spell-ignore-global", None);
        assert_eq!(words(tab), ["wrld"]);
        let written = std::fs::read_to_string(&file).expect("the global list");
        assert_eq!(written.trim(), "en_US = [\"helo\"]");
        assert!(!crate::spell::ignore::changed_elsewhere(), "our own write");

        // What another instance's Ignore Word does to the file.
        std::fs::write(&file, "en_US = [\"wrld\", \"zzother\"]\n").unwrap();
        assert_eq!(words(tab), ["wrld"], "control: not noticed yet");
        window.notify("is-active"); // as coming to the front does
        settle(tab);
        assert_eq!(words(tab), ["helo"]);
        CHARS_CHECKED.set(0);
        spelling::take_in_global_list(app);
        assert_eq!(CHARS_CHECKED.get(), 0, "nothing new, nothing checked");

        // Another instance takes a word off, and this one ignores another before it looks.
        std::fs::write(&file, "en_US = [\"zzother\"]\n").unwrap();
        gtk::prelude::ActionGroupExt::activate_action(window, "spell-ignore-global", None);
        assert_eq!(words(tab), Vec::<String>::new());
        window.notify("is-active");
        settle(tab);
        assert_eq!(words(tab), ["wrld"], "theirs is not lost under ours");
    });
}

/// A word whose list cannot be written is ignored until the application quits, and the
/// reader is told. Not offered where no editor shows (TDD 31.18).
#[gtktest::test]
fn an_unsaved_ignored_word_says_so_and_stays_ignored() {
    checked("unsaved", "helo wrld\n", |app, window, tab| {
        let list = crate::session::state_directory()
            .unwrap()
            .join("ignored-words.toml");
        std::fs::create_dir_all(&list).unwrap(); // a folder, where the file should go
        tab.editor_buf
            .place_cursor(&tab.editor_buf.iter_at_offset(2));
        let ignore = actions::simple_action(window, "spell-ignore-instance").unwrap();
        show(window, "preview");
        assert!(!ignore.is_enabled(), "the preview has no word to ignore");
        show(window, "edit");
        assert!(ignore.is_enabled());
        ignore.activate(None);
        assert_eq!(words(tab), ["wrld"]);
        assert_eq!(
            tab.chrome().status.borrow().label_text(),
            spelling::IGNORE_NOT_SAVED
        );
        crate::spell::ignore::load(); // as turning on or changing the language does
        turn_on(app);
        settle(tab);
        assert_eq!(words(tab), ["wrld"], "until the application quits");
    });
}

/// An edit looks only so far for the ends of the word it touched, and leaves a word that
/// limit falls inside as it was judged.
#[gtktest::test]
fn a_word_at_the_edge_of_what_is_checked_again_is_not_judged_in_part() {
    let dashes = "-".repeat(38);
    checked(
        "cutstart",
        &format!("world{dashes}a\n"),
        |_app, window, tab| {
            assert!(words(tab).is_empty());
            insert(tab, 44, " a");
            pause(window, tab);
            assert!(words(tab).is_empty(), "{:?}", words(tab));
        },
    );
    checked(
        "cutend",
        &format!("a{dashes}world\n"),
        |_app, window, tab| {
            insert(tab, 0, "a ");
            pause(window, tab);
            assert!(words(tab).is_empty(), "{:?}", words(tab));
        },
    );
}

/// TDD 31.11, while the view is still being put back at the reader's place: the editor
/// lands on the same line whether or not a check runs across the scroll.
#[gtktest::test]
fn checking_does_not_disturb_a_restore_in_flight() {
    let md = "the helo world\n\n".repeat(400);
    let landing = |id: &str, check: bool| {
        let _motion = crate::testmotion::AnimatedScrolls::pin();
        let mut at = None;
        checked(id, &md, |app, window, tab| {
            spelling::use_dictionary(app, None);
            show(window, "preview");
            let scroller = tab.split.preview_scroller().expect("a preview");
            let adjustment = scroller.vadjustment();
            until(Clock::Frame, "the preview's height", || {
                adjustment.upper() > 4_000.0
            });
            crate::testpump::drain_for(Clock::Frame, Duration::from_millis(300));
            #[expect(
                clippy::disallowed_methods,
                reason = "parks the reader; a bare jump would leave the last target in force"
            )]
            crate::preview::restore_preview_scroll_to_line(&scroller, 400);
            crate::testpump::drain_for(Clock::Frame, Duration::from_millis(300));
            show(window, "edit");
            assert!(
                crate::preview::editor_restore_in_flight(tab.editor.upcast_ref()).is_some(),
                "precondition: the restore is still in flight"
            );
            if check {
                let value = tab.editor.vadjustment().unwrap().value();
                turn_on(app);
                assert_eq!(tab.editor.vadjustment().unwrap().value(), value);
            }
            until(Clock::Frame, "the restore to land", || {
                crate::preview::editor_restore_in_flight(tab.editor.upcast_ref()).is_none()
            });
            let editor = tab.editor.vadjustment().unwrap();
            let settled = crate::testpump::until_stable(
                Clock::Frame,
                Duration::from_secs(10),
                Duration::from_millis(400),
                || editor.value(),
            );
            assert!(settled.converged);
            if check {
                settle(tab);
                assert!(!words(tab).is_empty());
            }
            let top = tab.editor.visible_rect().y();
            at = Some(tab.editor.line_at_y(top).0.line());
        });
        at.unwrap()
    };
    let without = landing("restoreoff", false);
    assert!(
        without > 50,
        "precondition: parked mid-document ({without})"
    );
    assert_eq!(landing("restoreon", true), without);
}

/// TDD 31.11: marking the whole document leaves the view where it is.
#[gtktest::test]
fn checking_does_not_scroll() {
    let md = "the helo world\n\n".repeat(400);
    checked("scroll", &md, |app, _window, tab| {
        spelling::use_dictionary(app, None);
        let adjustment = tab.editor.vadjustment().unwrap();
        until(Clock::Frame, "the document's height", || {
            adjustment.upper() > 4000.0
        });
        crate::saferizer::scrollpos::jump(&adjustment, 2000.0);
        until(Clock::Frame, "the scroll", || adjustment.value() > 1900.0);
        crate::testpump::drain_for(Clock::Frame, Duration::from_millis(200));
        let before = adjustment.value();
        turn_on(app);
        settle(tab);
        crate::testpump::drain_for(Clock::Frame, Duration::from_millis(200));
        assert_eq!(adjustment.value(), before);
        assert_eq!(words(tab).len(), 400);
    });
}
