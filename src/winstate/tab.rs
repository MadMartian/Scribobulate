//! Per-document tab state: the [`TabState`] struct, its [`TabInit`] constructor
//! bundle, and the small accessors on it.

use super::{ScrollSync, SelfDeleteGuard, TabId, ViewMode, WindowChrome};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

pub(crate) struct TabState {
    /// Stable identity of this tab: allocated once via
    /// [`alloc_tab_id`](super::alloc_tab_id) before construction and never changes,
    /// including across a Move-Tab-to-New-Window reparent — only
    /// [`chrome_cell`](Self::chrome_cell) repoints then.
    pub(crate) id: TabId,
    /// This tab's crash-recovery document identity — the name its swap file is filed
    /// under and the value its swap header carries (`swapfile::DocId`).
    ///
    /// Distinct from [`id`](Self::id) on purpose, and the two must not be merged:
    /// `TabId` is an in-process counter that is meaningless after a restart, whereas
    /// this has to survive one. It is also stable across everything that would break a
    /// path-derived identity — a save, a Save As, a rename on disk, a move to another
    /// window.
    ///
    /// **Mutable only at build time.** A fresh tab is born with a new id; the restore
    /// path immediately adopts the persisted one instead
    /// ([`adopt_doc_id`](Self::adopt_doc_id)). That reassignment is safe precisely
    /// because of the governing invariant: a just-built tab is clean, and only a *dirty*
    /// document ever has a swap file, so there is nothing filed under the discarded id
    /// to orphan.
    pub(crate) doc_id: RefCell<crate::swapfile::DocId>,
    /// Crash-recovery snapshot bookkeeping: the debounce timer, the latency cap, and the
    /// in-flight gate.
    pub(crate) swap: crate::winstate::SwapState,
    /// Its spell checking: the underlines, and what is waiting to be checked.
    pub(crate) spelling: crate::window::spelling::TabSpelling,
    /// `Some(ctx)` while this tab is reporting that its crash-recovery snapshots are
    /// failing — the handle for the persistent status-bar notice, and simultaneously the
    /// "am I already in the failed state?" flag.
    ///
    /// One field rather than a `bool` beside a handle, because the two can only ever
    /// disagree by being wrong: a notice with no handle cannot be retracted, and a handle
    /// with no notice pops something that isn't there. It is what makes the report fire on
    /// the **transition** rather than on every retry — a full disk would otherwise emit a
    /// toast every few seconds.
    pub(crate) swap_fail_status: Cell<Option<crate::winstate::StatusCtx>>,
    /// `Some(unix seconds)` while this tab is showing an outstanding "recovered unsaved
    /// changes" notice, naming when the recovered content was captured.
    ///
    /// Per **tab**, although the notice widget is per window: the recovery notice is a
    /// statement about one document, and several tabs can be recovered at once, so the
    /// window-shared widget is hidden on every tab switch and re-shown from whichever
    /// tab is now active — the same shape the external-change conflict prompt already
    /// uses for exactly the same reason.
    pub(crate) recovered_at: Cell<Option<i64>>,
    /// The tab's close is settled, but a PDF export holds it back: still on screen, and its
    /// text, which may have been discarded, is no longer to be written (TDD 4.12a).
    pub(crate) is_closing: Cell<bool>,
    /// The [`text_generation`](Self::text_generation) at which the reader chose Discard in a
    /// close that is still asking about other tabs: until they edit it, that text is neither
    /// to be written (TDD 4.12a) nor backed up (TDD 22.2). See
    /// [`text_is_discarded`](Self::text_is_discarded).
    discarded_at: Cell<Option<u64>>,
    /// Backing file path, or `None` for an untitled WELCOME window.
    pub(crate) path: RefCell<Option<PathBuf>>,
    /// Current source text (drives re-render on theme change / reload).
    ///
    /// **PRIVATE, and written only through [`TabState::set_source`].** Every derived view
    /// — the preview, the outline, the annotations list — renders from this and never from
    /// the editor buffer, so text that reaches it unrepaired shows a correct editor beside
    /// broken projections of it. That is not hypothetical: swap recovery assigned the
    /// decoded body here verbatim while the buffer it wrote alongside was repaired by the
    /// hook armed at its birth, and the whole in-crate suite stayed green because the
    /// assertions read `editor_text()`.
    ///
    /// Seven call sites write it. Six were safe only because their values happened to come
    /// from something already repaired; the setter makes that a property of the field
    /// rather than of where each caller sourced its string.
    source: RefCell<String>,
    /// Text as of the last load or successful save — the clean baseline the
    /// unsaved-changes check compares the editor against.
    ///
    /// Written by a load or a save through [`TabState::adopt_baseline`], which also
    /// retires [`TabState::recovered_basis`]; the two describe one fact and must move
    /// together.
    pub(crate) baseline: super::baseline::Baseline,
    /// Set while this tab holds recovered work whose file changed on disk after the
    /// snapshot was taken (TDD 22.7): the content digest of the file the recovered edits
    /// were made against, as the snapshot recorded it.
    ///
    /// Needed because `baseline` cannot say it. Recovery loads the tab from the
    /// file as it is NOW, so the baseline equals the disk and the save guard's
    /// baseline-against-disk comparison calls the save safe — Save then wrote the
    /// recovered text over the newer file without a word (found on macOS, where the
    /// conflict prompt was out of sight). While this is `Some`, the guard also requires
    /// the file to be the one the edits were based on (`winstate::save_is_safe`). Cleared
    /// by the next load or save, which is when the tab's baseline is the file again.
    pub(crate) recovered_basis: RefCell<Option<String>>,
    /// What to call the document when it is first saved, where it has a better name than
    /// "untitled": an imported one has the name of the file it came from.
    pub(crate) suggested_name: RefCell<Option<String>>,
    /// The editor view (created once, reused across mode switches).
    pub(crate) editor: sourceview::View,
    /// The editor's buffer (source of truth for in-progress edits).
    pub(crate) editor_buf: sourceview::Buffer,
    /// The tab's persistent two-pane splitter (ScrAP-58).
    /// Mounts `editor` in its one-and-only `GtkScrolledWindow` and
    /// is NEVER reparented, so a view-mode / split-order / orientation change is
    /// a pure relayout (no `gtk_scrolled_window_set_child`, so the editor's
    /// gutter vadjustment binding never re-fires → no use-after-free). Lives as
    /// the single child of [`content_box`](Self::content_box) for the tab's life.
    pub(crate) split: crate::window::SplitView,
    /// The swappable content slot. Holds exactly one child, this tab's
    /// [`split`](Self::split), for the tab's whole life; it remains the stable,
    /// reparent-across-windows handle every per-tab closure resolves through.
    pub(crate) content_box: gtk::Box,
    /// The heading last activated in the outline, if any — by its durable title PATH.
    /// `refresh_outline` rebuilds the tree widget from scratch on every document
    /// change / mode switch, which would otherwise drop the selection; this lets
    /// the rebuilt tree re-select the same heading (without re-navigating) so the
    /// panel keeps its position across a view-mode switch.
    ///
    /// **A path, not the `doc_index` it once held**, for the reason the sibling
    /// `outline_collapsed` is keyed on one: an index is a position in a list every
    /// rebuild replaces, so after an edit it re-selects whichever heading has moved
    /// into that position — the wrong row, silently, with nothing about the document's
    /// text to explain it (Document-Reference CAM, ScrAP-74).
    pub(crate) outline_selected: RefCell<Option<crate::outline::expansion::HeadingPath>>,
    /// Set while the reader's last move was to go to [`Self::outline_selected`] from the
    /// outline: the view mode it happened in and that heading's `doc_index`. The
    /// highlight then stays on it, whatever the panes' scrolling says, until the reader
    /// moves themselves ([`Self::release_outline_hold`], TDD 12.30). The index is only
    /// trusted while `outline_paths` still names the same heading there.
    pub(crate) outline_hold: Cell<Option<(ViewMode, usize)>>,
    /// Which outline nodes this document's reader has collapsed, and the title paths of
    /// the headings the current build shows.
    ///
    /// Beside `outline_selected` for the same reason it exists — `refresh_outline` destroys
    /// the tree widget on every rebuild, and GTK remembers no expansion of its own
    /// (GTK4Rs/AP-111), so anything the reader folded is lost unless it is held here. Per tab,
    /// which is the whole point: the outline scroller is window chrome shared by every
    /// document, so this state cannot live on the widget without one document's folds
    /// following the reader into another's.
    ///
    /// `outline_paths` is the current build's `doc_index` → path map, cached where
    /// `heading_index` is and for the same reason: it is derived from the same parse,
    /// and the capture site would otherwise have to re-parse the document to name a row.
    ///
    /// NOT round-tripped through `session/`, matching `folds` below — see
    /// `outline::expansion` for why a key that outlives the document it names is worse than
    /// no key at all.
    pub(crate) outline_collapsed: RefCell<crate::outline::expansion::OutlineExpansion>,
    pub(crate) outline_paths: RefCell<Vec<crate::outline::expansion::HeadingPath>>,
    /// Which disclosure blocks this document's reader has collapsed.
    ///
    /// Per-tab and NOT round-tripped through `session/`: the keys are source byte
    /// offsets, so they mean nothing against a document that has changed underneath
    /// them, and HTML's own model treats a disclosure's state as a property of the
    /// document (the `open` attribute) rather than of the session. Survives every
    /// re-render that leaves the source alone — zoom, theme, view-mode, live preview —
    /// which is the set a reader expects, and is cleared when the text changes.
    pub(crate) folds: RefCell<crate::fold::FoldState>,
    /// The current outline's headings reduced to what a HOT PATH needs — source byte
    /// offset and level, in document order — i.e. `refresh_outline`'s own
    /// `extract_headings` result, kept so the handlers that fire continuously can read
    /// it instead of re-parsing the document (Hot-path CAM rows 1 and 3).
    ///
    /// **One cache, every hot reader.** Both fields live here rather than in two vectors
    /// because two readers wanted two different projections of ONE parse: a caret move
    /// binary-searches the offsets (`editor_cursor_doc_index`), and the scroll-spy maps
    /// the levels (`current_heading_levels`). The second of those re-parsed the whole
    /// document on every viewport change for as long as it existed — 4,001 parses and 20
    /// seconds of frozen window to open this project's own `sdd/TDD.md` — because the
    /// cache was there and it simply did not read it.
    ///
    /// **Staleness, stated:** only ever as fresh as the last `refresh_outline` — the same
    /// window the rebuilt tree widget already has during the live-edit debounce, so a
    /// reader here cannot disagree with what the tree currently shows.
    pub(crate) heading_index: RefCell<Vec<crate::outline::HeadingRef>>,
    /// The same parse's full headings, titles included, for the outline's sidebar filter
    /// (TDD 12.26): a keystroke in the filter box re-filters and rebuilds the list from
    /// this rather than re-parsing the document (Hot-path CAM row 8). Written beside
    /// `heading_index` by `refresh_outline` and nowhere else, so the two cannot disagree;
    /// staleness is the same as `heading_index`'s.
    pub(crate) outline_headings: RefCell<Rc<Vec<crate::outline::Heading>>>,
    /// The annotations `refresh_annotations` last extracted — the annotations filter's
    /// equivalent of `outline_headings`, written only by that refresh (Hot-path CAM row 8).
    pub(crate) annotation_entries: RefCell<Rc<Vec<crate::annotations::AnnotationEntry>>>,
    /// The text `annotation_entries` was extracted from, written beside it. The next
    /// refresh carries `annotations_selected` from this scan into its own
    /// (`annotations::follow_selection`), which needs the text the selection was made in.
    pub(crate) annotation_source: RefCell<String>,
    /// This document's sidebar filters — whether each pane's filter box is open and what
    /// it holds (TDD 12.29, 20.24). Per document for the reason `outline_collapsed` is:
    /// the filter boxes are window chrome shared by every tab, so the reader's filter
    /// has to live here or it would follow them into another document.
    /// `window::sidebarfilter` owns the box ↔ state traffic. Not persisted.
    pub(crate) outline_filter: RefCell<crate::sidebarfilter::PaneFilter>,
    pub(crate) annotations_filter: RefCell<crate::sidebarfilter::PaneFilter>,
    /// The source-span START byte of the annotation last activated in the annotations
    /// viewer, if any — its **identity**, not a row index (the list is a filtered
    /// subsequence of all constructs, so position is not identity).
    /// `refresh_annotations` rebuilds the flat list on every document
    /// change / mode switch, first carrying this start into the new scan (an edit above
    /// the annotation moves it; TDD 20.15), and re-selects the row with that span so the
    /// panel keeps its selection, without re-navigating. No scroll-spy counterpart exists — an
    /// annotation owns no region to track a caret/viewport against (Q3, TDD 20.10).
    pub(crate) annotations_selected: Cell<Option<usize>>,
    /// Guard: `true` while the scroll-spy is programmatically setting the outline
    /// selection, so the `selected-item` notify handler does not treat it as a
    /// user-activated navigation (spy selection is visual-only). Covers only the
    /// SYNCHRONOUS emission inside `set_selected`; a `GtkSingleSelection` also
    /// re-emits `selected-item` for its current selection AFTER the guard resets
    /// (deferred, and again on each `items-changed` during an expand/collapse) —
    /// those are caught by `outline_spy_doc` instead (see its note; GTK4Rs/AP-112).
    pub(crate) outline_spy_selecting: Cell<bool>,
    /// The HEADING the scroll-spy currently OWNS (last set as the visual selection, or
    /// `None` when it cleared it), named by the same durable path `outline_selected`
    /// uses. Any `selected-item` activation whose heading equals this is a spy-origin echo — GtkSingleSelection re-emits
    /// it asynchronously and on model mutation, OUTSIDE `outline_spy_selecting` —
    /// so `make_outline_activate` must suppress navigation for it (else expanding
    /// or collapsing a node spuriously scrolls the preview to the highlighted row).
    /// A genuine user click on a DIFFERENT heading never matches, so navigation
    /// still works (GTK4Rs/AP-112).
    pub(crate) outline_spy_doc: RefCell<Option<crate::outline::expansion::HeadingPath>>,
    /// Current scroll-spy connection: (preview SW, handler-ID on its
    /// vadjustment, the pointer identity of the window the handler's closure
    /// was bound to). Stored so `wire_scroll_spy` can disconnect the old
    /// handler before rewiring when the preview SW changes on a mode switch
    /// (old SW may still be alive in this cell after content_box removes its
    /// reference). The window-pointer field exists because a cross-window
    /// tab move (cross-window drag/rehome) can leave the SAME preview
    /// widget instance in place — the tab's whole subtree is reused, not
    /// rebuilt — while the tab now belongs to a different window; without it,
    /// the SW-only identity check would wrongly treat the stale handler
    /// (whose closure still holds a weak ref to the now-closed source window)
    /// as already correctly wired, silently breaking scroll-spy for any
    /// dragged-in tab.
    pub(crate) scroll_spy_conn:
        RefCell<Option<(gtk::ScrolledWindow, gtk::glib::SignalHandlerId, u64)>>,
    /// After "Dismiss", suppress the conflict toast until the next save/reload so
    /// the user is not nagged about a change they chose to keep editing over.
    pub(crate) suppress_conflict: Cell<bool>,
    /// The on-disk text the conflict prompt was last raised for. A Dismiss answers
    /// about THAT text only: the file changing to something else is a new conflict and
    /// raises a new prompt (TDD 5.1) — see [`winstate::dismissal_covers`].
    pub(crate) conflict_disk: RefCell<Option<String>>,
    /// Set when this tab's OWN backing file changed on disk while it was in
    /// the BACKGROUND (TDD 15.13) — the conflict/reload
    /// decision was correctly evaluated against this tab's own state, but not
    /// applied or shown, because doing so would mean either touching another
    /// tab's on-screen widgets or building a second, parallel render path for
    /// an invisible tab. Instead the tab's label is badged and the check is
    /// replayed for real once the user switches to it (`window/tabs/`'s
    /// `on_active_tab_changed`), at which point it IS the active tab and the
    /// existing, well-tested active-tab path applies normally.
    pub(crate) pending_external: Cell<bool>,
    /// Set immediately before this tab's own [`support::atomic_io::write_atomic`]
    /// call (write-temp-then-rename) and cleared by the very next
    /// `FileMonitorEvent::Deleted` the file monitor delivers (GTK4Rs/AP-62).
    /// `write_atomic`'s `rename()` replaces the target's inode; with
    /// `FileMonitorFlags::NONE` (no `WATCH_MOVES`) GIO's local file monitor
    /// reports that as the watched path being deleted, then recreated — so
    /// every save, not just a real external deletion, fired the "File deleted
    /// on disk" notice. This flag lets the monitor's `Deleted` handler
    /// distinguish "our own rename-based save" (swallow it) from "the file was
    /// genuinely removed out from under us" (still surface it). Typed as
    /// [`SelfDeleteGuard`], not a bare `Cell<bool>` (QA round-2 R2-2): its
    /// `arm`/`disarm`/`consume` methods are the only access, so the
    /// arm/consume/clear protocol is enforced at the type level instead of by
    /// convention across the five call sites that used to touch a `Cell`
    /// directly (the original structural root cause QA flagged) — and,
    /// being a plain data type with no GTK dependency, its logic is
    /// unit-tested directly rather than only reachable through a live
    /// `TabState`.
    pub(crate) expect_self_delete: SelfDeleteGuard,
    /// Why this document's buffer is the only copy of it, if it is: its file was
    /// deleted, or emptied, on disk (TDD 3.4, 3.5, 15.22). Independent of the dirty
    /// flag — a *clean* buffer over a lost file still reads as clean against its
    /// baseline, so this is what keeps Save enabled, the tab badged ⚠, the close
    /// prompt armed and a crash-recovery snapshot on disk. Set and cleared by
    /// `window::backingloss`, and cleared by a completed save or an explicit reload.
    /// Always `None` for an untitled document.
    pub(crate) backing_loss: Cell<Option<super::BackingLoss>>,
    /// True while live reload could not watch this document's file — GIO refused the
    /// monitor — so the status bar says so for as long as it holds (TDD 16.16). Set and
    /// cleared by `app::open::attach_file_backing`, the one place a monitor attaches.
    /// It cannot see a monitor that attaches and then never fires (GTK4Rs/AP-275).
    pub(crate) live_reload_off: Cell<bool>,
    /// Bumped on every change to the editor buffer, so a word count computed off the
    /// main thread can tell whether it still describes the buffer (TDD 16.11), and a
    /// deferred fold toggle or reveal whether the text it was resolved against is
    /// still the text (`window::defer_with_tab`). A reload writes the buffer, so it
    /// moves this too.
    pub(crate) text_generation: Cell<u64>,
    /// The [`text_generation`](Self::text_generation) the preview was last rendered from
    /// the editor at (a view-mode switch into a preview, or a split re-render). The
    /// live-preview debounce skips a render this already is, which Focus Here in Preview
    /// (TDD 9.41) relies on after rendering ahead of it; Focus Here treats a preview of
    /// an older generation as stale. A generation, not a text compare: an edit undone
    /// inside the debounce is the same text and still has the reader's dropped folds to
    /// redraw.
    pub(crate) split_rendered_generation: Cell<Option<u64>>,
    /// The last word count and line-ending classification computed for this document,
    /// with the generation it describes. A background tab keeps a stale one until it
    /// is activated (Derived-view CAM deferral rule).
    pub(crate) text_stats: Cell<Option<super::statusbar::TextStats>>,
    /// Whether the reader dismissed the backing-loss PROMPT for this document. Retires
    /// the prompt only — the badge, the close guard and the snapshot all read
    /// `backing_loss`, which this never touches — and is itself retired when the loss
    /// is, so a later loss raises a fresh prompt.
    pub(crate) suppress_backing_toast: Cell<bool>,
    /// The tab's path was opened by a name with no file behind it, and none has been seen
    /// there since. Recorded in the crash snapshot, so that a missing file is told apart
    /// from a deleted empty one (TDD 22.7).
    pub(crate) never_on_disk: Cell<bool>,
    /// The pending re-read that decides whether a file seen blank or seen gone really
    /// lost its backing, or was only caught mid-replacement (TDD 3.4, 3.5).
    pub(crate) backing_settle: Cell<Option<gtk::glib::SourceId>>,
    /// True while the editor buffer is being replaced programmatically (load /
    /// external reload), so the split-preview debounce ignores that change.
    pub(crate) loading: Cell<bool>,
    /// One-writer-at-a-time gate over this document's file — held for as long as a
    /// save of it is outstanding on GLib's I/O thread pool.
    ///
    /// Distinct from [`swap`](Self::swap)'s own in-flight gate, which guards the
    /// crash-recovery snapshot of the same document: those writes are unprompted
    /// and coalesce (latest-wins), because no user is waiting on any particular
    /// one. Same hazard, different correct answer — which is why they are two
    /// fields and not one. See [`WriteGate`](crate::winstate::WriteGate).
    pub(crate) write_gate: crate::winstate::WriteGate,
    /// This document's content generation — the guard against a deferred operation
    /// applying an answer about a document state that no longer exists.
    ///
    /// Several operations on one document can be in flight at once now that reads and
    /// writes leave the main thread, and GLib's pool orders neither their completions
    /// nor their effects. The costly case is a reload whose read was already out when
    /// a save landed: applying it wipes the just-saved text from the buffer AND
    /// records that stale text as the clean baseline, so the tab reads clean while its
    /// buffer differs from its file. See [`DocEpoch`](crate::winstate::DocEpoch), which
    /// carries the contract: **mutations bump, deferred readers check.**
    pub(crate) doc_epoch: crate::winstate::DocEpoch,
    /// How many saves of OURS have reached this document's file — the guard against
    /// the save guard comparing a disk read against a baseline its own write moved.
    ///
    /// Separate from [`doc_epoch`](Self::doc_epoch) on purpose: that counter is
    /// claimed by the live-reload watcher too, and a save guard that re-issues
    /// whenever it has moved never lands at all on a polled filesystem. See
    /// [`WriteEpoch`](crate::winstate::WriteEpoch).
    pub(crate) write_epoch: crate::winstate::WriteEpoch,
    /// Set on a tab that was added in the BACKGROUND without rendering its
    /// preview (a multi-file `open` batch adds every file after the first this
    /// way — startup perf, so opening `docs/*.md sdd/*.md` does not build every
    /// file's preview widget tree up front). `window/tabs/`'s
    /// `on_active_tab_changed` calls `materialize_deferred_preview`, which reads
    /// and clears this flag to render the preview the first time the user
    /// actually switches to the tab. A preview-less `SplitView` is already a
    /// fully-supported state (it is exactly what Edit mode is — every
    /// `preview_scroller()` consumer treats `None` as "no preview"), so a
    /// deferred tab needs no other special-casing until it is activated.
    pub(crate) needs_render: Cell<bool>,
    /// Where the reader was in a preview that was dropped while the tab was in the
    /// background, for the one built in its place (Reading-Position Preservation CAM
    /// row 4). A line and character of the rendered text, which a new theme does not change.
    pub(crate) dropped_place: Cell<Option<crate::preview::DroppedPlace>>,
    /// Coalesced, frame-clock-driven split editor↔preview scroll sync state
    /// (modeled on GtkSourceView's GtkSourceMap — see [`ScrollSync`], GTK4Rs/AP-16).
    pub(crate) scroll: ScrollSync,
    /// True when the replace row is shown (find-replace mode vs. find-only).
    pub(crate) find_replace_mode: Cell<bool>,
    /// The current match (1-based) as reported by the last forward/backward call —
    /// **carrying which occurrence list that index belongs to**. The editor's
    /// `GtkSourceSearchContext` list and the preview's unified body+cell list are
    /// numbered independently with no conversion between them, so the space is part of
    /// the value; see [`FindCursor`](crate::window::FindCursor).
    pub(crate) find_cursor: Cell<crate::window::FindCursor>,
    /// This tab's cached preview find hit list, keyed on the preview buffer and query it
    /// was built from. Owned here (per document, like `find_query`) so a tab keeps its
    /// own list across a tab switch; built, validated and invalidated entirely by
    /// `window/find.rs`, which is why its contents are opaque from here.
    pub(crate) preview_find: crate::window::PreviewFindCache,
    /// The live-reload file monitor for the current backing file, or `None` when
    /// untitled. Stored here (not just kept alive by a destroy closure) so a later
    /// Save As to a different path can cancel and replace it cleanly — and so it
    /// stops when this state is dropped on window destroy.
    ///
    /// Held as a [`DocMonitor`](crate::saferizer::DocMonitor) rather than a raw
    /// `gio::FileMonitor` so that cancelling one necessarily consumes it: a
    /// cancelled monitor released after a main-loop dispatch aborts the process on
    /// Windows (GTK4Rs/AP-340).
    pub(crate) file_monitor: RefCell<Option<crate::saferizer::DocMonitor>>,
    /// Whether [`file_monitor`](Self::file_monitor) still watches the folder that stands
    /// at this document's path — where the monitor is bound to the folder it was
    /// attached in (Windows), a folder replaced under it leaves it watching nothing
    /// (`window::rewatch`). Re-pointed with the monitor, by `app::attach_file_backing`.
    pub(crate) folder_watch: super::FolderWatch,
    /// Whether "Show Unsafe Images" is on for this window. When true, remote
    /// (http/https) image URLs and local images outside the document folder are
    /// loaded. Initialised from the session, written back on window close.
    /// Drives `links::resolve_image` via `preview::render` / `re_render`.
    pub(crate) allow_unsafe_images: Cell<bool>,
    /// Whether this tab permits navigating a clicked local Markdown link to a
    /// target OUTSIDE this document's folder. Off by default and
    /// gates ONLY the click-time containment check in `links::resolve_doc_link`
    /// — unlike `allow_unsafe_images`, it never affects rendering, so it is not
    /// threaded through `render`/`RenderData`, `WindowInit`, or `TabInit`;
    /// every fresh `TabState` starts at `false` regardless of caller.
    ///
    /// **Deliberately NOT persisted** (operator decision):
    /// a security permission that silently outlives the session that granted
    /// it is a materially weaker consent than the one the user actually gave —
    /// "let me follow this one link, on this one document, right now" is not
    /// "let every document I ever open navigate anywhere, forever." This is a
    /// deliberate exception to this app's usual chrome-toggle convention
    /// (`show_statusbar`, `allow_unsafe_images`, etc. all persist); do not "fix"
    /// the inconsistency by wiring it into `session/`.
    ///
    /// **Deliberately NOT copied forward to a tab this navigates to** — unlike
    /// `allow_unsafe_images`, which glob-open's `app/setup.rs` DOES copy from
    /// the active tab onto every new tab in the same batch (same document
    /// family, one trust decision covering images embedded throughout it).
    /// Mirroring that for link navigation would be a silent trust ratchet: ON
    /// here would grant unrestricted navigation to whatever the linked
    /// document links to next, and the next document after that. Instead,
    /// permission RE-ROOTS at every hop — the tab landed on by following an
    /// out-of-folder link starts with this field at its default (`false`), so
    /// its OWN outgoing links are governed by its OWN (fresh) toggle. See
    /// `window::linknav::activate_doc_link`, which never reads a source tab's
    /// value when creating the destination tab.
    pub(crate) allow_outside_links: Cell<bool>,
    /// This tab's `GtkSourceSearchContext`, bound to `editor_buf` (per-tab, so a
    /// tab's buffer is what it searches). `window/findbar.rs`'s closures fetch this
    /// fresh via `state(window)` on every use rather than capturing a clone, so
    /// they always operate on whichever tab is currently active.
    pub(crate) search_context: sourceview::SearchContext,
    /// This tab's `GtkSourceSearchSettings` (paired 1:1 with [`search_context`](Self::search_context)).
    pub(crate) search_settings: sourceview::SearchSettings,
    /// The last search query text entered while this tab was active (per-tab,
    /// operator decision) — repopulated into the shared `find_entry`
    /// widget on tab switch so re-opening find on a tab shows its own last
    /// search rather than whatever the previously active tab left behind.
    pub(crate) find_query: RefCell<String>,
    /// The text in the replace field while this tab was active — the same per-tab
    /// ownership as [`find_query`](Self::find_query), so a new or switched-to tab
    /// shows its own replacement rather than the previous tab's. Not persisted: a
    /// replacement survives a restart as the head of `replace_history`.
    pub(crate) replace_text: RefCell<String>,
    /// This tab's find **match options** — case, whole word, regular expression.
    ///
    /// Per tab for the same reason as [`find_query`](Self::find_query), and it has to
    /// be: the options are half of what the reader asked for, so carrying the query per
    /// tab while leaving the options shared restores one tab's term under another tab's
    /// interpretation of it. Persisted with the tab (`session::TabSession`), unlike the
    /// live query — a term survives a restart as the head of that tab's history, whereas
    /// a restored *search in force* would put the reader into a search they did not just
    /// ask for.
    ///
    /// Read by both engines: pushed onto `search_settings` for the editor, and handed to
    /// `window::find`'s matcher for the preview's three texts.
    pub(crate) find_options: Cell<crate::window::FindOptions>,
    /// The passage **search in selection** confined this tab's search to, or `None`
    /// when the search covers the whole pane.
    ///
    /// Per tab like the options, but **never persisted**: it indexes a buffer that does
    /// not exist until the document has been re-read, so restoring it would name a
    /// passage that is not there. The toggle restores off.
    ///
    /// A `RefCell` rather than a `Cell` because the editor arm holds two `GtkTextMark`s
    /// and a `GtkTextMark` is not `Copy`. Read it with the same discipline every other
    /// `RefCell` here takes: clone out before calling into GTK, because a setter that
    /// re-enters and borrows this again is a process abort rather than an error
    /// (GTK4Rs/AP-61).
    pub(crate) find_scope: RefCell<Option<crate::window::FindScope>>,
    /// What the search finds in the editor, where the application does the searching
    /// (`window::find::lineends`).
    pub(crate) find_searched: crate::window::Searched,
    /// How many [`EditRefreshHold`](crate::window::tabs::EditRefreshHold)s are on.
    pub(crate) edit_refresh_holds: Cell<u32>,
    /// The editor's current match, as Find's own mark rather than the selection
    /// (`window::find::editorhit`).
    pub(crate) find_editor_hit: RefCell<Option<crate::window::EditorHit>>,
    /// This tab's committed search terms and replacement texts, most recent first.
    ///
    /// Per tab and PERSISTED, unlike the live query. The distinction is the one the
    /// find bar turns on: restoring a search *in force* would put the reader into a
    /// search they did not just ask for, whereas restoring what they have searched for
    /// puts nothing in force and simply keeps the terms reachable.
    pub(crate) find_history: RefCell<crate::window::FindHistory>,
    /// The replacement-text counterpart of [`find_history`](Self::find_history).
    pub(crate) replace_history: RefCell<crate::window::FindHistory>,
    /// Back-reference to this tab's window's shared chrome (see module doc).
    /// A `RefCell` (not a plain `Rc`) because Move Tab to
    /// New Window / cross-window drag re-homes a tab under a DIFFERENT window's
    /// chrome without rebuilding the tab (preserving its editor/undo stack) —
    /// see [`set_chrome`](Self::set_chrome). Call sites read it via the
    /// [`chrome`](Self::chrome) accessor (`st.chrome().field`), never this field directly.
    pub(crate) chrome_cell: RefCell<Rc<WindowChrome>>,
    /// This tab's own view mode (per-tab, operator decision). The `win.view-mode`
    /// GAction's reported state is re-synced to
    /// this value on every tab switch (`window/tabs/`'s `on_active_tab_changed`)
    /// via `set_state` (not `change_state`, which would needlessly rebuild
    /// `content_box` — already correct for this tab and untouched by a switch).
    pub(crate) view_mode: Cell<ViewMode>,
}

