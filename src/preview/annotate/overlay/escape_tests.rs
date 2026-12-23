//! Escape takes the Annotate pop-up down, as it does the editor's formatting bar.

use super::{action_card_of, ACTION_CARD_ESCAPE_NAME};
use crate::codeview::CodePreviewView;
use crate::testpump::{destroy_after_tooltip_delay, until, until_or_for, Clock};
use crate::widgets::floating_card::FloatingCardExt;
use gtk::prelude::*;
use std::time::Duration;

/// Press Escape on the pane's own key controller, and say whether it claimed the key.
fn press_escape(pane: &gtk::Widget) -> bool {
    let controllers = pane.observe_controllers();
    let key = (0..controllers.n_items())
        .filter_map(|i| {
            controllers
                .item(i)
                .and_downcast::<gtk::EventControllerKey>()
        })
        .find(|c| c.name().as_deref() == Some(ACTION_CARD_ESCAPE_NAME))
        .expect("the pane answers Escape for its Annotate pop-up");
    key.emit_by_name(
        "key-pressed",
        &[
            &gtk::gdk::Key::Escape,
            &0u32,
            &gtk::gdk::ModifierType::empty(),
        ],
    )
}

/// Before the fix the pop-up had no Escape at all: it stayed up over the selection until
/// the reader clicked or scrolled. The selection stays, so the pop-up must also not come
/// back over it by itself, and a second Escape is left for whatever else wants the key
/// (the find bar). Mutation: dropping `wire_action_card_escape` fails this.
#[gtktest::test]
fn escape_closes_the_annotate_pop_up_and_keeps_the_selection() {
    let win = gtk::Window::new();
    let pane = crate::preview::render(
        None,
        "The cat sat.\n",
        None,
        1.0,
        false,
        &crate::fold::FoldState::default(),
    );
    let view = pane
        .downcast_ref::<gtk::Overlay>()
        .and_then(|o| o.child())
        .and_downcast::<gtk::ScrolledWindow>()
        .and_then(|s| s.child())
        .and_downcast::<CodePreviewView>()
        .expect("the preview view");
    view.set_annotation_sink(std::rc::Rc::new(|_| {}));
    win.set_default_size(700, 400);
    win.set_child(Some(&pane));
    win.present();
    until(Clock::Frame, "the preview to map", || view.height() > 0);
    let card = action_card_of(&view).expect("the action card");
    assert!(
        !press_escape(&pane),
        "with no pop-up up, Escape is not ours"
    );

    let buf = view.buffer();
    buf.select_range(&buf.iter_at_offset(4), &buf.iter_at_offset(7));
    until(Clock::Frame, "the pop-up to rise", || card.is_visible());

    // From one of the pop-up's own buttons, whose hiding would strand the focus.
    assert!(card.child_focus(gtk::DirectionType::TabForward));
    assert!(press_escape(&pane), "Escape closes the pop-up");
    assert!(!card.is_visible(), "the pop-up is down");
    assert!(
        gtk::prelude::GtkWindowExt::focus(&win).is_some_and(|f| f == view),
        "the focus went back to the preview"
    );
    assert!(buf.has_selection(), "the selection stays");
    let back = until_or_for(Clock::Frame, Duration::from_millis(600), || {
        card.is_visible()
    });
    assert!(
        !back,
        "the pop-up came back over the selection it was closed on"
    );
    assert!(!press_escape(&pane), "the next Escape is not ours");
    destroy_after_tooltip_delay(&win, move || card.popdown());
}
