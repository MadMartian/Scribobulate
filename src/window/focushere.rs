//! Focus Here in Editor / Focus Here in Preview (TDD 9.41): select, in the other pane,
//! the text the reader has selected in this one, bring it on screen, move the keyboard
//! there, and play the spotlight around it.
//!
//! Two directed actions rather than one with a target, because each has its own enabled
//! state (each needs a selection in a different pane); the context menus offer them:
//!
//! * `win.focus-in-editor` — from a PREVIEW selection. Enabled while the preview is on
//!   screen and its buffer holds a selection. In Preview mode it switches to Edit.
//! * `win.focus-in-preview` — from an EDITOR selection. Enabled while the editor is on
//!   screen and holds a selection. In Edit mode it switches to Preview.
//!
//! The span is carried through the original source, the one coordinate both panes
//! resolve (`readingpos`): the preview side through the render's source map, precisely
//! (`sourcemap::select_span` / `sourcemap::buffer_span`), and CriticMarkup's cleaned ↔
//! original shift table, exactly as the annotation commands cross it.
//!
//! * `win.focus-here` — the Edit menu's one item, the Edit toolbar button and `Ctrl+J`:
//!   whichever of the two applies. When both do (a selection in each pane of a split),
//!   the pane that last held the keyboard is the one the reader means to leave. The Edit
//!   item is relabelled to name the pane it leads to (`app::update_focus_menu_label`).
//!   Surfaces split three ways by a granted CAM exception (sdd/CAM.md).
//!
//! Focus is taken on the next idle, not inside the action: a menu's pop-down restores
//! focus to where it was after the handler returns, which would take it straight back
//! (GTK4Rs/AP-116).

use super::focusplace;
use super::*;
use crate::preview::scrib_render_data;
use crate::span::{CleanedByteOffset, OriginalByteOffset};

/// The action names, bare (registered on the window, so `win.` in every surface).
pub(crate) const TO_EDITOR: &str = "focus-in-editor";
pub(crate) const TO_PREVIEW: &str = "focus-in-preview";
pub(crate) const EITHER: &str = "focus-here";

pub(super) fn register(window: &ApplicationWindow) {
    for (name, run) in [
        (TO_EDITOR, to_editor as fn(&ApplicationWindow)),
        (TO_PREVIEW, to_preview as fn(&ApplicationWindow)),
        (EITHER, either as fn(&ApplicationWindow)),
    ] {
        let action = SimpleAction::new(name, None);
        action.set_enabled(false);
        action.connect_activate(glib::clone!(
            #[weak]
            window,
            move |_, _| run(&window)
        ));
        window.add_action(&action);
    }
}

/// Re-derive both actions' enabled states. Rides on every trigger
/// `update_annotate_action_state` already has (mode and tab switches, a selection change
/// in either pane), since both are "is there a selection in this pane".
pub(crate) fn update_state(window: &ApplicationWindow) {
    let mode = current_mode(window);
    // Edit mode frees the preview, so "on screen" is "exists" here.
    let preview_sel = preview_view(window).is_some_and(|v| preview_has_selection(&v));
    let editor_sel =
        mode.is_editor_visible() && state(window).is_some_and(|st| st.editor_buf.has_selection());
    set_action_enabled(window, TO_EDITOR, preview_sel);
    set_action_enabled(window, TO_PREVIEW, editor_sel);
    set_action_enabled(window, EITHER, preview_sel || editor_sel);
    // Edit ▸ Focus Here names the pane it would lead to now. Left as it is while the
    // item is disabled: a greyed label need not follow every click between panes, and on
    // macOS every relabel re-copies menu items the system bar never frees
    // (`platform::mac::menubar`).
    if preview_sel || editor_sel {
        let to_editor = leads_to_editor(preview_sel, editor_sel, mode, focused_pane(window));
        let label = crate::app::FOCUS_HERE[usize::from(!to_editor)].label;
        crate::app::update_focus_menu_label(window, label);
    }
}

fn focused_pane(window: &ApplicationWindow) -> crate::winstate::FocusedPane {
    crate::winstate::chrome(window)
        .map(|ch| ch.focused_pane.get())
        .unwrap_or(crate::winstate::FocusedPane::Editor)
}

/// Whether `win.focus-here` (Edit ▸ Focus Here, Ctrl+J, the toolbar button) leads to the
/// editor, given which panes hold a selection. The one direction that applies; with both
/// or neither, away from the pane the reader was last in: in a split the focused pane,
/// otherwise the one on screen. Neither is only for the label — the action is disabled.
pub(crate) fn leads_to_editor(
    preview_sel: bool,
    editor_sel: bool,
    mode: ViewMode,
    focused: crate::winstate::FocusedPane,
) -> bool {
    match (preview_sel, editor_sel) {
        (true, false) => true,
        (false, true) => false,
        _ => match mode {
            ViewMode::Preview => true,
            ViewMode::Edit => false,
            ViewMode::Split => focused == crate::winstate::FocusedPane::Preview,
        },
    }
}

fn enabled(window: &ApplicationWindow, name: &str) -> bool {
    window.lookup_action(name).is_some_and(|a| a.is_enabled())
}

/// The toolbar button: the one direction that applies, or, with a selection in both
/// panes, away from the pane that last held the keyboard.
fn either(window: &ApplicationWindow) {
    let (to_ed, to_pv) = (enabled(window, TO_EDITOR), enabled(window, TO_PREVIEW));
    if !to_ed && !to_pv {
        return;
    }
    if leads_to_editor(to_ed, to_pv, current_mode(window), focused_pane(window)) {
        to_editor(window);
    } else {
        to_preview(window);
    }
}

