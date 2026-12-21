//! Giving the document its selection back when a find field takes the PRIMARY clipboard.
//!
//! Only one widget in a display may own PRIMARY. A text field claims it whenever text is
//! selected in it, and GTK answers the loss by collapsing the previous owner's selection
//! (`gtk_text_buffer_content_detach`). Find selects its own term each time it opens, so
//! opening it dropped the passage the reader had chosen — and *Search in selection*, which
//! is available only while there is one, went with it (TDD 11.24).
//!
//! The field keeps PRIMARY and the document gets its selection back without claiming it.
//! Selecting again in the ordinary way would claim it back and collapse the field's in
//! turn, so the buffer is off PRIMARY for that one call. The removal is undone before
//! anything else runs: a buffer left off it makes GTK's next `set_buffer` raise a critical
//! (`crate::clipboard`).
//!
//! A table cell's selection is not recovered: a label has no way to select without
//! claiming.

use super::*;

/// One pane's selection as a field was about to take PRIMARY, in buffer chars.
struct Held {
    view: glib::WeakRef<gtk::TextView>,
    insert: i32,
    bound: i32,
}

/// Keep the document's selection when text is selected in `field`.
pub(in crate::window) fn guard(window: &ApplicationWindow, field: &impl IsA<gtk::Editable>) {
    let Some(text) = field.delegate() else {
        return;
    };
    let pending = Rc::new(Cell::new(false));
    // `GtkText` announces its new selection and then claims PRIMARY, in one call, so the
    // document's is still whole here; the idle is the first chance after the claim, and
    // runs before anything is painted.
    for property in ["selection-bound", "cursor-position"] {
        text.connect_notify_local(
            Some(property),
            glib::clone!(
                #[weak]
                window,
                #[strong]
                pending,
                move |_, _| {
                    if pending.get() {
                        return;
                    }
                    let held = selections(&window);
                    if held.is_empty() {
                        return;
                    }
                    pending.set(true);
                    let pending = pending.clone();
                    glib::idle_add_local_full(glib::Priority::HIGH, move || {
                        pending.set(false);
                        held.iter().for_each(give_back);
                        glib::ControlFlow::Break
                    });
                }
            ),
        );
    }
}

/// Realize `field` before the caller puts text in it. A field is first realized when its bar
/// is first shown, and GTK then claims PRIMARY for a selection already in it without
/// announcing one (`gtk_text_realize`), which [`guard`] cannot see.
pub(in crate::window) fn prepare(field: &impl IsA<gtk::Editable>) {
    let Some(text) = field.delegate() else {
        return;
    };
    // A window not yet on screen has no selection to lose.
    if text.root().is_some_and(|root| root.is_realized()) {
        text.realize();
    }
}

fn selections(window: &ApplicationWindow) -> Vec<Held> {
    let Some(st) = state(window) else {
        return Vec::new();
    };
    let preview = crate::window::zoom::get_preview_view(window);
    [
        Some(st.editor.clone().upcast::<gtk::TextView>()),
        preview.map(|view| view.upcast()),
    ]
    .into_iter()
    .flatten()
    .filter(|view| view.buffer().has_selection())
    .map(|view| {
        let buf = view.buffer();
        Held {
            insert: buf.iter_at_mark(&buf.get_insert()).offset(),
            bound: buf.iter_at_mark(&buf.selection_bound()).offset(),
            view: view.downgrade(),
        }
    })
    .collect()
}

fn give_back(held: &Held) {
    // An unrealized view's buffer is not on PRIMARY, so it lost nothing.
    let Some(view) = held.view.upgrade().filter(|view| view.is_realized()) else {
        return;
    };
    let buf = view.buffer();
    // GTK's collapse leaves the caret in place. Anything else moved it since: the reader.
    let caret = buf.iter_at_mark(&buf.get_insert()).offset();
    if buf.has_selection() || caret != held.insert || held.bound > buf.char_count() {
        return;
    }
    let primary = view.primary_clipboard();
    buf.remove_selection_clipboard(&primary);
    buf.select_range(
        &buf.iter_at_offset(held.insert),
        &buf.iter_at_offset(held.bound),
    );
    buf.add_selection_clipboard(&primary);
}
