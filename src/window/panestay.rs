//! Each pane goes on showing the text it showed when the same document is laid out anew:
//! a zoom, a theme change, a resize of the window, a drag of the divider, the sidebar
//! coming or going (TDD 7.15a).
//!
//! The panes of a split each have their own place. The scroll sync used to put the preview
//! where the editor was after a zoom, which is another place whenever the editor cannot
//! scroll as far or the preview is part-way down a block; and nothing put the editor back
//! when its width changed. So the places are kept by character
//! ([`crate::preview::lineanchor`]), the sync is held as it is over a reload
//! ([`super::reloadplace`]), and it is released where the panes stand.
//!
//! A zoom reads the places as it starts. A resize is noticed only while GTK allocates the
//! panes, where a character may not be looked up (GTK4Rs/AP-22), so what is at the top is
//! read after every scroll and is there to be used. A character put back is remembered as
//! the one at the top, though another may start its row: reading the row's first one each
//! time would walk the reader up the paragraph, and one that could not reach the top, near
//! the end, would be lost.
//!
//! Edit and Preview have one pane, kept the same way. The preview also re-anchors itself
//! when its width changes (`CodePreviewView::reanchor_to_reading_line`), to the place it is
//! given here: its own record follows the scrolls GTK makes while it re-wraps.

use super::*;
use crate::preview::lineanchor::{is_on_top_row, put_on_top_row, viewport_anchor, LineAnchor};
use crate::saferizer::viewport::{has_viewport, ViewportTopIter};
use crate::winstate::{HeldPlace, PaneTop, PaneTops};

/// Closer than this, two scroll positions are one: GTK rounds a position after it is set.
const SAME_VALUE: f64 = 1.0;

/// A pane that is on screen, with where its last read top is kept.
struct Pane<'a> {
    view: gtk::TextView,
    top: &'a Cell<Option<PaneTop>>,
    /// The text a glide is taking this pane to, which is its place while it is on the way.
    bound_for: Option<LineAnchor>,
}

impl Pane<'_> {
    fn value(&self) -> f64 {
        self.view.vadjustment().map_or(0.0, |adj| adj.value())
    }

    /// The text last read at the top, if the pane has not scrolled since.
    fn known(&self) -> Option<LineAnchor> {
        if self.bound_for.is_some() {
            return self.bound_for;
        }
        let top = self.top.get()?;
        ((top.value - self.value()).abs() < SAME_VALUE).then_some(top.at)
    }

    fn remember(&self, at: LineAnchor) {
        let value = self.value();
        self.top.set(Some(PaneTop { at, value }));
    }

    /// The text at the top, read now if it is not known. Not for use in `size_allocate`.
    fn read(&self) -> LineAnchor {
        let was = self.top.get().map(|top| top.at);
        let at = self
            .known()
            .or_else(|| was.filter(|at| is_on_top_row(&self.view, *at)))
            .unwrap_or_else(|| viewport_anchor(&self.view));
        self.remember(at);
        at
    }

    /// The text at the top as well as it can be told inside `size_allocate`.
    fn recorded(&self) -> LineAnchor {
        self.known()
            .unwrap_or_else(|| LineAnchor::line_start(ViewportTopIter::of(&self.view).line()))
    }

    fn put_back(&self, at: LineAnchor) {
        if !is_on_top_row(&self.view, at) {
            put_on_top_row(&self.view, at);
        }
    }
}

fn editor(st: &TabState) -> Option<Pane<'_>> {
    let view: gtk::TextView = st.editor.clone().upcast();
    (st.view_mode.get().is_editor_visible() && has_viewport(&view)).then_some(Pane {
        view,
        top: &st.scroll.ed_top,
        bound_for: None,
    })
}

fn preview(st: &TabState) -> Option<Pane<'_>> {
    if !st.view_mode.get().is_preview_visible() {
        return None;
    }
    let view = st.split.preview_scroller()?.child()?;
    let view = view.downcast::<gtk::TextView>().ok()?;
    has_viewport(&view).then_some(Pane {
        view,
        top: &st.scroll.pv_top,
        bound_for: super::glide::bound_for(st),
    })
}

/// A pane has scrolled: read what is at the top once GTK is done, for a resize to find.
pub(super) fn note_scrolled(st: &TabState) {
    if reloadplace::current_hold(st).is_some() || st.scroll.tops_queued.replace(true) {
        return;
    }
    let tab = st.id;
    glib::idle_add_local_once(move || {
        let Some(st) = crate::winstate::tab_by_id(tab) else {
            return;
        };
        st.scroll.tops_queued.set(false);
        if reloadplace::current_hold(&st).is_none() {
            for pane in [editor(&st), preview(&st)].into_iter().flatten() {
                if pane.view.is_mapped() {
                    pane.read();
                }
            }
        }
    });
}

