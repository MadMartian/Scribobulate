//! The editor-pane Annotate card — the editor's in-surface
//! comment-entry card, the sibling of the preview's create overlay
//! (`preview/annotate/overlay.rs`). Unlike the preview, the editor buffer holds the RAW
//! Markdown source, so there is **no sourcemap/shift indirection**: a selection's char
//! offsets convert directly to source byte offsets ([`capture_editor_selection`]),
//! and the created annotation is written straight into the editor buffer via the shared
//! [`apply_annotation_edit`](crate::window::apply_annotation_edit) path (which the normal
//! dirty-tracking + live-preview re-render then pick up for free — decision 3).
//!
//! The card is a typing entry, so it CANNOT live in a popover on X11 (GTK4Rs/AP-83); it is an
//! in-surface `GtkOverlay` child of the editor pane's overlay (the SplitView wraps the
//! editor scroller in that overlay for exactly this). There is no selection popover on
//! the editor side — the editor already has its format/caret overlay; Annotate is raised
//! only by the `win.annotate` action (keyboard/menu/toolbar), so this module just builds
//! the card and returns the trigger closure the action calls.
//!
//! Pure GTK wiring (coverage-excluded, like `preview/annotate/overlay.rs`); the bug-prone
//! placement math and the char→byte/block-crossing logic live in the unit-tested
//! `preview/annotate.rs` helpers it reuses.

