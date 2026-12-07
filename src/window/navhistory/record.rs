//! The recording choke points — a document switch, an in-document jump, and Find's
//! step to a match — and the observation each needs from the live view before it can
//! hand the decision to the pure core.

use super::*;

/// Record that `tab_id` became `window`'s active tab. THE recording call site —
/// see the module doc before adding a second one.
pub(crate) fn record_active_tab(window: &ApplicationWindow, tab_id: TabId) {
    nav_record(window, tab_id);
}

/// Record that the reader navigated to `to` *inside* the document `tab` already
/// shows (TDD 23.11) — a same-document `#anchor`, an outline-sidebar activation,
/// or the arrival of a cross-document fragment link.
///
/// THE recording call site for a within-document navigation, and the counterpart
/// to [`record_active_tab`]: the same "one place records, the exceptions opt out"
/// arrangement, for the same reason. Note the inverse enforcement problem though
/// — this one is opt-**in** per call site, because unlike a page switch there is
/// no single event that means "the viewport moved because the reader asked".
/// Deliberately so: the scroll sync and the reading-position restores move the
/// viewport constantly and must never be history, so a choke point on *movement*
/// would be wrong. The set of call sites is small and named in TDD 23.11; Find's
/// steps to a match (23.16) record through [`record_find_match_in_editor`] and
/// [`record_find_match_in_preview`], which differ only in how the departure is read
/// and what the arrival names.
pub(crate) fn record_in_document_jump(window: &ApplicationWindow, tab: &Rc<TabState>, to: NavSpot) {
    let from = departure_spot(window, tab);
    record_jump(window, tab, from, to);
}

/// Where the reader stands as a Find step begins, taken BEFORE the step selects or
/// scrolls anything (TDD 23.16). Only [`find_departure`] makes one, so a step cannot
/// hand a recording a reading taken after its own scroll.
pub(crate) struct FindDeparture(Option<NavSpot>);

/// Read the departure for a Find step about to run in `tab`. The decision — keep a
/// match entry as it is, otherwise stamp the live reading — is
/// `winstate::find_departure_stamp`, unit-tested there; the live reading is taken only
/// when that decision needs it.
pub(crate) fn find_departure(window: &ApplicationWindow, tab: &Rc<TabState>) -> FindDeparture {
    FindDeparture(find_departure_stamp(
        nav_current(window).as_ref(),
        tab.id,
        || departure_spot(window, tab),
    ))
}

/// Record a Find step that landed on the editor match starting at buffer char
/// `match_start` (TDD 23.16): Find Next / Previous, Enter / Shift+Enter in the find
/// field, and Replace's move on to the next match, which all land through
/// `find::do_find_next`.
///
/// The entry is the match's own place in the source, never the viewport: the step's
/// scroll is still to come. Landing on the match the reader is already on is the
/// same place, so it adds no entry (`NavHistory::record_jump`'s already-current test).
pub(crate) fn record_find_match_in_editor(
    window: &ApplicationWindow,
    tab: &Rc<TabState>,
    FindDeparture(from): FindDeparture,
    match_start: i32,
) {
    let to = NavSpot::Match(crate::readingpos::from_editor_char(
        &tab.editor_text(),
        match_start,
    ));
    record_jump(window, tab, from, to);
}

/// [`record_find_match_in_editor`] for a preview hit, already named by its place in
/// the source (`find::preview_hit_doc_position`, which maps a table-cell hit through its
/// own cell rather than the table's shared anchor).
pub(crate) fn record_find_match_in_preview(
    window: &ApplicationWindow,
    tab: &Rc<TabState>,
    FindDeparture(from): FindDeparture,
    at: crate::readingpos::DocPosition,
) {
    record_jump(window, tab, from, NavSpot::Match(at));
}

/// The shared tail of every within-document recording.
fn record_jump(window: &ApplicationWindow, tab: &Rc<TabState>, from: Option<NavSpot>, to: NavSpot) {
    nav_record_jump(window, tab.id, from, to);
    // TDD 23.5's "immediately after every event that can change it". Unlike a
    // document switch this fires NO switch-page callback — the active tab does
    // not change — so `resync_tab_action_state`, which settles the buttons for
    // every other navigation, never runs for this one. Refreshing here rather
    // than at the call sites keeps that a property of recording.
    // Measured: without this, Back records correctly and stays greyed out.
    refresh_nav_history_actions(window);
}

