//! Window-level chrome: the widgets and state shared across every tab in a window.

use super::{FmtInsertKind, FocusedPane, InfoToast, StatusStack};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

/// Window-level chrome: widgets and state shared across every tab in a window,
/// refreshed to reflect the *active* tab on every tab switch (the `switch-page`
/// handler) the same way they are already refreshed today on
/// every view-mode change. See the module doc for why [`TabState`](super::TabState)
/// holds a back-reference to this instead of every call site doing a second lookup.
pub(crate) struct WindowChrome {
    /// This window's toolbar row. Held because the toolbar layout is APP-WIDE
    /// (`window::toolbarchrome`): a change made in any window has to reach every
    /// other window's bar, and this is how the app action finds them. Nothing else
    /// reads it — the whole-bar `:visible` is the app action's to set (invariant
    /// I1), never a per-window decision.
    pub(crate) toolbar: crate::widgets::wrapbox::ToolbarWrapBox,
    /// The toolbar sections' item lists, in canonical
    /// [`crate::app::TBTN_SECTION_IDS`] order (invariant I7). A section is a LIST of
    /// individually-wrappable pack items rather than one container — that is what
    /// lets the toolbar wrap per button (`window::toolbar`) — so hiding a section
    /// means hiding every widget in its list, its leading separator included
    /// (invariant I2). Held for the same app-wide reason as
    /// [`toolbar`](Self::toolbar).
    pub(crate) toolbar_sections: [Vec<gtk::Widget>; crate::app::TBTN_SECTION_COUNT],
    /// The outline sidebar's scroller (the first section of the sidebar `GtkPaned`).
    /// Its inner
    /// child (the heading tree / "No headings" placeholder) is rebuilt whenever
    /// the document changes; the scroller itself persists and is hidden/shown by
    /// the `win.outline` toggle. The whole sidebar box (header + this scroller)
    /// that toggle actually hides/shows is captured directly by
    /// `window::viewactions::register_outline_actions` (not held here) — the
    /// toggle is wired before `WindowChrome` exists.
    pub(crate) outline_scroller: gtk::ScrolledWindow,
    /// The annotations viewer's scroller (the second sidebar section). Its inner
    /// child (the annotation list / "No annotations" placeholder) is rebuilt whenever
    /// the document changes by `refresh_annotations`; the scroller itself persists.
    /// The section box it lives in — whose `:visible` the `win.annotations` toggle
    /// drives — is `Chrome::annotations_section`, reached via
    /// `reconcile_sidebar_visibility`, not held here (mirroring `outline_scroller`).
    pub(crate) annotations_scroller: gtk::ScrolledWindow,
    /// Floating conflict notification (shown when the file changes on disk while
    /// the buffer is dirty); its visibility is toggled, never re-created.
    pub(crate) conflict_toast: gtk::Box,
    /// The crash-recovery prompt ("Recovered unsaved changes from …" · Keep · Discard
    /// recovery), hidden until a recovery happens. Window-shared like the conflict
    /// prompt, and re-synced from the active tab's own `recovered_at` on every tab
    /// switch, because the state it reports is per document.
    pub(crate) recovery_toast: gtk::Box,
    /// The recovery prompt's label, retargeted per notice so it can name the time the
    /// recovered content was captured.
    pub(crate) recovery_toast_label: gtk::Label,
    /// The backing-loss prompt ("File was truncated. This window has the only known copy."
    /// · Save · Dismiss), hidden until a document's file is truncated or deleted out
    /// from under it. Window-shared and re-synced from the active tab's own
    /// `backing_loss` on every tab switch, like the two prompts above.
    pub(crate) backing_loss_toast: gtk::Box,
    /// The backing-loss prompt's label, retargeted per loss so it can name which of the
    /// two happened.
    pub(crate) backing_loss_toast_label: gtk::Label,
    /// The one transient informational toast, retargeted per notice and shown
    /// briefly after a *clean* reload from disk (TDD §5.4) or a successful save,
    /// then auto-dismissed. See [`InfoToast`] for why the notices share a single
    /// widget rather than getting one each.
    pub(crate) info_toast: InfoToast,
    /// The notice about updates. About the application rather than a document, so nothing
    /// re-derives it on a tab switch; it keeps clear of the toasts above by itself.
    pub(crate) update_toast: crate::window::UpdateToast,
    /// Whether this window's documents are being asked about, by its own close or by a
    /// departure (`window::departure`).
    pub(crate) asking_to_close: std::rc::Rc<std::cell::Cell<bool>>,
    /// The tabs discarded in answer to those questions while the window is still open, for
    /// whatever calls the close off to take back.
    pub(crate) discarded_in_close: std::rc::Rc<std::cell::RefCell<Vec<super::TabId>>>,
    /// The offer to open the file the window's last export wrote. About a file rather than
    /// the active document, so a tab switch leaves it too; it gives way to the document
    /// prompts and `info_toast` by itself, and `update_toast` gives way to it.
    pub(crate) export_toast: crate::window::ExportToast,
    /// The footer status bar's message stack (unsaved indicator + transient notices).
    pub(crate) status: RefCell<StatusStack>,
    /// The footer status bar's widgets — the message area [`status`](Self::status)
    /// drives, the export progress bar and Cancel, and the indicators (TDD 16.10).
    /// Indicators are separate widgets rather than `StatusStack` entries because the
    /// stack shows only its single latest entry; `window::statusbar` owns one refresh
    /// choke point per indicator.
    pub(crate) statusbar: crate::window::StatusBar,
    /// The annotations viewer's heading label, which counts the annotations
    /// (TDD 20.22); set by `refresh_annotations`.
    pub(crate) annotations_title: gtk::Label,
    /// The two panes' filter bars (search toggle, bar and box), window chrome shared by
    /// every tab; what each shows is re-synced from the active tab's own filter
    /// (`window::sidebarfilter`).
    pub(crate) outline_filter: crate::window::FilterBar,
    pub(crate) annotations_filter: crate::window::FilterBar,
    /// Debounce for recounting the active document's words and line endings after an
    /// edit (TDD 16.11).
    pub(crate) text_stats_timer: RefCell<Option<gtk::glib::SourceId>>,
    /// The words in the current selection, and which tab it belongs to.
    pub(crate) selection_count: Cell<Option<(super::TabId, super::statusbar::TextCount)>>,
    /// The PDF export running in this window, if any, and the tab whose document it draws:
    /// what disables `win.export`, and what a close of that tab or of the window cancels
    /// and waits for (Deferred-operation CAM row 8).
    pub(crate) export_op: RefCell<Option<(super::TabId, gtk::PrintOperation)>>,
    /// Work deferred until the running export has stopped — a window or tab close that
    /// arrived during it. Run from an idle once the export returns, outside its stack.
    #[allow(clippy::type_complexity)] // a plain list of deferred closures
    pub(crate) after_export: RefCell<Vec<Box<dyn FnOnce()>>>,
    /// The find bar's revealer (shared chrome). Read-only from most call
    /// sites — used to check whether the bar is currently open (QA round-1
    /// M2: `window/tabs/`'s tab-switch handler needs this to know whether
    /// to re-sync highlighting/match-count for the newly active tab).
    pub(crate) find_bar_revealer: gtk::Revealer,
    /// Search-text entry inside the find bar (shared chrome — rebound to the
    /// active tab's search context on tab switch in Phase 2).
    pub(crate) find_entry: gtk::SearchEntry,
    /// Match-count label ("3 of 17"); hidden when the search string is empty.
    pub(crate) match_count_label: gtk::Label,
    /// The find bar's replace row (shared chrome widget; its VISIBILITY is
    /// per-tab state — `TabState.find_replace_mode` — restored here on tab
    /// switch by `window/tabs/`'s `on_active_tab_changed`, since it isn't
    /// itself part of any `win.*` action's state).
    pub(crate) replace_row: crate::widgets::wrapbox::ToolbarWrapBox,
    /// The replacement field. Held here rather than re-discovered from
    /// [`replace_row`](Self::replace_row)'s children: the find bar's history drop-down
    /// writes into it, and a tree walk for a widget the producer already built is
    /// ScrAP-10's shape.
    pub(crate) replace_entry: gtk::Entry,
    /// The find field's recent-searches drop-down, and the replacement field's. Their
    /// menus are built on demand from the ACTIVE tab's own history, so nothing about
    /// them needs resyncing on a tab switch except their sensitivity.
    pub(crate) find_history_btn: gtk::MenuButton,
    pub(crate) replace_history_btn: gtk::MenuButton,
    /// The Insert Link / Insert Image format buttons (toolbar + caret overlay) whose
    /// tooltip flips to "Edit …" when the editor selection is exactly that markup.
    pub(crate) fmt_edit_btns: Vec<(FmtInsertKind, gtk::Button)>,
    /// The Reading Theme toolbar picker (`GtkMenuButton`). Stored per window so its
    /// LABEL can be refreshed to the active theme's name and its SENSITIVITY toggled
    /// with the active tab's mode — disabled in edit-only mode (no preview to theme).
    /// Both go through `window::refresh_theme_button`. The theme itself is app-wide;
    /// only these two presentational facts are per-window.
    pub(crate) theme_btn: gtk::MenuButton,
    /// The open-documents combo box (`GtkMenuButton`, in the toolbar's view
    /// section). Its popup is bound to [`documents_menu`](Self::documents_menu) —
    /// the SAME model the menubar's View ▸ Documents submenu observes, so the two
    /// surfaces share one item list and one `win.select-tab` radio and cannot
    /// diverge. Stored per window so its LABEL can be refreshed to the active
    /// document's name (the only per-window presentational fact; the switch itself
    /// is driven by the shared action). Refreshed via `refresh_documents_button`
    /// (in `window/tabs/documents.rs`) on every tab open/close/move/rename (through
    /// the `documents_menu` rebuild) and on every tab switch.
    pub(crate) documents_btn: gtk::MenuButton,
    /// The Stage-2 caret/selection formatting overlay: ONE in-window
    /// [`FloatingCard`](crate::widgets::floating_card::FloatingCard) per window
    /// (GTK4Rs/AP-106), re-attached over the active tab's editor
    /// on every tab switch (`window/tabs/retarget_format_overlay`) rather than
    /// built once per tab. Built once at window creation (`editbar::build_format_overlay`),
    /// so its heading `GtkMenuButton` materialises its menu-model exactly once ever
    /// (O(1)) — the source-level cure for GTK4Rs/AP-106's N×6 accelerator-label
    /// font-resolution freeze, which per-tab overlays could only *amortise* via lazy
    /// parenting. The window tears it down on destroy.
    pub(crate) format_overlay: crate::widgets::floating_card::FloatingCard,
    /// Replaceable coalescing timer for the overlay's show/reposition (mark-set is
    /// chatty during a drag-select, so updates are debounced ~40 ms). Window-scoped
    /// alongside its single [`format_overlay`](Self::format_overlay).
    pub(crate) format_overlay_timer: RefCell<Option<gtk::glib::SourceId>>,
    /// The single caret overlay's Insert Link/Image buttons (the overlay's own copy,
    /// as opposed to the toolbar's [`fmt_edit_btns`](Self::fmt_edit_btns)) —
    /// relabeled Insert↔Edit alongside them. Window-scoped since Phase-2's per-tab
    /// overlay was folded to one-per-window (GTK4Rs/AP-106).
    pub(crate) overlay_edit_btns: Vec<(FmtInsertKind, gtk::Button)>,
    /// Last edit-kind painted onto the format surfaces (toolbar + the single caret
    /// overlay) — the dedup cache for the chatty mark-set relabel path. Window-scoped
    /// (GTK4Rs/AP-106): both button sets are now window-level, so the cache is too; a tab
    /// switch forces a repaint (`editbar::resync_format_edit_surfaces`) because the
    /// cache reflects whichever tab last painted the shared surfaces.
    pub(crate) fmt_edit_state: Cell<Option<FmtInsertKind>>,
    /// Which split pane last held focus — see [`FocusedPane`]. Window-scoped (focus
    /// is a window property); reset to `Editor` on every mode/tab switch and updated
    /// by the editor-focus gate as the user moves between panes.
    pub(crate) focused_pane: Cell<FocusedPane>,
    /// The editor-focus gate's last REAL decision — open when focus last entered an editor,
    /// closed when it last entered some other real area; a sticky surface (the menu bar, the
    /// find bar) never writes it. A tab switch forces the gate shut for a tab that shows no
    /// editor, so the open state would otherwise be lost across a round trip through one
    /// while the focus sits on a sticky surface; this is what that round trip reads back
    /// (`editbar::restore_remembered_gate`). Window-scoped like the gate itself.
    pub(crate) editor_gate_remembered: Cell<bool>,
    /// The link the user right-clicked ON, for the lifetime of one context-menu
    /// popover — set before the menu is built, cleared when it closes
    /// (`window::copylink`).
    ///
    /// It exists because the pointer knows something no window state does: *which*
    /// link, out of the several a rendered page shows, the reader means. Copy Link
    /// Location's other surfaces (menu bar, toolbar) have no pointer and take the
    /// caret's link instead — so this is not a second gate, it is the extra input
    /// the one gate consults, which keeps the single-`GAction` rule intact (the
    /// context-menu row still just reads `is_enabled()`, POLICY / ScrAP-9).
    ///
    /// Window-scoped rather than per-view because both panes' menus feed the one
    /// window action, and at most one context menu is open at a time.
    pub(crate) ctx_link: RefCell<Option<String>>,
    /// Current preview zoom factor (e.g. 1.0 = 100%, 1.5 = 150%). Initialised
    /// from the session; written back on window close. Stepped on the discrete
    /// ladder [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0] by the
    /// win.zoom-in / win.zoom-out / win.zoom-reset actions.
    ///
    /// Scoped to the **window**, not the tab (operator decision):
    /// zoom is an accessibility accommodation and should not vary as the user
    /// switches documents in the same window.
    pub(crate) zoom_level: Cell<f64>,
    /// Where this window's sidebar divider sits, as the fraction of the sidebar's
    /// height given to the outline (TDD 20.21) — the value `read_window_chrome`
    /// persists and `inherit_from` hands to a new window.
    ///
    /// Cached here rather than read off the `GtkPaned` at save time, because the
    /// paned cannot answer at the one moment that matters: a window closed with
    /// both sidebar sections hidden has a zero-height sidebar, and the reading
    /// would be meaningless exactly when it is being written down for good. The
    /// cache is refreshed from the paned's own `notify::position` whenever the
    /// reading IS meaningful, so it holds the last value the reader actually chose
    /// (`session::sidebar_split_fraction` owns the "is it meaningful" test).
    pub(crate) sidebar_split: Cell<f64>,
    /// Per-window CSS provider that holds this window's single zoom rule,
    /// `.scrib-win-<id> textview.scrib-preview { font-size: Xem; }` (built by
    /// `window::zoom::zoom_css_rule`). Added to the shared display once at window
    /// creation; updated in-place on each zoom change (CssProvider re-evaluates on
    /// load_from_data, so no remove/re-add cycle is needed); removed from the
    /// display on window destroy. **The `.scrib-win-<id>` scope is load-bearing:**
    /// the provider is process-global (on the display), so a bare
    /// `textview.scrib-preview` selector would collide across windows at equal
    /// priority — most-recently-loaded wins — and one window would dictate the
    /// font-size of EVERY window's preview (GTK4Rs/AP-77). A preview moved to another
    /// window re-matches by tree position, so cross-window tab moves need no
    /// reparenting.
    pub(crate) zoom_css_provider: gtk::CssProvider,
    /// The tab strip + body stack wrapping every tab's `content_box` as a page
    /// (widgets/tab — replaced the `GtkNotebook`-based strip; see
    /// `widgets/tab`'s module doc). Always shown, regardless of tab
    /// count (TDD 15.7). Its active-tab-changed callback
    /// is wired at window creation (`window/tabs/`, `wire_tab_switch_page`).
    pub(crate) tabs: crate::window::TabView,
    /// This window's OWN `View ▸ Documents` submenu model (one item per open
    /// tab, `win.select-tab::<id>`). Rebuilt — `remove_all` + re-append in
    /// visual strip order — by `window/tabs/refresh_documents_menu` on every
    /// tab open/new/close/move/reorder/rename. It is per-window because a
    /// GMenuModel carries CONTENT (labels + item count), and content cannot vary
    /// per window when the model is shared: the app-level `set_menubar` model is
    /// observed identically by every window's menubar, so each window builds its
    /// own `GtkPopoverMenuBar::from_model` (see `app::build_menubar` and
    /// GTK4Rs/AP-76). Action STATE (enabled/checked) is still per-window for
    /// free via `win.*` scoping — only content had to be split out.
    pub(crate) documents_menu: gtk::gio::Menu,
    /// This window's OWN `Format ▸` insert section (Link = index 0, Image = 1,
    /// Table = 2). Its Link/Image items are relabeled Insert↔Edit to follow THIS
    /// window's editor selection (`app::update_format_menu_labels`). Per-window
    /// for the same reason as [`documents_menu`](Self::documents_menu) — and this
    /// also fixes the pre-migration shared-model compromise where the relabel
    /// tracked only the focused window and leaked into every other menubar.
    pub(crate) format_insert_menu: gtk::gio::Menu,
    /// This window's self-built `GtkPopoverMenuBar` (GTK4Rs/AP-76). Retained
    /// only so the nested-submenu-action choke point's stray-popover dismissal
    /// (`window::actions::dismiss_stray_menubar_popovers`, invoked solely through
    /// the `nested_submenu_action*` constructors — GTK4Rs/AP-108)
    /// can reach it: after a nested-submenu item is activated, GTK 4.6.x's
    /// `item_enter_cb` hover-switch can leave a *sibling* top-level menu popped
    /// open (always "Edit"), and the bar clears its open menu through exactly one
    /// channel — a top-level popover's `unmap`. The workaround walks these item
    /// popovers on idle and `popdown()`s any still mapped (a latent
    /// GtkPopoverMenuBar behaviour, not our code).
    ///
    /// `None` on macOS: the menus are rendered as a native `NSMenu` (see
    /// `platform::mac::menubar`) and there is no in-window bar at all, so
    /// the workaround above has nothing to walk and correctly does nothing.
    pub(crate) menubar: Option<gtk::PopoverMenuBar>,
    /// This window's whole menu model — the File/Edit/Format/View/Help submenus the
    /// in-window bar renders. Held for the memory gate's check that windows share their
    /// File/Edit/Help submenus (`memgate::window`), so only that build has it.
    #[cfg(all(test, feature = "memory-gates"))]
    pub(crate) menu_model: gtk::gio::Menu,
    /// Last edit-kind applied to [`format_insert_menu`](Self::format_insert_menu),
    /// to skip redundant remove/insert churn (was a process-global thread-local
    /// before the per-window menubar migration).
    ///
    /// **"What the menu currently SHOWS", not "what was last requested"** — the two
    /// diverge now that the mutation is deferred, and conflating them is how a
    /// there-and-back toggle inside one main-loop turn leaves the menu displaying the
    /// wrong label while this field claims otherwise. The requested value lives in
    /// [`format_menu_pending`](Self::format_menu_pending); this one is written only by
    /// the idle that actually performs the remove/insert.
    pub(crate) format_menu_kind: Cell<Option<FmtInsertKind>>,
    /// The edit-kind most recently REQUESTED for
    /// [`format_insert_menu`](Self::format_insert_menu), awaiting the coalesced idle.
    ///
    /// Separate from [`format_menu_kind`](Self::format_menu_kind) so the last request in
    /// a turn wins and a request that returns to the displayed value costs no mutation
    /// at all. Reading the LATEST value here is correct precisely because the menu must
    /// end up matching the final state — the opposite of GTK4Rs/AP-185's "defer the
    /// captured value", because the subject is a state to converge on rather than an
    /// event to replay.
    pub(crate) format_menu_pending: Cell<Option<FmtInsertKind>>,
    /// Coalescing guard for [`format_insert_menu`](Self::format_insert_menu) relabels,
    /// the exact twin of
    /// [`documents_refresh_scheduled`](Self::documents_refresh_scheduled) below and for
    /// the same reason.
    ///
    /// It did not exist until 2026-08-21, and its absence was the defect: the sibling
    /// submenu of the SAME live-bound `GtkPopoverMenuBar` model was mutated straight
    /// from three signal handlers — the `win.format` action's `notify::enabled`, the
    /// window's `notify::is-active`, and the editor buffer's `mark-set`. The first of
    /// those is the sharp one: `win.format`'s enabled state flips precisely when focus
    /// moves INTO a menu popover, which is the mid-activation window GTK4Rs/AP-76 is
    /// about. Either that rule is real and this site had to obey it, or the Documents
    /// idle machinery beside it was unnecessary; both could not be true.
    pub(crate) format_menu_refresh_scheduled: Cell<bool>,
    /// This window's own Edit ▸ Select All section; its last item is Focus Here, whose
    /// label says which pane it leads to (TDD 9.41).
    pub(crate) focus_here_menu: gtk::gio::Menu,
    /// The label [`focus_here_menu`](Self::focus_here_menu) SHOWS — written only by the
    /// idle that relabels it, as [`format_menu_kind`](Self::format_menu_kind) is.
    pub(crate) focus_menu_label: Cell<&'static str>,
    /// The label most recently REQUESTED, awaiting that idle.
    pub(crate) focus_menu_pending: Cell<&'static str>,
    /// Coalescing guard for the relabel, the twin of
    /// [`format_menu_refresh_scheduled`](Self::format_menu_refresh_scheduled).
    pub(crate) focus_menu_refresh_scheduled: Cell<bool>,
    /// Coalescing guard for [`documents_menu`](Self::documents_menu) rebuilds:
    /// set true when a rebuild is scheduled, cleared when the single
    /// `glib::idle_add_local` fires. Mutating a GMenu bound to a realized (and
    /// possibly OPEN) menubar is synchronous and UNSAFE from inside a menu
    /// item's own activation — GTK frees the `GtkModelButton` mid-`clicked`
    /// (gtkmenusectionbox.c refs only the popover), our prior UAF class. So every
    /// data-change event only marks this flag and defers the actual mutation to
    /// idle (out of any signal dispatch); see GTK4Rs/AP-76.
    pub(crate) documents_refresh_scheduled: Cell<bool>,
    /// The drag this window's tab strip has in flight, held weakly: `Some` with a live
    /// referent from `drag-begin` until the drag is over on every layer, which is not
    /// `drag-end` — on Win32 a cancelled drag ends before `DoDragDrop` has returned, and
    /// the window that owns the drag's capture must outlive that return (TDD 7.7).
    /// `window::tabs::dnd::track_tab_drag` names the event that ends it on each path.
    pub(crate) tab_drag: RefCell<Option<gtk::glib::WeakRef<gtk::gdk::Drag>>>,
    /// The window lost its last tab while its own drag was still in flight, so it is
    /// left open but insensitive until the drag lets go (TDD 7.7). A tab arriving in the
    /// meantime clears it and gives the window back.
    pub(crate) retiring: Cell<bool>,
    /// The status entries of the *acknowledgement* notices ("File saved", "File
    /// reloaded") still outstanding, so a condition that is true NOW — a conflict
    /// prompt, a backing loss — can retract them: they report something already
    /// done, and left standing they sit over the persistent line that reports what is
    /// wrong with the file.
    pub(crate) info_notices: RefCell<Vec<super::StatusCtx>>,
    /// The status entry of every timed notice still up, those acknowledgements among
    /// them, for a switch to a tab whose own report none of them may cover.
    pub(crate) timed_notices: RefCell<Vec<super::StatusCtx>>,
}

