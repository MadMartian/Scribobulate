//! TDD 17.82: a selection's pop-up is not drawn under an open menu.
//!
//! Driven through the real window, because the defect is two of its surfaces meeting:
//! the selection pop-up (the preview's Annotate card, the editor's formatting bar) is
//! drawn inside the window, and the menus that open over it — the document's right-click
//! menu, the menu bar's menus — are popovers of their own. The mechanism is
//! `widgets::menuveil`; these check that the real pop-ups and the real menus meet it.

use super::*;
use crate::testpump::{drain_for, until, Clock, TOOLTIP_HOVER_DRAIN};
use crate::widgets::floating_card::FloatingCard;
use crate::widgets::menuveil::is_concealed;

const MD: &str = "# Heading\n\nSome prose to select in either pane.\n";

/// A presented window over [`MD`] whose preview has laid out, under its own app id.
fn document_window(id: &str) -> (ApplicationWindow, CodePreviewView) {
    document_window_over(id, MD)
}

/// A presented window over `md` whose preview has laid out, under its own app id.
fn document_window_over(id: &str, md: &str) -> (ApplicationWindow, CodePreviewView) {
    let app = crate::window::testkit::test_app(&format!(
        "com.extollit.scribobulate.integrationtest.{id}"
    ));
    let win = crate::window::new_window(&app, "IT-menuveil", md, None);
    win.present();
    let view = crate::window::zoom::get_preview_view(&win).expect("a preview");
    until(Clock::Frame, "the preview to lay out", || view.height() > 0);
    (win, view)
}

/// The preview's selection pop-up (the Annotate card).
fn annotate_card(view: &CodePreviewView) -> FloatingCard {
    use gtk::subclass::prelude::*;
    view.imp()
        .overlay_popover
        .borrow()
        .clone()
        .expect("the preview's Annotate card is wired")
}

/// The first `GtkPopoverMenu` under `root`.
fn first_menu(root: &gtk::Widget) -> Option<gtk::PopoverMenu> {
    let mut stack = vec![root.clone()];
    while let Some(w) = stack.pop() {
        if let Ok(menu) = w.clone().downcast::<gtk::PopoverMenu>() {
            return Some(menu);
        }
        let mut child = w.first_child();
        while let Some(c) = child {
            child = c.next_sibling();
            stack.push(c);
        }
    }
    None
}

/// Right-click `view` over the middle of its selection through its own secondary-button
/// gesture, as a pointer press would, and return the menu that opens.
fn open_context_menu(view: &gtk::TextView) -> gtk::Popover {
    let (start, end) = view.buffer().selection_bounds().expect("a selection");
    let (r0, r1) = (view.iter_location(&start), view.iter_location(&end));
    let (x, y) = view.buffer_to_window_coords(
        gtk::TextWindowType::Widget,
        (r0.x() + r1.x()) / 2,
        r0.y() + r0.height() / 2,
    );
    let press = view
        .observe_controllers()
        .into_iter()
        .filter_map(|c| c.ok().and_downcast::<gtk::GestureClick>())
        .find(|g| g.button() == 3)
        .expect("the pane carries the right-click gesture");
    press.emit_by_name::<()>("pressed", &[&1i32, &f64::from(x), &f64::from(y)]);
    // The menu is parented above the pane, so look from the window.
    let root = view.root().expect("a rooted pane").upcast::<gtk::Widget>();
    until(Clock::Frame, "the right-click menu to open", || {
        open_popover(&root).is_some()
    });
    open_popover(&root).expect("the menu is open")
}

/// The first mapped `GtkPopover` under `root`.
fn open_popover(root: &gtk::Widget) -> Option<gtk::Popover> {
    let mut stack = vec![root.clone()];
    while let Some(w) = stack.pop() {
        if let Some(p) = w.downcast_ref::<gtk::Popover>().filter(|p| p.is_mapped()) {
            return Some(p.clone());
        }
        let mut child = w.first_child();
        while let Some(c) = child {
            child = c.next_sibling();
            stack.push(c);
        }
    }
    None
}