/// A command is about to take `pane` somewhere: it ends a hold on the old place, and until
/// it has arrived a new layout keeps to its target, as the pane's own scroll does.
pub(super) fn note_navigation(st: &TabState, pane: ScrollDriver) {
    note_navigation_then(st, pane, |_| ());
}

/// [`note_navigation`], with `at_rest` run on the pane once it has come to rest, unless
/// another command or the reader's own scroll has taken it elsewhere.
pub(super) fn note_navigation_then(
    st: &TabState,
    pane: ScrollDriver,
    at_rest: impl FnOnce(&gtk::TextView) + 'static,
) {
    reloadplace::yield_to_navigation(st);
    // A command that finds its place already on screen scrolls nothing, so no sync would
    // follow to bring the preview out of the picture.
    if super::glide::stop(st) {
        scrollsync::queue_sync_of(st);
    }
    let shown = match pane {
        ScrollDriver::Editor => editor(st),
        ScrollDriver::Preview => preview(st),
    };
    let Some(shown) = shown else {
        return;
    };
    scrollsync::mark_until_settled(
        st,
        &shown.view,
        |st| &st.scroll.navigating,
        move |view, current| {
            if current {
                at_rest(view);
            }
        },
    );
}

/// Where the panes of a split are, before the preview is rendered again from the same
/// text. `None` when the preview has no place of its own: outside Split, and while it is
/// on its way to the editor's.
pub(super) fn capture(st: &TabState) -> Option<HeldPlace> {
    let (Some(editor), Some(preview)) = (editor(st), preview(st)) else {
        return None;
    };
    if let Some(hold) = reloadplace::current_hold(st) {
        return Some(hold.place);
    }
    if st.scroll.following_render.get().is_some() {
        return None;
    }
    if st.scroll.navigating.get().is_some() {
        // The preview goes on to where the command sent it, and the editor follows it there.
        let target = (st.scroll.driver.get() == ScrollDriver::Preview)
            .then(|| {
                preview
                    .view
                    .downcast::<crate::codeview::CodePreviewView>()
                    .ok()
            })
            .flatten()?
            .reading_anchor();
        return Some(HeldPlace::SameText(PaneTops {
            editor: None,
            preview: Some(target),
        }));
    }
    Some(HeldPlace::SameText(PaneTops {
        editor: Some(editor.read()),
        preview: Some(preview.read()),
    }))
}

/// Keep the panes at `tops` over the render just made, with `leader` leading the sync
/// again. The caller has put the preview on its way.
pub(super) fn keep_over_render(st: &TabState, tops: PaneTops, leader: ScrollDriver) {
    let generation = reloadplace::hold(st, HeldPlace::SameText(tops));
    st.scroll.driver.set(leader);
    reloadplace::release_when_landed(st, generation);
}

/// The tab whose split `preview` is a pane of, `None` when it is shown on its own.
fn split_showing(preview: &crate::codeview::CodePreviewView) -> Option<Rc<TabState>> {
    let split = preview.ancestor(SplitView::static_type())?;
    let tab = scrollsync::tab_of_split(split.downcast_ref()?)?;
    (tab.view_mode.get() == ViewMode::Split).then_some(tab)
}

/// Whether `preview` is shown side by side with the editor.
pub(crate) fn is_in_split(preview: &crate::codeview::CodePreviewView) -> bool {
    split_showing(preview).is_some()
}

/// Make `change`, which gives text above the reader's place in `preview` another height,
/// and leave what each pane shows where it is.
pub(crate) fn keep_place_over(preview: &crate::codeview::CodePreviewView, change: impl FnOnce()) {
    let Some(scroller) = preview.parent().and_downcast::<gtk::ScrolledWindow>() else {
        change();
        return;
    };
    let split = split_showing(preview).map(|tab| (tab.scroll.driver.get(), capture(&tab), tab));
    if let Some((_, None, _)) = split {
        // It has no place of its own: it follows the editor, over this change too.
        change();
        return;
    }
    let top = crate::preview::PageTop::of(preview);
    change();
    #[expect(
        clippy::disallowed_methods,
        reason = "a reading-position restore: the page grew above the reader's place, which must not lead (Reading-Position Preservation CAM)"
    )]
    crate::preview::restore_reloaded_preview(&scroller, top);
    match split {
        Some((leader, Some(HeldPlace::SameText(tops)), tab)) => {
            keep_over_render(&tab, tops, leader)
        }
        Some((leader, Some(HeldPlace::Reload(place)), tab)) => {
            reloadplace::restore(&tab, place, leader)
        }
        _ => {}
    }
}

