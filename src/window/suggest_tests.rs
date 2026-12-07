//! TDD 17.79: `win.suggest` writes a suggested addition, replacement or deletion over the
//! selection, from either pane, through a real window.

use super::*;
use crate::testpump::{drain_for, until, Clock};
use crate::widgets::comment_entry::OpenAt;
use std::time::Duration;

/// Long enough for a deferred write (an idle) to run.
const SETTLE: Duration = Duration::from_millis(300);
const DOC: &str = "The cat sat.\n\nA dog ran.\n";

fn document_window(id: &str) -> (ApplicationWindow, crate::codeview::CodePreviewView) {
    window_over(id, DOC)
}

fn window_over(id: &str, doc: &str) -> (ApplicationWindow, crate::codeview::CodePreviewView) {
    let app = crate::window::testkit::test_app(&format!(
        "com.extollit.scribobulate.integrationtest.{id}"
    ));
    let win = crate::window::new_window(&app, id, doc, None);
    win.present();
    let view = crate::window::zoom::get_preview_view(&win).expect("a preview");
    until(Clock::Frame, "the preview to lay out", || view.height() > 0);
    (win, view)
}

/// Select `needle` in the preview's text.
fn select_in_preview(view: &crate::codeview::CodePreviewView, needle: &str) {
    let buf = view.buffer();
    let text = crate::saferizer::BufferText::of(&buf).into_string();
    let at = text[..text.find(needle).unwrap()].chars().count() as i32;
    let len = needle.chars().count() as i32;
    buf.select_range(&buf.iter_at_offset(at), &buf.iter_at_offset(at + len));
}

/// Activate `win.suggest::<kind>`, which the selection must have enabled.
fn suggest(win: &ApplicationWindow, kind: crate::annotate::suggest::SuggestKind) {
    crate::window::update_annotate_action_state(win);
    let action = win.lookup_action("suggest").expect("win.suggest");
    assert!(
        action.is_enabled(),
        "precondition: a selection enables win.suggest"
    );
    assert!(
        win.lookup_action(crate::window::ANNOTATE_AVAILABLE)
            .is_some_and(|a| a.is_enabled()),
        "the submenu row is live with its items"
    );
    action.activate(Some(&kind.target().to_variant()));
}

/// The card's field, once it has the focus, holding `expected` and opened as `at` says;
/// then `typed` as a reader types it, + Enter. Returns the card's width as it opened.
fn type_into_card(win: &ApplicationWindow, expected: &str, at: OpenAt, typed: &str) -> i32 {
    until(Clock::Frame, "the card to take the focus", || {
        GtkWindowExt::focus(win)
            .is_some_and(|f| f.has_css_class(crate::widgets::comment_entry::COMMENT_FIELD_CLASS))
    });
    let field = GtkWindowExt::focus(win)
        .and_downcast::<sourceview::View>()
        .expect("the card's field holds the focus");
    assert_eq!(
        crate::widgets::comment_entry::comment_text(&field),
        expected
    );
    crate::widgets::comment_entry::assert_opened_at(&field, at);
    until(Clock::Frame, "the card to be laid out", || {
        card_of(&field).width() > 0
    });
    let opened_width = card_of(&field).width();
    crate::widgets::comment_entry::type_as_reader(&field, typed);
    assert!(crate::widgets::comment_entry::press_key(
        &field,
        gtk::gdk::Key::Return
    ));
    drain_for(Clock::Frame, SETTLE);
    opened_width
}

/// The Create card holding `field`.
fn card_of(field: &sourceview::View) -> gtk::Widget {
    let mut at = field.parent();
    while let Some(w) = at {
        if w.has_css_class(crate::window::ANNOTATION_CARD_CLASS) {
            return w;
        }
        at = w.parent();
    }
    panic!("the field sits in an annotation card")
}

fn source(win: &ApplicationWindow) -> String {
    crate::window::document_source(win).unwrap_or_default()
}