impl WindowChrome {
    /// Push a transient status notice on this window's footer stack and retract it
    /// after `duration` — **from the stack that issued it**, whatever has happened
    /// to the tab that raised it in the meantime.
    ///
    /// The one route for a timed notice, and the reason it takes `&Rc<Self>`: the
    /// retraction closure captures a weak reference to *this chrome*, so the handle
    /// and its stack travel together and cannot disagree. The shape it replaces
    /// re-resolved the stack at fire time through the raising tab
    /// (`tab.chrome()` / `state(window)`), which reads the tab's **current** window —
    /// so a tab dragged to another window inside the notice's few-second lifetime
    /// popped the origin's handle out of the destination's stack, matched nothing,
    /// and stranded the notice in the origin window permanently. Silently: nothing
    /// in a `pop` that matches no entry is an error (see
    /// [`StatusStack::pop`](super::StatusStack::pop), which now at least says so).
    /// That is `CAM.md`'s Status-notice matrix, column C — and the *tab* being
    /// closed rather than moved (column B) stranded it the same way, because a
    /// dropped `TabState` upgrades to nothing and the pop simply never ran.
    ///
    /// Weak, not strong: a fired-and-forgotten strong reference would hold a closed
    /// window's whole chrome (and its widget tree) alive for the notice's remaining
    /// seconds. When the window is gone there is no stack left to retract from and
    /// nothing to do, which is exactly what a failed upgrade expresses.
    ///
    /// A condition that can end before its notice's time is up is not a timed notice: it
    /// belongs in the persistent base line, as a lost file does (TDD 16.16).
    pub(crate) fn push_timed_notice(self: &Rc<Self>, msg: &str, duration: Duration) {
        let ctx = self.status.borrow_mut().push(msg);
        self.retract_after(ctx, duration);
    }

