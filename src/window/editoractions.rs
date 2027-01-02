//! Registration of the editor / document `win.*` actions (copy, cut, paste, delete,
//! undo/redo, select-all, auto-reload, reload, insert-emoji, change-case, format,
//! save, save-all, save-as, copy-path, copy-document). The state-enablement helpers these
//! drive live in `actions.rs`; Copy Link Location keeps its registration and its
//! gate together in `copylink.rs`, which this module calls into.
use super::*;

/// Register every editor / document action on `window`. `heading_btn` is not itself
/// action-driven, so its sensitivity is bound to the `win.format` action's enabled
/// state here.
pub(super) fn register_editor_actions(window: &ApplicationWindow, heading_btn: &gtk::MenuButton) {
    // Copy — disabled until the buffer has a selection; enabled state is kept
    // in sync via connect_buf_to_copy_action so the main menu and context menu
    // both reflect the same state from one action object.
    let copy_action = SimpleAction::new("copy", None);
    copy_action.set_enabled(false);
    copy_action.connect_activate(glib::clone!(
        #[weak(rename_to = w)]
        window,
        move |_, _| {
            // Copy from the focused split pane (editor or preview), not always the
            // editor (TDD 9.25) — non-split modes resolve to the sole view.
            if let Some(tv) = focused_text_view(&w) {
                tv.emit_copy_clipboard();
            }
        }
    ));
    window.add_action(&copy_action);

    connect_buf_to_copy_action(window);

    // Cut and Delete act on the editor and are enabled only in edit/split mode
    // with an active selection (kept in sync by update_edit_action_state); in
    // read-only preview mode they stay disabled.  Both target the editor View /
    // Buffer explicitly rather than the focused widget, so they never act on the
    // preview.
    let cut_action = SimpleAction::new("cut", None);
    cut_action.set_enabled(false);
    cut_action.connect_activate(glib::clone!(
        #[weak(rename_to = w)]
        window,
        move |_, _| {
            if let Some(st) = state(&w) {
                st.editor.emit_cut_clipboard();
            }
        }
    ));
    window.add_action(&cut_action);

    // Paste targets the editor View explicitly, like Cut, and is enabled whenever the
    // editor is visible (`apply_mode_action_state`). It emits the view's own
    // `paste-clipboard`, the signal Ctrl+V is bound to, so the menu, toolbar and
    // context menu cannot paste differently from the keyboard.
    let paste_action = SimpleAction::new("paste", None);
    paste_action.set_enabled(false);
    paste_action.connect_activate(glib::clone!(
        #[weak(rename_to = w)]
        window,
        move |_, _| {
            if let Some(st) = state(&w) {
                st.editor.emit_paste_clipboard();
            }
        }
    ));
    window.add_action(&paste_action);

    let delete_action = SimpleAction::new("delete", None);
    delete_action.set_enabled(false);
    delete_action.connect_activate(glib::clone!(
        #[weak(rename_to = w)]
        window,
        move |_, _| {
            if let Some(st) = state(&w) {
                // The Delete key's own signal, so that a list it empties of items is
                // renumbered alike (`wire_item_deletions`). With nothing selected it would
                // take a character.
                if st.editor_buf.has_selection() {
                    st.editor.emit_delete_from_cursor(gtk::DeleteType::Chars, 1);
                }
            }
        }
    ));
    window.add_action(&delete_action);

    // Undo / Redo target the editor's GtkSourceBuffer (GTK4 GtkTextBuffer undo).
    // Disabled in preview and whenever there is nothing to (un)do — driven by
    // update_undo_redo_state via the buffer's notify::can-undo / notify::can-redo
    // and every view-mode change. File loads/reloads are wrapped in irreversible
    // actions (load_into_editor) so they are never on the undo stack.
    let undo_action = SimpleAction::new("undo", None);
    undo_action.set_enabled(false);
    undo_action.connect_activate(glib::clone!(
        #[weak(rename_to = w)]
        window,
        move |_, _| step_history(&w, HistoryStep::Undo)
    ));
    window.add_action(&undo_action);

    let redo_action = SimpleAction::new("redo", None);
    redo_action.set_enabled(false);
    redo_action.connect_activate(glib::clone!(
        #[weak(rename_to = w)]
        window,
        move |_, _| step_history(&w, HistoryStep::Redo)
    ));
    window.add_action(&redo_action);

    // (helper defined below the action registrations)

    let select_all_action = SimpleAction::new("select-all", None);
    select_all_action.connect_activate(glib::clone!(
        #[weak(rename_to = w)]
        window,
        move |_, _| {
            // Select all in the focused split pane (editor or preview), not always
            // the editor (TDD 9.25) — non-split modes resolve to the sole view.
            if let Some(tv) = focused_text_view(&w) {
                let buf = tv.buffer();
                buf.select_range(&buf.start_iter(), &buf.end_iter());
            }
        }
    ));
    window.add_action(&select_all_action);

    // Stand `win.select-all` down while ANY text-entry widget (a `GtkText` — the
    // internal editable behind every `GtkEntry`/`GtkSearchEntry`: the annotation
    // comment card's entry, the find bar, the Find & Replace replace entry, and any
    // future entry in the window chrome) holds the keyboard, so Ctrl+A goes to the
    // entry's own text instead of selecting the whole document.
    //
    // GTK dispatches a window accelerator from a GTK_PHASE_CAPTURE shortcut controller at
    // GTK_SHORTCUT_SCOPE_GLOBAL (gtkwindow.c:2855-2859), and capture runs root→target
    // BEFORE a focused widget's own GTK_PHASE_BUBBLE keybinding (gtkwidget.c:4416). So this
    // action BEATS the focused `GtkText` on every such entry: with one focused, Ctrl+A
    // would select the whole document (`focused_text_view` resolves to a *pane*, never an
    // entry) instead of the entry's own text. Confirmed live on Xvfb: established first
    // for the annotation card, and this predicate widens it to every entry.
    //
    // Disabling is what hands the key back rather than merely withholding it: when a
    // shortcut's action activation fails, the controller leaves its return FALSE and
    // propagation CONTINUES (gtkshortcutcontroller.c:409-422), so the entry's own
    // `gtk_text_select_all` binding then runs. One change, both halves — the action stops
    // stealing Ctrl+A, and the entry gains the select-all it never had.
    //
    // Keyed on WIDGET TYPE (`GtkText`), not an ancestor CSS class: a `GtkTextView` (the
    // editor/preview panes) is a different GObject type, so this predicate naturally
    // leaves select-all enabled there — document-wide select-all is correct in those
    // panes; only entries need the standdown. See `focus_in_text_entry`'s doc comment.
    //
    // Recomputed on every focus move, not just when an entry gains it: state driven only
    // off a delta signal misses the lifecycle boundaries (GTK4Rs/AP-47). `focus-widget` notify IS
    // the boundary.
    {
        let win = window.downgrade();
        let select_all_action = select_all_action.clone();
        let sync = move |w: &gtk::ApplicationWindow| {
            select_all_action.set_enabled(!crate::window::focus_in_text_entry(w));
            // Undo/Redo stand down on the same predicate; their state also depends on the
            // editor's history, so they are recomputed whole rather than set here.
            crate::window::update_undo_redo_state(w);
        };
        sync(window);
        window.connect_notify_local(Some("focus-widget"), move |w, _| {
            let _ = &win;
            sync(w);
        });
    }

    // Auto-Reload — boolean toggle, default ON. The file
    // monitor consults this state before reacting to any disk change. The
    // change-state handler commits the new value so the toolbar toggle and the
    // checkable menu item stay in sync.
    let auto_reload_action = SimpleAction::new_stateful("auto-reload", None, &true.to_variant());
    auto_reload_action.connect_change_state({
        let win = window.downgrade();
        move |action, value| {
            let Some(v) = value else { return };
            action.set_state(v);
            // On (re-)enabling, catch up on any change the file may have undergone
            // while auto-reload was off — monitor events fired then were lost.
            // Sweeps EVERY tab of the window, not just the active one (TDD
            // 15.13) — a background tab's monitor was equally
            // suppressed while auto-reload was off, via `check_and_reload_tab`.
            if v.get::<bool>() == Some(true) {
                if let Some(w) = win.upgrade() {
                    for tab in winstate::tabs_for_window(&w) {
                        check_and_reload_tab(&tab);
                    }
                }
            }
        }
    });
    window.add_action(&auto_reload_action);

    // Reload — explicit File ▸ Reload; disabled until a file
    // is open (enabled in connect_open alongside copy-path).
    let reload_action = SimpleAction::new("reload", None);
    reload_action.set_enabled(false);
    reload_action.connect_activate(glib::clone!(
        #[weak(rename_to = w)]
        window,
        move |_, _| {
            reload_command(&w);
        }
    ));
    window.add_action(&reload_action);

    // Load Unsafe Linked Documents — File-menu + toolbar checkable
    // toggle (operator decision: option (c), a dedicated toggle, NOT
    // a reuse of "Show Unsafe Images"). Per-tab (`TabState.allow_outside_links`;
    // see that field's doc comment for the full rationale — not persisted, not
    // copied to a tab reached by navigation), default OFF. Gates ONLY the
    // click-time containment check in `links::resolve_doc_link` — it never
    // touches rendering, so unlike "Show Unsafe Images" this action is always
    // seeded `false` here rather than threaded through `WindowInit`/`TabInit`.
    // Re-synced to the active tab's own value on every tab switch
    // (`window/tabs/switch.rs`) and on Move-Tab-to-New-Window (`dnd.rs`) — both
    // required so the checkbox/button can never show a value that doesn't match
    // what the active tab will actually do on the next click (the same
    // lying-mirror bug class `show-unsafe-images` had before its own fix).
    let allow_outside_links_action =
        SimpleAction::new_stateful("allow-outside-links", None, &false.to_variant());
    allow_outside_links_action.connect_change_state({
        let win = window.downgrade();
        move |action, value| {
            let Some(on) = value.and_then(|v| v.get::<bool>()) else {
                return;
            };
            action.set_state(&on.to_variant());
            if let Some(w) = win.upgrade() {
                if let Some(st) = state(&w) {
                    st.allow_outside_links.set(on);
                }
            }
        }
    });
    window.add_action(&allow_outside_links_action);

    // Insert Emoji — mirrors the editor's context-menu item in the Edit menu.
    // Opens the GTK emoji chooser at the cursor. Enabled in edit/split only.
    let insert_emoji_action = SimpleAction::new("insert-emoji", None);
    insert_emoji_action.set_enabled(false);
    insert_emoji_action.connect_activate(glib::clone!(
        #[weak(rename_to = w)]
        window,
        move |_, _| {
            if let Some(st) = state(&w) {
                // On the NEXT idle, not here: the editor's context-menu row activates this
                // action and then dismisses its own popover, and a chooser opened first
                // loses to that dismissal on macOS (the chooser shows, but takes no click
                // and no Esc).
                let editor = st.editor.clone();
                glib::idle_add_local_once(move || editor.emit_insert_emoji());
            }
        }
    ));
    window.add_action(&insert_emoji_action);

    // Change Case — mirrors GtkSourceView's context-menu submenu in the Edit
    // menu. A parameterised action: the target ("upper"/"lower"/"title"/"toggle")
    // picks the transform applied to the editor selection. Enabled in edit/split
    // with a selection (managed by update_edit_action_state).
    // Edit ▸ Change Case is a nested submenu; built through `nested_submenu_action`
    // so the GTK4Rs/AP-108 stray-popover dismissal is wired in and cannot be forgotten.
    let change_case_action = nested_submenu_action(
        window,
        "change-case",
        Some(&gtk::glib::VariantType::new("s").unwrap()),
        |w, param| {
            let Some(st) = state(w) else { return };
            let case = match param.and_then(|v| v.str()) {
                Some("upper") => sourceview::ChangeCaseType::Upper,
                Some("lower") => sourceview::ChangeCaseType::Lower,
                Some("title") => sourceview::ChangeCaseType::Title,
                Some("toggle") => sourceview::ChangeCaseType::Toggle,
                _ => return,
            };
            if let Some((mut start, mut end)) = st.editor_buf.selection_bounds() {
                st.editor_buf.change_case(case, &mut start, &mut end);
            }
        },
    );
    change_case_action.set_enabled(false);
    window.add_action(&change_case_action);
    // The Change Case submenu ROW's own action. A `GMenu` submenu row has no action, so GTK
    // draws it enabled over greyed items; the row names this one instead. No handler: a
    // row that opens a submenu does nothing when activated. Kept equal to `change-case`'s
    // enabled state by `update_edit_action_state`, its only writer.
    let change_case_available = SimpleAction::new("change-case-available", None);
    change_case_available.set_enabled(false);
    window.add_action(&change_case_available);

    // Format — one parameterised action behind the Format menu, toolbar section,
    // and (Stage 2) the caret overlay.  The string target ("bold".."hr", "h1".."h6")
    // selects the FormatCmd applied to the editor selection/caret.  Enabled only
    // while the editor has focus (wired by setup_editor_focus_gate below); after
    // applying, focus is returned to the editor so successive commands stack.
    // Format ▸ Heading is a nested submenu: after activation GTK can leave a
    // sibling top-level menu ("Edit") popped open. Built through
    // `nested_submenu_action` so the GTK4Rs/AP-108 dismissal is wired in and cannot be
    // forgotten (no-op from the toolbar/overlay, which open no menubar popover).
    // The constructor schedules that dismissal BEFORE this handler runs, so its
    // idle is enqueued ahead of the deferred `grab_focus` idle below — the
    // stray-popover pop-down must not run last and steal the editor focus (GTK4Rs/AP-108).
    let format_action = nested_submenu_action(
        window,
        "format",
        Some(&gtk::glib::VariantType::new("s").unwrap()),
        |w, param| {
            let Some(target) = param.and_then(|v| v.str()) else {
                return;
            };
            // Tier-2 insertions open a modal field dialog (which manages its own focus
            // and splices on Insert); the inline wraps apply synchronously.
            match target {
                "link" => insert_link(w),
                "image" => insert_image(w),
                "table" => insert_table(w),
                _ => {
                    let Some(st) = state(w) else { return };
                    let Some(cmd) = FormatCmd::from_target(target) else {
                        return;
                    };
                    apply_format(&st, cmd);
                    // Defer focus return so that when this fires from a menu/popover
                    // item (the heading MenuButton) the grab doesn't race the popover
                    // dismissal; harmless for the toolbar buttons, which never took
                    // focus anyway. Weak-capture across the idle hop (GTK4Rs/AP-63 parity;
                    // `grab_focus` is surface-independent, so not a crash class).
                    let editor = &st.editor;
                    gtk::glib::idle_add_local_once(gtk::glib::clone!(
                        #[weak]
                        editor,
                        move || {
                            editor.grab_focus();
                        }
                    ));
                }
            }
        },
    );
    format_action.set_enabled(false);
    window.add_action(&format_action);

    // The heading MenuButton isn't itself action-driven, so mirror the action's
    // enabled state onto its sensitivity (its menu items also gate on the action).
    // Because the focus gate is sticky over transient popover focus, this binding
    // never desensitises the button while its own menu is open.
    format_action
        .bind_property("enabled", heading_btn, "sensitive")
        .sync_create()
        .build();

    // Go To Line. One `win.go-to-line` action drives the View menu
    // item, the toolbar button, and the accelerator (single source of truth);
    // disabled initially (preview mode) and re-gated the same two ways as
    // `format` above: `apply_mode_action_state` forces it off in preview mode
    // (the sticky focus gate alone can't catch a View-menu mode switch), and
    // `setup_editor_focus_gate` enables/disables it with editor focus in
    // edit/split mode.
    let go_to_line_action = SimpleAction::new("go-to-line", None);
    go_to_line_action.set_enabled(false);
    go_to_line_action.connect_activate(glib::clone!(
        #[weak(rename_to = w)]
        window,
        move |_, _| {
            go_to_line(&w);
        }
    ));
    window.add_action(&go_to_line_action);

    // Save — disabled initially (preview mode); enabled in edit/split by the
    // view-mode change_state handler below.
    let save_action = SimpleAction::new("save", None);
    save_action.set_enabled(false);
    save_action.connect_activate(glib::clone!(
        #[weak(rename_to = window)]
        window,
        move |_, _| {
            // save_with_guard handles the no-path (WELCOME) case, the external-
            // change overwrite guard (C2), the saved-baseline refresh, and surfaces
            // any write failure rather than dropping it silently (C1).
            save_with_guard(&window);
        }
    ));
    window.add_action(&save_action);

    // Save As — always opens a chooser and writes the editor content to the chosen
    // path, promoting an untitled window into a titled one (or relocating a titled
    // one: `adopt_and_save` → `attach_file_backing` re-points the live-reload monitor
    // to the new file). Enabled in every mode (the editor buffer holds the content
    // even in preview), unlike `win.save` which gates on a backing file.
    let save_as_action = SimpleAction::new("save-as", None);
    save_as_action.connect_activate(glib::clone!(
        #[weak(rename_to = window)]
        window,
        move |_, _| {
            save_as(&window, |_, _| {});
        }
    ));
    window.add_action(&save_as_action);

    // Rename — change the filename of the backing file, in place. Disabled
    // initially and re-gated by `update_save_action_state`, which owns every trigger
    // rename shares with Save (TDD 24.6). Enabled in every view mode, like Save: it
    // is a file-side operation, not a buffer mutation.
    let rename_action = SimpleAction::new("rename", None);
    rename_action.set_enabled(false);
    rename_action.connect_activate(glib::clone!(
        #[weak(rename_to = window)]
        window,
        move |_, _| {
            rename_document_command(&window);
        }
    ));
    window.add_action(&rename_action);

    // Save All — every dirty / deleted-backing tab in this window (TDD 4.12).
    // Sensitivity tracks "any tab needs saving", not only the active one.
    let save_all_action = SimpleAction::new("save-all", None);
    save_all_action.set_enabled(false);
    save_all_action.connect_activate(glib::clone!(
        #[weak(rename_to = window)]
        window,
        move |_, _| {
            save_all(&window);
        }
    ));
    window.add_action(&save_all_action);

    // Copy Full Path — disabled until a backing file is known; enabled in
    // connect_open at the point the path is set.
    // On activate it reads the path from the window state and writes the absolute
    // path verbatim to the clipboard (to_string_lossy handles non-UTF-8 paths).
    let copy_path_action = SimpleAction::new("copy-path", None);
    copy_path_action.set_enabled(false);
    copy_path_action.connect_activate(glib::clone!(
        #[weak(rename_to = window)]
        window,
        move |_, _| {
            let Some(path) = state(&window).and_then(|st| st.path.borrow().clone()) else {
                return;
            };
            let text = path.to_string_lossy();
            crate::clipboard::set_text(&window.clipboard(), &text);
        }
    ));
    window.add_action(&copy_path_action);

    // Copy Document (operator-requested): copies the
    // ACTIVE tab's whole document — the raw Markdown SOURCE, never rendered
    // text — to the clipboard, distinct from `win.copy` (selection only).
    // Reads `editor_text()`, not `st.source` directly: the editor buffer is
    // live-edited whenever the tab is in edit/split mode and otherwise holds
    // whatever was last loaded/flushed into it (the same "current content
    // regardless of view mode" source `save_window` itself reads from), so
    // this stays correct even while the active tab sits in Preview mode with
    // a `st.source` that hasn't been flushed yet.
    // Copy Link Location — the URL of the Markdown link under the editor caret.
    // Registered from its own module (`window::copylink`), which also owns the
    // one place its enabled state is computed.
    register_copy_link_action(window);
    super::spelling::register_actions(window);

    let copy_document_action = SimpleAction::new("copy-document", None);
    copy_document_action.connect_activate(glib::clone!(
        #[weak(rename_to = window)]
        window,
        move |_, _| {
            let Some(st) = state(&window) else { return };
            crate::clipboard::set_markdown(&window.clipboard(), &st.editor_text());
            // A copy changes nothing on screen, so it is acknowledged (TDD 16.15).
            st.chrome().push_timed_notice(
                crate::winstate::statusbar::DOCUMENT_COPIED,
                super::toast::INFO_STATUS_TIME,
            );
        }
    ));
    window.add_action(&copy_document_action);
}

