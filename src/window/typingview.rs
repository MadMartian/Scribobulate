//! A key that moves the editor's caret while it is out of view brings it into view, also
//! while GTK is still measuring a new layout (TDD 7.15c).
//!
//! GTK scrolls to the caret itself, by animating the scroll position. Each batch of lines
//! it measures above the view writes that position, which ends the animation where it is
//! (`gtk_text_view_value_changed` through `changed_handler`, the same in 4.6.9 and 4.22.5).
//! So after a resize or a change of view the first keys left the reader up to where they
//! had been before. MEASURED: within 0 to 0.1 s of a resize, every time.
//!
//! So the key counts as a command that goes to the caret
//! ([`super::panestay::note_navigation_then`]), which ends a hold on the old place, and the
//! scroll is made again once the lines are measured, unless the reader has scrolled.

use super::*;
use crate::saferizer::viewport::has_viewport;

/// How long after a key a move of the caret is still that key's. An input method commits
/// its text some time after the press; a caret that moves later was moved by the app.
const KEY_MOVES_CARET_US: i64 = 500_000;

/// The key controller's name, for a test to press a key on this one and not on GTK's own.
pub(super) const KEYS: &str = "scrib-typing-view";

/// Watch the editor of `split`, which lives as long as its tab.
pub(super) fn wire(split: &SplitView) {
    let Some(view) = split
        .editor_scroller()
        .child()
        .and_downcast::<gtk::TextView>()
    else {
        return;
    };
    let pressed = Rc::new(Cell::new(None));
    let key = gtk::EventControllerKey::new();
    key.set_name(Some(KEYS));
    key.set_propagation_phase(gtk::PropagationPhase::Capture);
    key.connect_key_pressed(glib::clone!(
        #[strong]
        pressed,
        move |_, _, _, _| {
            pressed.set(Some(glib::monotonic_time()));
            glib::Propagation::Proceed
        }
    ));
    view.add_controller(key);

    let queued = Rc::new(Cell::new(false));
    view.buffer().connect_cursor_position_notify(glib::clone!(
        #[weak]
        split,
        move |_| {
            let by_key = pressed
                .get()
                .is_some_and(|at| glib::monotonic_time() - at < KEY_MOVES_CARET_US);
            if !by_key || queued.replace(true) {
                return;
            }
            // Not in the handler: the text is still being changed. Ahead of the next layout,
            // so that one coming finds the reader on the way to the caret.
            let queued = Rc::clone(&queued);
            glib::idle_add_local_full(glib::Priority::HIGH_IDLE, move || {
                queued.set(false);
                follow(&split);
                glib::ControlFlow::Break
            });
        }
    ));
}

fn follow(split: &SplitView) {
    let Some(st) = host_window(split)
        .map(|window| crate::winstate::tabs_for_window(&window))
        .and_then(|tabs| tabs.into_iter().find(|tab| tab.split == *split))
    else {
        return;
    };
    let view: gtk::TextView = st.editor.clone().upcast();
    if !has_viewport(&view) || caret_shown(&view) {
        return;
    }
    let held = super::reloadplace::current_hold(&st).map(|hold| hold.place);
    if matches!(held, Some(crate::winstate::HeldPlace::Reload(_))) {
        return; // `preview::readerinput` moves the place a reload is restoring
    }
    // Once more at rest: a resize that comes after the key cuts the next scroll short too.
    super::panestay::note_navigation_then(&st, ScrollDriver::Editor, show_caret);
    let command = st.scroll.navigating.get();
    let tab = st.id;
    crate::farscroll::after_line_heights_validated(&view, move |view| {
        let current =
            crate::winstate::tab_by_id(tab).is_some_and(|st| st.scroll.navigating.get() == command);
        if current {
            show_caret(view);
        }
    });
}

fn show_caret(view: &gtk::TextView) {
    if has_viewport(view) && !caret_shown(view) {
        view.scroll_mark_onscreen(&view.buffer().get_insert());
    }
}

fn caret_shown(view: &gtk::TextView) -> bool {
    let buffer = view.buffer();
    let caret = view.iter_location(&buffer.iter_at_mark(&buffer.get_insert()));
    let shown = view.visible_rect();
    caret.y() >= shown.y() && caret.y() + caret.height() <= shown.y() + shown.height()
}