    fn retract_after(self: &Rc<Self>, ctx: super::StatusCtx, duration: Duration) {
        self.timed_notices.borrow_mut().push(ctx);
        let chrome = Rc::downgrade(self);
        gtk::glib::timeout_add_local_once(duration, move || {
            if let Some(chrome) = chrome.upgrade() {
                chrome.status.borrow_mut().pop(ctx);
                chrome.info_notices.borrow_mut().retain(|c| *c != ctx);
                chrome.timed_notices.borrow_mut().retain(|c| *c != ctx);
            }
        });
    }

    /// [`push_timed_notice`](Self::push_timed_notice) for an acknowledgement that a
    /// condition raised afterwards supersedes: its entry is remembered so
    /// [`retract_info_notices`](Self::retract_info_notices) can take it down early.
    pub(crate) fn push_info_notice(self: &Rc<Self>, msg: &str, duration: Duration) {
        let ctx = self.status.borrow_mut().push(msg);
        self.retract_after(ctx, duration);
        self.info_notices.borrow_mut().push(ctx);
    }

    /// [`push_info_notice`](Self::push_info_notice) for something every other message
    /// matters more than: it goes beneath the notices already up, so it is seen only if
    /// they have gone before its own time is up.
    pub(crate) fn push_quiet_notice(self: &Rc<Self>, msg: &str, duration: Duration) {
        let ctx = self.status.borrow_mut().push_beneath(msg);
        self.retract_after(ctx, duration);
        self.info_notices.borrow_mut().push(ctx);
    }