/// The fields a fresh [`TabState`] genuinely needs from its call site — see
/// [`TabState::new`]'s doc comment (QA round-1 H7). A named struct rather
/// than a long positional parameter list: named fields at each call site are
/// self-documenting and immune to an accidental argument-order swap between
/// same-typed fields (the same class of defect as the boolean-blindness fix,
/// M7, applied to construction generally), and it keeps `TabState::new`
/// itself under clippy's `too_many_arguments` threshold without suppressing
/// the lint.
pub(crate) struct TabInit {
    pub(crate) id: TabId,
    pub(crate) path: Option<PathBuf>,
    pub(crate) text: String,
    pub(crate) editor: sourceview::View,
    pub(crate) editor_buf: sourceview::Buffer,
    pub(crate) split: crate::window::SplitView,
    pub(crate) content_box: gtk::Box,
    pub(crate) allow_unsafe_images: bool,
    pub(crate) search_settings: sourceview::SearchSettings,
    pub(crate) search_context: sourceview::SearchContext,
    pub(crate) chrome: Rc<WindowChrome>,
}

/// The CLEANED Markdown a raw source becomes — tabs normalised, CriticMarkup lifted
/// out — which is the space every offset a render hands back is measured in, fold keys
/// included.
///
/// A free function because two questions need it and only one of them is about a mode:
/// [`TabState::previewed_cleaned`] asks it of the pane, and [`TabState::set_source`]
/// asks it of two candidate texts to decide whether anything a reader holds has moved.
pub(crate) fn cleaned_of(raw: &str) -> String {
    let normalised = crate::renderer::NormalizedMd::new(raw);
    crate::annotate::extract(normalised.as_str()).cleaned
}