/// The reader's live position, to be stamped onto the entry they are leaving —
/// or `None` to leave that entry's spot as it is.
///
/// `None` when the entry already names the heading the reader is still sitting
/// on, i.e. they have not moved since arriving there. That case matters because
/// the stamp would otherwise *downgrade* a re-establishable slug to a bare line
/// for no gain (the Document-Reference CAM's "carry something that can be
/// re-established") — the two describe the same position, and only one of them
/// survives an edit.
fn departure_spot(window: &ApplicationWindow, tab: &Rc<TabState>) -> Option<NavSpot> {
    // Two live observations — where the reader is, and where a slug sits — then
    // the decision itself is `winstate::departure_stamp`, unit-tested over both.
    // Each read from the pane the reader is reading (`reading_in_editor`): the editor
    // in the editor-only view (TDD 23.15) and in the split view while the editor leads
    // it, the preview otherwise.
    let current = nav_current(window);
    if reading_in_editor(tab) {
        let text = tab.editor_text();
        let anchors = crate::outline::source_anchor_map(&text);
        let line_of = |offset: crate::span::OriginalByteOffset| {
            let char_off = crate::readingpos::byte_to_char(&text, offset.raw());
            tab.editor_buf.iter_at_offset(char_off).line()
        };
        return departure_stamp(current.as_ref(), tab.id, editor_spot(tab), |slug| {
            anchors.resolve(slug).map(|(_, offset)| line_of(offset))
        });
    }
    let sw = tab.split.preview_scroller()?;
    let line = crate::preview::preview_top_line(&sw)?;
    let here = NavSpot::Line(line, preview_line_source(&sw, line));
    departure_stamp(current.as_ref(), tab.id, here, |slug| {
        crate::preview::preview_heading_line(&sw, slug)
    })
}

/// Where the reader is in the editor: its top line and its caret.
fn editor_spot(tab: &TabState) -> NavSpot {
    let buf = &tab.editor_buf;
    let caret = buf.iter_at_mark(&buf.get_insert());
    let top = crate::saferizer::viewport::ViewportTopIter::top_offset(&tab.editor);
    NavSpot::Editor {
        top: buf.iter_at_offset(top).line(),
        caret_line: caret.line(),
        caret_col: caret.line_offset(),
    }
}

