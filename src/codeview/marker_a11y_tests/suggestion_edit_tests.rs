//! A suggested edit's card in a real window: Edit Suggestion opens on what the
//! suggestion adds, as written, and saving rewrites only that side (TDD 17.78).

use super::{find_button, find_descendant_where, hitbox_count, settle};
use crate::annotations::Direction;
use crate::codeview::markerrows::{EDIT_NOTE, EDIT_SUGGESTION};
use crate::codeview::CodePreviewView;
use gtk::prelude::*;

/// Open the only chip's card in a window showing `doc`, returning the window and view.
fn open_card(id: &str, doc: &str) -> (gtk::ApplicationWindow, CodePreviewView) {
    let app = crate::window::testkit::test_app(&format!(
        "com.extollit.scribobulate.integrationtest.{id}"
    ));
    let win = crate::window::new_window(&app, id, doc, None);
    let view = super::find_descendant::<CodePreviewView>(&win).expect("the preview view");
    settle("the chip to paint", || hitbox_count(&view) == 1);
    assert!(view.open_stepped_marker_popover(0, Direction::Next));
    settle("the card to open", || view.has_open_marker_popover());
    (win, view)
}

fn card(view: &CodePreviewView) -> crate::codeview::card::AnnotationCard {
    use gtk::subclass::prelude::*;
    view.imp()
        .marker_card
        .borrow()
        .clone()
        .expect("the card exists once opened")
}

/// The field on the editor page now showing.
fn shown_field(view: &CodePreviewView) -> sourceview::View {
    let mut found = None;
    settle("an editor page to show", || {
        found = find_descendant_where::<sourceview::View>(&card(view), |f| f.is_mapped());
        found.is_some()
    });
    found.unwrap()
}

#[gtktest::test]
fn edit_suggestion_rewrites_what_a_replacement_adds_and_keeps_the_card_open() {
    let (win, view) = open_card("editsuggest", "A {~~cat~>**dog**~~}{>>pet<<} sat.\n");
    assert!(
        find_button(&card(&view), EDIT_NOTE).is_some(),
        "the note stays editable"
    );
    find_button(&card(&view), EDIT_SUGGESTION)
        .expect("a replacement offers Edit Suggestion")
        .emit_clicked();
    let field = shown_field(&view);
    assert_eq!(
        crate::widgets::comment_entry::comment_text(&field),
        "**dog**",
        "the field holds the new side as written, formatting and all"
    );
    // Opened selected, so what is typed replaces the old new side (TDD 17.78).
    crate::widgets::comment_entry::assert_opened_at(
        &field,
        crate::widgets::comment_entry::OpenAt::SelectAll,
    );
    crate::widgets::comment_entry::type_as_reader(&field, "*fox*");
    crate::widgets::comment_entry::press_key(&field, gtk::gdk::Key::Return);
    let source = || crate::window::document_source(&win).unwrap_or_default();
    settle("the new side to reach the document", || {
        source() == "A {~~cat~>*fox*~~}{>>pet<<} sat.\n"
    });
    settle("the card to come back on the edited suggestion", || {
        view.has_open_marker_popover() && find_button(&card(&view), EDIT_SUGGESTION).is_some()
    });
    crate::testpump::destroy_after_tooltip_delay(win.upcast_ref(), || {
        view.popdown_marker_popover()
    });
}

#[gtktest::test]
fn only_an_addition_or_a_replacement_offers_edit_suggestion() {
    for (id, doc, offered) in [
        ("editsuggest-ins", "A {++dog++} sat.\n", true),
        ("editsuggest-del", "A {--dog--} sat.\n", false),
        ("editsuggest-hl", "A {==dog==} sat.\n", false),
    ] {
        let (win, view) = open_card(id, doc);
        assert_eq!(
            find_button(&card(&view), EDIT_SUGGESTION).is_some(),
            offered,
            "{doc:?}"
        );
        assert!(find_button(&card(&view), EDIT_NOTE).is_some(), "{doc:?}");
        crate::testpump::destroy_after_tooltip_delay(win.upcast_ref(), || {
            view.popdown_marker_popover()
        });
    }
}

/// TDD 17.78, operator decision: Save over text holding the construct's closer writes
/// nothing, keeps the card on the field with the text exactly as typed, and says why.
/// Before, `a~~}b` was saved as `a~~ }b` and the card closed.
#[gtktest::test]
fn a_typed_closer_is_refused_and_the_text_kept() {
    let doc = "A {~~cat~>dog~~}{>>pet<<} sat.\n";
    let (win, view) = open_card("editsuggest-closer", doc);
    find_button(&card(&view), EDIT_SUGGESTION)
        .expect("a replacement offers Edit Suggestion")
        .emit_clicked();
    let field = shown_field(&view);
    settle("the edit page to be laid out", || {
        field.height() > 0 && card(&view).width() > 0
    });
    let (opened_width, opened_height) = (card(&view).width(), card(&view).height());
    crate::widgets::comment_entry::set_comment_text(&field, "a~~}b");
    crate::widgets::comment_entry::press_key(&field, gtk::gdk::Key::Return);
    crate::testpump::drain_for(
        crate::testpump::Clock::Frame,
        std::time::Duration::from_millis(400),
    );
    assert_eq!(
        crate::window::document_source(&win).unwrap_or_default(),
        doc,
        "a refused Save writes nothing"
    );
    assert!(
        view.has_open_marker_popover() && field.is_mapped(),
        "the card stays open on the field"
    );
    assert_eq!(
        crate::widgets::comment_entry::comment_text(&field),
        "a~~}b",
        "the typed text is untouched"
    );
    let why = find_descendant_where::<gtk::Label>(&card(&view), |l| {
        l.widget_name() == crate::widgets::comment_entry::REFUSAL_LABEL && l.is_mapped()
    })
    .expect("the edit page shows a refusal message");
    assert!(
        why.is_mapped() && why.label().contains("~~}"),
        "the card says why, naming the closer: {:?}",
        why.label()
    );
    assert_eq!(
        card(&view).width(),
        opened_width,
        "the message wraps within the card, which does not widen to fit it"
    );
    // The rows' scroller asks the message's height at its natural width, so a natural
    // width narrower than the card made it a word per line and the card a dozen empty
    // lines taller. It grows by the message, as drawn, and its spacing.
    let (_, one_line) = why.create_pango_layout(Some("0")).pixel_size();
    assert!(
        why.height() > one_line && card(&view).height() <= opened_height + why.height() + 8,
        "the card grows by the wrapped message alone ({} → {}, message {} tall)",
        opened_height,
        card(&view).height(),
        why.height()
    );
    crate::testpump::destroy_after_tooltip_delay(win.upcast_ref(), || {
        view.popdown_marker_popover()
    });
}