/// Which way an Undo/Redo command moves through the editor's history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HistoryStep {
    Undo,
    Redo,
}

/// Run one Undo or Redo and show the reader what it changed (TDD 9.16), in whichever
/// panes the view mode shows.
fn step_history(window: &ApplicationWindow, step: HistoryStep) {
    let Some(st) = state(window) else { return };
    // Read before the step: the preview is re-rendered from the new text below, and
    // "was the change already on screen" is a question about the view the reader saw.
    let preview_before = super::panescroll::preview_lines_on_screen(&st);
    let change = first_changed_char(&st.editor_buf, || match step {
        HistoryStep::Undo => st.editor_buf.undo(),
        HistoryStep::Redo => st.editor_buf.redo(),
    });
    reveal_editor_caret(&st);
    if current_mode(window) == ViewMode::Preview {
        refresh_preview_after_undo_redo(window);
        reveal_change_in_preview(&st, change, preview_before);
    }
}

/// Run one history `step` on `buf` and answer the lowest editor char offset it
/// inserted or deleted at: where the change it made begins.
///
/// The caret does not answer this. Undoing a deletion restores the selection the
/// buffer had when the deletion was recorded (`gtk_text_history_reverse`,
/// `gtktexthistory.c:668-676` at 4.6.9), and an annotation is recorded as a delete plus
/// an insert (`annotate::splice_minimal`) made while the caret sat wherever the reader
/// last left it in the editor, so undoing one parks the caret there — at the end of the
/// document, say — far from the text that changed.
///
/// The lowest offset is exact across a group: an operation moves only offsets at or
/// after its own, so the minimum seen so far stays valid in the final buffer. The
/// offset is used in the same turn, before anything else can edit the buffer.
fn first_changed_char(buf: &impl IsA<gtk::TextBuffer>, step: impl FnOnce()) -> Option<i32> {
    let first = std::rc::Rc::new(std::cell::Cell::new(None::<i32>));
    let note = {
        let first = first.clone();
        move |at: i32| first.set(Some(first.get().map_or(at, |seen| seen.min(at))))
    };
    let inserted = buf.connect_insert_text({
        let note = note.clone();
        move |_, at, _| note(at.offset())
    });
    let deleted =
        buf.connect_delete_range(move |_, start, end| note(start.offset().min(end.offset())));
    step();
    buf.disconnect(inserted);
    buf.disconnect(deleted);
    first.get()
}