/// Open a menu with `open`, assert it conceals `card`, and that closing it draws `card`
/// again. `what` names the pair for the failure messages. With `kept`, also that the
/// card is still up once the close has settled, i.e. its owner did not take it down.
fn assert_menu_veils(
    open: impl FnOnce() -> gtk::Popover,
    card: &FloatingCard,
    what: &str,
    kept: bool,
) {
    assert!(
        card.is_mapped() && !is_concealed(card),
        "precondition: the {what} pop-up is up and drawn before the menu opens"
    );
    let menu = open();
    until(Clock::Frame, "the menu to map", || menu.is_mapped());
    assert!(
        is_concealed(card),
        "the {what} pop-up must not be drawn while the menu is open"
    );
    menu.popdown();
    assert!(
        !is_concealed(card),
        "the {what} pop-up must be drawn again as soon as the menu closes"
    );
    if kept {
        // Past every idle the close queues (focus restore, release), so a card some
        // later handler took down would show here.
        drain_for(Clock::Frame, TOOLTIP_HOVER_DRAIN);
        assert!(
            card.is_mapped() && !is_concealed(card),
            "the {what} pop-up must still be up after the menu closed over a selection \
             that is still there"
        );
    }
}

/// **Preview: the Annotate card hides under the document's right-click menu and under a
/// menu bar menu, and comes back after each (TDD 17.82).**
///
/// Mutation: with `menuveil::register` removed from the card's `constructed`, the first
/// "must not be drawn" assertion fails.
#[gtktest::test]
fn the_preview_annotate_card_is_not_drawn_under_a_menu() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let (win, view) = document_window("menuveilpreview");
        view.grab_focus();
        until(Clock::Frame, "the preview to take focus", || {
            view.has_focus()
        });
        let buf = view.buffer();
        let start = buf.start_iter().offset() + 10;
        buf.select_range(&buf.iter_at_offset(start), &buf.iter_at_offset(start + 5));
        let card = annotate_card(&view);
        until(Clock::Frame, "the Annotate card to come up", || {
            card.is_mapped()
        });

        assert_menu_veils(
            || open_context_menu(view.upcast_ref()),
            &card,
            "Annotate (right-click menu)",
            true,
        );

        // macOS has no in-window menu bar: its Edit menu is the system NSMenu, which no
        // GTK popover hook sees (MANUAL-TEST 17.82 records that difference).
        if let Some(bar) = state(&win).and_then(|st| st.chrome().menubar.clone()) {
            let menu = first_menu(bar.upcast_ref()).expect("the menu bar holds its menus");
            assert_menu_veils(
                || {
                    menu.popup();
                    menu.clone().upcast()
                },
                &card,
                "Annotate (menu bar)",
                true,
            );
        } else {
            if !cfg!(target_os = "macos") {
                panic!("an in-window menu bar off macOS");
            }
            println!("SKIPPED [TDD 17.82]: the menu-bar half; macOS menus are the system's");
        }
        assert!(buf.has_selection(), "the selection is untouched");
    });
}

/// **Editor: the formatting bar hides under a right-click menu and comes back (TDD
/// 17.82).** The same card type as the preview's, so the same mechanism; this checks
/// the window's one shared formatting bar is a card it reaches.
#[gtktest::test]
fn the_editor_formatting_bar_is_not_drawn_under_a_menu() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let (win, _view) = document_window("menuveileditor");
        crate::window::change_action_state(&win, "view-mode", &"edit".to_variant());
        let st = state(&win).expect("state");
        let editor = st.editor.clone();
        until(Clock::Frame, "the editor to lay out", || {
            editor.height() > 0
        });
        editor.grab_focus();
        until(Clock::Frame, "the editor to take focus", || {
            editor.has_focus()
        });
        let buf = &st.editor_buf;
        buf.select_range(&buf.iter_at_offset(12), &buf.iter_at_offset(18));
        let bar = st.chrome().format_overlay.clone();
        until(Clock::Frame, "the formatting bar to come up", || {
            bar.is_mapped()
        });

        assert_menu_veils(
            || open_context_menu(editor.upcast_ref()),
            &bar,
            "formatting bar (right-click menu)",
            // Kept: the menu hands the focus back to the editor when it closes holding
            // it. Without that, GTK's fallback put it on the toolbar's first button and the
            // focus gate took the bar down (MEASURED, Linux 4.6.9; Windows 4.24.1).
            true,
        );
        assert!(
            editor.has_focus(),
            "closing the menu returns the focus to the editor it was opened on"
        );
        assert!(buf.has_selection(), "the selection is untouched");
    });
}