    /// Take down every outstanding acknowledgement (its status entry and the info
    /// toast) because something more important is now true of the document: a
    /// conflict prompt or a backing loss. The timed pop that follows finds nothing and
    /// does nothing, which `StatusStack::pop` treats as the expected race.
    pub(crate) fn retract_info_notices(&self) {
        self.info_toast.hide();
        let ctxs: Vec<_> = self.info_notices.borrow_mut().drain(..).collect();
        let mut status = self.status.borrow_mut();
        for ctx in ctxs {
            status.pop(ctx);
        }
    }

    /// Take down every timed notice, because the tab being switched to has something to
    /// report that none of them may cover (TDD 16.16).
    pub(crate) fn retract_timed_notices(&self) {
        self.retract_info_notices();
        let ctxs: Vec<_> = self.timed_notices.borrow_mut().drain(..).collect();
        let mut status = self.status.borrow_mut();
        for ctx in ctxs {
            status.pop(ctx);
        }
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod tests {
    use super::WindowChrome;
    use crate::window::new_window;
    use crate::winstate::{chrome, rehome_tab, state};
    use gtk::gio::ApplicationFlags;
    use gtk::prelude::*;
    use std::rc::Rc;
    use std::time::Duration;

    /// Long enough that the notice is provably still up when the tab is moved,
    /// short enough that the pump below is not a wall-clock cost.
    const TEST_NOTICE_TIME: Duration = Duration::from_millis(30);

    fn make_app(name: &str) -> gtk::Application {
        let app = gtk::Application::new(Some(name), ApplicationFlags::NON_UNIQUE);
        app.register(gtk::gio::Cancellable::NONE)
            .expect("register before building a window");
        app
    }

    /// Pump the main loop until `done` or a 2s bound elapses; reports whether it
    /// converged. `crate::testpump::until_or_for` under `Clock::Frame` (M31) —
    /// the notice below is retracted by a real `glib::timeout_add` timer, which needs
    /// actual wall-clock time to fire the same way a frame-clock animation does; `2_000
    /// * 1ms` matches this function's old ceiling.
    fn pump_until(done: impl FnMut() -> bool) -> bool {
        crate::testpump::until_or_for(
            crate::testpump::Clock::Frame,
            Duration::from_millis(2_000),
            done,
        )
    }

    /// TDD 16.8 — a timed notice is retracted from the window that showed it,
    /// even when the tab that raised it has moved to another window inside the
    /// notice's lifetime.
    ///
    /// The failure this guards is silent by construction: a handle popped against
    /// the destination's stack matches nothing there and leaves the origin's
    /// footer line up permanently, with no error, no warning and no log line —
    /// `CAM.md`'s Status-notice matrix, column C.
    #[gtktest::test]
    fn a_timed_notice_is_retracted_from_the_window_that_showed_it_after_a_tab_move() {
        let app = make_app("com.extollit.scribobulate.integrationtest.chrome.timednotice");
        let origin = new_window(&app, "origin", "# Origin\n", None);
        let destination = new_window(&app, "destination", "# Destination\n", None);
        let origin_chrome = chrome(&origin).expect("origin chrome registered");
        let destination_chrome = chrome(&destination).expect("destination chrome registered");
        let tab = state(&origin).expect("the origin window has a tab");

        origin_chrome.push_timed_notice("notice", TEST_NOTICE_TIME);
        assert!(
            !origin_chrome.status.borrow().is_empty(),
            "sanity: the notice is showing in the window that raised it"
        );

        // The move, exactly as `window/tabs` performs it: re-home the tab's chrome
        // back-reference, then repoint the registry.
        tab.set_chrome(Rc::clone(&destination_chrome));
        rehome_tab(&destination, tab.id);

        assert!(
            pump_until(|| origin_chrome.status.borrow().is_empty()),
            "the notice must be retracted from the origin window, not stranded there \
             because the tab it was raised for now lives somewhere else"
        );
        assert!(
            destination_chrome.status.borrow().is_empty(),
            "and it must never have been pushed onto the destination's stack"
        );

        // Positive control (GEP-12): the shape this replaced — re-resolving the
        // stack through the tab at fire time — is proven to strand the notice, so
        // the assertions above cannot be passing vacuously.
        let stranded = origin_chrome.status.borrow_mut().push("stranded");
        tab.chrome().status.borrow_mut().pop(stranded);
        assert!(
            !origin_chrome.status.borrow().is_empty(),
            "control: popping the origin's handle out of the tab's CURRENT stack \
             leaves the origin's notice up — the defect being fixed"
        );

        origin.destroy();
        destination.destroy();
    }

    /// The same contract for the other way a tab stops being a usable route to
    /// the stack: it is closed while the notice is still up. The retraction must
    /// still happen, because the notice belongs to the window, not the tab.
    #[gtktest::test]
    fn a_timed_notice_is_retracted_even_if_the_tab_that_raised_it_is_gone() {
        let app = make_app("com.extollit.scribobulate.integrationtest.chrome.tabclosed");
        let window = new_window(&app, "w", "# W\n", None);
        let window_chrome: Rc<WindowChrome> = chrome(&window).expect("chrome registered");
        let tab = state(&window).expect("the window has a tab");

        window_chrome.push_timed_notice("notice", TEST_NOTICE_TIME);
        crate::winstate::remove_tab(&window, tab.id);
        drop(tab);

        assert!(
            pump_until(|| window_chrome.status.borrow().is_empty()),
            "a notice outlives the tab that raised it and must still come down"
        );

        window.destroy();
    }
}