/// A tab's editor never finalizes on its own: once its gutter has a line-number renderer,
/// GtkSourceView holds the view from that renderer (GTK4Rs/AP-386), and the gutter is the
/// view's child, so `view → gutter → renderer → view` is a cycle no reference-counting
/// owner can break — the view, its buffer and the document's text stay for the life of the
/// process, on every tab and window close. Removing the renderer from the gutter drops
/// that reference, so the tab removes it once the tab is gone and the editor is out of
/// any tree.
///
/// Not `run_dispose` on the view: newer GtkSourceView (the Windows and macOS builds)
/// asserts in its snippets shutdown when a disposed view is disposed again at finalize,
/// aborting the process.
///
/// The renderer is not the only cycle. Before GtkSourceView 5.21, a gutter that has drawn
/// keeps the last frame's `GtkSourceGutterLines`, which holds a strong ref on the view, and
/// only its NEXT snapshot clears it (`gtk_source_gutter_snapshot` opens with
/// `g_clear_object (&gutter->lines)`; no dispose, unroot or unmap does, 5.4.1 to 5.20.x).
/// A closed tab is never drawn again (an unmapped widget's snapshot returns before the
/// vfunc), so every editor that was ever on screen stayed alive with its buffer and text:
/// found by the window-teardown barrier (`window::testkit::teardown`) as one surviving
/// `GtkSourceView` per drawn editor. With every renderer removed, the gutter's own snapshot
/// vfunc clears that cache and returns before it reads anything else, so it is called once,
/// directly, on a throwaway snapshot. 5.21 made the ref weak and clears the cache at
/// dispose (upstream MR !438), so from 5.21 on none of this runs (GTK4Rs/AP-407).
///
/// Either way the buffer is emptied first, on every GtkSourceView version. A buffer that
/// has ever held a selection is never freed: GTK's selection content takes a ref on the
/// buffer and drops the pointer without the unref (GTK4Rs/AP-318), so a closed tab whose
/// editor ever had a selection keeps its buffer for the life of the process. That ref is
/// GTK's and cannot be returned from here; what it pins can be made small, so the text and
/// the undo history go (see [`empty_closed_buffer`]).
///
/// Deferred to an idle rather than run here: this drop runs inside the registry's
/// `RefCell` borrow (`unregister`, `remove_tab`), and the removal can emit signals whose
/// handlers resolve their window through that same registry (GTK4Rs/AP-61). The idle
/// holds the one strong reference the tab leaves behind, so the editor is finalized when
/// the idle ends.
impl Drop for TabState {
    fn drop(&mut self) {
        let editor = self.editor.clone();
        gtk::glib::idle_add_local_once(move || {
            use gtk::prelude::*;
            // A parented editor is not the tab's to end (the tab was moved, not closed).
            if editor.parent().is_some() {
                return;
            }
            empty_closed_buffer(&editor.buffer());
            // 5.21 holds the view weakly from both the renderers and the gutter's lines
            // cache, and clears the cache at dispose: nothing to break, and removing the
            // renderers would only leave the view's own pointers to them dangling.
            if sourceview::check_version(5, 21, 0) {
                return;
            }
            let gutter = sourceview::prelude::ViewExt::gutter(&editor, gtk::TextWindowType::Left);
            let mut child = gutter.first_child();
            while let Some(c) = child {
                child = c.next_sibling();
                if let Some(renderer) = c.downcast_ref::<sourceview::GutterRenderer>() {
                    gutter.remove(renderer);
                }
            }
            if gutter.first_child().is_none() {
                release_gutter_lines(&gutter);
            }
        });
    }
}