#[gtktest::test]
fn each_suggestion_is_written_from_the_preview() {
    use crate::annotate::suggest::SuggestKind;
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let (win, view) = document_window("suggestpreview");
        select_in_preview(&view, "cat");
        suggest(&win, SuggestKind::Delete);
        until(Clock::Frame, "the deletion", || {
            source(&win).contains("{--cat--}")
        });

        select_in_preview(&view, "dog");
        suggest(&win, SuggestKind::Replace);
        type_into_card(&win, "dog", OpenAt::SelectAll, "fox");
        until(Clock::Frame, "the replacement", || {
            source(&win).contains("A {~~dog~>fox~~} ran.")
        });

        select_in_preview(&view, "ran");
        suggest(&win, SuggestKind::Add);
        type_into_card(&win, "", OpenAt::End, " away");
        until(Clock::Frame, "the addition", || {
            source(&win).contains("ran{++ away++}.")
        });

        // Across two paragraphs: refused, nothing written.
        let before = source(&win);
        let buf = view.buffer();
        buf.select_range(&buf.start_iter(), &buf.end_iter());
        suggest(&win, SuggestKind::Delete);
        drain_for(Clock::Frame, SETTLE);
        assert_eq!(source(&win), before);
        // GTK4Rs/AP-117: the popover's tooltip timeout fires before the barrier destroys.
        crate::testpump::drain_for(
            crate::testpump::Clock::Frame,
            crate::testpump::TOOLTIP_HOVER_DRAIN,
        );
    });
}

#[gtktest::test]
fn a_suggestion_is_written_from_the_editor() {
    use crate::annotate::suggest::SuggestKind;
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let (win, _view) = document_window("suggesteditor");
        crate::window::change_action_state(&win, "view-mode", &"edit".to_variant());
        let st = state(&win).expect("state");
        let editor = st.editor.clone();
        until(Clock::Frame, "the editor to lay out", || {
            editor.height() > 0
        });
        editor.grab_focus();
        let buf = st.editor_buf.clone();
        let at = DOC.find("cat").unwrap() as i32;
        buf.select_range(&buf.iter_at_offset(at), &buf.iter_at_offset(at + 3));
        suggest(&win, SuggestKind::Replace);
        type_into_card(&win, "cat", OpenAt::SelectAll, "dog");
        until(Clock::Frame, "the replacement", || {
            source(&win).starts_with("The {~~cat~>dog~~} sat.")
        });
        // GTK4Rs/AP-117: the popover's tooltip timeout fires before the barrier destroys.
        crate::testpump::drain_for(
            crate::testpump::Clock::Frame,
            crate::testpump::TOOLTIP_HOVER_DRAIN,
        );
    });
}

/// The toolbar's Annotate section (TDD 17.80): hidden by default, its four buttons are the
/// Edit ▸ Annotate items, grey without a selection, and a click writes the same thing the
/// menu item does.
#[gtktest::test]
fn the_toolbar_annotate_section_drives_the_same_commands() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let (win, view) = document_window("suggesttoolbar");
        let at = crate::app::TBTN_SECTION_IDS
            .iter()
            .position(|id| *id == "annotate")
            .expect("an annotate section");
        let items = crate::winstate::chrome(&win)
            .expect("chrome")
            .toolbar_sections[at]
            .clone();
        assert!(
            items.iter().all(|w| !w.is_visible()),
            "the Annotate section is hidden on a fresh profile"
        );
        let buttons: Vec<gtk::Button> = items
            .iter()
            .filter_map(|w| w.clone().downcast::<gtk::Button>().ok())
            .collect();
        let bound: Vec<_> = buttons
            .iter()
            .map(|b| {
                (
                    b.icon_name().map(|l| l.to_string()),
                    b.action_name().map(|a| a.to_string()),
                    b.action_target_value().and_then(|t| t.get::<String>()),
                )
            })
            .collect();
        let expected: Vec<_> = crate::app::ANNOTATE_SUBMENU
            .iter()
            .map(|i| {
                (
                    Some(i.icon.name().to_string()),
                    Some(i.action.to_string()),
                    i.target.map(str::to_string),
                )
            })
            .collect();
        assert_eq!(
            bound, expected,
            "the section's buttons are the submenu's items"
        );
        let format_at = crate::app::TBTN_SECTION_IDS
            .iter()
            .position(|id| *id == "format")
            .expect("a format section");
        assert!(
            crate::winstate::chrome(&win)
                .expect("chrome")
                .toolbar_sections[format_at]
                .iter()
                .filter_map(|w| w.dynamic_cast_ref::<gtk::Actionable>())
                .all(|a| a.action_name().as_deref() != Some("win.annotate")),
            "Comment is in the Annotate section, not the Format section"
        );

        let app = win.application().expect("an application");
        app.change_action_state(
            &toolbarchrome::section_action("annotate"),
            &true.to_variant(),
        );
        drain_for(Clock::Frame, SETTLE);
        assert!(
            items.iter().all(|w| w.is_visible()),
            "View ▸ Toolbar ▸ Annotate shows it"
        );

        crate::window::update_annotate_action_state(&win);
        assert!(
            buttons.iter().all(|b| !b.is_sensitive()),
            "with nothing selected every Annotate button is grey"
        );

        select_in_preview(&view, "cat");
        crate::window::update_annotate_action_state(&win);
        let delete = buttons
            .iter()
            .find(|b| b.tooltip_text().is_some_and(|t| t.starts_with("Delete (")))
            .expect("a Delete button");
        assert!(delete.is_sensitive(), "a selection enables the section");
        delete.emit_clicked();
        until(Clock::Frame, "the deletion", || {
            source(&win).contains("{--cat--}")
        });
        // GTK4Rs/AP-117: the popover's tooltip timeout fires before the barrier destroys.
        crate::testpump::drain_for(
            crate::testpump::Clock::Frame,
            crate::testpump::TOOLTIP_HOVER_DRAIN,
        );
    });
}