/// Bring the editor's caret into view after an undo or redo, so the reader sees what
/// was reverted or re-applied (TDD 9.16).
///
/// The buffer's history already puts the caret on the change (it selects re-inserted
/// text and parks the caret at a removal), but nothing scrolls to it: GTK's own
/// `text.undo`/`text.redo` follow the undo with `scroll_mark_onscreen` on the insert
/// mark (`gtktextview.c:10135-10147` at 4.6.9), and this window action replaces them
/// with a bare `buffer.undo()`. This restores that step with the same minimal scroll
/// (no alignment, so a change already on screen does not move the view), through
/// `panescroll`, which reaches a change far away in a document still being laid out
/// (GTK4Rs/AP-260) and, in split mode, makes the editor lead the scroll sync so the
/// preview follows it there rather than holding it back (ScrAP-361).
///
/// Skipped when the editor is not on screen (preview mode): there is no viewport to
/// scroll, and the next switch to the editor restores its position from the
/// document (Reading-Position CAM row 5). The preview is revealed instead.
fn reveal_editor_caret(st: &crate::winstate::TabState) {
    if !st.editor.is_mapped() {
        return;
    }
    super::panescroll::editor_to_mark(
        st,
        &st.editor_buf.get_insert(),
        super::panescroll::Placement::MINIMAL,
    );
}

