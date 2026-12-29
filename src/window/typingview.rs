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
//! scroll is made again once the lines are measured and the editor has come to rest, unless
//! the reader has scrolled.
//!
//! A paste is followed the same way (TDD 7.15g). GTK scrolls to the caret once the text is
//! in, by animating, and measuring the new lines ends that early, which left the caret far
//! below the page after a long paste. No key is seen for one: Ctrl+V is the window's
//! accelerator. So it is the buffer's `paste-done` that counts, which a paste made by the
//! app emits too (`clipboard::paste`).

use super::*;
use crate::saferizer::viewport::has_viewport;

/// How long after a key a move of the caret is still that key's. An input method commits
/// its text some time after the press; a caret that moves later was moved by the app.
const KEY_MOVES_CARET_US: i64 = 500_000;

/// The key controller's name, for a test to press a key on this one and not on GTK's own.
const KEYS: &str = "scrib-typing-view";

/// How often to look whether the caret has come into view. Each look waits for the editor to
/// be at rest, and the first few settle it.
const REST_CHECKS: u8 = 8;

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

    view.buffer().connect_paste_done(glib::clone!(
        #[weak]
        split,
        move |_, _| {
            // Not now: GTK's own scroll to the caret is made by a later handler. And not
            // `follow`'s first look, as a line not yet measured has no height, which
            // makes a caret far below look shown.
            glib::idle_add_local_full(
                glib::Priority::HIGH_IDLE,
                glib::clone!(
                    #[weak]
                    split,
                    #[upgrade_or]
                    glib::ControlFlow::Break,
                    move || {
                        if let Some(st) = super::scrollsync::tab_of_split(&split) {
                            show_caret_at_rest(&st, None, REST_CHECKS);
                        }
                        glib::ControlFlow::Break
                    }
                ),
            );
        }
    ));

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
    let Some(st) = super::scrollsync::tab_of_split(split) else {
        return;
    };
    let view: gtk::TextView = st.editor.clone().upcast();
    // A change of view is still taking the editor to the reader's line. The key has ended
    // that, and GTK's own scroll would put the caret at the bottom edge instead.
    if let Some(top) = crate::preview::editor_restore_in_flight(&view) {
        let shown = if has_viewport(&view) {
            super::caretcarry::caret_is_shown(&view, top, view.visible_rect().height())
        } else {
            view.buffer()
                .iter_at_mark(&view.buffer().get_insert())
                .line()
                == top
        };
        if shown {
            #[expect(
                clippy::disallowed_methods,
                reason = "a reading-position restore: the same one the mode switch issued, for the caret a key has just moved (Reading-Position Preservation CAM)"
            )]
            crate::preview::restore_preview_scroll_to_line(&st.split.editor_scroller(), top);
            return;
        }
    }
    if !has_viewport(&view) || caret_shown(&view) {
        return;
    }
    let held = super::reloadplace::current_hold(&st).map(|hold| hold.place);
    if matches!(held, Some(crate::winstate::HeldPlace::Reload(_))) {
        return; // `preview::readerinput` moves the place a reload is restoring
    }
    show_caret_at_rest(&st, None, REST_CHECKS);
}

/// Scroll to the caret once the editor is at rest without it in view, and look again after
/// that, for GTK can still be measuring. `last` is where it was at rest the time before.
///
/// At rest, not before: GTK's own scroll is under way, and one made on top of it ends that as
/// soon as the caret shows, which stopped Page Down after a few lines. A pause between two
/// frames looks like rest too, so it counts only where lines were measured meanwhile, which
/// is what cuts GTK's scroll short, or where the editor has not moved since the last look.
fn show_caret_at_rest(st: &TabState, last: Option<f64>, checks: u8) {
    if checks == 0 {
        return;
    }
    let stands = |view: &gtk::TextView| {
        let adj = view.vadjustment();
        adj.map_or((0.0, 0.0), |adj| (adj.value(), adj.upper()))
    };
    let (_, height) = stands(st.editor.upcast_ref());
    let tab = st.id;
    super::panestay::note_navigation_then(st, ScrollDriver::Editor, move |view| {
        if !has_viewport(view) || caret_shown(view) {
            return;
        }
        let (at, height_now) = stands(view);
        if height_now != height || last == Some(at) {
            view.scroll_mark_onscreen(&view.buffer().get_insert());
        }
        if let Some(st) = crate::winstate::tab_by_id(tab) {
            show_caret_at_rest(&st, Some(at), checks - 1);
        }
    });
}

fn caret_shown(view: &gtk::TextView) -> bool {
    let buffer = view.buffer();
    let caret = view.iter_location(&buffer.iter_at_mark(&buffer.get_insert()));
    let shown = view.visible_rect();
    caret.y() >= shown.y() && caret.y() + caret.height() <= shown.y() + shown.height()
}

/// Test-only: a key where the app listens for it, on `editor`.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(super) fn press_for_test(editor: &impl IsA<gtk::Widget>, key: std::ffi::c_int) {
    for controller in editor.observe_controllers().into_iter().flatten() {
        if let Ok(keys) = controller.downcast::<gtk::EventControllerKey>() {
            if keys.name().as_deref() == Some(KEYS) {
                let none = gdk::ModifierType::empty();
                keys.emit_by_name::<bool>("key-pressed", &[&key.unsigned_abs(), &0u32, &none]);
            }
        }
    }
}

/// Test-only: type a letter as a key does: the press, the text, and GTK's own scroll to the
/// caret, in that order.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(super) fn type_for_test(editor: &impl IsA<gtk::TextView>) {
    let editor = editor.upcast_ref::<gtk::TextView>();
    press_for_test(editor, gdk::ffi::GDK_KEY_z);
    editor.buffer().insert_at_cursor("z");
    editor.scroll_mark_onscreen(&editor.buffer().get_insert());
}