/// A replacement in one table cell, then another in the next row's cell: each card opens
/// holding its own cell's text and writes over it. A suggestion changes a cell's text
/// while the body buffer stays identical (the table is one anchor), so the preview's
/// in-place refresh must hand every live cell its new source map — a cell left with the
/// old one resolved the second selection one byte early, onto the space before it.
#[gtktest::test]
fn successive_replacements_in_one_table_each_land_on_their_cell() {
    use crate::annotate::suggest::SuggestKind;
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let (win, view) = window_over(
            "suggestcells",
            "| # | Target |\n|---|---|\n| 1 | P |\n| 2 | P |\n",
        );
        for (typed, expected) in [
            ("G", "| 1 | {~~P~>G~~} |\n| 2 | P |"),
            ("GP", "| 1 | {~~P~>G~~} |\n| 2 | {~~P~>GP~~} |"),
        ] {
            until(Clock::Frame, "the table's cells to lay out", || {
                crate::preview::scrib_labels(&view)
                    .is_some_and(|l| l.borrow().iter().any(|c| c.text() == "P" && c.width() > 0))
            });
            let cell = crate::preview::scrib_labels(&view)
                .expect("the table registered its cells")
                .borrow()
                .iter()
                .find(|l| l.text() == "P")
                .cloned()
                .expect("a cell reading P");
            cell.select_region(0, 1);
            suggest(&win, SuggestKind::Replace);
            type_into_card(&win, "P", OpenAt::SelectAll, typed);
            until(Clock::Frame, "the replacement", || {
                source(&win).contains(expected)
            });
        }
        // GTK4Rs/AP-117: the popover's tooltip timeout fires before the barrier destroys.
        crate::testpump::drain_for(
            crate::testpump::Clock::Frame,
            crate::testpump::TOOLTIP_HOVER_DRAIN,
        );
    });
}

/// The shown refusal message nearest `field`: searched under each ancestor in turn.
fn shown_refusal(field: &sourceview::View) -> Option<gtk::Label> {
    fn under(w: &gtk::Widget) -> Option<gtk::Label> {
        if let Some(l) = w.downcast_ref::<gtk::Label>() {
            if l.widget_name() == crate::widgets::comment_entry::REFUSAL_LABEL && l.is_mapped() {
                return Some(l.clone());
            }
        }
        let mut child = w.first_child();
        while let Some(c) = child {
            if let Some(found) = under(&c) {
                return Some(found);
            }
            child = c.next_sibling();
        }
        None
    }
    let mut at = field.parent();
    while let Some(w) = at {
        if let Some(found) = under(&w) {
            return Some(found);
        }
        at = w.parent();
    }
    None
}