/// Empty a closed tab's editor buffer, so the ref GTK leaks on it (GTK4Rs/AP-318) pins an
/// empty buffer rather than the document and its whole undo history.
///
/// Undo goes off FIRST: disabling it clears both of GTK's undo queues
/// (`gtk_text_history_set_enabled`, GTK 4.6.9 `gtktexthistory.c:1073-1078`;
/// GTK4Rs/AP-397), and with it off the deletion below is not recorded, so nothing re-fills
/// them. Deleting the text collapses the selection, and the deletion's own clipboard update
/// withdraws the buffer from PRIMARY if it still owned it (`gtktextbuffer.c:1971`,
/// `:3807-3820`): a middle-click paste of a closed tab's selection no longer pastes it.
/// The marks and tags this app adds carry no data beyond a position or a style, so they
/// stay.
///
/// The deletion emits `delete-range`, `changed` and `mark-set` on a buffer whose handlers
/// were wired for a live tab (dirty state, the crash-recovery snapshot, the split
/// preview's re-render, the caret indicators), and none of them acts on it here: each
/// resolves its tab through the registry, or its window through the tab's content box or
/// the editor's own root, and by now the tab has left the registry, its content box is
/// finalized (the tab held the last reference) and the editor is in no window. That is also why this runs from
/// the drop's idle and never before the tab leaves the registry.
fn empty_closed_buffer(buffer: &gtk::TextBuffer) {
    use gtk::prelude::*;
    buffer.set_enable_undo(false);
    buffer.set_text("");
}