use crate::codeview::AnnotationEdit;
use crate::preview::annotate::{
    capture_editor_selection, follow_scroll_after_paint, position_card, position_card_at,
    AfterPaintSlot, AnnotateKind, Opening, PendingTarget,
};
use crate::widgets::comment_entry::CommentEntry;
use gtk::glib;
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Build the editor Annotate card as an in-surface child of `overlay` (which wraps the
/// editor scroller) and return the trigger that raises it over the editor's current
/// selection. Wired once per tab in `SplitView::new` (the editor is persistent — never
/// rebuilt), so the trigger survives every mode switch. The returned closure captures
/// only weak widget refs, so storing it on the SplitView creates no reference cycle
/// (GTK4Rs/AP-63).
pub(crate) fn wire_editor_annotate_card(
    overlay: &gtk::Overlay,
    editor: &sourceview::View,
) -> crate::codeview::AnnotateTrigger {
    // The card: a comment entry + Save, hidden until the action raises it. Same shape and
    // CSS (`.annotation-entry`) as the preview card so the two panes look identical.
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    // Use the const, not a literal: this class is shared with the preview card
    // (`preview/annotate/overlay.rs`) purely for styling — a bare literal here would
    // couple the two by string coincidence and let them drift apart silently. (The
    // `win.select-all` standdown no longer keys off this class at all; it gates on the
    // focused widget's TYPE — see `focus_in_text_entry` — which the card's own entry
    // satisfies regardless of this class.)
    bar.add_css_class(crate::window::ANNOTATION_CARD_CLASS);
    bar.set_halign(gtk::Align::Start);
    bar.set_valign(gtk::Align::Start);
    bar.set_visible(false);

    // True while the card is showing; `pending` holds the selection captured when it was
    // raised — already crossed into SOURCE space and carrying its own text — so the
    // commit writes where the reader pointed even if the caret has moved, an undo has
    // landed, or a Replace All has run while they were typing the comment.
    let entry_open = Rc::new(Cell::new(false));
    let pending: Rc<RefCell<Option<PendingTarget>>> = Rc::new(RefCell::new(None));
    // What the card was raised for — a comment or a suggested edit — read at commit.
    let kind = Rc::new(Cell::new(AnnotateKind::Comment));

    //
    // `hide` is reached from controllers and handlers that live ON `bar` (the focus-leave
    // controller, the Escape controller, the × button), so it must not own `bar`: a strong
    // capture closes `bar` → controller → closure → `hide` → `bar` into a cycle that strands
    // the card, the editor it points at and everything they own on every window close
    // (GTK4Rs/AP-63, GTK4Rs/AP-140).
    let hide: Rc<dyn Fn()> = Rc::new({
        let bar = bar.downgrade();
        let entry_open = entry_open.clone();
        move || {
            entry_open.set(false);
            if let Some(bar) = bar.upgrade() {
                bar.set_visible(false);
            }
        }
    });

    // Dismiss the card AND hand the keyboard back to the editor — the one exit both the
    // commit (Enter, Save) and the cancel (Escape, ×) take, so neither can leave the focus
    // behind. Hiding the card that holds the focus does not move it here: GTK defers a
    // successor to after-paint and picks the first focusable ancestor of the card or,
    // failing that, the window's first focusable widget (gtkwindow.c
    // `maybe_unset_focus_and_default`, 4.6.9) — a `GtkPaned` on Linux, the tab strip's ×
    // on Windows, where the reader's next Enter closed the tab. Grabbing a visible widget
    // straight after the hide cancels that deferred move (`gtk_window_root_set_focus`).
    let dismiss: Rc<dyn Fn()> = Rc::new({
        let hide = hide.clone();
        let editor = editor.downgrade();
        move || {
            hide();
            if let Some(editor) = editor.upgrade() {
                editor.grab_focus();
            }
        }
    });

    // Commit: map the captured selection to a CreateAnnotation over the RAW source and
    // write it into the editor buffer. DEFER the buffer mutation to an idle turn — doing
    // it synchronously inside the Save `clicked` handler mutates (and, in split, re-renders
    // the preview) while the press gesture is still active, breaking active-state
    // accounting up the ancestor chain (GTK4Rs/AP-30). The dirty-tracking + live-preview re-render
    // then pick the edit up through the normal editor path (no explicit refresh needed —
    // the editor buffer's `changed` already drives them).
    //
    // `CommentEntry` hands the text in and wires this to BOTH Enter and Save, so the two
    // routes cannot diverge.
    // Set once the field exists (below); the commit only runs after that.
    let refusal: Rc<RefCell<Option<gtk::Label>>> = Rc::new(RefCell::new(None));
    let card = CommentEntry::new("", {
        let editor = editor.downgrade();
        let pending = pending.clone();
        let dismiss = dismiss.clone();
        let kind = kind.clone();
        let refusal = refusal.clone();
        move |text: &str| {
            let Some(editor) = editor.upgrade() else {
                return;
            };
            // A suggestion holding its own closer is refused, not altered (TDD 17.79):
            // nothing is written, the card stays open on the text as typed, and says why.
            if let crate::preview::annotate::AnnotateKind::Suggest(k) = kind.get() {
                if let Some(why) = crate::annotate::suggest::new_suggestion_refusal(k, text) {
                    if let Some(label) = refusal.borrow().as_ref() {
                        crate::widgets::comment_entry::refuse(label, &why);
                    }
                    return;
                }
            }
            let buf = editor.buffer();
            let create = pending
                .borrow_mut()
                .take()
                .and_then(|target| target.with_text(kind.get(), text));
            dismiss();
            if let Some(create) = create {
                glib::idle_add_local_once(move || {
                    crate::window::apply_annotation_edit(&buf, AnnotationEdit::Create(create));
                });
            }
        }
    });
    card.style_as_card();
    let entry = card.field.clone();
    let hint = card.hint();
    // The field with the reason a Save was refused under it (TDD 17.79).
    let refusal_label = crate::widgets::comment_entry::refusal_label(&card.field);
    refusal.replace(Some(refusal_label.clone()));
    let column = gtk::Box::new(gtk::Orientation::Vertical, 4);
    column.append(&card.area);
    column.append(&refusal_label);
    bar.append(&column);
    bar.append(&card.save);
    bar.append(&card.close);
    overlay.add_overlay(&bar);
    // Clip the card to the overlay and keep it OUT of the overlay's size measurement — it
    // must never influence the editor's allocated size (same as the preview card).
    overlay.set_clip_overlay(&bar, true);
    overlay.set_measure_overlay(&bar, false);

    // The span the card was raised over, in buffer offsets: what the card follows when
    // the editor scrolls, whatever the reader has clicked or selected since (TDD 17.25).
    let anchor: Rc<Cell<Option<(i32, i32)>>> = Rc::new(Cell::new(None));
    follow_scroll_with_card(editor, overlay, &bar, &entry_open, &anchor);

    // The trigger: capture the editor selection, then — as the shared decision
    // (`PendingTarget::opening`) says for the kind asked for — refuse it with a notice,
    // write it at once (a deletion), or reveal + position the card and focus it.
    let show: crate::codeview::AnnotateTrigger = Rc::new({
        let editor = editor.downgrade();
        let overlay = overlay.downgrade();
        let bar = bar.downgrade();
        let entry = entry.downgrade();
        let hint = hint.downgrade();
        let entry_open = entry_open.clone();
        let pending = pending.clone();
        let anchor = anchor.clone();
        let kind = kind.clone();
        move |asked: AnnotateKind| {
            let (Some(editor), Some(overlay), Some(bar), Some(entry), Some(hint)) = (
                editor.upgrade(),
                overlay.upgrade(),
                bar.upgrade(),
                entry.upgrade(),
                hint.upgrade(),
            ) else {
                return;
            };
            let Some((a, b)) = editor.buffer().selection_bounds() else {
                return;
            };
            let buf = editor.buffer();
            let source = crate::saferizer::BufferText::of(&buf).into_string();
            let target = capture_editor_selection(&source, a.offset(), b.offset());
            let Some(opening) = target.as_ref().map(|t| t.opening(asked, &source)) else {
                return;
            };
            // A comment opens pre-populated with the comments it is about to MERGE, so a
            // destructive merge is visible and user-controlled instead of silent (the
            // preview-side sibling of this card does the same): `insert_or_extend_highlight`
            // replaces every intersecting construct, its `{>>comment<<}` included. The
            // decision is made from the CAPTURED target, the same reference the commit acts
            // on, and `merged_comment_for` shares the merge rule with the mutation — so the
            // card and the mutation cannot disagree about what will be merged.
            let (prefill, open_at, hint_text, field_name) = match opening {
                // Refused — a comment wholly inside a comment (TDD 17.59), a suggestion
                // where none can be written (TDD 17.79): say so rather than raising a card
                // whose commit would write nothing.
                Opening::Refused(notice) => {
                    crate::window::announce_annotation_refused(&editor, notice);
                    return;
                }
                Opening::Write(create) => {
                    // Deferred, as the card's commit is (GTK4Rs/AP-30).
                    glib::idle_add_local_once(move || {
                        crate::window::apply_annotation_edit(&buf, AnnotationEdit::Create(create));
                    });
                    return;
                }
                Opening::Card {
                    prefill,
                    open_at,
                    hint,
                    name,
                } => (prefill, open_at, hint, name),
            };
            *pending.borrow_mut() = target;
            kind.set(asked);
            anchor.set(Some((a.offset(), b.offset())));
            hint.set_label(hint_text);
            crate::a11y::name_field(&entry, field_name);
            crate::widgets::comment_entry::open_comment(&entry, &prefill);
            entry_open.set(true);
            // Show BEFORE positioning — `position_card` measures the card, and a hidden
            // widget measures 0 (GTK4Rs/AP-85); a stale margin also inflates the re-measure
            // (GTK4Rs/AP-87), both handled inside `position_card`.
            bar.set_visible(true);
            position_card(&editor, &overlay, bar.upcast_ref());
            // As the opening decided: a merged comment is being AMENDED, so the caret goes
            // to the END unselected and the first keystroke cannot erase it; a
            // replacement's text opens SELECTED, so typing replaces it (TDD 17.40, 17.79).
            crate::widgets::comment_entry::focus_field(&entry, open_at);
        }
    });

    // Escape or the corner × dismisses the card and returns focus to the editor (an
    // in-surface overlay child has no popover autohide, so this is wired explicitly).
    card.wire_cancel(&bar, {
        let dismiss = dismiss.clone();
        move || dismiss()
    });

    // Focus leaving the whole card (a genuine outside click / focus move — not the
    // entry↔Save hop, which stays inside the bar subtree) dismisses it. On commit `hide()`
    // has already cleared `entry_open`, so the ensuing leave is a no-op (no double hide).
    // Not while the card holds a draft: a changed comment closes only when the reader
    // says so (TDD 17.70).
    let focus = gtk::EventControllerFocus::new();
    focus.connect_leave({
        let hide = hide.clone();
        let entry_open = entry_open.clone();
        let entry = entry.downgrade();
        move |_| {
            let draft = entry
                .upgrade()
                .is_some_and(|e| crate::widgets::comment_entry::holds_draft(&e));
            if entry_open.get() && !draft {
                hide();
            }
        }
    });
    bar.add_controller(focus);

    show
}

/// Keep the open card over the span it was raised for while the editor scrolls, by any
/// scroll — the reader's or the editor's own. The editor's vadjustment is set by its
/// scroller after this is wired, and may be replaced, so the follow is attached to
/// whichever adjustment the editor holds.
fn follow_scroll_with_card(
    editor: &sourceview::View,
    overlay: &gtk::Overlay,
    bar: &gtk::Box,
    entry_open: &Rc<Cell<bool>>,
    anchor: &Rc<Cell<Option<(i32, i32)>>>,
) {
    let slot: AfterPaintSlot = Rc::new(RefCell::new(None));
    let follow: Rc<dyn Fn()> = Rc::new({
        let editor = editor.downgrade();
        let overlay = overlay.downgrade();
        let bar = bar.downgrade();
        let entry_open = entry_open.clone();
        let anchor = anchor.clone();
        move || {
            let Some(ed) = editor.upgrade() else {
                return;
            };
            if !entry_open.get() || !bar.upgrade().is_some_and(|b| b.is_visible()) {
                return;
            }
            let Some(span) = anchor.get() else {
                return;
            };
            let Some(b) = bar.upgrade() else {
                return;
            };
            let (ew, ow, bw) = (ed.downgrade(), overlay.clone(), bar.clone());
            follow_scroll_after_paint(ed.upcast_ref(), b.upcast_ref(), &slot, move || {
                let (Some(ed), Some(ov), Some(b)) = (ew.upgrade(), ow.upgrade(), bw.upgrade())
                else {
                    return false;
                };
                position_card_at(&ed, &ov, b.upcast_ref(), span)
            });
        }
    });
    let attach = {
        let follow = follow.clone();
        move |adj: &gtk::Adjustment| {
            let follow = follow.clone();
            adj.connect_value_changed(move |_| follow());
        }
    };
    if let Some(adj) = editor.vadjustment() {
        attach(&adj);
    }
    editor.connect_vadjustment_notify(move |ed| {
        if let Some(adj) = ed.vadjustment() {
            attach(&adj);
        }
    });
}

/// The editor card's own contract, driven through the real trigger.
///
/// These assert on the CARD, not on the pure helpers it calls: the helper-level guards in
/// `preview/annotate.rs` pass whether or not this card ever asks them anything, so they
/// cannot catch a card that hands the mutation an empty comment. Only driving `show` can.
///
/// `#[gtktest::test]` rather than `#[test]` — a plain `#[test]` calling `gtk::init` panics on
/// the second test in the binary when the thread changes (GTK4Rs/AP-71).
#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;

    /// Build a wired editor card over `source`, select `[a, b)` chars, raise it, and return
    /// the card's entry — the widget the user is about to type into.
    fn raise_card_over(source: &str, a: i32, b: i32) -> sourceview::View {
        let _teardown = crate::window::testkit::Teardown::new();
        let editor = sourceview::View::new();
        let buf = editor.buffer();
        buf.set_text(source);
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&gtk::Label::new(None)));
        let show = wire_editor_annotate_card(&overlay, &editor);

        buf.select_range(&buf.iter_at_offset(a), &buf.iter_at_offset(b));
        show(crate::preview::AnnotateKind::Comment);

        // Walk the overlay for the card's entry rather than plumbing it out of the
        // builder: the test must see what the user sees.
        let bar = overlay
            .last_child()
            .expect("the card bar is an overlay child");
        card_field(&bar)
    }

    /// The comment field inside a card bar: the bar's first child is the column holding
    /// the field's area over its refusal message (TDD 17.79); the area holds the field's
    /// scroller, which holds the field.
    fn card_field(bar: &gtk::Widget) -> sourceview::View {
        bar.first_child()
            .and_then(|column| column.first_child())
            .and_downcast::<gtk::Overlay>()
            .expect("the card's first child is the comment field's area")
            .child()
            .and_downcast::<gtk::ScrolledWindow>()
            .expect("the area holds the field's scroller")
            .child()
            .and_downcast::<sourceview::View>()
            .expect("the scroller holds the comment field")
    }

    fn text(field: &sourceview::View) -> String {
        crate::saferizer::BufferText::of(&field.buffer()).into_string()
    }

    /// **The data loss, at the surface that caused it.** Raising the card over a selection
    /// that overlaps an existing annotation must show that annotation's comment. Before the
    /// fix the card opened EMPTY and handed the mutation only the newly typed text, so
    /// `insert_or_extend_highlight` replaced the intersecting construct — its
    /// `{>>comment<<}` included — and the reviewer's earlier remark was gone with no prompt
    /// and no trace. This guard fails on an empty card, which is exactly the bug.
    #[gtktest::test]
    fn the_card_opens_prepopulated_with_the_comment_it_would_destroy() {
        let _teardown = crate::window::testkit::Teardown::new();
        let entry = raise_card_over("the earth is {==flat==}{>>citation needed<<}", 16, 20);
        assert_eq!(
            text(&entry),
            "citation needed",
            "the card must open showing the comment its commit is about to overwrite"
        );
    }

    /// Multi-overlap: every intersecting comment, ` | `-joined, source order — the decided
    /// semantics, asserted at the card so the editor cannot drift from the preview.
    #[gtktest::test]
    fn the_card_shows_every_comment_a_multi_overlap_would_destroy() {
        let _teardown = crate::window::testkit::Teardown::new();
        let src = "{==alpha==}{>>note A<<} middle {==omega==}{>>note B<<}";
        let entry = raise_card_over(src, 4, (src.chars().count() - 4) as i32);
        assert_eq!(text(&entry), "note A | note B");
    }

    /// A selection that overlaps nothing opens an EMPTY card — the pre-population must not
    /// invent a comment where none is at risk.
    #[gtktest::test]
    fn the_card_opens_empty_when_nothing_would_be_destroyed() {
        let _teardown = crate::window::testkit::Teardown::new();
        let entry = raise_card_over("the earth is flat and round", 13, 17);
        assert_eq!(text(&entry), "", "nothing is merged, so nothing is offered");
    }

    /// Raise the card inside a **mapped** toplevel and return the window and its entry.
    ///
    /// The mapping is the load-bearing part. A focused `GtkText` selects all its text on
    /// focus-in, and `grab_focus` only delivers focus-in inside a mapped toplevel — so a
    /// card wired into an unmapped overlay never runs the select-on-focus at all, and any
    /// assertion about the caret passes vacuously there. Mapping (`present` + pump) is what
    /// makes the hazard observable. A window MANAGER is *not* required: the WM matters for
    /// delivering real keystrokes, not for intra-hierarchy focus, so this guard bites under
    /// a plain `xvfb-run -a` (POLICY's canonical test command) with no WM running —
    /// measured both ways, not assumed.
    fn raise_card_over_mapped(source: &str, a: i32, b: i32) -> (gtk::Window, sourceview::View) {
        let editor = sourceview::View::new();
        let buf = editor.buffer();
        buf.set_text(source);
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&editor));
        let show = wire_editor_annotate_card(&overlay, &editor);

        let win = gtk::Window::new();
        win.set_default_size(800, 600);
        win.set_child(Some(&overlay));
        win.present();

        // Pump to mapped, bounded by a timeout SOURCE rather than a wall-clock check
        // between iterations — the latter never returns on an idle display (GTK4Rs/AP-79).
        let deadline = std::rc::Rc::new(std::cell::Cell::new(false));
        glib::timeout_add_local_once(std::time::Duration::from_secs(5), {
            let deadline = deadline.clone();
            move || deadline.set(true)
        });
        while !win.is_mapped() && !deadline.get() {
            glib::MainContext::default().iteration(true);
        }
        assert!(
            win.is_mapped(),
            "the toplevel must map for focus-in to fire"
        );

        buf.select_range(&buf.iter_at_offset(a), &buf.iter_at_offset(b));
        show(crate::preview::AnnotateKind::Comment);
        for _ in 0..50 {
            glib::MainContext::default().iteration(false);
        }

        let bar = overlay
            .last_child()
            .expect("the card bar is an overlay child");
        (win, card_field(&bar))
    }

    /// **The trap the pre-population opens, guarded.** The merged comment must open
    /// UNSELECTED with the caret at the end, so the user's first keystroke APPENDS.
    ///
    /// A focused `GtkText` selects all its text on focus-in (`gtk-entry-select-on-focus`,
    /// default TRUE — gtktext.c:3310-3317), which silently undoes a caret set BEFORE
    /// `grab_focus`. With the pre-population that is not cosmetic: the merged comment would
    /// open fully selected and the first keystroke would replace it — the data loss walking
    /// straight back in through the door the fix opened, with the pre-population present
    /// and useless. Setting the caret AFTER the grab is what prevents it, and this guard
    /// fails (selection `Some((0, 15))`) if the two are swapped — verified by mutation.
    #[gtktest::test]
    fn the_prepopulated_comment_opens_unselected_with_the_caret_at_the_end() {
        let _teardown = crate::window::testkit::Teardown::new();
        let (_win, entry) =
            raise_card_over_mapped("the earth is {==flat==}{>>citation needed<<}", 16, 20);
        assert_eq!(text(&entry), "citation needed");
        let buf = entry.buffer();
        assert!(
            !buf.has_selection(),
            "the merged comment must not open SELECTED — the first keystroke would erase it"
        );
        assert_eq!(
            buf.iter_at_mark(&buf.get_insert()).offset(),
            "citation needed".chars().count() as i32,
            "caret at end → typing appends to the merged comment rather than replacing it"
        );
    }

    /// **Focus leaving the editor's card closes it only while it holds no draft (TDD
    /// 17.18).** Mutation: without the `draft` term in the focus-leave controller, the
    /// draft card closes too.
    #[gtktest::test]
    fn focus_leaving_the_card_closes_it_unless_it_holds_a_draft() {
        let _teardown = crate::window::testkit::Teardown::new();
        for typed in [false, true] {
            let (win, entry) = raise_card_over_mapped("the earth is flat", 4, 9);
            assert!(entry.is_visible(), "precondition: the card is up");
            if typed {
                crate::widgets::comment_entry::set_comment_text(&entry, "draft");
            }
            // The window's overlay holds the editor (the comment field has an overlay of
            // its own, so an ancestor search would find that one).
            let editor = win
                .child()
                .and_then(|o| o.downcast::<gtk::Overlay>().ok())
                .and_then(|o| o.child())
                .expect("the editor under the card");
            assert!(
                editor.grab_focus(),
                "precondition: focus moves to the editor"
            );
            for _ in 0..50 {
                glib::MainContext::default().iteration(false);
            }
            assert_eq!(
                entry.is_visible(),
                typed,
                "typed={typed}: an unchanged card closes on focus loss, a draft stays"
            );
            crate::window::testkit::teardown([win], ());
        }
    }

    /// The card's bar must carry `ANNOTATION_CARD_CLASS` — shared with the preview card
    /// for styling, and the handle every test uses to locate the card (including the
    /// readiness probe in `editoractions.rs`'s standdown rubric, which would spin forever
    /// without it).
    ///
    /// **This does NOT pin the `win.select-all` standdown.** It once did: the standdown
    /// walked the ancestor chain for this class, so the class was load-bearing. It was
    /// widened to every text entry by keying on the focused widget's TYPE
    /// (`focus_in_text_entry` → `gtk::Text`), which reaches this card's entry regardless of
    /// any class. The behavioral guard now lives in `editoractions.rs`
    /// (`select_all_stands_down_for_every_text_entry_and_recovers_for_the_editor`), which
    /// asserts the action's enabled state across the card, find, and replace.
    ///
    /// Kept because the class is genuinely still load-bearing for styling and for test
    /// discovery — but retargeted, because a test whose name and message claim to guard
    /// the standdown while asserting only that a CSS class exists is the vacuous guard
    /// this codebase mutation-tests against (GTK4Rs/AP-78).
    #[gtktest::test]
    fn the_card_bar_carries_the_shared_styling_and_test_discovery_class() {
        let _teardown = crate::window::testkit::Teardown::new();
        let (_win, entry) = raise_card_over_mapped("the earth is {==flat==}{>>note<<}", 16, 20);
        let mut w: Option<gtk::Widget> = Some(entry.upcast());
        let mut found = false;
        while let Some(cur) = w {
            if cur.has_css_class(crate::window::ANNOTATION_CARD_CLASS) {
                found = true;
                break;
            }
            w = cur.parent();
        }
        assert!(
            found,
            "the editor card's bar must carry ANNOTATION_CARD_CLASS — the preview card \
             shares it for styling, and every test locates the card through it"
        );
    }

    /// TDD 17.25: a card the reader is writing in stays open and moves with its text
    /// when the editor scrolls. Before the fix it was placed once, on opening, and sat
    /// still while its text scrolled away.
    #[gtktest::test]
    fn an_open_card_moves_with_its_text_when_the_editor_scrolls() {
        let _teardown = crate::window::testkit::Teardown::new();
        let source: String = (0..200)
            .map(|i| format!("line {i} of the document\n"))
            .collect();
        let editor = sourceview::View::new();
        let buf = editor.buffer();
        buf.set_text(&source);
        let scroller = gtk::ScrolledWindow::new();
        scroller.set_child(Some(&editor));
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&scroller));
        let show = wire_editor_annotate_card(&overlay, &editor);
        let win = gtk::Window::new();
        win.set_default_size(800, 600);
        win.set_child(Some(&overlay));
        win.present();

        // Pump until `done` holds, bounded by a timeout SOURCE (GTK4Rs/AP-79).
        let pump_until = |done: &dyn Fn() -> bool| {
            let deadline = std::rc::Rc::new(std::cell::Cell::new(false));
            let id = glib::timeout_add_local_once(std::time::Duration::from_secs(5), {
                let deadline = deadline.clone();
                move || deadline.set(true)
            });
            while !done() && !deadline.get() {
                glib::MainContext::default().iteration(true);
            }
            if !deadline.get() {
                id.remove();
            }
        };
        pump_until(&|| win.is_mapped() && scroller.vadjustment().upper() > 600.0);

        // A span on line 12, well inside the first screen and below the card's height.
        let line = buf.iter_at_line(12).expect("line 12 exists");
        let mut end = line;
        end.forward_chars(4);
        buf.select_range(&line, &end);
        show(crate::preview::AnnotateKind::Comment);
        for _ in 0..50 {
            glib::MainContext::default().iteration(false);
        }
        let bar = overlay
            .last_child()
            .expect("the card bar is an overlay child");
        assert!(bar.is_visible(), "the card opened");
        let before = bar.margin_top();

        let vadj = scroller.vadjustment();
        crate::saferizer::scrollpos::jump(&vadj, vadj.value() + 60.0);
        pump_until(&|| bar.margin_top() != before);

        assert!(bar.is_visible(), "scrolling must not close the card");
        let moved = before - bar.margin_top();
        assert!(
            (40..=80).contains(&moved),
            "the card must move up with its text by about the 60 px scrolled; it moved {moved} px \
             (from {before})"
        );

        // Its text scrolls out of view: the card is concealed, not closed, and not left
        // over lines it does not belong to; it returns with its text.
        let start = vadj.value() - 60.0;
        crate::saferizer::scrollpos::jump(&vadj, start + 1500.0);
        pump_until(&|| bar.opacity() == 0.0);
        assert!(
            bar.is_visible(),
            "scrolling its text away must not close the card"
        );
        assert!(
            bar.opacity() == 0.0 && !bar.can_target(),
            "a card whose text is off screen must be concealed"
        );
        crate::saferizer::scrollpos::jump(&vadj, start);
        pump_until(&|| bar.opacity() == 1.0);
        assert!(
            bar.opacity() == 1.0 && bar.can_target(),
            "the card returns with its text"
        );
        assert!(
            (bar.margin_top() - before).abs() <= 4,
            "the card returns over its text: at {} (was {before})",
            bar.margin_top()
        );
    }
}