/// The source position of preview buffer `line`, read now, while the render that
/// laid it out still exists — the editor-only view throws the preview away, and a
/// traversal made there needs this to open the editor at the same place (TDD 23.15).
/// The document's start when the preview carries no render, which only a preview
/// still being built can.
///
/// When `line` is a table the reader has scrolled down into, the first cell with text
/// on the row at the top instead: the whole table is that one line, so the line alone
/// sends Back to the table's header (TDD 23.16), and the traversal scrolls to a cell
/// named this way as a Find step scrolls to a match in one.
fn preview_line_source(sw: &gtk::ScrolledWindow, line: i32) -> crate::readingpos::DocPosition {
    sw.child()
        .and_then(|c| c.downcast::<crate::codeview::CodePreviewView>().ok())
        .and_then(|view| {
            // GTK reads before the render data is borrowed (GTK4Rs/AP-61).
            let cells: Vec<_> = view
                .cells_on_top_row(line)
                .iter()
                .filter_map(crate::preview::cell_sourcemap)
                .collect();
            let rd = crate::preview::scrib_render_data(&view)?;
            let rd = rd.borrow();
            let in_cell = cells.iter().find_map(|tree| {
                let span = crate::sourcemap::select_span(tree, &rd.md_owned, 0, 1)?;
                Some(crate::readingpos::DocPosition::new(
                    crate::annotate::cleaned_to_original(
                        &rd.shifts,
                        crate::span::CleanedByteOffset::new(span.start),
                    ),
                ))
            });
            if in_cell.is_some() {
                return in_cell;
            }
            let buf_char = view.buffer().iter_at_line(line)?.offset();
            Some(crate::readingpos::from_preview_char(
                &rd.waypoint_map,
                &rd.shifts,
                buf_char,
            ))
        })
        .unwrap_or_else(crate::readingpos::DocPosition::start)
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::super::testkit::*;
    use super::*;
    use crate::winstate::state;

    /// GEP-53 — the shape the feature is *for*, and the one every other test
    /// here missed: a table of contents at the head of the file, followed from the
    /// top of the document.
    ///
    /// The reader's departure is then line **0**, and the restore seam
    /// (`restore_preview_scroll_to_line`) used to treat `line <= 0` as "already at
    /// the top, nothing to do" — a claim about its original zoom caller, not about
    /// a traversal. Back therefore scrolled nowhere, and Forward re-scrolled to the
    /// section the reader had never left, so both directions looked dead while the
    /// history underneath was perfectly correct.
    ///
    /// Deliberately distinct from the sibling test below rather than a parameter of
    /// it: that one parks the reader at line 2 and passes either way, so it is not
    /// the guard for this. Mutation-checked — restoring the `line <= 0` early
    /// return fails this body's Back assertion (`16` against an expected `0`) and
    /// leaves every other navigation test green.
    #[gtktest::test]
    fn back_from_a_link_followed_at_the_top_of_the_document_returns_to_the_top() {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = make_app("com.extollit.scribobulate.integrationtest.nav.fromtop");
        let window = new_window(&app, "IT", TOC_DOC, None);
        let (sw, view) = preview_of(&window);

        // Where a reader actually is when the first thing in the file is its TOC.
        park_reader_at(&view, 0);
        crate::preview::activate_link_url(&view, "#section-two");
        assert_eq!(
            view.reading_line(),
            line_of(&sw, "section-two"),
            "precondition: the link scrolled to its section"
        );
        assert!(
            enabled(&window, "nav-back"),
            "precondition: the jump was recorded — the defect this guards is in the \
             traversal, not the recording"
        );

        WidgetExt::activate_action(&window, "win.nav-back", None).expect("nav-back activates");
        assert_eq!(
            view.reading_line(),
            0,
            "Back must return to the top of the document, where the link was followed"
        );

        WidgetExt::activate_action(&window, "win.nav-forward", None)
            .expect("nav-forward activates");
        assert_eq!(
            view.reading_line(),
            line_of(&sw, "section-two"),
            "and Forward is still its exact inverse"
        );
    }

    /// TDD 23.11/23.12 — the feature itself: following a link to a section of the
    /// document already open is a navigation, Back returns to where the link was
    /// clicked from, and Forward returns to the section. The active tab never
    /// changes throughout.
    #[gtktest::test]
    fn a_link_to_a_section_of_the_same_document_walks_back_and_forward() {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = make_app("com.extollit.scribobulate.integrationtest.nav.section");
        let window = new_window(&app, "IT", TOC_DOC, None);
        let only_tab = state(&window).expect("a tab").id;
        let (sw, view) = preview_of(&window);
        assert!(
            !enabled(&window, "nav-back"),
            "precondition: one document, no navigation yet"
        );

        let toc_line = 2;
        park_reader_at(&view, toc_line);
        crate::preview::activate_link_url(&view, "#section-two");

        assert_eq!(
            state(&window).map(|t| t.id),
            Some(only_tab),
            "a within-document jump must not touch which document is active"
        );
        assert_eq!(
            view.reading_line(),
            line_of(&sw, "section-two"),
            "precondition: the link actually scrolled to its section"
        );
        assert!(
            enabled(&window, "nav-back"),
            "Back leads somewhere even though the active document never changed"
        );

        WidgetExt::activate_action(&window, "win.nav-back", None).expect("nav-back activates");
        assert_eq!(
            view.reading_line(),
            toc_line,
            "Back returns to the position the link was clicked from, not to the top"
        );
        assert_eq!(state(&window).map(|t| t.id), Some(only_tab));

        WidgetExt::activate_action(&window, "win.nav-forward", None)
            .expect("nav-forward activates");
        assert_eq!(
            view.reading_line(),
            line_of(&sw, "section-two"),
            "Forward is Back's exact inverse for a within-document jump too"
        );
    }

    /// TDD 23.13 — the two kinds of navigation are one history: walking back from
    /// a section of document B crosses into document A only after it has retraced
    /// B's own sections.
    #[gtktest::test]
    fn in_document_places_and_documents_are_one_history() {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = make_app("com.extollit.scribobulate.integrationtest.nav.interleave");
        let window = new_window(&app, "IT", "# First\n", None);
        let first = state(&window).expect("a tab").id;
        let second = add_tab(&window, TOC_DOC);
        let (_, view) = preview_of(&window);

        park_reader_at(&view, 2);
        crate::preview::activate_link_url(&view, "#section-two");

        WidgetExt::activate_action(&window, "win.nav-back", None).expect("activates");
        assert_eq!(
            state(&window).map(|t| t.id),
            Some(second),
            "the first Back retraces the jump WITHIN the second document"
        );
        assert_eq!(view.reading_line(), 2);

        WidgetExt::activate_action(&window, "win.nav-back", None).expect("activates");
        assert_eq!(
            state(&window).map(|t| t.id),
            Some(first),
            "only the second Back crosses back to the first document"
        );
        assert!(!enabled(&window, "nav-back"));
    }
}