fn preview_view(window: &ApplicationWindow) -> Option<CodePreviewView> {
    preview_text_view(window).and_then(|tv| tv.downcast::<CodePreviewView>().ok())
}

/// The preview's selection: the buffer's, or else a table cell's (a cell's text lives in
/// its own label, a selection island, as Copy and Annotate treat it).
fn preview_has_selection(view: &CodePreviewView) -> bool {
    view.buffer().has_selection() || crate::preview::annotate::selected_cell_label(view).is_some()
}

/// The character of the table holding `label`, or the preview's start if it has none.
fn cell_anchor(view: &CodePreviewView, label: &gtk::Label) -> i32 {
    crate::preview::cell_search_targets(view)
        .into_iter()
        .find(|(_, cell)| cell == label)
        .map_or(0, |(anchor, _)| anchor)
}

/// Preview selection → the same span in the editor.
fn to_editor(window: &ApplicationWindow) {
    let Some(st) = state(window) else { return };
    let Some(view) = preview_view(window) else {
        return;
    };
    let Some(rd) = scrib_render_data(&view) else {
        return;
    };
    // The buffer's selection, or else a table cell's, through that cell's own map.
    let (tree, a, b, in_preview) = match view.buffer().selection_bounds() {
        Some((a, b)) => (
            None,
            a.offset(),
            b.offset(),
            focusplace::Spot::Text(a.offset()),
        ),
        None => {
            let Some((label, a, b)) = crate::preview::annotate::selected_cell_label(&view) else {
                return;
            };
            let Some(tree) = crate::preview::cell_sourcemap(&label) else {
                return;
            };
            let at = focusplace::Spot::Cell {
                anchor: cell_anchor(&view, &label),
                label: label.downgrade(),
            };
            (Some(tree), a, b, at)
        }
    };
    let (span, original) = {
        let rd = rd.borrow();
        let tree = tree.as_deref().unwrap_or(&rd.sourcemap);
        let Some(span) = crate::sourcemap::select_span(tree, &rd.md_owned, a, b) else {
            return;
        };
        // Each end on its own side of any CriticMarkup cleaned away there: the start
        // after it, the end before it, so the selection holds the words alone.
        let start =
            crate::annotate::cleaned_to_original(&rd.shifts, CleanedByteOffset::new(span.start));
        let end = crate::annotate::mutate::cleaned_to_original_before(
            &rd.shifts,
            CleanedByteOffset::new(span.end),
        );
        (
            start.raw()..end.raw().max(start.raw()),
            rd.original_owned.clone(),
        )
    };
    if current_mode(window) == ViewMode::Preview {
        change_action_state(window, "view-mode", &ViewMode::Edit.as_str().to_variant());
    }
    // In a split the render lags typing by the live-preview debounce; carry the span
    // across what was typed since (identity when nothing was).
    let text = st.editor_text();
    // The render holds the tab-normalised text (`renderer::NormalizedMd`), which keeps
    // every offset, so carry against that form and index the raw text with the result.
    let span = crate::readingpos::carry_span(
        &original,
        crate::renderer::NormalizedMd::new(&text).as_str(),
        span,
    );
    let (s, e) = (
        crate::readingpos::byte_to_char(&text, span.start),
        crate::readingpos::byte_to_char(&text, span.end),
    );
    let buf = &st.editor_buf;
    buf.select_range(&buf.iter_at_offset(e), &buf.iter_at_offset(s));
    let target = focusplace::Target {
        pane: ScrollDriver::Editor,
        spot: focusplace::Spot::Text(s),
        other: in_preview,
    };
    focusplace::place(window, &st, target, || {
        panescroll::editor_to_mark(&st, &buf.get_insert(), panescroll::Placement::MIDDLE);
    });
    defer_with_tab(
        window,
        &st,
        move |_, st, _| {
            st.editor.grab_focus();
            let overlay = st.split.editor_overlay();
            crate::widgets::spotlight::play(&overlay, st.editor.upcast_ref(), s, e);
        },
        || {},
    );
}

