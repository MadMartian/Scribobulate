//! *Show me* (TDD 11.23): bring the current match back on screen and play the spotlight
//! around it, for a reader who knows there is a match and cannot see where.
//!
//! `win.find-show-match` acts on the match the readout names ("3 of 9") and is enabled
//! only while it names one. [`set_available`] is called by the functions that write the
//! readout and by nothing else, so the two cannot disagree.
//!
//! It moves nothing but the view: the keyboard and the selection stay where they are, the
//! search stays on the same match, and no Back/Forward entry is recorded, because the
//! reader is being shown where they already are.

use super::*;
use crate::widgets::spotlight;

/// The action's bare name, and as a button names it.
const NAME: &str = "find-show-match";
pub(in crate::window) const DETAILED: &str = "win.find-show-match";

pub(in crate::window) fn register(window: &ApplicationWindow) {
    let action = gtk::gio::SimpleAction::new(NAME, None);
    // No search yet, so no match to show.
    action.set_enabled(false);
    action.connect_activate(glib::clone!(
        #[weak]
        window,
        move |_, _| show(&window)
    ));
    window.add_action(&action);
}

/// Enable the command in the window `readout` belongs to, or disable it. A readout in no
/// window (a test's probe) has no command to drive.
pub(super) fn set_available(readout: &gtk::Label, available: bool) {
    if let Some(window) = readout.root().and_downcast::<ApplicationWindow>() {
        crate::window::actions::set_action_enabled(&window, NAME, available);
    }
}

fn show(window: &ApplicationWindow) {
    let Some(st) = state(window) else { return };
    if !find_bar_open(&st) {
        return;
    }
    match find_target(window) {
        FindTarget::Editor => show_in_editor(&st),
        FindTarget::Preview(view) => show_in_preview(window, &st, &view),
        FindTarget::PreviewUnresolved => warn_preview_unresolved("showing the current match"),
    }
}

fn show_in_editor(st: &Rc<TabState>) {
    let Some((start, end)) = editorhit::matching(st) else {
        return;
    };
    editorhit::scroll_to(st);
    spotlight::play(
        &st.split.editor_overlay(),
        st.editor.upcast_ref(),
        start,
        end,
    );
}

fn show_in_preview(window: &ApplicationWindow, st: &Rc<TabState>, view: &CodePreviewView) {
    let FindCursor::Preview { ordinal, at } = st.find_cursor.get() else {
        return;
    };
    let query = st.chrome().find_entry.text();
    let at = resolve_hit_anchor(view, at);
    let scope = preview_scope_for(window, st, view);
    let shown = st.preview_find.with_hits(
        view,
        &query,
        st.find_options.get(),
        scope,
        |targets, hits| {
            let cur = resume_ordinal(hits, ordinal, at);
            let hit = drawn_hit_at(hits, cur, at)?.clone();
            land_on_hit(view, st, targets, hits, (cur - 1) as usize);
            Some(hit)
        },
    );
    let (Ok(Some(hit)), Some(overlay)) = (shown, st.split.preview_overlay()) else {
        return;
    };
    match hit {
        PreviewHit::Body { start, end } => {
            spotlight::play(&overlay, view.upcast_ref(), start, end);
        }
        PreviewHit::Cell { label, .. } => {
            spotlight::play_widget(&overlay, view.upcast_ref(), &label);
        }
        PreviewHit::Hidden { .. } => {}
    }
}
