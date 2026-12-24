//! Which pane of the document gets the keyboard when a command changes what the window
//! shows: a new window (TDD 7.33), a tab switch (TDD 15.24), a change of view mode
//! (TDD 7.31), an explicit reload (TDD 7.33), and hiding the sidebar section that held it
//! (TDD 7.32).
//!
//! In all but the first GTK takes the focus away from a widget that has just been hidden or
//! dropped and picks another on its own, after the next frame. MEASURED on GTK 4.6.9 by
//! reading the window's focus widget: after Edit → Preview by shortcut, or after hiding
//! the outline while its list held the focus, it is the sidebar's `GtkPaned`, whose own
//! Page Up and Page Down move the divider. Focus given to a pane in the same turn stands,
//! because setting the focus cancels GTK's own choice.

use super::find::{find_target, FindTarget};
use super::*;

/// Give the keyboard to the shown document, unless one of its shown panes already has it
/// (a table cell, the split's other side).
///
/// Focus elsewhere in the tab's page is not enough: the split's divider can hold it, and
/// so, until GTK's next frame, can an editor the mode has just hidden. In a split it goes
/// to the pane last worked in, by the rule Find follows (TDD 11.19).
///
/// Taking the focus scrolls neither pane. In a split it does make that pane lead the
/// scroll sync, as a click in it would.
pub(super) fn focus_shown_pane(window: &ApplicationWindow, st: &Rc<TabState>) {
    let mode = st.view_mode.get();
    let editor = mode
        .is_editor_visible()
        .then(|| st.editor.clone().upcast::<gtk::Widget>());
    let preview = mode
        .is_preview_visible()
        .then(|| st.split.preview_scroller().and_then(|sw| sw.child()))
        .flatten();
    if [editor, preview]
        .iter()
        .flatten()
        .any(|pane| focus_is_within(window, pane))
    {
        return;
    }
    match find_target(window) {
        FindTarget::Editor => {
            st.editor.grab_focus();
        }
        FindTarget::Preview(view) => {
            view.grab_focus();
        }
        FindTarget::PreviewUnresolved => {}
    }
}

/// [`focus_shown_pane`] after the current mode was put on again, which rebuilds the
/// preview: a split keeps the keyboard in the pane last worked in, `worked_in`, as it was
/// before the rebuild. The caller passes it because the rebuild resets the record; the
/// record then follows the focus, with everything that reads it (`editbar::focusgate`).
pub(super) fn focus_rebuilt_pane(
    window: &ApplicationWindow,
    st: &Rc<TabState>,
    worked_in: winstate::FocusedPane,
) {
    if st.view_mode.get() == ViewMode::Split && worked_in == winstate::FocusedPane::Preview {
        if let Some(view) = super::zoom::get_preview_view(window) {
            view.grab_focus();
            return;
        }
    }
    focus_shown_pane(window, st);
}

/// Whether the window's focus is `area` or inside it.
pub(super) fn focus_is_within(window: &ApplicationWindow, area: &gtk::Widget) -> bool {
    GtkWindowExt::focus(window).is_some_and(|f| f == *area || f.is_ancestor(area))
}