/// Editor selection → the same span in the preview.
fn to_preview(window: &ApplicationWindow) {
    let Some(st) = state(window) else { return };
    let Some((a, b)) = st.editor_buf.selection_bounds() else {
        return;
    };
    let text = st.editor_text();
    let (byte_a, byte_b) = (
        crate::readingpos::char_to_byte(&text, a.offset().max(0) as usize),
        crate::readingpos::char_to_byte(&text, b.offset().max(0) as usize),
    );
    match current_mode(window) {
        // Leaving Edit flushes the buffer to the source and renders it, so the map is
        // the editor's text.
        ViewMode::Edit => change_action_state(
            window,
            "view-mode",
            &ViewMode::Preview.as_str().to_variant(),
        ),
        // Split: the preview follows the editor on a debounce. A selection made right
        // after typing would map through the previous text, so render now; the pending
        // debounce then finds the preview current and leaves it (`livepreview`).
        _ => {
            // Against the render's own form of the text: it holds the tab-normalised
            // source (`renderer::NormalizedMd`).
            let normalized = crate::renderer::NormalizedMd::new(&text);
            // Stale when rendered at an older edit — an edit undone since is the same
            // text but still owes the render that redraws its dropped folds, and doing it
            // NOW keeps the debounce from doing it over this command's result — or when the
            // text differs.
            let stale = st.split_rendered_generation.get() != Some(st.text_generation.get())
                || preview_view(window)
                    .and_then(|v| scrib_render_data(&v))
                    .is_none_or(|rd| rd.borrow().original_owned != normalized.as_str());
            if stale {
                rerender_split_preview_driven_by_editor(window, &text);
            }
        }
    }
    let Some(view) = preview_view(window) else {
        return;
    };
    let Some(rd) = scrib_render_data(&view) else {
        return;
    };
    let (cs, ce) = {
        let rd = rd.borrow();
        let to_clean = |o: usize| {
            crate::annotate::original_to_cleaned(&rd.shifts, OriginalByteOffset::new(o)).raw()
        };
        (to_clean(byte_a), to_clean(byte_b))
    };
    // Text in a table lives in the cells' labels, not the buffer: select it there.
    // Cloned, not borrowed: the scroll below may re-enter the render data (GTK4Rs/AP-61).
    let md = rd.borrow().md_owned.clone();
    let in_editor = focusplace::Spot::Text(a.offset().min(b.offset()));
    if to_cell(window, &st, &view, &md, (cs, ce), in_editor.clone()) {
        return;
    }
    let span = {
        let rd = rd.borrow();
        crate::sourcemap::buffer_span(&rd.sourcemap, &rd.md_owned, cs, ce).unwrap_or_else(|| {
            // Markup alone (a `## `, a lone `**`): no text to select, so the caret goes
            // where that markup's block begins.
            let at = crate::readingpos::src_byte_to_buf_char(&rd.waypoint_map_inv, cs);
            crate::sourcemap::BufSpan::new(at, at)
        })
    };
    let buf = view.buffer();
    buf.select_range(
        &buf.iter_at_offset(span.start),
        &buf.iter_at_offset(span.end),
    );
    let target = focusplace::Target {
        pane: ScrollDriver::Preview,
        spot: focusplace::Spot::Text(span.start),
        other: in_editor,
    };
    focusplace::place(window, &st, target, || {
        panescroll::preview_to_offset(&st, &view, span.start);
    });
    defer_with_tab(
        window,
        &st,
        move |_, st, _| {
            let Some(view) = st.split.preview_scroller().and_then(|sw| sw.child()) else {
                return;
            };
            view.grab_focus();
            if let (Some(overlay), Ok(view)) =
                (st.split.preview_overlay(), view.downcast::<gtk::TextView>())
            {
                if span.end > span.start {
                    crate::widgets::spotlight::play(&overlay, &view, span.start, span.end);
                }
            }
        },
        || {},
    );
}

/// [`to_preview`] for source inside a table: select the mapped text in the first cell it
/// touches, scroll to that cell, focus it and spotlight it. `false` when no cell holds
/// any of `[cs, ce)` (cleaned bytes).
fn to_cell(
    window: &ApplicationWindow,
    st: &Rc<crate::winstate::TabState>,
    view: &CodePreviewView,
    md: &str,
    (cs, ce): (usize, usize),
    in_editor: focusplace::Spot,
) -> bool {
    let hit = crate::preview::cell_search_targets(view)
        .into_iter()
        .find_map(|(anchor_off, label)| {
            let tree = crate::preview::cell_sourcemap(&label)?;
            let span = crate::sourcemap::buffer_span(&tree, md, cs, ce)?;
            Some((anchor_off, label, span))
        });
    let Some((anchor_off, label, span)) = hit else {
        return false;
    };
    // The buffer's own selection would be a second, stale one.
    let buf = view.buffer();
    buf.place_cursor(&buf.iter_at_offset(anchor_off));
    let target = focusplace::Target {
        pane: ScrollDriver::Preview,
        spot: focusplace::Spot::Cell {
            anchor: anchor_off,
            label: label.downgrade(),
        },
        other: in_editor,
    };
    focusplace::place(window, st, target, || {
        panescroll::preview_to_cell(st, view, anchor_off, &label);
    });
    let view = view.clone();
    defer_with_tab(
        window,
        st,
        move |_, st, _| {
            // A selectable label selects all of itself on a keyboard focus grab
            // (GTK4Rs/AP-107), so the span is set after the grab.
            label.grab_focus();
            label.select_region(span.start, span.end);
            if let Some(overlay) = st.split.preview_overlay() {
                crate::widgets::spotlight::play_widget(&overlay, view.upcast_ref(), &label);
            }
        },
        || {},
    );
    true
}

#[cfg(test)]
mod tests {
    use super::leads_to_editor;
    use crate::winstate::{FocusedPane, ViewMode};

