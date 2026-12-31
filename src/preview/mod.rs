//! Builds the read-only Markdown *preview* widget (the "preview"/"split" view
//! mode). Drives the low-level `renderer::Renderer` mechanics and assembles the
//! resulting `GtkTextView` inside a `GtkScrolledWindow`. The editor counterpart
//! lives in `window/`.
//!
//! ## File layout
//!
//! Decomposed from the former monolithic `preview.rs`; the crate-facing API
//! (`preview::render`, `preview::re_render`, `preview::css`, the scroll helpers, …)
//! is re-exported here so call sites are unchanged.
//!
//! * [`waypoints`] — the pure, unit-tested selection→source waypoint helpers
//!   (`waypoint_src_offset`, `invert_waypoint_map`, `finalize_waypoint_map`).
//! * [`qdata`] — the [`RenderData`] per-render state struct and the typed
//!   `scrib_*` GLib-qdata accessors that store/read it on the view.
//! * [`cells`] — table-cell label/sourcemap helpers (`collect_cell_labels`,
//!   `attach_cell_sourcemaps`, `cell_search_targets`, …).
//! * [`build`] — the shared parse-and-render core: [`RenderProducts`] +
//!   `build_render_products` + `apply_preview_margins`.
//! * [`interactions`] — the buffer/gesture wiring split out of `render`
//!   (`connect_selection_marks`, the table-click / link / copy-clipboard gestures).
//! * [`render`] — the public `render` (fresh view) and `re_render` (in-place swap).
//! * [`scroll`] — the scroll-position / restore helpers (validation-safe, GTK4Rs/AP-22/65).
//! * [`refillnav`] — a navigation to a pane still laying out a refill.
//! * [`css`] — the preview/table/outline/tab-strip CSS.

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod adjacenttests;
#[cfg(all(test, feature = "gtk-integration-tests"))]
mod altsuppression;
pub(crate) mod annotate;
#[cfg(all(test, feature = "gtk-integration-tests"))]
mod bmptests;
pub(crate) use annotate::AnnotateKind;
pub(crate) mod build;
#[cfg(all(test, feature = "gtk-integration-tests"))]
mod cellmarkertests;
mod cells;
mod css;
#[cfg(all(test, feature = "gtk-integration-tests"))]
mod htmlordertests;
mod interactions;
#[cfg(all(test, feature = "gtk-integration-tests"))]
mod itemsplittests;
#[cfg(all(test, feature = "gtk-integration-tests"))]
mod lateimagetests;
pub(crate) mod lineanchor;
#[cfg(all(test, feature = "gtk-integration-tests"))]
mod linebreaks;
#[cfg(all(test, feature = "gtk-integration-tests"))]
mod longpara;
#[cfg(all(test, feature = "gtk-integration-tests"))]
mod markertests;
pub(crate) mod qdata;
mod readerinput;
mod refillnav;
#[cfg(all(test, feature = "gtk-integration-tests"))]
mod refusalnotice;
mod render;
#[cfg(all(test, feature = "gtk-integration-tests"))]
mod scripttests;
mod scroll;
#[cfg(all(test, feature = "gtk-integration-tests"))]
mod sectionordertests;
pub(crate) mod splice;
pub(crate) mod waypoints;
#[cfg(all(test, feature = "gtk-integration-tests"))]
mod wrapchar_tests;

pub(crate) use cells::{cell_search_targets, cell_sourcemap};
/// Re-exported for `widgets::disclosure`'s vocabulary guard only — the sheet is the sole
/// production consumer, so the export carries the same cfg as its caller rather than
/// standing as dead code under `-D warnings` (POLICY § GTK-object integration tests).
#[cfg(test)]
pub(crate) use css::DISCLOSURE_MARKER_SELECTORS;
pub(crate) use css::{css, theme_css};
pub(crate) use interactions::{activate_link_url, link_url_at, refresh_selection_marks};
pub(crate) use qdata::{scrib_labels, scrib_render_data};
pub(crate) use readerinput::{
    hold_followed_place, note_followed_place, note_followed_place_shown, wire_keys_during_restore,
    wire_wheel_beside_page,
};
pub(crate) use refillnav::{is_settling, land_while_refill_settles};
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) use render::view_of;
pub(crate) use render::{re_render, refresh_annotations_in_place, render};

/// Test-only completion counter for the reload's deferred restore (`scroll`'s
/// `RESTORES_LANDED`).
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) use scroll::restore_generation;
pub(crate) use scroll::{
    abandon_far_restore, editor_restore_in_flight, far_restore_in_flight, is_place_being_measured,
    line_being_restored, place_still_to_come, preview_heading_line, preview_heading_slugs,
    preview_reading_anchor, preview_top_line, reader_scrolled_editor, rejoin_far_restore,
    restore_follows_reader, restore_preview_scroll_to_line, restore_preview_scroll_to_line_fresh,
    restore_refilled_preview_to_line, restore_reloaded_editor_to_line, restore_reloaded_preview,
    restore_rerendered_preview, restore_under_way, scroll_preview_to_fragment,
    scroll_preview_to_heading, take_over_by_scroll, DroppedPlace, FirstLine, HandScroll, PageTop,
};
pub(crate) use splice::install::{splice_disclosure, OnSettled, SpliceInputs, SpliceVerdict};