/// Every capped text area on `card` that is showing: the claim, the change's lines and
/// the comment, each a `GtkScrolledWindow` around its label (`cardscroll::bounded_text`).
fn capped_areas(root: &gtk::Widget, out: &mut Vec<(gtk::ScrolledWindow, gtk::Label)>) {
    let mut child = root.first_child();
    while let Some(c) = child {
        if let Ok(area) = c.clone().downcast::<gtk::ScrolledWindow>() {
            let label = area
                .child()
                .and_then(|v| v.first_child())
                .and_downcast::<gtk::Label>();
            if let (Some(label), true) = (label, area.is_mapped()) {
                out.push((area, label));
            }
        }
        capped_areas(&c, out);
        child = c.next_sibling();
    }
}

/// `label`'s own height at its width: what its text needs. Its allocation is no measure of
/// that, since the scroller's viewport stretches it to the area's height.
fn text_height(label: &gtk::Label) -> i32 {
    label.measure(gtk::Orientation::Vertical, label.width()).0
}

/// TDD 17.60, 17.67: a suggested edit's card has no empty space between its text and its
/// buttons. Each line that fits its cap takes exactly its text's height — a capped area
/// used to be never shorter than its scrollbar's minimum length (46 px against a 19 px
/// line), so every one-line quote and note carried a blank band, and a note-less
/// suggestion an empty one above its buttons — and a card with no note shows no line for
/// one. Under the app's theme, since the scrollbar's length is the theme's.
#[gtktest::test]
fn a_suggestion_card_has_no_gap_between_its_text_and_its_buttons() {
    let _sheet = crate::window::testkit::ThemeSheet::install(&crate::theme::active());
    for (id, doc, areas) in [
        // "Replace:", "With:", the note.
        ("gap-note", "A {~~cat~>dog~~}{>>pet<<} sat.\n", 3),
        // No note, so no line for one.
        ("gap-nonote", "A {~~cat~>dog~~} sat.\n", 2),
        (
            "gap-three",
            "We propose {++adding a staging gate++}, removing {--the manual approval \
             step--}, and changing the cache from {~~30s~>5s~~}.\n",
            4,
        ),
    ] {
        let (win, view) = open_card(id, doc);
        let mut found = Vec::new();
        settle("the card's text to be laid out", || {
            found.clear();
            capped_areas(card(&view).upcast_ref(), &mut found);
            found.len() == areas && found.iter().all(|(_, l)| l.width() > 0)
        });
        // The policy is set in an idle after the allocation; let it land.
        crate::testpump::drain_for(
            crate::testpump::Clock::Frame,
            std::time::Duration::from_millis(200),
        );
        for (area, label) in &found {
            assert_eq!(
                area.height(),
                text_height(label),
                "{id}: {:?} sits in exactly its own height",
                label.label()
            );
        }
        crate::testpump::destroy_after_tooltip_delay(win.upcast_ref(), || {
            view.popdown_marker_popover()
        });
    }
}

/// The other half of TDD 17.60: text longer than its cap still scrolls inside the card,
/// with a scrollbar, at the cap's height.
#[gtktest::test]
fn a_long_suggestion_still_scrolls_inside_its_cap() {
    let _sheet = crate::window::testkit::ThemeSheet::install(&crate::theme::active());
    let long = "and then some more words ".repeat(40);
    let doc = format!("A {{~~{long}~>dog~~}} sat.\n");
    let (win, view) = open_card("gap-long", &doc);
    let mut found = Vec::new();
    settle("the long side to take a scrollbar", || {
        found.clear();
        capped_areas(card(&view).upcast_ref(), &mut found);
        found
            .iter()
            .any(|(a, _)| a.vscrollbar_policy() == gtk::PolicyType::Automatic)
    });
    let (area, label) = found
        .iter()
        .find(|(a, _)| a.vscrollbar_policy() == gtk::PolicyType::Automatic)
        .expect("the long side");
    assert!(
        area.height() < text_height(label),
        "capped below its text ({} < {})",
        area.height(),
        text_height(label)
    );
    crate::testpump::destroy_after_tooltip_delay(win.upcast_ref(), || {
        view.popdown_marker_popover()
    });
}