/// **A comment card being written is concealed under a right-click menu and comes back
/// with its draft when the menu closes (TDD 17.82).** The comment card is not a floating
/// card but an overlay child its owner conceals itself when its text scrolls away, so
/// this checks the veil reaches it through that owner's own concealment.
///
/// Mutation: with `reveal_card` setting the opacity itself again (bypassing the veil),
/// the "must not be drawn" assertion fails.
#[gtktest::test]
fn a_comment_card_being_written_is_not_drawn_under_a_menu() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let (win, view) = document_window("menuveilcomment");
        view.grab_focus();
        until(Clock::Frame, "the preview to take focus", || {
            view.has_focus()
        });
        let buf = view.buffer();
        let start = buf.start_iter().offset() + 10;
        buf.select_range(&buf.iter_at_offset(start), &buf.iter_at_offset(start + 5));
        crate::window::update_annotate_action_state(&win);
        win.lookup_action("annotate")
            .expect("win.annotate")
            .activate(None);
        until(Clock::Frame, "the comment card to take the focus", || {
            GtkWindowExt::focus(&win).is_some_and(|f| {
                f.has_css_class(crate::widgets::comment_entry::COMMENT_FIELD_CLASS)
            })
        });
        let field = GtkWindowExt::focus(&win)
            .and_downcast::<sourceview::View>()
            .expect("the card's field holds the focus");
        crate::widgets::comment_entry::set_comment_text(&field, "draft");
        let mut card = field.clone().upcast::<gtk::Widget>();
        while !card.has_css_class(crate::window::ANNOTATION_CARD_CLASS) {
            card = card.parent().expect("the field sits in the comment card");
        }
        assert!(
            card.is_mapped() && !is_concealed(&card),
            "precondition: the comment card is up and drawn"
        );

        let menu = open_context_menu(view.upcast_ref());
        assert!(
            is_concealed(&card),
            "the comment card must not be drawn while the menu is open"
        );
        menu.popdown();
        drain_for(Clock::Frame, TOOLTIP_HOVER_DRAIN);
        assert!(
            card.is_mapped() && !is_concealed(&card),
            "the comment card is drawn again, still open, when the menu closes"
        );
        assert_eq!(
            crate::widgets::comment_entry::comment_text(&field),
            "draft",
            "the draft survives"
        );
    });
}