/// `split` is about to give its panes other sizes: keep their text where it is. Called
/// from `size_allocate`, so it looks nothing up and scrolls nothing yet.
pub(super) fn panes_resize(split: &SplitView) {
    let Some(st) = scrollsync::tab_of_split(split) else {
        return;
    };
    let tops = match reloadplace::current_hold(&st).map(|hold| hold.place) {
        Some(HeldPlace::SameText(tops)) => tops,
        // A reload or a toggle is putting the panes back already.
        Some(HeldPlace::Reload(_)) => return,
        None if st.scroll.held.get().is_some() => return,
        // A pane is on its way to a place it was sent to, or the editor about to be put on one by
        // the change of view that also resized it: what they show now is neither.
        None if st.scroll.navigating.get().is_some()
            || crate::preview::editor_restore_in_flight(st.editor.upcast_ref()).is_some()
            || crate::preview::far_restore_in_flight(&st.editor).is_some()
            || st.scroll.stay_check.borrow().is_some() =>
        {
            return
        }
        None => PaneTops {
            editor: editor(&st).map(|pane| pane.recorded()),
            preview: preview(&st)
                .filter(|pane| {
                    // On its way to a place already, which its own re-anchor joins.
                    st.scroll.following_render.get().is_none()
                        && crate::preview::far_restore_in_flight(&pane.view).is_none()
                })
                .map(|pane| heading_for(&st, &pane.view).unwrap_or_else(|| pane.recorded())),
        },
    };
    if tops.editor.is_none() && tops.preview.is_none() {
        return;
    }
    // The preview re-anchors itself when its width changes, to the place it was last told.
    let view = preview(&st).and_then(|pane| {
        pane.view
            .downcast::<crate::codeview::CodePreviewView>()
            .ok()
    });
    if let (Some(view), Some(at)) = (view, tops.preview) {
        view.adopt_programmatic_target(at);
    }
    let generation = reloadplace::hold(&st, HeldPlace::SameText(tops));
    reloadplace::release_when_landed(&st, generation);
    let tab = st.id;
    // On every frame until the hold ends, not once on an idle: GTK goes on measuring the
    // text above, which moves the panes again, and idles wait for it. Through a drag of the
    // window's edge in a long document that is until the drag is over, and the panes
    // drifted by a paragraph or more meanwhile.
    split.add_tick_callback(move |_, _| {
        match crate::winstate::tab_by_id(tab) {
            Some(st) if st.scroll.held.get() == Some(generation) => put_back(&st, tops),
            _ => return glib::ControlFlow::Break,
        }
        glib::ControlFlow::Continue
    });
}

/// Where the app last sent the preview on its own, which it may still be on its way to; a
/// restore is queued, then animated. `None` once the reader has scrolled it by hand, and in
/// a split, where it follows the editor without a target of its own.
fn heading_for(st: &TabState, view: &gtk::TextView) -> Option<LineAnchor> {
    let view = view.downcast_ref::<crate::codeview::CodePreviewView>()?;
    (st.view_mode.get() == ViewMode::Preview)
        .then(|| view.programmatic_target())
        .flatten()
}

fn put_back(st: &TabState, tops: PaneTops) {
    for (pane, at) in [(editor(st), tops.editor), (preview(st), tops.preview)] {
        if let (Some(pane), Some(at)) = (pane, at) {
            if pane.view.is_mapped() {
                pane.put_back(at);
            }
        }
    }
}

/// GTK has measured the new layout: put the panes back once more, now that the heights are
/// the real ones, and remember what they were put back to.
pub(super) fn settle(st: &TabState, tops: PaneTops) {
    put_back(st, tops);
    for (pane, at) in [(editor(st), tops.editor), (preview(st), tops.preview)] {
        if let (Some(pane), Some(at)) = (pane, at) {
            pane.remember(at);
        }
    }
}

/// What each shown pane has at its top now, for a test to look for afterwards.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(super) fn shown_places(st: &TabState) -> PaneTops {
    PaneTops {
        editor: editor(st).map(|pane| viewport_anchor(&pane.view)),
        preview: preview(st).map(|pane| viewport_anchor(&pane.view)),
    }
}