/// Drop the `GtkSourceGutterLines` a gutter keeps from its last frame, and with it that
/// object's strong ref on the view (see [`TabState`]'s `Drop`). Runs the gutter's own
/// `snapshot` vfunc, which clears the cache first and, with no renderers left, returns
/// before it reads anything else. The caller has removed every renderer.
fn release_gutter_lines(gutter: &sourceview::Gutter) {
    use gtk::glib::translate::ToGlibPtr;
    let widget: &gtk::Widget = gtk::prelude::Cast::upcast_ref(gutter);
    let widget_ptr: *mut gtk::ffi::GtkWidget = widget.to_glib_none().0;
    let snapshot = gtk::Snapshot::new();
    // SAFETY: `widget_ptr` is a live GtkSourceGutter (borrowed from `gutter` for the whole
    // call), so its instance's class pointer is its GtkWidgetClass; `snapshot` is a live
    // GtkSnapshot. The vfunc is GtkSourceGutter's, called on its own instance, with its
    // early return taken because the gutter has no renderers.
    unsafe {
        let class = (*(widget_ptr as *mut gtk::glib::gobject_ffi::GTypeInstance)).g_class
            as *const gtk::ffi::GtkWidgetClass;
        if let Some(snapshot_fn) = (*class).snapshot {
            snapshot_fn(widget_ptr, snapshot.to_glib_none().0);
        }
    }
}