/// **Escape that hands the focus to the menu bar still leaves the reader in the editor,
/// with the formatting bar up (TDD 9.42).** On Linux/X11, Escape with the pointer outside
/// the menu's rows makes GTK focus a menu-bar item as the menu hides, before `closed`
/// (MEASURED, driven: the bar hears a pointer enter at the pointer's popover-relative
/// position and its hover-switch grabs the focus). That focus move is planted here, as
/// GTK's own `set_active_item` makes it: a grab on the bar's first item, the menu still
/// open.
///
/// Mutation: dropping `on_an_idle_menubar` from the focus return leaves the focus on the
/// menu bar and the formatting bar down.
#[gtktest::test]
fn a_menu_bar_item_taking_the_focus_as_the_menu_closes_gives_it_back() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let (win, _view) = document_window("menuveilmenubar");
        crate::window::change_action_state(&win, "view-mode", &"edit".to_variant());
        let st = state(&win).expect("state");
        let editor = st.editor.clone();
        until(Clock::Frame, "the editor to lay out", || {
            editor.height() > 0
        });
        editor.grab_focus();
        until(Clock::Frame, "the editor to take focus", || {
            editor.has_focus()
        });
        let buf = &st.editor_buf;
        buf.select_range(&buf.iter_at_offset(12), &buf.iter_at_offset(18));
        let bar = st.chrome().format_overlay.clone();
        until(Clock::Frame, "the formatting bar to come up", || {
            bar.is_mapped()
        });
        // macOS has no in-window menu bar (its menus are the system's), so there is no
        // menu-bar item for the X11 crossing this test plants to land on.
        let Some(menubar) = st.chrome().menubar.clone() else {
            if !cfg!(target_os = "macos") {
                panic!("an in-window menu bar off macOS");
            }
            println!("SKIPPED [TDD 9.42]: the menu-bar focus half; macOS menus are the system's");
            return;
        };
        let item = menubar.first_child().expect("the menu bar's first item");

        let menu = open_context_menu(editor.upcast_ref());
        // What GTK's hover-switch does on the enter it hears as the menu hides.
        assert!(
            item.grab_focus(),
            "precondition: a menu-bar item takes the focus"
        );
        menu.popdown();
        drain_for(Clock::Frame, TOOLTIP_HOVER_DRAIN);
        assert!(
            editor.has_focus(),
            "the focus must come back to the editor, not stay on the menu bar"
        );
        assert!(
            bar.is_mapped() && !is_concealed(&bar),
            "the formatting bar must still be up over the selection"
        );
    });
}

/// **Escape on the preview's menu leaves a partial selection in a table cell as it was
/// (TDD 9.42).** The cell is a selectable label that kept the focus through the
/// right-click, so the menu hands the focus back to it as it closes. A programmatic
/// grab on such a label selects all of its text (`gtk-label-select-on-focus`,
/// `gtklabel.c` `gtk_label_grab_focus`), which turned "conten" into the whole cell.
///
/// Mutation: dropping `without_select_on_focus` from the focus return reads (0, 14).
#[gtktest::test]
fn escape_on_the_menu_keeps_a_partial_selection_in_a_table_cell() {
    const TABLE: &str = "| Width | Note |\n|---|---|\n| 814 | content column |\n";
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let (win, view) = document_window_over("menuveilcell", TABLE);
        let labels = crate::preview::scrib_labels(&view).expect("the preview's cell labels");
        let cell = labels
            .borrow()
            .iter()
            .find(|l| l.text() == "content column")
            .cloned()
            .expect("the 'content column' cell");
        until(Clock::Frame, "the cell to map", || cell.is_mapped());
        cell.grab_focus();
        until(Clock::Frame, "the cell to take the focus", || {
            cell.has_focus()
        });
        // What a drag over "conten" leaves.
        cell.select_region(0, 6);
        assert_eq!(cell.selection_bounds(), Some((0, 6)), "precondition");

        let press = view
            .observe_controllers()
            .into_iter()
            .filter_map(|c| c.ok().and_downcast::<gtk::GestureClick>())
            .find(|g| g.button() == 3)
            .expect("the pane carries the right-click gesture");
        press.emit_by_name::<()>("pressed", &[&1i32, &20f64, &20f64]);
        let root = view.root().expect("a rooted pane").upcast::<gtk::Widget>();
        until(Clock::Frame, "the right-click menu to open", || {
            open_popover(&root).is_some()
        });
        let menu = open_popover(&root).expect("the menu is open");
        until(Clock::Frame, "the menu to take the focus", || {
            gtk::prelude::GtkWindowExt::focus(&win).is_some_and(|f| f.is_ancestor(&menu))
        });
        // What Escape does: GTK's popover binding pops it down.
        menu.popdown();
        drain_for(Clock::Frame, TOOLTIP_HOVER_DRAIN);

        assert!(cell.has_focus(), "the focus must come back to the cell");
        assert_eq!(
            cell.selection_bounds(),
            Some((0, 6)),
            "the cell's partial selection must be kept as it was"
        );
    });
}