/// What a refused Save is checked against: the document before it, what was typed, the
/// closer the message must name, and the card's width as it opened.
struct Refused<'a> {
    before: &'a str,
    typed: &'a str,
    closer: &'a str,
    opened_width: i32,
}

/// After a Save that must be refused: nothing written, the field still holding the focus
/// and the typed text, and a message naming the closer shown, wrapped within the card's
/// width as it opened — the card does not widen to fit it.
fn assert_refused(win: &ApplicationWindow, refused: &Refused, what: &str) {
    let Refused {
        before,
        typed,
        closer,
        opened_width,
    } = *refused;
    assert_eq!(source(win), before, "{what}: a refused Save writes nothing");
    let field = GtkWindowExt::focus(win)
        .and_downcast::<sourceview::View>()
        .unwrap_or_else(|| panic!("{what}: the card's field still holds the focus"));
    assert_eq!(
        crate::widgets::comment_entry::comment_text(&field),
        typed,
        "{what}: the typed text is untouched"
    );
    let why = shown_refusal(&field).unwrap_or_else(|| panic!("{what}: the card says why"));
    assert!(
        why.label().contains(closer),
        "{what}: the message names the closer: {:?}",
        why.label()
    );
    until(Clock::Frame, "the message to be laid out", || {
        why.width() > 0
    });
    let card = card_of(&field);
    assert_eq!(
        card.width(),
        opened_width,
        "{what}: the card keeps its width while the message shows"
    );
    let (_, one_line) = why.create_pango_layout(Some("0")).pixel_size();
    assert!(
        why.width() <= card.width() && why.height() > one_line,
        "{what}: the message wraps within the card ({}x{} in a card {} wide)",
        why.width(),
        why.height(),
        card.width()
    );
}

/// TDD 17.79, operator decision: a new addition or replacement whose typed text holds its
/// own closer is refused, from either pane: nothing written, the card open on the text as
/// typed, the reason under it. Before, the closer was written with a space wedged in.
#[gtktest::test]
fn a_new_suggestion_holding_its_closer_is_refused_and_the_text_kept() {
    use crate::annotate::suggest::SuggestKind;
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let (win, view) = document_window("suggestrefuse");

        select_in_preview(&view, "dog");
        suggest(&win, SuggestKind::Replace);
        let opened_width = type_into_card(&win, "dog", OpenAt::SelectAll, "a~~}b");
        let refused = Refused {
            before: DOC,
            typed: "a~~}b",
            closer: "~~}",
            opened_width,
        };
        assert_refused(&win, &refused, "preview replacement");
        crate::widgets::comment_entry::set_comment_text(
            &GtkWindowExt::focus(&win)
                .and_downcast::<sourceview::View>()
                .expect("the field"),
            "fox",
        );
        assert!(
            GtkWindowExt::focus(&win)
                .and_downcast::<sourceview::View>()
                .and_then(|f| shown_refusal(&f))
                .is_none(),
            "changing the text takes the message away"
        );

        crate::window::change_action_state(&win, "view-mode", &"edit".to_variant());
        let st = state(&win).expect("state");
        let editor = st.editor.clone();
        until(Clock::Frame, "the editor to lay out", || {
            editor.height() > 0
        });
        editor.grab_focus();
        let buf = st.editor_buf.clone();
        let at = DOC.find("cat").unwrap() as i32;
        buf.select_range(&buf.iter_at_offset(at), &buf.iter_at_offset(at + 3));
        suggest(&win, SuggestKind::Add);
        let opened_width = type_into_card(&win, "", OpenAt::End, "x++}y");
        let refused = Refused {
            before: DOC,
            typed: "x++}y",
            closer: "++}",
            opened_width,
        };
        assert_refused(&win, &refused, "editor addition");
        // GTK4Rs/AP-117: the popover's tooltip timeout fires before the barrier destroys.
        crate::testpump::drain_for(
            crate::testpump::Clock::Frame,
            crate::testpump::TOOLTIP_HOVER_DRAIN,
        );
    });
}