    /// TDD 9.41: the one direction that applies wins; with both or neither, away from
    /// the pane the reader is in.
    #[test]
    fn focus_here_leads_away_from_where_the_reader_is() {
        for mode in [ViewMode::Preview, ViewMode::Edit, ViewMode::Split] {
            for f in [FocusedPane::Editor, FocusedPane::Preview] {
                assert!(
                    leads_to_editor(true, false, mode, f),
                    "only the preview has one"
                );
                assert!(
                    !leads_to_editor(false, true, mode, f),
                    "only the editor has one"
                );
            }
        }
        for sel in [true, false] {
            assert!(leads_to_editor(
                sel,
                sel,
                ViewMode::Preview,
                FocusedPane::Editor
            ));
            assert!(!leads_to_editor(
                sel,
                sel,
                ViewMode::Edit,
                FocusedPane::Preview
            ));
            assert!(leads_to_editor(
                sel,
                sel,
                ViewMode::Split,
                FocusedPane::Preview
            ));
            assert!(!leads_to_editor(
                sel,
                sel,
                ViewMode::Split,
                FocusedPane::Editor
            ));
        }
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;
    use crate::testpump::{until, Clock};

    const DOC: &str = "# Title\n\nSome **bold words** and plain tail.\n\n## Next\n\nomega line\n";

    fn window_in(id: &str, mode: ViewMode) -> (ApplicationWindow, Rc<crate::winstate::TabState>) {
        let app = crate::window::testkit::test_app_suffixed(id);
        let window = crate::window::new_window(&app, "IT", DOC, None);
        window.present();
        change_action_state(&window, "view-mode", &mode.as_str().to_variant());
        let st = state(&window).expect("a tab");
        (window, st)
    }

    fn enabled(window: &ApplicationWindow, name: &str) -> bool {
        window.lookup_action(name).is_some_and(|a| a.is_enabled())
    }

    /// Select `needle`'s first occurrence in the preview buffer.
    fn select_in_preview(window: &ApplicationWindow, needle: &str) {
        let view = preview_view(window).expect("a preview");
        let buf = view.buffer();
        let text = buf.slice(&buf.start_iter(), &buf.end_iter(), true);
        let at = text[..text.find(needle).expect("needle in preview")]
            .chars()
            .count() as i32;
        let end = at + needle.chars().count() as i32;
        buf.select_range(&buf.iter_at_offset(at), &buf.iter_at_offset(end));
        update_annotate_action_state(window);
    }

    fn select_in_editor(st: &crate::winstate::TabState, needle: &str) {
        let at = DOC[..DOC.find(needle).expect("needle in source")]
            .chars()
            .count() as i32;
        let end = at + needle.chars().count() as i32;
        let buf = &st.editor_buf;
        buf.select_range(&buf.iter_at_offset(at), &buf.iter_at_offset(end));
    }

    fn selected(buf: &gtk::TextBuffer) -> String {
        buf.selection_bounds()
            .map(|(a, b)| buf.slice(&a, &b, true).to_string())
            .unwrap_or_default()
    }

    fn spotlights(overlay: &gtk::Overlay) -> usize {
        let mut n = 0;
        let mut c = overlay.first_child();
        while let Some(w) = c {
            n += usize::from(w.is::<crate::widgets::spotlight::Spotlight>());
            c = w.next_sibling();
        }
        n
    }

    /// TDD 9.41: each command is enabled only by a selection in the pane it starts
    /// from, and only while that pane is on screen.
    #[gtktest::test]
    fn each_command_follows_a_selection_in_its_own_pane() {
        let (window, st) = window_in("focushere.enabled", ViewMode::Split);
        assert!(
            !enabled(&window, TO_EDITOR) && !enabled(&window, TO_PREVIEW),
            "no selection"
        );
        select_in_preview(&window, "bold");
        assert!(
            enabled(&window, TO_EDITOR),
            "a preview selection enables Focus Here in Editor"
        );
        assert!(!enabled(&window, TO_PREVIEW));
        select_in_editor(&st, "omega");
        assert!(
            enabled(&window, TO_PREVIEW),
            "an editor selection enables Focus Here in Preview"
        );
        change_action_state(&window, "view-mode", &"preview".to_variant());
        assert!(
            !enabled(&window, TO_PREVIEW),
            "the editor is not on screen in Preview"
        );
        change_action_state(&window, "view-mode", &"edit".to_variant());
        assert!(
            preview_view(&window).is_none(),
            "Edit mode frees the preview, so no preview selection can enable the command"
        );
        select_in_editor(&st, "omega");
        update_annotate_action_state(&window);
        assert!(
            enabled(&window, TO_PREVIEW),
            "precondition: a selection that WOULD enable a command is in place"
        );
        assert!(
            !enabled(&window, TO_EDITOR),
            "the preview is not on screen in Edit"
        );
        window.destroy();
    }

    /// TDD 9.41: in Split, a preview selection inside bold text selects the same
    /// letters in the editor — not the `**` around them — and the editor takes focus.
    #[gtktest::test]
    fn a_preview_selection_is_selected_in_the_editor_and_focused() {
        let (window, st) = window_in("focushere.toeditor", ViewMode::Split);
        let view = preview_view(&window).expect("a preview");
        view.grab_focus();
        assert_eq!(
            GtkWindowExt::focus(&window).as_ref(),
            Some(view.upcast_ref()),
            "precondition: the preview holds the keyboard"
        );
        select_in_preview(&window, "bold words");
        WidgetExt::activate_action(&window, &format!("win.{TO_EDITOR}"), None).unwrap();
        assert_eq!(selected(st.editor_buf.upcast_ref()), "bold words");
        until(Clock::Idle, "the editor to take focus", || {
            GtkWindowExt::focus(&window).as_ref() == Some(st.editor.upcast_ref())
        });
        window.destroy();
    }

    /// TDD 9.41: from Preview mode the command opens the editor.
    #[gtktest::test]
    fn from_preview_mode_it_switches_to_the_editor() {
        let (window, st) = window_in("focushere.previewmode", ViewMode::Preview);
        select_in_preview(&window, "plain tail");
        WidgetExt::activate_action(&window, &format!("win.{TO_EDITOR}"), None).unwrap();
        assert_eq!(current_mode(&window), ViewMode::Edit);
        assert_eq!(selected(st.editor_buf.upcast_ref()), "plain tail");
        window.destroy();
    }

    /// TDD 9.41: from Edit mode, an editor selection spanning markup opens the preview
    /// and selects the text that markup renders as.
    #[gtktest::test]
    fn from_edit_mode_it_switches_to_the_preview_and_selects_the_rendered_text() {
        let (window, st) = window_in("focushere.editmode", ViewMode::Edit);
        select_in_editor(&st, "**bold words**");
        WidgetExt::activate_action(&window, &format!("win.{TO_PREVIEW}"), None).unwrap();
        assert_eq!(current_mode(&window), ViewMode::Preview);
        let view = preview_view(&window).expect("a preview");
        assert_eq!(selected(&view.buffer()), "bold words");
        until(Clock::Idle, "the preview to take focus", || {
            GtkWindowExt::focus(&window).as_ref() == Some(view.upcast_ref())
        });
        window.destroy();
    }

    /// TDD 9.41: the spotlight plays over the destination pane, a second Focus Here
    /// REPLACES it rather than stacking a second, it ends on its own, and it does not
    /// play at all when the desktop asks for no motion.
    #[gtktest::test]
    fn the_spotlight_plays_once_and_not_when_motion_is_off() {
        use crate::widgets::spotlight::{MotionOverride, Spotlight};
        let (window, st) = window_in("focushere.spotlight", ViewMode::Split);
        let overlay = st.split.editor_overlay();
        let the_one = |o: &gtk::Overlay| -> Option<Spotlight> {
            let mut c = o.first_child();
            while let Some(w) = c {
                if let Ok(s) = w.clone().downcast::<Spotlight>() {
                    return Some(s);
                }
                c = w.next_sibling();
            }
            None
        };
        {
            let _motion = MotionOverride::set(true);
            select_in_preview(&window, "omega");
            WidgetExt::activate_action(&window, &format!("win.{TO_EDITOR}"), None).unwrap();
            until(Clock::Idle, "the spotlight to start", || {
                spotlights(&overlay) == 1
            });
            let first = the_one(&overlay).expect("a spotlight");
            select_in_preview(&window, "bold");
            WidgetExt::activate_action(&window, &format!("win.{TO_EDITOR}"), None).unwrap();
            // Wait for the replacement itself, not a fixed span: the glow lives
            // `spotlight::DURATION_US` of WALL time, so a span stretched by the test time
            // scale (testpump) outlives it and reads the count after it ended. The count is
            // read the moment a glow other than the first appears, while a stacked first
            // one would still be up.
            until(Clock::Idle, "a second glow to start", || {
                let mut c = overlay.first_child();
                while let Some(w) = c {
                    if w.clone().downcast::<Spotlight>().is_ok_and(|s| s != first) {
                        return true;
                    }
                    c = w.next_sibling();
                }
                false
            });
            assert_eq!(
                spotlights(&overlay),
                1,
                "a second Focus Here does not stack a glow"
            );
            assert_ne!(
                the_one(&overlay),
                Some(first),
                "the second glow replaced the first"
            );
            until(Clock::Frame, "the spotlight to end", || {
                spotlights(&overlay) == 0
            });
        }
        let _still = MotionOverride::set(false);
        select_in_preview(&window, "omega");
        WidgetExt::activate_action(&window, &format!("win.{TO_EDITOR}"), None).unwrap();
        crate::testpump::drain_for(Clock::Idle, std::time::Duration::from_millis(200));
        assert_eq!(
            spotlights(&overlay),
            0,
            "no motion when the desktop asks for none"
        );
        assert_eq!(
            selected(st.editor_buf.upcast_ref()),
            "omega",
            "the selection still lands"
        );
        window.destroy();
    }

    /// TDD 9.41: the toolbar's one button runs whichever direction applies, and with a
    /// selection in both panes leaves the pane that last held the keyboard.
    #[gtktest::test]
    fn the_toolbar_button_leaves_the_pane_that_held_the_keyboard() {
        use crate::winstate::FocusedPane;
        let (window, st) = window_in("focushere.either", ViewMode::Split);
        assert!(!enabled(&window, EITHER), "no selection anywhere");
        select_in_editor(&st, "omega");
        select_in_preview(&window, "plain tail");
        assert!(enabled(&window, EITHER));
        let chrome = crate::winstate::chrome(&window).expect("chrome");

        chrome.focused_pane.set(FocusedPane::Preview);
        WidgetExt::activate_action(&window, &format!("win.{EITHER}"), None).unwrap();
        assert_eq!(
            selected(st.editor_buf.upcast_ref()),
            "plain tail",
            "preview → editor"
        );

        select_in_editor(&st, "omega");
        chrome.focused_pane.set(FocusedPane::Editor);
        WidgetExt::activate_action(&window, &format!("win.{EITHER}"), None).unwrap();
        let view = preview_view(&window).expect("a preview");
        assert_eq!(selected(&view.buffer()), "omega", "editor → preview");
        window.destroy();
    }

    const TABLE_DOC: &str =
        "Intro.\n\n| Name | Note |\n| --- | --- |\n| alpha | **bold cell** text |\n\nAfter.\n";

    fn cell_with(view: &CodePreviewView, needle: &str) -> gtk::Label {
        crate::preview::cell_search_targets(view)
            .into_iter()
            .map(|(_, l)| l)
            .find(|l| l.text().contains(needle))
            .expect("a cell with the needle")
    }

    fn label_selected(label: &gtk::Label) -> String {
        label
            .selection_bounds()
            .map(|(a, b)| {
                label
                    .text()
                    .chars()
                    .skip(a as usize)
                    .take((b - a) as usize)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// TDD 9.41: a selection inside a table cell goes to the same words in the editor,
    /// exactly as a selection in the body does.
    #[gtktest::test]
    fn a_table_cell_selection_goes_to_the_editor() {
        let app = crate::window::testkit::test_app_suffixed("focushere.cell.toeditor");
        let window = crate::window::new_window(&app, "IT", TABLE_DOC, None);
        window.present();
        change_action_state(&window, "view-mode", &"split".to_variant());
        let st = state(&window).expect("a tab");
        let view = preview_view(&window).expect("a preview");
        let label = cell_with(&view, "bold cell");
        let at = label.text().find("bold").unwrap() as i32;
        label.select_region(at, at + "bold cell".len() as i32);
        update_annotate_action_state(&window);
        assert!(
            enabled(&window, TO_EDITOR),
            "a cell selection enables Focus Here in Editor"
        );
        WidgetExt::activate_action(&window, &format!("win.{TO_EDITOR}"), None).unwrap();
        assert_eq!(selected(st.editor_buf.upcast_ref()), "bold cell");
        window.destroy();
    }

    /// TDD 9.41: editor text inside a table is selected in its cell in the preview, and
    /// the cell takes the keyboard.
    #[gtktest::test]
    fn editor_text_in_a_table_is_selected_in_its_cell() {
        let app = crate::window::testkit::test_app_suffixed("focushere.cell.topreview");
        let window = crate::window::new_window(&app, "IT", TABLE_DOC, None);
        window.present();
        change_action_state(&window, "view-mode", &"edit".to_variant());
        let st = state(&window).expect("a tab");
        let at = TABLE_DOC.find("**bold cell**").unwrap() as i32;
        let buf = &st.editor_buf;
        buf.select_range(
            &buf.iter_at_offset(at),
            &buf.iter_at_offset(at + "**bold cell**".len() as i32),
        );
        WidgetExt::activate_action(&window, &format!("win.{TO_PREVIEW}"), None).unwrap();
        let view = preview_view(&window).expect("a preview");
        let label = cell_with(&view, "bold cell");
        until(
            Clock::Idle,
            "the cell to take the keyboard and the selection",
            || {
                label_selected(&label) == "bold cell"
                    && GtkWindowExt::focus(&window).as_ref() == Some(label.upcast_ref())
            },
        );
        window.destroy();
    }

    fn focus_menu_label(window: &ApplicationWindow) -> String {
        let menu = crate::winstate::chrome(window)
            .expect("chrome")
            .focus_here_menu
            .clone();
        menu.item_attribute_value(menu.n_items() - 1, "label", None)
            .and_then(|v| v.str().map(str::to_owned))
            .unwrap_or_default()
            .replace('_', "")
    }

    /// TDD 9.41: Edit ▸ Focus Here names the pane it leads to, and follows the selection.
    #[gtktest::test]
    fn the_edit_menu_item_names_the_pane_it_leads_to() {
        let (window, st) = window_in("focushere.relabel", ViewMode::Split);
        select_in_editor(&st, "omega");
        update_annotate_action_state(&window);
        until(Clock::Idle, "the Edit item to read \"in Preview\"", || {
            focus_menu_label(&window) == "Focus Here in Preview"
        });
        st.editor_buf
            .select_range(&st.editor_buf.start_iter(), &st.editor_buf.start_iter());
        select_in_preview(&window, "bold");
        until(Clock::Idle, "the Edit item to read \"in Editor\"", || {
            focus_menu_label(&window) == "Focus Here in Editor"
        });
        window.destroy();
    }

    /// TDD 9.41: a selection beside CriticMarkup carries the words alone into the editor,
    /// never the `{>>…<<}` or `==}` around them.
    #[gtktest::test]
    fn critic_markup_beside_the_words_stays_out_of_the_editor_selection() {
        const DOC: &str = "A word{>>c<<} next and see {==this==}{>>n<<} now.\n";
        let app = crate::window::testkit::test_app_suffixed("focushere.critic");
        let window = crate::window::new_window(&app, "IT", DOC, None);
        window.present();
        change_action_state(&window, "view-mode", &"split".to_variant());
        let st = state(&window).expect("a tab");
        for needle in ["word", "this"] {
            select_in_preview(&window, needle);
            WidgetExt::activate_action(&window, &format!("win.{TO_EDITOR}"), None).unwrap();
            assert_eq!(selected(st.editor_buf.upcast_ref()), needle);
        }
        window.destroy();
    }

    /// TDD 9.41: the destination is brought on screen — a far span in a long document.
    /// Mutation: dropping either `panescroll` call leaves that pane at the top.
    #[gtktest::test]
    fn a_far_span_is_scrolled_into_view_in_either_pane() {
        let doc: String = (1..=400).map(|n| format!("line {n}\n\n")).collect();
        let app = crate::window::testkit::test_app_suffixed("focushere.far");
        let window = crate::window::new_window(&app, "IT", &doc, None);
        window.set_default_size(700, 400);
        window.present();
        change_action_state(&window, "view-mode", &"split".to_variant());
        let st = state(&window).expect("a tab");
        let on_screen = |tv: &gtk::TextView| {
            let buf = tv.buffer();
            let (y, h) = tv.line_yrange(&buf.iter_at_mark(&buf.get_insert()));
            let r = tv.visible_rect();
            r.height() > 0 && y + h > r.y() && y < r.y() + r.height()
        };
        let ed: gtk::TextView = st.editor.clone().upcast();
        until(Clock::Frame, "the editor to lay out", || {
            ed.visible_rect().height() > 0
        });
        assert_eq!(
            ed.vadjustment().map(|a| a.value()),
            Some(0.0),
            "precondition: the editor starts at the top, far from line 390"
        );
        select_in_preview(&window, "line 390\n");
        WidgetExt::activate_action(&window, &format!("win.{TO_EDITOR}"), None).unwrap();
        until(Clock::Frame, "the editor to show the span", || {
            on_screen(&ed)
        });

        let pv: gtk::TextView = preview_view(&window).expect("a preview").upcast();
        select_in_editor_text(&st, &doc, "line 12\n");
        // Park the preview near the document's end, line 12 far off its screen. Explicitly:
        // whether the split sync has carried it down by now varies by platform (macOS CI).
        let near_end = pv.buffer().line_count() - 5;
        panescroll::preview_to_line(&st, near_end);
        until(Clock::Frame, "the preview to reach the end", || {
            pv.visible_rect().y() > 2000
        });
        let target_on_screen = |tv: &gtk::TextView| {
            let buf = tv.buffer();
            let text = buf.slice(&buf.start_iter(), &buf.end_iter(), true);
            let at = text[..text.find("line 12\n").expect("line 12")]
                .chars()
                .count() as i32;
            let (y, h) = tv.line_yrange(&buf.iter_at_offset(at));
            let r = tv.visible_rect();
            y + h > r.y() && y < r.y() + r.height()
        };
        assert!(
            !target_on_screen(&pv),
            "precondition: the target starts off screen"
        );
        WidgetExt::activate_action(&window, &format!("win.{TO_PREVIEW}"), None).unwrap();
        until(Clock::Frame, "the preview to show the span", || {
            on_screen(&pv)
        });
        window.destroy();
    }

    fn select_in_editor_text(st: &crate::winstate::TabState, doc: &str, needle: &str) {
        let at = doc[..doc.find(needle).expect("needle")].chars().count() as i32;
        let end = at + needle.trim_end().chars().count() as i32;
        let buf = &st.editor_buf;
        buf.select_range(&buf.iter_at_offset(at), &buf.iter_at_offset(end));
    }

    /// TDD 9.41: in Split, Focus Here in Preview right after typing renders the preview
    /// now, and the live-preview debounce that was already queued does not then wipe the
    /// selection. Mutation: drop `livepreview`'s already-current check and the selection
    /// is gone after the debounce.
    #[gtktest::test]
    fn a_selection_made_right_after_typing_survives_the_live_preview_debounce() {
        let (window, st) = window_in("focushere.debounce", ViewMode::Split);
        let rendered = |w: &ApplicationWindow| {
            preview_view(w)
                .and_then(|v| scrib_render_data(&v))
                .map(|rd| rd.borrow().original_owned.clone())
                .unwrap_or_default()
        };
        // Control: the debounce is armed and renders in this fixture.
        let mut at = st.editor_buf.end_iter();
        st.editor_buf.insert(&mut at, "control\n");
        until(
            Clock::Frame,
            "the live preview to render the control edit",
            || rendered(&window).contains("control"),
        );
        let mut at = st.editor_buf.start_iter();
        st.editor_buf.insert(&mut at, "Fresh ");
        let typed = st.editor_text();
        let start = typed.find("omega").unwrap() as i32;
        let buf = &st.editor_buf;
        buf.select_range(&buf.iter_at_offset(start), &buf.iter_at_offset(start + 5));
        WidgetExt::activate_action(&window, &format!("win.{TO_PREVIEW}"), None).unwrap();
        let view = preview_view(&window).expect("a preview");
        assert_eq!(
            selected(&view.buffer()),
            "omega",
            "mapped through the fresh text"
        );
        crate::testpump::drain_for(Clock::Frame, std::time::Duration::from_millis(700));
        assert_eq!(
            selected(&preview_view(&window).expect("a preview").buffer()),
            "omega",
            "the queued live-preview render wiped the selection"
        );
        // The skip is for that one edit only: the next keystroke renders as ever.
        let mut at = st.editor_buf.end_iter();
        st.editor_buf.insert(&mut at, "more\n");
        until(
            Clock::Frame,
            "the live preview to render the next edit",
            || rendered(&window).contains("more"),
        );
        window.destroy();
    }

    /// TDD 9.41 / Derived-view CAM: once Focus Here in Preview has rendered ahead of the
    /// debounce, an edit and its undo inside the next debounce — the same text, a newer
    /// generation, with the reader's folds dropped by the keystroke — still re-renders.
    /// Mutation: key the debounce's skip on the text instead of the generation and the
    /// preview is never rebuilt.
    #[gtktest::test]
    fn an_edit_undone_inside_the_debounce_still_re_renders() {
        let (window, st) = window_in("focushere.undoredraw", ViewMode::Split);
        select_in_editor(&st, "omega");
        WidgetExt::activate_action(&window, &format!("win.{TO_PREVIEW}"), None).unwrap();
        // A re-render refills the preview's own buffer in place (GTK4Rs/AP-258), so a
        // change on that buffer is the render.
        let refills = Rc::new(Cell::new(0u32));
        preview_view(&window)
            .expect("a preview")
            .buffer()
            .connect_changed(glib::clone!(
                #[strong]
                refills,
                move |_| refills.set(refills.get() + 1)
            ));
        let buf = &st.editor_buf;
        let mut at = buf.start_iter();
        buf.insert(&mut at, "x");
        buf.delete(&mut buf.start_iter(), &mut buf.iter_at_offset(1));
        assert_eq!(
            st.editor_text(),
            DOC,
            "precondition: the text is back as it was"
        );
        until(
            Clock::Frame,
            "the debounce to re-render the preview",
            || refills.get() > 0,
        );
        window.destroy();
    }

    /// The reduced-motion setting the spotlight reads by NAME exists where GTK has it
    /// (≥ 4.22): a misspelt name reads as "absent" and silently ignores the desktop.
    /// GTK 4.6–4.20 have no such property, which this states rather than skips.
    #[gtktest::test]
    fn the_reduced_motion_setting_the_spotlight_reads_exists_from_gtk_4_22() {
        let settings = gtk::Settings::default().expect("settings");
        let has = settings
            .find_property(crate::widgets::motionpref::REDUCED_MOTION_SETTING)
            .is_some();
        let since = gtk::check_version(4, 22, 0).is_none();
        assert_eq!(
            has, since,
            "gtk-interface-reduced-motion present exactly from 4.22"
        );
    }

    /// TDD 9.41: in Split, text typed into the editor ahead of a preview that has not yet
    /// re-rendered still maps — the span is carried across the edit — including in a
    /// document whose prose holds tabs (the render keeps a tab-normalised copy).
    /// Mutation: drop `carry_span`, or carry against the raw text, and this fails.
    #[gtktest::test]
    fn typing_ahead_of_the_preview_still_maps_to_the_same_words() {
        for (i, (doc, needle)) in [
            (DOC, "omega"),
            ("a\tb\n\nSome words here\n\nc\td\n", "words"),
        ]
        .into_iter()
        .enumerate()
        {
            let app = crate::window::testkit::test_app_suffixed(&format!("focushere.carry{i}"));
            let window = crate::window::new_window(&app, "IT", doc, None);
            window.present();
            change_action_state(&window, "view-mode", &"split".to_variant());
            let st = state(&window).expect("a tab");
            let mut at = st.editor_buf.start_iter();
            st.editor_buf.insert(&mut at, "Typed ahead. ");
            select_in_preview(&window, needle);
            WidgetExt::activate_action(&window, &format!("win.{TO_EDITOR}"), None).unwrap();
            assert_eq!(selected(st.editor_buf.upcast_ref()), needle, "in {doc:?}");
            window.destroy();
        }
    }

    /// TDD 9.41: an edit and its undo land, and Focus Here in Preview runs before the
    /// debounce fires: the text matches the last render but the generation does not, so
    /// Focus Here renders first and the debounce then leaves its result alone.
    /// Mutation: drop the generation half of `to_preview`'s staleness test and Focus Here
    /// does not render (the stamp assertion), so the debounce would wipe the selection.
    #[gtktest::test]
    fn focus_here_right_after_an_undone_edit_survives_the_debounce() {
        let (window, st) = window_in("focushere.undothenfocus", ViewMode::Split);
        let buf = &st.editor_buf;
        let mut at = buf.start_iter();
        buf.insert(&mut at, "x");
        buf.delete(&mut buf.start_iter(), &mut buf.iter_at_offset(1));
        assert_eq!(
            st.editor_text(),
            DOC,
            "precondition: the text is back as it was"
        );
        assert_ne!(
            st.split_rendered_generation.get(),
            Some(st.text_generation.get()),
            "precondition: the render is of an older generation"
        );
        select_in_editor(&st, "omega");
        WidgetExt::activate_action(&window, &format!("win.{TO_PREVIEW}"), None).unwrap();
        assert_eq!(
            st.split_rendered_generation.get(),
            Some(st.text_generation.get()),
            "Focus Here rendered the current generation"
        );
        crate::testpump::drain_for(Clock::Frame, std::time::Duration::from_millis(700));
        assert_eq!(
            selected(&preview_view(&window).expect("a preview").buffer()),
            "omega",
            "the queued live-preview render wiped the selection"
        );
        window.destroy();
    }

    /// A window closed while a glow plays tears the glow down without a GLib-CRITICAL
    /// (fatal under `G_DEBUG=fatal-criticals`): its tick, its after-paint handler on the
    /// view's frame clock and its marks all go with the window.
    #[gtktest::test]
    fn closing_the_window_mid_glow_tears_the_glow_down_quietly() {
        let _motion = crate::widgets::spotlight::MotionOverride::set(true);
        let (window, st) = window_in("focushere.closemidglow", ViewMode::Split);
        let overlay = st.split.editor_overlay();
        select_in_preview(&window, "omega");
        WidgetExt::activate_action(&window, &format!("win.{TO_EDITOR}"), None).unwrap();
        until(Clock::Idle, "the spotlight to start", || {
            spotlights(&overlay) == 1
        });
        drop(overlay);
        drop(st);
        window.destroy();
        drop(window);
        crate::testpump::drain_for(Clock::Frame, std::time::Duration::from_millis(300));
    }
}