/// Preview-only mode: bring the change an undo or redo made into view in the preview,
/// unless it was already on screen (TDD 9.16). The change's start, from
/// [`first_changed_char`], is carried across as a document position; the caret stands in
/// only for a step that changed no text.
fn reveal_change_in_preview(
    st: &crate::winstate::TabState,
    change: Option<i32>,
    before: Option<(i32, i32)>,
) {
    let buf = &st.editor_buf;
    let at = change.unwrap_or_else(|| buf.iter_at_mark(&buf.get_insert()).offset());
    let pos = crate::readingpos::from_editor_char(&st.editor_text(), at);
    super::panescroll::preview_reveal(st, pos, before);
}

/// Refresh the preview after an Undo/Redo so a reverted/re-applied CriticMarkup
/// annotation's highlights and margin markers update. Only needed in preview-only
/// mode: there the live-preview debounce (`wire_live_preview`) is gated off, so the
/// buffer `changed` an undo emits never reaches the preview. Split mode's debounce
/// already re-renders on that same `changed`; edit mode has no preview. Uses the
/// live-buffer re-render (with the annotation-in-place fast path), the same one the
/// Annotate flow uses.
fn refresh_preview_after_undo_redo(window: &ApplicationWindow) {
    rerender_preview_from_live_edit(window);
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;

    /// Pump the default main context until `cond` holds, or panic naming `what`.
    /// `crate::testpump::until_for` under `Clock::Idle` with this module's own 5s
    /// deadline (M31), args reordered to `(clock, what, done)` to match every other
    /// migrated call site.
    fn pump_until(cond: impl FnMut() -> bool, what: &str) {
        crate::testpump::until_for(
            crate::testpump::Clock::Idle,
            std::time::Duration::from_secs(5),
            what,
            cond,
        );
    }

    fn select_all_enabled(window: &ApplicationWindow) -> bool {
        simple_action(window, "select-all")
            .map(|a| a.is_enabled())
            .unwrap_or(false)
    }

    /// Readiness probe: is the window's focus widget `target` itself, or nested
    /// inside it?
    ///
    /// Two independent reasons every wait in this module must use this rather than
    /// `target.has_focus()`, and the second is the one that bit us:
    ///
    /// 1. `GtkEntry`/`GtkSearchEntry` DELEGATE focus to an internal `GtkText` child,
    ///    so the wrapper's own `has_focus()` stays false even once the entry is
    ///    genuinely focused — polling it directly spins until the timeout every time.
    /// 2. **`has_focus()` is strictly STRONGER than the behaviour under test.** It
    ///    reports the GLOBAL input focus, which additionally requires the toplevel to
    ///    be ACTIVE. But the action being probed is gated on `notify::focus-widget`,
    ///    and its handler (`focus_in_text_entry`) only walks `gtk_window_get_focus()` —
    ///    it never consults activation. So a probe on `has_focus()` can block on a
    ///    condition the assertion does not need. Under Xvfb the two become true in the
    ///    same instant (a window is active as soon as it maps), which is exactly why
    ///    this stayed invisible here while failing intermittently on a platform that
    ///    decouples them. A readiness probe must be no stronger than the predicate the
    ///    code under test actually reads.
    fn focus_is_within(window: &ApplicationWindow, target: &impl IsA<gtk::Widget>) -> bool {
        let target = target.as_ref();
        let mut w = GtkWindowExt::focus(window);
        while let Some(cur) = w {
            if &cur == target {
                return true;
            }
            w = cur.parent();
        }
        false
    }

    /// Readiness probe only (not the behavioral assertion) — walks the same
    /// ancestor chain the former `focus_in_annotation_card` used, purely to know
    /// when the idle-deferred `win.annotate` card has actually taken focus so the
    /// test can stop pumping. The actual pass/fail check is `select_all_enabled`.
    fn focus_is_in_annotation_card(window: &ApplicationWindow) -> bool {
        let mut w = GtkWindowExt::focus(window);
        while let Some(cur) = w {
            if cur.has_css_class(crate::window::ANNOTATION_CARD_CLASS) {
                return true;
            }
            w = cur.parent();
        }
        false
    }

    /// The required rubric for the widened select-all standdown: `win.select-all`
    /// must stand down while focus is in the find entry, the replace entry, OR the
    /// annotation comment card's entry — not just the card (the narrower scope this
    /// predicate replaces) — and must come back up when focus returns to the editor.
    ///
    /// Mutation-checked: reverting `focus_in_text_entry` to its former
    /// ANNOTATION_CARD_CLASS-ancestor-only check makes the find/replace assertions
    /// below FAIL — neither entry's ancestor chain carries that class, so the
    /// action would stay enabled and Ctrl+A would still steal the key from those
    /// two surfaces.
    #[gtktest::test]
    fn select_all_stands_down_for_every_text_entry_and_recovers_for_the_editor() {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = gtk::Application::new(
            Some("com.extollit.scribobulate.integrationtest.editoractions.selectall"),
            gtk::gio::ApplicationFlags::NON_UNIQUE,
        );
        app.register(gtk::gio::Cancellable::NONE)
            .expect("register (emits startup) before building any window");
        let window = crate::window::new_window(&app, "IT", "# Heading\n\nbody text", None);
        window.present();
        pump_until(|| window.is_mapped(), "toplevel to map");
        assert!(window.is_mapped(), "toplevel must map for focus-in to fire");

        let st = state(&window).expect("state registered after new_window");
        let chrome = winstate::chrome(&window).expect("chrome registered");

        // Edit mode for the whole test: the replace row is only sensitive (and so
        // only focusable) with the editor visible, and the annotation card case
        // below needs it too.
        change_action_state(&window, "view-mode", &"edit".to_variant());

        // Baseline: editor focused → select-all stays enabled (document-wide select
        // is correct there; this pins the "editor/preview are unaffected" half of
        // the widened predicate).
        st.editor.grab_focus();
        pump_until(
            || focus_is_within(&window, &st.editor),
            "editor to take focus",
        );
        assert!(
            select_all_enabled(&window),
            "select-all must stay enabled while the editor itself holds focus"
        );

        // Find entry. `chrome.find_entry` is a `GtkSearchEntry`, which delegates
        // focus to an internal `GtkText`, so poll via `focus_is_within` rather than
        // the wrapper's own `has_focus()` (see that helper's doc comment).
        simple_action(&window, "find")
            .expect("win.find registered")
            .activate(None);
        pump_until(
            || focus_is_within(&window, &chrome.find_entry),
            "find entry to take focus",
        );
        assert!(
            !select_all_enabled(&window),
            "select-all must stand down while the find entry holds focus"
        );

        // Recovery: back to the editor between surfaces, so each case below starts
        // from a clean, known baseline rather than chaining off the previous one.
        st.editor.grab_focus();
        pump_until(
            || focus_is_within(&window, &st.editor),
            "editor to reclaim focus",
        );
        assert!(
            select_all_enabled(&window),
            "select-all must re-enable once focus leaves the find entry"
        );

        // Replace entry (find-replace mode; win.find only focuses the find entry, so
        // grab the replace entry explicitly — same as a user Tabbing into it).
        simple_action(&window, "find-replace")
            .expect("win.find-replace registered")
            .activate(None);
        let replace_entry = chrome
            .replace_row
            .first_child()
            .and_downcast::<gtk::Entry>()
            .expect("replace_row's first child is the replace entry");
        replace_entry.grab_focus();
        pump_until(
            || focus_is_within(&window, &replace_entry),
            "replace entry to take focus",
        );
        assert!(
            !select_all_enabled(&window),
            "select-all must stand down while the replace entry holds focus"
        );

        st.editor.grab_focus();
        pump_until(
            || focus_is_within(&window, &st.editor),
            "editor to reclaim focus (2)",
        );
        assert!(select_all_enabled(&window));

        // Annotation (editor) comment card — the narrower, pre-existing scope,
        // which must still work after the predicate widens (still in edit mode
        // from the setup above).
        let buf = &st.editor_buf;
        buf.select_range(&buf.start_iter(), &buf.iter_at_offset(9)); // "# Heading"
        update_annotate_action_state(&window);
        simple_action(&window, "annotate")
            .expect("win.annotate registered")
            .activate(None);
        // The action raises the card on an idle turn (see annotate.rs) to dodge a
        // menu-popdown focus-restore race — pump past that idle, then wait for the
        // card's entry to actually take focus.
        pump_until(
            || focus_is_in_annotation_card(&window),
            "the annotation card's entry to take focus",
        );
        assert!(
            !select_all_enabled(&window),
            "select-all must stand down while the editor annotation card's entry holds focus"
        );
    }

    /// Undo/Redo stand down while the annotation comment field holds focus, so Ctrl+Z
    /// undoes the COMMENT being typed rather than the document — and come back when focus
    /// returns to the editor. The document must HAVE undo history first: on a fresh
    /// document `win.undo` is already disabled, and the check passes with the standdown
    /// deleted (which is how the defect got past a first live check).
    #[gtktest::test]
    fn undo_stands_down_in_the_comment_field_when_the_document_has_history() {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = gtk::Application::new(
            Some("com.extollit.scribobulate.integrationtest.editoractions.undo"),
            gtk::gio::ApplicationFlags::NON_UNIQUE,
        );
        app.register(gtk::gio::Cancellable::NONE)
            .expect("register (emits startup) before building any window");
        let window = crate::window::new_window(&app, "IT", "# Heading\n\nbody text", None);
        window.present();
        pump_until(|| window.is_mapped(), "toplevel to map");
        let st = state(&window).expect("state registered after new_window");
        change_action_state(&window, "view-mode", &"edit".to_variant());
        let undo_enabled = || {
            simple_action(&window, "undo")
                .expect("win.undo registered")
                .is_enabled()
        };

        st.editor.grab_focus();
        pump_until(
            || focus_is_within(&window, &st.editor),
            "editor to take focus",
        );
        let buf = &st.editor_buf;
        buf.insert(&mut buf.end_iter(), " more");
        pump_until(undo_enabled, "an edit to give the document undo history");

        buf.select_range(&buf.start_iter(), &buf.iter_at_offset(9));
        update_annotate_action_state(&window);
        simple_action(&window, "annotate")
            .expect("win.annotate registered")
            .activate(None);
        pump_until(
            || focus_is_in_annotation_card(&window),
            "the annotation card's field to take focus",
        );
        assert!(
            !undo_enabled(),
            "undo must stand down while the comment field holds focus — enabled, Ctrl+Z \
             undoes the document instead of the comment"
        );

        st.editor.grab_focus();
        pump_until(
            || focus_is_within(&window, &st.editor),
            "editor to reclaim focus",
        );
        assert!(
            undo_enabled(),
            "undo must come back once focus returns to the editor"
        );
    }

    /// Undo and Redo bring the editor's caret into view (TDD 9.16): an edit far below
    /// the viewport, undone and redone while the reader is at the top, scrolls the
    /// editor to the change each time — as GTK's own `text.undo` does, and as the
    /// window action replacing it did not.
    ///
    /// The precondition asserts the change is off screen before each command, so the
    /// test cannot pass by the change having been visible already. Mutation: dropping
    /// `reveal_editor_caret` from either action fails the matching half.
    #[gtktest::test]
    fn undo_and_redo_scroll_the_editor_to_the_change() {
        let _teardown = crate::window::testkit::Teardown::new();
        assert_undo_and_redo_reveal_the_change("edit", None);
    }

    /// Split mode, with the PREVIEW last driving the scroll sync (the reader scrolled or
    /// clicked it before pressing Undo): the sync must not drag the editor back off the
    /// change once the undo has scrolled it there (TDD 9.16).
    #[gtktest::test]
    fn undo_and_redo_reveal_the_change_in_split_mode_when_the_preview_drove_last() {
        let _teardown = crate::window::testkit::Teardown::new();
        assert_undo_and_redo_reveal_the_change(
            "split",
            Some(crate::winstate::ScrollDriver::Preview),
        );
    }

    /// Preview-only mode: there is no editor on screen, so the PREVIEW scrolls to the
    /// change an undo or redo made (TDD 9.16). The precondition puts the preview at the
    /// top with the change at the document's end, so the test cannot pass by the change
    /// having been visible already. Mutation: dropping `reveal_change_in_preview` from
    /// `step_history` leaves the preview at the top and fails both halves.
    #[gtktest::test]
    fn undo_and_redo_scroll_the_preview_to_the_change_in_preview_mode() {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = gtk::Application::new(
            Some("com.extollit.scribobulate.integrationtest.editoractions.undoreveal.preview"),
            gtk::gio::ApplicationFlags::NON_UNIQUE,
        );
        app.register(gtk::gio::Cancellable::NONE)
            .expect("register (emits startup) before building any window");
        let doc: String = (1..=400).map(|n| format!("line {n}\n\n")).collect();
        let window = crate::window::new_window(&app, "IT", &doc, None);
        window.set_default_size(700, 400);
        window.present();
        pump_until(|| window.is_mapped(), "toplevel to map");
        let st = state(&window).expect("state registered after new_window");
        st.editor_buf
            .insert(&mut st.editor_buf.end_iter(), "appended\n");
        change_action_state(&window, "view-mode", &"preview".to_variant());

        let adjustment = || {
            st.split
                .preview_scroller()
                .expect("preview mode has a preview pane")
                .vadjustment()
        };
        let preview = || {
            st.split
                .preview_scroller()
                .and_then(|sw| sw.child())
                .and_then(|c| c.downcast::<crate::codeview::CodePreviewView>().ok())
                .expect("the preview view")
        };
        // The first buffer line at the viewport's top, with or without the empty space
        // above it, which a scroll to that line brings along.
        let at_top = || preview().visible_rect().y() <= 0;
        let at_bottom = || {
            let a = adjustment();
            a.value() > 0.0 && a.value() + a.page_size() >= a.upper() - 1.0
        };
        // A page size of 0 is a preview not laid out yet, and an undo then has nowhere to
        // scroll: a new preview's adjustment reads 0 of 32 on macOS.
        pump_until(
            || {
                let a = adjustment();
                a.page_size() > 0.0 && a.upper() > a.page_size() * 2.0
            },
            "the preview to be laid out taller than two screens",
        );

        for command in ["undo", "redo"] {
            // The preview is new, or the previous step rendered it again, and a scroll issued
            // while its layout is still growing can be dropped (GTK4Rs/AP-260).
            crate::window::testkit::settle_panes(&st);
            if !at_top() {
                #[expect(
                    clippy::disallowed_methods,
                    reason = "a test fixture positioning the view as a precondition, not a navigation"
                )]
                preview().scroll_to_buffer_offset(0);
            }
            crate::testpump::until(
                crate::testpump::Clock::Frame,
                "precondition: the preview at the top, the change off screen",
                at_top,
            );
            simple_action(&window, command)
                .expect("the window action")
                .activate(None);
            crate::testpump::until(
                crate::testpump::Clock::Frame,
                &format!("{command} to bring the preview to the change"),
                at_bottom,
            );
        }
    }

    /// TDD 9.16a — a preview just switched to has no height yet, and reads the buffer's last line as
    /// what is on screen (GTK4Rs/AP-263): a change at the end then passed for one already
    /// in view, and nothing scrolled to it. Mutation: dropping the `has_viewport` gate from
    /// `panescroll::preview_lines_on_screen` leaves the preview at the top.
    #[gtktest::test]
    fn an_undo_before_a_new_preview_is_laid_out_scrolls_to_the_change() {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = gtk::Application::new(
            Some("com.extollit.scribobulate.integrationtest.editoractions.undoreveal.early"),
            gtk::gio::ApplicationFlags::NON_UNIQUE,
        );
        app.register(gtk::gio::Cancellable::NONE)
            .expect("register (emits startup) before building any window");
        let doc: String = (1..=400).map(|n| format!("line {n}\n\n")).collect();
        let window = crate::window::new_window(&app, "IT", &doc, None);
        window.set_default_size(700, 400);
        window.present();
        pump_until(|| window.is_mapped(), "toplevel to map");
        let st = state(&window).expect("state registered after new_window");
        st.editor_buf
            .insert(&mut st.editor_buf.end_iter(), "appended\n");
        change_action_state(&window, "view-mode", &"preview".to_variant());
        let preview = st.split.preview_scroller().expect("a preview pane");
        assert_eq!(
            preview.vadjustment().page_size(),
            0.0,
            "precondition: the preview is not laid out yet"
        );
        simple_action(&window, "undo")
            .expect("the window action")
            .activate(None);
        crate::window::testkit::settle_panes(&st);
        let adj = st
            .split
            .preview_scroller()
            .expect("a preview pane")
            .vadjustment();
        assert!(
            adj.value() > 0.0 && adj.value() + adj.page_size() >= adj.upper() - 1.0,
            "at {} of {}",
            adj.value(),
            adj.upper()
        );
    }

    /// Preview-only mode, the other half of TDD 9.16: an undo whose change is already on
    /// screen leaves the preview where it is.
    ///
    /// The change sits in the MIDDLE of the document and the reader is parked with it in
    /// view BELOW the top line. A reveal puts its line at the top of the viewport, so a
    /// preview that scrolled when it should not have moves its top line down to the
    /// change, and the assertion sees it. At the document's end, where this test used to
    /// park, a reveal clamps to the bottom it was already at and an always-reveal
    /// mutation passed. Mutation check: making `reveal_needed` always answer `true`
    /// fails here on the first undo.
    #[gtktest::test]
    fn an_undo_already_on_screen_in_preview_mode_does_not_move_the_preview() {
        let _teardown = crate::window::testkit::Teardown::new();
        const MARKER: &str = "inserted mid-document";
        let app = gtk::Application::new(
            Some("com.extollit.scribobulate.integrationtest.editoractions.undoreveal.onscreen"),
            gtk::gio::ApplicationFlags::NON_UNIQUE,
        );
        app.register(gtk::gio::Cancellable::NONE)
            .expect("register (emits startup) before building any window");
        let doc: String = (1..=400).map(|n| format!("line {n}\n\n")).collect();
        let window = crate::window::new_window(&app, "IT", &doc, None);
        window.set_default_size(700, 400);
        window.present();
        pump_until(|| window.is_mapped(), "toplevel to map");
        let st = state(&window).expect("state registered after new_window");
        // Paragraph 200 of 400 starts on editor line 398.
        st.editor_buf.insert(
            &mut st.editor_buf.iter_at_line(398).expect("line 398"),
            &format!("{MARKER}\n\n"),
        );
        change_action_state(&window, "view-mode", &"preview".to_variant());
        let preview = || {
            st.split
                .preview_scroller()
                .and_then(|sw| sw.child())
                .and_then(|c| c.downcast::<crate::codeview::CodePreviewView>().ok())
                .expect("the preview view")
        };
        let adjustment = || preview().vadjustment().expect("the preview scrolls");
        // A view not yet allocated has no page, and any height is twice that.
        pump_until(
            || {
                adjustment().page_size() > 0.0
                    && adjustment().upper() > adjustment().page_size() * 2.0
            },
            "the preview to be laid out taller than two screens",
        );
        // The preview renders the document as loaded, so it shows no `MARKER` yet; the
        // change an undo makes is where that paragraph sits, just above paragraph 200.
        let marker_at = preview()
            .buffer()
            .start_iter()
            .forward_search("line 200", gtk::TextSearchFlags::empty(), None)
            .map(|(start, _)| start)
            .expect("paragraph 200 in the preview");
        let change_line = marker_at.line();
        // Park a few lines above the change, so the change is on screen below the top.
        let mut park = marker_at;
        park.backward_lines(4);
        // The park goes out once, so only to a pane that has come to rest: the switch's own
        // restore is still to run, and a page being measured can lose a scroll.
        crate::window::testkit::settle_panes(&st);
        #[expect(
            clippy::disallowed_methods,
            reason = "a test fixture positioning the view as a precondition, not a navigation"
        )]
        preview().scroll_to_buffer_offset(park.offset());
        let lines_on_screen = || super::super::panescroll::preview_lines_on_screen(&st);
        let on_screen = || lines_on_screen().expect("the preview is on screen");
        // A preview with no layout to read, which this answers with `None`, is one to wait for.
        let change_below_top = || {
            lines_on_screen()
                .is_some_and(|(top, bottom)| top < change_line && change_line <= bottom)
        };
        // The scroll runs from a later idle, which a preview still being measured holds
        // back: a page that has not moved yet is not one that has come to rest.
        let reached = crate::testpump::until_or_for(
            crate::testpump::Clock::Frame,
            std::time::Duration::from_secs(30),
            change_below_top,
        );
        if reached {
            crate::window::testkit::settle_panes(&st);
        }
        let (top, bottom) = on_screen();
        assert!(
            change_below_top(),
            "precondition: the change (line {change_line}) on screen below the top; \
             lines {top}..={bottom} are, at {} of {}",
            adjustment().value(),
            adjustment().upper()
        );

        for command in ["undo", "redo", "undo"] {
            simple_action(&window, command)
                .expect("the window action")
                .activate(None);
            crate::testpump::drain_for(
                crate::testpump::Clock::Frame,
                std::time::Duration::from_millis(800),
            );
            // A wrong reveal is carried out later, too: wait for the re-render to end.
            crate::window::testkit::settle_panes(&st);
            let (now_top, _) = on_screen();
            assert!(
                now_top.abs_diff(top) <= 1,
                "{command}: the change was on screen, so the preview must not move; its top \
                 line went from {top} to {now_top} (the change is line {change_line})"
            );
        }
    }

    fn assert_undo_and_redo_reveal_the_change(
        mode: &str,
        driver: Option<crate::winstate::ScrollDriver>,
    ) {
        let app = gtk::Application::new(
            Some(&format!(
                "com.extollit.scribobulate.integrationtest.editoractions.undoreveal.{mode}"
            )),
            gtk::gio::ApplicationFlags::NON_UNIQUE,
        );
        app.register(gtk::gio::Cancellable::NONE)
            .expect("register (emits startup) before building any window");
        let doc: String = (1..=400).map(|n| format!("line {n}\n")).collect();
        let window = crate::window::new_window(&app, "IT", &doc, None);
        window.set_default_size(700, 400);
        window.present();
        pump_until(|| window.is_mapped(), "toplevel to map");
        let st = state(&window).expect("state registered after new_window");
        change_action_state(&window, "view-mode", &mode.to_variant());
        let view = st.editor.upcast_ref::<gtk::TextView>().clone();
        let buf = st.editor_buf.clone();
        pump_until(
            || view.visible_rect().height() > 0,
            "the editor to be allocated",
        );
        // At this width the toolbar sits at a row break (MEASURED: it wraps once the Edit
        // section's Focus Here button is in), and the document picker takes its label
        // after the window maps (36 → 92 px), which then adds a row and takes ~34 px from
        // the editor mid-reveal. The subject here is the reveal, not a resize, so start
        // from a settled layout.
        let settled = crate::testpump::until_stable(
            crate::testpump::Clock::Frame,
            std::time::Duration::from_secs(10),
            std::time::Duration::from_millis(500),
            || view.height(),
        );
        assert!(
            settled.converged,
            "precondition: the window's layout settles"
        );

        let caret_on_screen = || {
            let (y, h) = view.line_yrange(&buf.iter_at_mark(&buf.get_insert()));
            let r = view.visible_rect();
            y + h > r.y() && y < r.y() + r.height()
        };
        let to_top = || {
            buf.place_cursor(&buf.start_iter());
            #[expect(
                clippy::disallowed_methods,
                reason = "test fixture positioning the view as a precondition, not a navigation"
            )]
            crate::farscroll::scroll_to_mark_when_ready(
                &view,
                &buf.get_insert(),
                0.0,
                true,
                0.0,
                0.0,
            );
            crate::testpump::until(
                crate::testpump::Clock::Frame,
                "the editor to reach the top",
                || view.vadjustment().is_some_and(|a| a.value() == 0.0),
            );
        };
        let end_on_screen = || {
            let (y, _) = view.line_yrange(&buf.end_iter());
            let r = view.visible_rect();
            y < r.y() + r.height()
        };

        buf.insert(&mut buf.end_iter(), "appended");
        for command in ["undo", "redo"] {
            to_top();
            assert!(
                !end_on_screen(),
                "precondition: the change must start off screen"
            );
            if let Some(driver) = driver {
                st.scroll.driver.set(driver);
            }
            simple_action(&window, command)
                .expect("the window action")
                .activate(None);
            crate::testpump::until(
                crate::testpump::Clock::Frame,
                &format!("{command} to bring the caret into view"),
                &caret_on_screen,
            );
            // Let the split sync and the preview's live re-render settle: the change
            // must still be on screen after they have had their say.
            crate::testpump::drain_for(
                crate::testpump::Clock::Frame,
                std::time::Duration::from_millis(800),
            );
            assert!(
                caret_on_screen(),
                "{command} in {mode} mode: the caret was revealed, then scrolled away"
            );
        }
    }

    /// Paste follows the view mode and hands the paste to the editor's own
    /// `paste-clipboard` — the signal Ctrl+V is bound to — so every Edit surface pastes
    /// exactly as the keyboard does (TDD 9.37). Every surface binds `win.paste` by name, so
    /// this is the one action they all show and run.
    ///
    /// Asserted on the SIGNAL, with the emission stopped before GTK reads the clipboard,
    /// because the emission is the whole of what this action owns: what a paste then inserts
    /// is GTK's behaviour, covered by `clipboard`'s own paste tests and the running-app check.
    #[gtktest::test]
    fn paste_follows_the_view_mode_and_hands_the_paste_to_the_editor() {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = gtk::Application::new(
            Some("com.extollit.scribobulate.integrationtest.paste"),
            gtk::gio::ApplicationFlags::NON_UNIQUE,
        );
        app.register(gtk::gio::Cancellable::NONE)
            .expect("register (emits startup) before building any window");
        let window = crate::window::new_window(&app, "IT", "ab\n", None);
        let paste = || simple_action(&window, "paste").expect("win.paste registered");

        change_action_state(&window, "view-mode", &"preview".to_variant());
        assert!(
            !paste().is_enabled(),
            "preview-only has no editor to paste into"
        );
        change_action_state(&window, "view-mode", &"edit".to_variant());
        assert!(
            paste().is_enabled(),
            "the editor is visible, so Paste is available"
        );

        let st = state(&window).expect("state registered after new_window");
        // The editor's own handler runs first and would take over the paste of any HTML the
        // host's clipboard happens to hold, so hold text of our own. Not by making the
        // editor read-only: on Windows that crashed the next case (ScrSEC-3).
        crate::clipboard::set_text(&window.clipboard(), "text");
        let pastes = std::rc::Rc::new(std::cell::Cell::new(0u32));
        let handler = st.editor.connect_paste_clipboard(glib::clone!(
            #[strong]
            pastes,
            move |view| {
                pastes.set(pastes.get() + 1);
                // Stop before GTK's own handler reads the system clipboard.
                view.stop_signal_emission_by_name("paste-clipboard");
            }
        ));
        paste().activate(None);
        assert_eq!(
            pastes.get(),
            1,
            "win.paste must hand exactly one paste to the editor's own paste-clipboard"
        );
        st.editor.disconnect(handler);
    }

    /// `win.insert-emoji` opens the chooser on the NEXT idle, not inside its own
    /// activation.
    ///
    /// The editor's context-menu row activates this action and then dismisses its own
    /// popover. On macOS a chooser opened first loses to that dismissal: it shows, but a
    /// click picks nothing and Esc does not close it. The chooser cannot be
    /// driven here, so this pins the ordering that fixes it: the editor's `insert-emoji`
    /// signal has not fired when the activation returns, and fires once the loop turns.
    #[gtktest::test]
    fn insert_emoji_opens_the_chooser_after_the_activation_returns() {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = gtk::Application::new(
            Some("com.extollit.scribobulate.integrationtest.emojideferred"),
            gtk::gio::ApplicationFlags::NON_UNIQUE,
        );
        app.register(gtk::gio::Cancellable::NONE).expect("register");
        let window = crate::window::new_window(&app, "IT", "# Emoji\n", None);
        change_action_state(&window, "view-mode", &"edit".to_variant());
        let st = state(&window).expect("tab state");
        let opened = std::rc::Rc::new(std::cell::Cell::new(0u32));
        st.editor.connect_insert_emoji(glib::clone!(
            #[strong]
            opened,
            move |view| {
                opened.set(opened.get() + 1);
                // Stop before GTK builds and shows the chooser.
                view.stop_signal_emission_by_name("insert-emoji");
            }
        ));

        simple_action(&window, "insert-emoji")
            .expect("the action")
            .activate(None);
        assert_eq!(
            opened.get(),
            0,
            "the chooser opened inside the activation, ahead of the popover dismissal \
             that follows it on the context-menu route"
        );
        pump_until(|| opened.get() > 0, "the deferred chooser to open");
        assert_eq!(opened.get(), 1, "exactly one chooser per activation");
    }
}