impl TabState {
    /// The reader has moved on from the heading they went to from the outline: the
    /// highlight follows their caret or their page again (see [`Self::outline_hold`]).
    pub(crate) fn release_outline_hold(&self) {
        self.outline_hold.set(None);
    }

    /// The current source text every derived view renders from.
    ///
    /// Read-only by design: see [`Self::set_source`] for why writing goes through a
    /// choke point.
    pub(crate) fn source(&self) -> std::cell::Ref<'_, String> {
        self.source.borrow()
    }

    /// (An aside earned the hard way, twice in one session: the blanket substitution that
    /// converted this file's readers to the accessor above also rewrote the accessor's own
    /// body into a call to itself. A source-transforming operation whose pattern matches
    /// the text it produces — GEP-11's fourth route. Caught by the compiler both times,
    /// which is luck rather than method.)
    ///
    /// Replace the source text, repairing it on the way in.
    ///
    /// **The only writer**, so "the text every derived view renders from has no lone
    /// carriage return" is a property of the FIELD rather than of whichever caller last
    /// touched it. `crate::lineendings`' module doc names the doors that file-borne text
    /// arrives through and records that repairing the editor buffer alone was the first
    /// attempt at that defect — it looked convincing while every projection stayed broken.
    /// This is the same guarantee for the other half of the pair.
    ///
    /// The substitution is length- and position-preserving, so every offset any caller
    /// holds into this text still indexes the same logical position.
    pub(crate) fn set_source(&self, text: &str) {
        // **A flush that changes nothing moves nothing** (F-AP-B-101). Every path that
        // leaves an editor-visible mode calls this with the editor's text, whether or
        // not the reader typed anything — and so does Ctrl+S on a clean buffer, and the
        // zoom re-render. Clearing unconditionally meant a reader who collapsed three
        // blocks in Preview, glanced at Split and came back found them all open, with
        // nothing having changed underneath them. The comparison is against the
        // NORMALISED text, so a document whose only difference is a line ending it did
        // not have is still a change.
        let next = crate::lineendings::normalize_lone_cr(text);
        if *self.source.borrow() == next {
            return;
        }
        // **Does this move the text a FOLD KEY indexes?** Not the same question as
        // "did this field change", and answering the second one for the first is what
        // stranded every disclosure control in the pane on an ordinary Ctrl+S.
        //
        // Two reasons the answer can be no while the field changes. In SPLIT mode this
        // field is not the text the preview renders from at all — the editor buffer is
        // ([`Self::previewed_source`]) — so a flush that makes the two agree moves
        // nothing the reader can see, and the reader's own keystrokes have already been
        // through `window::livepreview`'s call. And in every mode a key is measured in
        // the CLEANED space, which a CriticMarkup edit leaves byte-identical by
        // construction: the delimiters are extracted before the walk that mints the key.
        let moved_fold_keys = self.view_mode.get() != crate::winstate::ViewMode::Split && {
            let before = cleaned_of(&self.source.borrow());
            // A ticked box changes a character in place and moves nothing.
            !crate::tasklist::differ_only_in_boxes(&before, &cleaned_of(&next))
        };
        *self.source.borrow_mut() = next.into_owned();
        // Fold keys are byte offsets into that cleaned text, so once it has moved a key
        // that still matched would collapse an unrelated block. Clearing here — at the
        // single choke point every document replacement passes through — also gives the
        // behaviour HTML itself specifies, where a disclosure's state is the `open`
        // attribute and therefore a property of the document rather than of the session
        // (`crate::fold`).
        if moved_fold_keys {
            self.note_source_offsets_moved();
        }
    }

    /// Forget every reader-held state keyed on a SOURCE OFFSET, because the source
    /// text has moved underneath it.
    ///
    /// Today that is the fold map alone. It is a named method rather than an inline
    /// `folds.clear()` because [`Self::set_source`] is **not** the only way the text a
    /// preview renders can change: in split mode the editor buffer is authoritative and
    /// `window::livepreview` re-renders straight from it, so the source moves without
    /// this field ever being written. That path called nothing, and a `FoldKey` is a
    /// byte offset — so every character typed above a `<details>` moved its key while
    /// the map kept the old one, silently reverting a collapsed block or, when a stale
    /// key happened to land on a different block's new start offset, collapsing THE
    /// WRONG BLOCK.
    ///
    /// **Which text "the source" is, is a question with a mode in it** — see
    /// [`Self::previewed_source`]. In split mode the editor buffer is what the preview
    /// renders from and what a fold key indexes, so the flush [`Self::set_source`]
    /// performs there moves nothing and does not reach this. That is a property of the
    /// CALLER rather than of this method, which is why the rule is stated at the one
    /// call site that has a mode.
    ///
    /// **Clearing is the decision, not a shortcut.** `crate::fold`'s module doc already
    /// states that fold state is deliberately not stable across an edit, matching HTML,
    /// where a disclosure's state is the `open` attribute and therefore a property of
    /// the document rather than of the reader. Re-keying survivors against the new
    /// offsets was the alternative and is rejected: it would have to decide what a
    /// disclosure's identity is across an edit that can split, merge or delete one, and
    /// the answer it produced would be a guess the reader could not predict. A reload is
    /// the exception, and it does not change this method: it holds both whole texts, and
    /// re-keys what can be recognised after the clearing ([`Self::across_reload`]).
    pub(crate) fn note_source_offsets_moved(&self) {
        self.folds.borrow_mut().clear();
    }

    /// Run `replace`, which puts the file's text in place of this tab's, keeping every
    /// section the reader opened or closed that the new text still holds (TDD 2.26p).
    ///
    /// Around the replacement and not after it, because `replace` clears the map: through
    /// [`Self::set_source`], or in split mode through the editor buffer's `changed`, which
    /// fires even when the text put there is the text it held.
    pub(crate) fn across_reload(&self, replace: impl FnOnce()) {
        let held = self.folds.borrow().clone();
        if held == crate::fold::FoldState::default() {
            replace();
            return;
        }
        let mode = self.view_mode.get();
        let before = self.previewed_cleaned(mode);
        replace();
        let carried = held.carried(&before, &self.previewed_cleaned(mode));
        *self.folds.borrow_mut() = carried;
    }

    /// Construct a fresh tab, filling in the universal-default fields that do
    /// not vary across construction call sites (QA round-1 H7): both
    /// `window/mod.rs::build_window` (a window's first tab) and
    /// `window/tabs/create_tab_in_window` (every later tab) used to each
    /// hand-write a ~28-field `TabState` literal, identical except for a
    /// handful of fields — a *forgotten* field there is a compile error, but a
    /// *plausible-but-wrong* value present in only one copy is silent, and
    /// this struct grows fields often. Takes only the fields that genuinely
    /// differ per call site (bundled in [`TabInit`]); every other field gets
    /// its one true default here.
    pub(crate) fn new(init: TabInit) -> Self {
        let TabInit {
            id,
            path,
            text,
            editor,
            editor_buf,
            split,
            content_box,
            allow_unsafe_images,
            search_settings,
            search_context,
            chrome,
        } = init;
        let find_searched = crate::window::Searched::of(&editor_buf);
        Self {
            id,
            // Every tab is born with a fresh recovery identity; restore overwrites it
            // with the persisted one (see the field's doc for why that is safe).
            doc_id: RefCell::new(crate::swapfile::DocId::generate()),
            swap: crate::winstate::SwapState::default(),
            spelling: Default::default(),
            swap_fail_status: Cell::new(None),
            recovered_at: Cell::new(None),
            is_closing: Cell::new(false),
            discarded_at: Cell::new(None),
            path: RefCell::new(path),
            baseline: super::baseline::Baseline::of(text.clone(), &editor_buf),
            recovered_basis: RefCell::new(None),
            suggested_name: RefCell::new(None),
            source: RefCell::new(text),
            editor,
            editor_buf,
            split,
            content_box,
            outline_selected: RefCell::new(None),
            outline_hold: Cell::new(None),
            outline_collapsed: RefCell::default(),
            outline_paths: RefCell::default(),
            folds: RefCell::new(crate::fold::FoldState::default()),
            heading_index: RefCell::new(Vec::new()),
            outline_headings: RefCell::default(),
            annotation_entries: RefCell::default(),
            annotation_source: RefCell::default(),
            outline_filter: RefCell::default(),
            annotations_filter: RefCell::default(),
            annotations_selected: Cell::new(None),
            outline_spy_selecting: Cell::new(false),
            outline_spy_doc: RefCell::new(None),
            scroll_spy_conn: RefCell::new(None),
            suppress_conflict: Cell::new(false),
            conflict_disk: RefCell::new(None),
            pending_external: Cell::new(false),
            expect_self_delete: SelfDeleteGuard::default(),
            // A freshly loaded/created tab's file is present (or it is untitled).
            backing_loss: Cell::new(None),
            suppress_backing_toast: Cell::new(false),
            never_on_disk: Cell::new(false),
            backing_settle: Cell::new(None),
            live_reload_off: Cell::new(false),
            text_generation: Cell::new(0),
            split_rendered_generation: Cell::new(None),
            text_stats: Cell::new(None),
            loading: Cell::new(false),
            write_gate: crate::winstate::WriteGate::default(),
            doc_epoch: crate::winstate::DocEpoch::default(),
            write_epoch: crate::winstate::WriteEpoch::default(),
            // A tab starts fully rendered; only `create_tab_in_window`'s
            // deferred (background-add) path flips this true after construction.
            needs_render: Cell::new(false),
            dropped_place: Cell::new(None),
            scroll: ScrollSync::default(),
            find_replace_mode: Cell::new(false),
            find_cursor: Cell::new(crate::window::FindCursor::None),
            preview_find: crate::window::PreviewFindCache::default(),
            file_monitor: RefCell::new(None),
            folder_watch: super::FolderWatch::default(),
            allow_unsafe_images: Cell::new(allow_unsafe_images),
            // Always false at construction — never threaded through `TabInit`;
            // see the field's own doc comment for why (not persisted, not
            // copied forward from any source tab).
            allow_outside_links: Cell::new(false),
            search_context,
            search_settings,
            find_query: RefCell::new(String::new()),
            replace_text: RefCell::new(String::new()),
            // Born at the default — a case-insensitive literal, the behaviour the bar
            // had before options existed. A restored tab's own options are applied
            // after construction by `window::findbar::adopt_find_options`, which is the
            // one path that also has to move the three GActions; setting the field here
            // from a `TabInit` would leave those unmoved and the toggles lying.
            find_options: Cell::new(crate::window::FindOptions::default()),
            find_scope: RefCell::new(None),
            find_searched,
            edit_refresh_holds: Cell::new(0),
            find_editor_hit: RefCell::new(None),
            find_history: RefCell::default(),
            replace_history: RefCell::default(),
            chrome_cell: RefCell::new(chrome),
            // Every tab starts at Preview; a restored session's real view mode is
            // replayed through the actual GAction right after construction (see
            // `window/mod.rs`'s `WindowInit` doc comment and
            // `restore::apply_restored_tab_state`).
            view_mode: Cell::new(ViewMode::Preview),
        }
    }

    /// This tab's crash-recovery document identity (cheap clone).
    pub(crate) fn doc_id(&self) -> crate::swapfile::DocId {
        self.doc_id.borrow().clone()
    }

    /// Adopt a persisted document identity, replacing the one generated at construction.
    ///
    /// Called immediately after a tab is built from a session entry, before the tab can
    /// become dirty and therefore before anything can be filed under the id being
    /// replaced; and by the first snapshot's claim check, which swaps in a fresh id before
    /// anything of this process's is filed under either.
    pub(crate) fn adopt_doc_id(&self, doc_id: crate::swapfile::DocId) {
        *self.doc_id.borrow_mut() = doc_id;
    }

    /// This tab's window's shared chrome (cheap `Rc` clone). See
    /// [`chrome_cell`](Self::chrome_cell) for why this is a method rather than a
    /// plain field.
    pub(crate) fn chrome(&self) -> Rc<WindowChrome> {
        self.chrome_cell.borrow().clone()
    }

    /// Re-home this tab under a different window's chrome (Move Tab to New
    /// Window, and the cross-window drag). Callers must
    /// separately move the tab's `content_box` into the new window's
    /// `GtkNotebook` and repoint the registry's window↔tab mapping via
    /// [`rehome_tab`](super::rehome_tab) — this only repoints the back-reference
    /// so every existing `st.chrome().field` call site reads the destination
    /// window's chrome from then on.
    pub(crate) fn set_chrome(&self, new_chrome: Rc<WindowChrome>) {
        // Retract any outstanding snapshot-failure notice from the window we are LEAVING,
        // before the back-reference repoints.
        //
        // The notice is a `StatusCtx` handed out by one window's status stack, and
        // popping it is only meaningful against that same stack. After this assignment
        // `chrome()` resolves to the DESTINATION, so a later retraction would pop the
        // origin's id out of the destination's stack, match nothing, and silently leave
        // the notice up in the origin window forever — precisely the failure
        // [`StatusCtx`](super::StatusCtx)'s own doc comment describes. The newtype makes
        // transposing an id TYPE unrepresentable; it cannot make popping into the wrong
        // STACK unrepresentable, so that has to be handled here, at the one place a tab
        // changes windows.
        //
        // Retracting rather than migrating is deliberate: if the snapshot is still
        // failing, the next attempt re-reports it against the destination window, which
        // is where the user is now looking.
        if let Some(ctx) = self.swap_fail_status.take() {
            self.chrome_cell.borrow().status.borrow_mut().pop(ctx);
        }
        *self.chrome_cell.borrow_mut() = new_chrome;
    }

    /// Live text of the editor buffer.
    pub(crate) fn editor_text(&self) -> String {
        crate::saferizer::BufferText::of(&self.editor_buf).into_string()
    }

    /// The Markdown the reader is currently looking at, for `mode`: the live editor
    /// buffer in the editor-backed modes — so a derived view tracks in-progress edits
    /// (TDD 20.15) — and the stored source in preview, where the buffer is not what is
    /// on screen.
    ///
    /// **THE answer, so a fourth consumer cannot pick a different one.** The outline
    /// (`refresh_outline`), its scroll-spy (`current_heading_levels`) and the
    /// annotations viewer (`refresh_annotations`) each carried this two-arm match
    /// verbatim, and the coupling was held by a comment in one of them saying it
    /// "matches `refresh_outline`" — a comment doing a function's job. The arms are not
    /// interchangeable: pick the wrong one and a derived view silently shows the
    /// pre-edit document while the pane beside it shows the edited one, which reads as
    /// a refresh that did not fire rather than as a source that was never the same.
    pub(crate) fn shown_source(&self, mode: crate::winstate::ViewMode) -> String {
        use crate::winstate::ViewMode;
        match mode {
            ViewMode::Edit | ViewMode::Split => self.editor_text(),
            ViewMode::Preview => self.source().clone(),
        }
    }

    /// The Markdown the PREVIEW PANE is showing for `mode`.
    ///
    /// **Differs from [`Self::shown_source`] in EDIT-only mode, and the difference is
    /// the point** (F-DRY-102). A derived view — the outline, the annotations viewer —
    /// must track in-progress edits, so `shown_source` reads the editor buffer there.
    /// A preview pane in edit-only mode does not exist: it was freed on the way in, and
    /// the last text one rendered is the stored source. Three render paths hand-rolled
    /// this arm with a comment for company; two names is what stops the fourth from
    /// picking whichever it read first.
    pub(crate) fn previewed_source(&self, mode: crate::winstate::ViewMode) -> String {
        use crate::winstate::ViewMode;
        match mode {
            ViewMode::Split => self.editor_text(),
            ViewMode::Preview | ViewMode::Edit => self.source().clone(),
        }
    }

    /// The CLEANED Markdown the preview's maps are keyed to for `mode` — the text the
    /// renderer actually walked, with tabs normalised and CriticMarkup lifted out.
    ///
    /// **Every offset a render hands back is in THIS space**, fold keys included, and
    /// a consumer comparing one against the raw source is comparing two different
    /// coordinate systems (F-SEC-209). `foldreveal` did: on a document with an
    /// annotation ABOVE a disclosure the two disagree, its key lookup found no span,
    /// and its diverged-key fallback FLIPPED the fold — closing a block the reader had
    /// just asked to see, which is the exact inversion of what a reveal is for. With
    /// the annotation below the block the offsets agree and the defect is invisible.
    ///
    /// Named beside [`Self::previewed_source`] for the reason that one exists: the
    /// derivation is three calls deep and a fourth consumer would be free to get one of
    /// them wrong.
    pub(crate) fn previewed_cleaned(&self, mode: crate::winstate::ViewMode) -> String {
        cleaned_of(&self.previewed_source(mode))
    }

    /// True when the editor differs from the saved baseline (unsaved changes).
    /// Make `text` — just read from, or just written to, the tab's file — its clean
    /// baseline. Retires a recovery basis with it: the file and the baseline agree again,
    /// so the ordinary guard comparison is the whole truth.
    pub(crate) fn adopt_baseline(&self, text: String) {
        self.baseline.adopt(text);
        self.recovered_basis.replace(None);
        self.never_on_disk.set(false);
    }

    /// The text this tab was last loaded or saved with.
    pub(crate) fn saved_baseline(&self) -> std::cell::Ref<'_, String> {
        self.baseline.text()
    }

    /// Whether the editor holds anything but the saved baseline. Cheap to ask, however
    /// large the document and however often: see `winstate::baseline`.
    pub(crate) fn is_dirty(&self) -> bool {
        self.baseline.differs_from(&self.editor_buf)
    }

    /// Whether closing this tab must prompt the user first, exactly as a dirty
    /// tab does (TDD 15.22). True when the buffer has unsaved edits OR the
    /// backing file was deleted or truncated out from under the document
    /// (`backing_loss`): in the latter case the buffer holds the document's only
    /// remaining copy — closing without a Save would lose it — so it is guarded like
    /// unsaved work even though it is byte-for-byte "clean" against its baseline.
    /// The crash-recovery snapshot keys off the same answer (TDD 22.18).
    pub(crate) fn needs_close_prompt(&self) -> bool {
        self.is_dirty() || self.backing_loss.get().is_some()
    }

    /// Whether a save that waited may still write this tab: it is open, no close of it
    /// is under way, and its text has not been discarded (TDD 4.12a).
    pub(crate) fn may_still_be_saved(&self) -> bool {
        !self.is_closing.get() && !self.text_is_discarded() && super::tab_by_id(self.id).is_some()
    }

    /// Whether to keep a crash-recovery copy: closing would prompt, and the reader has not
    /// already answered that prompt with Discard.
    pub(crate) fn wants_recovery_copy(&self) -> bool {
        self.awaits_an_answer()
    }

    /// Whether closing has to ask about this tab: it holds what would be lost, and the
    /// reader has not given that up. The one rule for every close, so that a question is
    /// put exactly where there is one (TDD 7.4, 32.15).
    pub(crate) fn awaits_an_answer(&self) -> bool {
        self.needs_close_prompt() && !self.text_is_discarded()
    }

    /// Record that the reader discarded the text as it stands.
    pub(crate) fn discard_text(&self) {
        self.discarded_at.set(Some(self.text_generation.get()));
    }

    /// Whether the text is one the reader discarded and has not edited since.
    pub(crate) fn text_is_discarded(&self) -> bool {
        self.discarded_at.get() == Some(self.text_generation.get())
    }

    /// Withdraw a Discard: the close was called off, the tab left the closing window, or
    /// the reader asked for a save. `true` where there was one.
    pub(crate) fn revoke_discard(&self) -> bool {
        self.discarded_at.take().is_some()
    }

    pub(crate) fn has_path(&self) -> bool {
        self.path.borrow().is_some()
    }

    /// The loaded document's directory — the base for resolving + containment-checking
    /// image `src` paths in the preview. `None` for an untitled buffer (no local
    /// images resolve). See `links::resolve_contained_image`.
    pub(crate) fn doc_dir(&self) -> Option<PathBuf> {
        self.path
            .borrow()
            .as_ref()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
    }
}
