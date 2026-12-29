//! The right-click context menu attached to the preview/editor text views.

use super::*;
use crate::saferizer::{menu_click, MenuPoint};
use std::time::Instant;
/// Dismiss the per-invocation context popover from inside a child button's `clicked`
/// handler — but DEFERRED to a one-shot idle. The popover is `set_parent`/`popup`'d
/// per right-click and `unparent`s itself on `closed`; calling `popdown()` (→ `closed`
/// → `unparent`) synchronously inside the button's click tears the popover subtree down
/// while the pointer press→release dispatch is still in flight, so GTK then (a) finishes
/// "active"-state accounting on the now-unparented button → `Broken accounting of active
/// state for widget (GtkPopover)`, and (b) drops its still-held event/crossing refs on
/// finalized widgets → `g_object_unref: G_IS_OBJECT` (one per node). Running the popdown
/// on idle moves the whole teardown out of the dispatch. (GTK4Rs/AP-30;
/// researcher-verified, gtk-4-6.)
///
/// At `HIGH_IDLE`, not the default idle priority: the pop-down must run BEFORE any work
/// the row's command deferred to an idle of its own. A row bound by action name has
/// already activated its action when this handler runs (`clicked` is `RUN_FIRST`, and
/// the button's class handler is what activates it), so an action that defers to a
/// default idle — `win.annotate` raises its card that way — is queued AHEAD of a
/// same-priority pop-down. The card then took the focus first and the menu's pop-down
/// handed it back to the pane, which dismissed the card: the context menu's Annotate
/// closed the menu and showed nothing (TDD 17.23). A higher priority orders the two by
/// what they are rather than by which was queued first. `HIGH_IDLE` is still an idle,
/// outside the event dispatch the deferral exists to leave.
/// The document context menu's Annotate ▸ page.
const ANNOTATE_PAGE: &str = "annotate";

pub(super) fn dismiss_context_popover(po: &gtk::Popover) {
    let po = po.clone();
    gtk::glib::idle_add_local_full(glib::Priority::HIGH_IDLE, move || {
        po.popdown();
        glib::ControlFlow::Break
    });
}
/// The scaffold every right-click menu shares (the document, tab and toolbar menus): a
/// plain arrowless `GtkPopover` — the convention here, because `GtkPopoverMenu` grows a
/// spurious scrollbar on GTK 4.6 (ScrAP-9) — and one Capture/Local shortcut controller
/// serving bare-letter access keys (GTK4Rs/T-1). A menu builds its rows, registering each
/// row's access key through [`add_access_key`](Self::add_access_key), then
/// [`open`](Self::open)s it, which owns the parts the copies once disagreed on: the
/// scrolling body and the deferred release.
pub(crate) struct ContextMenu {
    pub(crate) popover: gtk::Popover,
    /// Private: every row's access key is registered through
    /// [`add_access_key`](Self::add_access_key), the one place that both reads the `_`
    /// marker and installs the shortcut. Three menus each spelled that pair out, and one
    /// of them once lost an access key silently when its label lost its marker.
    keys: gtk::ShortcutController,
}

impl ContextMenu {
    pub(crate) fn new() -> Self {
        let popover = gtk::Popover::new();
        popover.set_has_arrow(false);
        let keys = gtk::ShortcutController::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.set_scope(gtk::ShortcutScope::Local);
        Self { popover, keys }
    }

    /// Register `row`'s bare-letter access key from its `_`-marked label `marked`, live
    /// while `gate()` holds, and return the label's markup with that key underlined (a
    /// plain popover never shows mnemonics, GTK4Rs/T-1), for the caller to install.
    ///
    /// A label with no usable marker still gets its markup, and is logged: a row that
    /// reaches this has been declared to carry an access key, so losing it would
    /// otherwise show neither a warning nor a failing test. A row meant to have no key
    /// (the Change Case page's Back) does not come here.
    pub(crate) fn add_access_key(
        &self,
        row: &impl IsA<gtk::Widget>,
        marked: &str,
        gate: impl Fn() -> bool + 'static,
    ) -> String {
        let (key, markup) = crate::app::access_markup(marked);
        match key.and_then(|key| crate::app::access_shortcut(row, key, gate)) {
            Some(shortcut) => self.keys.add_shortcut(shortcut),
            None => log::warn!("context menu row {marked:?} has no usable access key"),
        }
        markup
    }

    /// Bind a key that is not a row's access key (the Change Case page's Left arrow) on
    /// the same Capture/Local controller.
    pub(crate) fn add_shortcut(&self, shortcut: gtk::Shortcut) {
        self.keys.add_shortcut(shortcut);
    }

    /// Show `body` as the menu, pointing at `at` in `parent`'s coordinates.
    /// `on_closed` is the menu's own close work; it runs before the deferred release.
    pub(crate) fn open(
        self,
        parent: &impl IsA<gtk::Widget>,
        at: MenuPoint,
        body: &impl IsA<gtk::Widget>,
        on_closed: impl Fn(&gtk::Popover) + 'static,
    ) -> gtk::Popover {
        let Self { popover, keys } = self;
        popover.set_parent(parent);
        popover.set_pointing_to(Some(&gdk::Rectangle::new(
            at.x() as i32,
            at.y() as i32,
            1,
            1,
        )));
        install_menu_body(&popover, body);
        popover.add_controller(keys);
        let witness = CloseWitness::arm(&popover, parent.as_ref());
        popover.connect_closed(move |p| {
            if let Some(witness) = &witness {
                witness.report(p);
            }
            on_closed(p);
            release_after_close(p);
        });
        popover.popup();
        popover
    }
}

/// Why a right-click menu closed, logged at debug when it does: how long after `popup()`,
/// when the popover widget mapped and when its surface did, and the last press seen on
/// the menu and on its window.
///
/// Exists for a macOS report of a menu that vanished on a click meant for one of its
/// rows. The widget maps before its surface is on screen, so both are recorded: a menu
/// closed by a press that came before its surface mapped, or that landed on the window
/// rather than on the menu, is a press the reader aimed at a menu not yet there.
///
/// Armed only when debug is enabled for this module, so a normal run gains no controller
/// and no handler: `RUST_LOG=scribobulate::window::contextmenu=debug`.
struct CloseWitness {
    opened: Instant,
    widget_mapped: Rc<Cell<Option<Instant>>>,
    surface_mapped: Rc<Cell<Option<Instant>>>,
    on_menu: Rc<RefCell<Option<Press>>>,
    on_window: Rc<RefCell<Option<Press>>>,
    window: glib::WeakRef<gtk::Widget>,
    window_observer: glib::WeakRef<gtk::EventControllerLegacy>,
}

/// One observed button press: when, which button, and the type of the widget under it.
struct Press(Instant, u32, String);

impl CloseWitness {
    fn arm(popover: &gtk::Popover, parent: &gtk::Widget) -> Option<Self> {
        if !log::log_enabled!(log::Level::Debug) {
            return None;
        }
        let widget_mapped = Rc::new(Cell::new(None));
        let surface_mapped = Rc::new(Cell::new(None));
        popover.connect_map({
            let widget_mapped = widget_mapped.clone();
            let surface_mapped = surface_mapped.clone();
            move |popover| {
                if widget_mapped.get().is_none() {
                    widget_mapped.set(Some(Instant::now()));
                }
                let Some(surface) = popover.native().and_then(|n| n.surface()) else {
                    return;
                };
                if surface.is_mapped() {
                    surface_mapped.set(Some(Instant::now()));
                    return;
                }
                let surface_mapped = surface_mapped.clone();
                surface.connect_notify_local(Some("mapped"), move |surface, _| {
                    if surface.is_mapped() && surface_mapped.get().is_none() {
                        surface_mapped.set(Some(Instant::now()));
                    }
                });
            }
        });
        // Observers only: each records and lets the event proceed. A press on the menu's
        // own surface goes to the popover, so the window's observer sees only presses
        // outside the menu. The popover's dies with it; the window's is removed on close.
        let (_, on_menu) = observe_presses(popover.upcast_ref());
        let window = parent.root().map(|root| root.upcast::<gtk::Widget>());
        let (window_observer, on_window) = match &window {
            Some(window) => observe_presses(window),
            None => (gtk::EventControllerLegacy::new(), Rc::default()),
        };
        Some(Self {
            opened: Instant::now(),
            widget_mapped,
            surface_mapped,
            on_menu,
            on_window,
            window: window.as_ref().map(|w| w.downgrade()).unwrap_or_default(),
            window_observer: window_observer.downgrade(),
        })
    }

    fn report(&self, popover: &gtk::Popover) {
        let ms = |at: Instant| at.saturating_duration_since(self.opened).as_millis();
        let mapped = |what: &str, at: Option<Instant>| match at {
            Some(at) => format!("{what} mapped at {} ms", ms(at)),
            None => format!("{what} NEVER mapped"),
        };
        let press = |place: &str, press: &Option<Press>| match press {
            Some(Press(at, button, picked)) => {
                format!(
                    "last press {place}: button {button} on {picked} at {} ms",
                    ms(*at)
                )
            }
            None => format!("no press {place}"),
        };
        let host = popover
            .parent()
            .map_or_else(|| "no host".to_owned(), |p| p.type_().name().to_owned());
        log::debug!(
            "context menu on {host} closed {} ms after popup; {}; {}; {}; {}",
            self.opened.elapsed().as_millis(),
            mapped("widget", self.widget_mapped.get()),
            mapped("surface", self.surface_mapped.get()),
            press("on the menu", &self.on_menu.borrow()),
            press("on its window", &self.on_window.borrow()),
        );
        // Removed after the emission, which a press may still be dispatching (GTK4Rs/AP-30).
        let (window, observer) = (self.window.clone(), self.window_observer.clone());
        glib::idle_add_local_once(move || {
            if let (Some(window), Some(observer)) = (window.upgrade(), observer.upgrade()) {
                window.remove_controller(&observer);
            }
        });
    }
}

/// Add a capture-phase observer to `widget` that records the last button press it sees,
/// for [`CloseWitness`].
fn observe_presses(
    widget: &gtk::Widget,
) -> (gtk::EventControllerLegacy, Rc<RefCell<Option<Press>>>) {
    let last = Rc::new(RefCell::new(None));
    let observer = gtk::EventControllerLegacy::new();
    observer.set_propagation_phase(gtk::PropagationPhase::Capture);
    observer.connect_event({
        let last = last.clone();
        move |observer, event| {
            if event.event_type() == gdk::EventType::ButtonPress {
                let button = event
                    .downcast_ref::<gdk::ButtonEvent>()
                    .map_or(0, |b| b.button());
                let picked = observer
                    .widget()
                    .and_then(|w| picked_at(&w, event))
                    .unwrap_or_else(|| "nothing".to_owned());
                *last.borrow_mut() = Some(Press(Instant::now(), button, picked));
            }
            glib::Propagation::Proceed
        }
    });
    widget.add_controller(observer.clone());
    (observer, last)
}

/// The type of the widget under `event` in `widget`'s surface, for [`CloseWitness`].
fn picked_at(widget: &gtk::Widget, event: &gdk::Event) -> Option<String> {
    let (x, y) = event.position()?;
    let (dx, dy) = widget.native()?.surface_transform();
    widget
        .pick(x - dx, y - dy, gtk::PickFlags::DEFAULT)
        .map(|w| w.type_().name().to_owned())
}

/// Unparent a closed menu later, never inside its `closed` emission. Every right-click
/// menu releases itself through this, installed by [`ContextMenu::open`] — module-private
/// so a menu cannot hand-roll its own `closed` release and get it wrong again (the
/// document and tab menus once unparented inside the emission).
///
/// `closed` is emitted from the popover's hide, and hiding the HOST hides the popover from
/// inside GTK's own unmap of it: the host's unmap walks its children, the popover's unmap
/// hides its surface, and on GDK-Win32 the surface's `mapped` notify fires synchronously
/// inside that hide (`gdk_win32_surface_hide` → `gdk_surface_set_is_mapped`; the generic
/// path queues it to an idle, which is why X11 never shows this), and the popover answers
/// it with `gtk_widget_set_visible(FALSE)` → `closed`. Unparenting there unrealizes the
/// popover — destroying the surface GDK is still hiding, and freeing the popover if the
/// host held its only reference — in the middle of both. Closing the window while the menu
/// is open is the same chain under `gtk_widget_unrealize`, which emits `unrealize` after
/// the unmap without checking again, so the popover is unrealized twice. Unparenting
/// after the emission has unwound avoids both (GTK4Rs/AP-30). The delay is the tooltip
/// drain, because unrealizing a popover the pointer has just been over is its own fault
/// (GTK4Rs/AP-117). Weak: a popover already gone with its window has nothing to release.
fn release_after_close(popover: &gtk::Popover) {
    let weak = popover.downgrade();
    glib::timeout_add_local_once(crate::widgets::TOOLTIP_HOVER_DRAIN, move || {
        if let Some(popover) = weak.upgrade() {
            if !popover.is_visible() && popover.parent().is_some() {
                popover.unparent();
            }
        }
    });
}

/// Hand the keyboard focus back to `pane`, what held it in the view the document menu
/// was opened on (the view, or a table cell in it), when the menu closes still holding
/// it (TDD 17.82).
///
/// Left alone, GTK moves the focus out of a hidden popover only after the next paint,
/// to the first of the popover's ancestors that takes it, which for this menu ends in
/// the window's first focusable widget, the toolbar's first button (GTK 4.6.9
/// `gtkwindow.c` `_gtk_window_unset_focus_and_default` and `maybe_unset_focus_and_default`,
/// unchanged at 4.24.1). Losing the pane's focus closes the editor's formatting
/// pop-up through the focus gate and sends the next key to the toolbar. MEASURED on
/// Linux 4.6.9 after Escape and after every row, and on Windows 4.24.1 after Escape.
///
/// Only while the focus is still in the menu: a row's command runs inside its click,
/// before this (the row defers the pop-down to an idle), so a command that moved the
/// focus on purpose has already moved it out and is left alone. A command that moves
/// it on a later idle (Focus Here, Annotate's card) still runs after this and wins.
/// Grabbing a visible widget here also cancels GTK's own pending move
/// (`gtk_window_root_set_focus` clears `move_focus`).
///
/// Also when the focus is on the menu bar with none of its menus open, which no command
/// of this menu does and GTK does on its own: on Linux/X11, Escape with the pointer
/// outside the menu's rows (left where the right-click was) hides the popover and, in
/// the same call, the menu bar hears a pointer ENTER at the pointer's position relative
/// to the popover (MEASURED: pointer at 410,193 on screen, enter at 123,1 on the bar,
/// before `closed`). GTK 4.6.9's menu bar focuses an item on any enter
/// (`gtkpopovermenubar.c` `item_enter_cb` → `set_active_item` → `gtk_widget_grab_focus`),
/// so "File" took the keyboard and the next arrow key walked the menu bar.
///
/// With GTK's select-on-focus off for the grab: a table cell is a selectable label,
/// and a programmatic grab on one selects all of its text (`gtk-label-select-on-focus`,
/// GTK 4.6.9 `gtklabel.c` `gtk_label_grab_focus`, GTK4Rs/AP-107), so a reader's partial
/// selection in the cell became the whole cell on Escape (MEASURED on Linux 4.6.9 and
/// macOS 4.24.1). The label keeps its selection while it loses the focus, so with the
/// setting off the grab leaves it as it was.
fn return_focus_to_pane(menu: &gtk::Popover, pane: &gtk::Widget) {
    let Some(focus) = pane.root().and_then(|r| r.focus()) else {
        return;
    };
    if (focus.is_ancestor(menu) || on_an_idle_menubar(&focus)) && pane.is_mapped() {
        super::pointergrab::without_select_on_focus(pane, || {
            pane.grab_focus();
        });
    }
}

/// Whether `focus` is in a menu bar none of whose menus is open: where GTK's hover-switch
/// leaves it, never where a reader or a command puts it while a context menu closes.
fn on_an_idle_menubar(focus: &gtk::Widget) -> bool {
    let Some(bar) = focus.ancestor(gtk::PopoverMenuBar::static_type()) else {
        return false;
    };
    let mut stack = vec![bar];
    while let Some(w) = stack.pop() {
        if w.downcast_ref::<gtk::Popover>()
            .is_some_and(|p| p.is_mapped())
        {
            return false;
        }
        let mut child = w.first_child();
        while let Some(c) = child {
            child = c.next_sibling();
            stack.push(c);
        }
    }
    true
}

/// Give `popover` its menu `body` inside a vertical scroller, so the menu's MINIMUM
/// height no longer equals its full height.
///
/// On GTK ≥ 4.14 a popover closes itself on the next frame when its surface is given
/// less room than its minimum size (GTK4Rs/AP-86). With the rows set straight in the
/// popover, the minimum was the whole menu (about 500 pt), so a right-click in the band
/// of the screen where the menu fits neither above nor below the pointer opened the
/// menu and closed it within one frame — the reader saw nothing, and the band depends
/// on screen height and window position, not on the document. Inside the scroller the
/// menu keeps its natural height wherever it fits (`propagate_natural_height`) and
/// scrolls where it does not, which is what GTK's own `GtkPopoverMenu` does. Every
/// right-click menu goes through here, from [`ContextMenu::open`] (TDD 9.39).
fn install_menu_body(popover: &gtk::Popover, body: &impl IsA<gtk::Widget>) {
    let scroller = gtk::ScrolledWindow::new();
    scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroller.set_propagate_natural_height(true);
    scroller.set_propagate_natural_width(true);
    scroller.set_child(Some(body));
    popover.set_child(Some(&scroller));
}

/// A context-menu row, `[label]  [dim accel hint]`, returned with its name label for the
/// caller to fill. Text only, as the menu bar is (icons ignored, GTK4Rs/AP-11).
pub(super) fn text_row(accel: &str) -> (gtk::Button, Label) {
    let name_lbl = Label::new(None);
    name_lbl.set_halign(gtk::Align::Start);
    name_lbl.set_hexpand(true);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    row.set_hexpand(true);
    row.append(&name_lbl);
    if !accel.is_empty() {
        let hint = Label::new(Some(accel));
        hint.set_halign(gtk::Align::End);
        hint.add_css_class("dim-label");
        hint.set_margin_start(24);
        row.append(&hint);
    }
    let btn = gtk::Button::new();
    btn.set_child(Some(&row));
    btn.add_css_class("flat");
    btn.set_halign(gtk::Align::Fill);
    (btn, name_lbl)
}

/// The page Back and the Left arrow lead to from `page`: a page named `a/b` was opened
/// from `a`, and any other from the main one.
fn parent_page(page: &str) -> &str {
    page.rsplit_once('/').map_or("main", |(parent, _)| parent)
}

/// A [`ContextMenu`] with submenus: a `GtkStack` holding a page for each, on the menu's
/// one surface, rather than nested popovers (GTK4Rs/AP-69). Its bare-letter access keys
/// are live per page, so `u` is Undo on "main" yet UPPER CASE on "change-case"
/// (GTK4Rs/T-1).
pub(super) struct MenuPages {
    menu: ContextMenu,
    stack: gtk::Stack,
}

impl MenuPages {
    fn new(menu: ContextMenu) -> Self {
        let stack = gtk::Stack::new();
        stack.set_vhomogeneous(false);
        stack.set_interpolate_size(true);
        stack.set_transition_type(gtk::StackTransitionType::SlideLeftRight);
        // Left is the keyboard's Back.
        let sw = stack.downgrade();
        let back = gtk::CallbackAction::new(move |_, _| {
            let Some(stack) = sw.upgrade() else {
                return glib::Propagation::Proceed;
            };
            match stack.visible_child_name() {
                Some(page) if page != "main" => {
                    stack.set_visible_child_name(parent_page(&page));
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        if let Some(left) = gtk::gdk::Key::from_name("Left") {
            let trigger = gtk::KeyvalTrigger::new(left, gtk::gdk::ModifierType::empty());
            menu.add_shortcut(gtk::Shortcut::new(Some(trigger), Some(back)));
        }
        Self { menu, stack }
    }

    pub(super) fn popover(&self) -> gtk::Popover {
        self.menu.popover.clone()
    }

    /// [`ContextMenu::add_access_key`], live only while `page` shows. The gate holds the
    /// stack weakly: the stack owns the row, which owns the shortcut's gate.
    pub(super) fn add_access_key(
        &self,
        row: &impl IsA<gtk::Widget>,
        marked: &str,
        page: &str,
    ) -> String {
        let sw = self.stack.downgrade();
        let page = page.to_owned();
        self.menu.add_access_key(row, marked, move || {
            sw.upgrade()
                .is_some_and(|s| s.visible_child_name().is_some_and(|v| v == page))
        })
    }

    /// A row on `page`, with its access key.
    fn keyed_row(&self, marked: &str, accel: &str, page: &str) -> gtk::Button {
        let (btn, name_lbl) = text_row(accel);
        name_lbl.set_markup(&self.add_access_key(&btn, marked, page));
        btn
    }

    /// A row on `page` that opens `child`. It never dismisses the menu.
    pub(super) fn submenu_row(&self, marked: &str, page: &str, child: &str) -> gtk::Button {
        let row = self.keyed_row(&format!("{marked} \u{25b8}"), "", page);
        let child = child.to_owned();
        // Weak: the stack owns this row, so a strong clone is a cycle that keeps the whole
        // menu body alive after every right-click (GTK4Rs/AP-63).
        row.connect_clicked(glib::clone!(
            #[weak(rename_to = stack)]
            self.stack,
            move |_| stack.set_visible_child_name(&child)
        ));
        row
    }

    /// Add the submenu page `page`, starting with its Back row. Back has no access key:
    /// the Left arrow is its keyboard route.
    pub(super) fn add_page(&self, page: &str) -> gtk::Box {
        let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let (back, name) = text_row("");
        name.set_text("\u{25c0} Back");
        let parent = parent_page(page).to_owned();
        back.connect_clicked(glib::clone!(
            #[weak(rename_to = stack)]
            self.stack,
            move |_| stack.set_visible_child_name(&parent)
        ));
        body.append(&back);
        body.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        self.stack.add_named(&body, Some(page));
        body
    }

    fn open(
        self,
        parent: &impl IsA<gtk::Widget>,
        at: MenuPoint,
        on_closed: impl Fn(&gtk::Popover) + 'static,
    ) -> gtk::Popover {
        let Self { menu, stack } = self;
        menu.open(parent, at, &stack, on_closed)
    }
}

/// Attach the right-click context menu to any text view (preview GtkTextView or
/// editor GtkSourceView).  Finds the inner GtkTextView if `container` is a
/// GtkScrolledWindow.  Table-cell label data is read from qdata at click time so
/// this can be called once per view and survives buffer swaps (re_render).
///
/// The capture-phase GestureClick suppresses the view's built-in popup on both
/// the preview and the editor, providing a single consistent menu across all modes.
pub(crate) fn attach_context_menu(container: &gtk::Widget) {
    let Some(view) = find_text_view(container) else {
        return;
    };

    // ctx_cell: the table-cell GtkLabel the user right-clicked on, or None for
    // plain document text.  Read by the Select All handler to select within a cell.
    let ctx_cell: Rc<RefCell<Option<Label>>> = Rc::new(RefCell::new(None));
    let ctx_r = Rc::clone(&ctx_cell);
    let view_weak = view.downgrade();

    let right_click = menu_click::gesture(move |at| {
        let (x, y) = (at.x(), at.y());
        let Some(view) = view_weak.upgrade() else {
            return;
        };
        // A right-click puts the reader in this pane. GTK's own press handler grabs the
        // view's focus on every button (`gtktextview.c` `gtk_text_view_click_gesture_pressed`,
        // 4.6.9), and claiming the press here in capture keeps that handler from running,
        // so the grab is done here instead. The window's focus tracking
        // (`editbar::focusgate`) then makes this the split's focused pane, which is what
        // `win.focus-here` (Ctrl+J) leaves, so the shortcut the Focus Here row shows goes
        // the row's way (TDD 9.41). Skipped while the focus is already inside the view —
        // a table cell holding its own selection keeps it.
        let focus_inside = view
            .root()
            .and_then(|r| r.focus())
            .is_some_and(|f| f == *view.upcast_ref::<gtk::Widget>() || f.is_ancestor(&view));
        if !focus_inside {
            view.grab_focus();
        }
        // What the menu hands the focus back to when it closes still holding it: the pane,
        // or the table cell inside it that kept the focus.
        let focus_before = view
            .root()
            .and_then(|r| r.focus())
            .filter(|f| f == view.upcast_ref::<gtk::Widget>() || f.is_ancestor(&view))
            .unwrap_or_else(|| view.clone().upcast())
            .downgrade();

        // Read table labels from qdata at click time so the list stays current
        // after re_render() swaps the buffer without recreating the view widget.
        let table_labels: Rc<RefCell<Vec<Label>>> = crate::preview::scrib_labels(&view)
            .unwrap_or_else(|| Rc::new(RefCell::new(Vec::new())));

        // Determine whether the click landed on a table-cell GtkLabel.
        *ctx_r.borrow_mut() = {
            let mut w = view.pick(x, y, gtk::PickFlags::DEFAULT);
            let mut found = None;
            while let Some(node) = w {
                if let Ok(label) = node.clone().dynamic_cast::<Label>() {
                    if table_labels.borrow().iter().any(|tl| tl == &label) {
                        found = Some(label);
                        break;
                    }
                }
                w = node.parent();
            }
            found
        };

        // Parented to the window's CONTENT, not the window: the release is deferred out of
        // `closed`, so on a window close it runs after the window is gone, and a
        // `GtkWindow` does not unparent children it was handed by `set_parent` — the
        // menu was left behind ("still has children left: GtkPopover") and leaked. The
        // content container's own teardown unparents it, as the tab bar and toolbar do
        // for theirs. Not the text view: a `set_parent` child of a text view never
        // finishes its dispose (GTK4Rs/AP-80).
        let Some(host) = view
            .root()
            .and_then(|r| r.downcast::<gtk::Window>().ok())
            .and_then(|w| w.child())
        else {
            return;
        };
        let menu = ContextMenu::new();
        let popover = menu.popover.clone();

        // One surface holding a page per submenu (`MenuPages`).
        let pages = MenuPages::new(menu);
        let stack = pages.stack.clone();
        let keyed_btn =
            |marked: &str, accel: &str, page: &str| pages.keyed_row(marked, accel, page);

        // Window for action-state lookups; sensitivity then mirrors the menu bar
        // automatically when actions are enabled/disabled (ScrAP-9).
        let win_ref = view
            .root()
            .and_then(|r| r.dynamic_cast::<ApplicationWindow>().ok());

        // Arm Copy Link Location with the link this right-click landed on, BEFORE
        // the rows below read `is_enabled()`. This is the only surface that knows
        // WHICH link the reader means, and it is what makes the row usable in the
        // read-only preview, which has no caret to gate on (`window::copylink`).
        // Disarmed on `closed`, at the bottom of this handler.
        if let Some(w) = win_ref.as_ref() {
            set_context_link(w, link_at_pointer(&view, x, y));
        }
        // Likewise Ignore Word with the misspelled word under the pointer, if this pane is
        // an editor: spelling is marked nowhere else (TDD 31.3).
        let spell_tab = win_ref.as_ref().and_then(state).filter(|tab| {
            tab.editor.upcast_ref::<gtk::Widget>() == view.upcast_ref::<gtk::Widget>()
        });
        let misspelled = spell_tab
            .as_ref()
            .and_then(|tab| super::spelling::menu_opening(tab, x, y));

        // Build buttons from EDIT_CMDS; accel hints derived at runtime via
        // accelerator_get_label so they are always platform-correct.
        let edit_btns: Vec<gtk::Button> = EDIT_CMDS
            .iter()
            .map(|cmd| {
                // Same accel-hint derivation the toolbar tooltips use (SSOT).
                let hint = crate::app::accel_hint(cmd.accel()).unwrap_or_default();
                keyed_btn(&crate::app::mnem(cmd.label), &hint, "main")
            })
            .collect();

        for (i, cmd) in EDIT_CMDS.iter().enumerate() {
            let bare = cmd
                .action
                .find('.')
                .map_or(cmd.action, |p| &cmd.action[p + 1..]);
            edit_btns[i].set_sensitive(
                win_ref
                    .as_ref()
                    .and_then(|w| w.lookup_action(bare))
                    .is_some_and(|a| a.is_enabled()),
            );

            // Select All has a per-cell branch for table cells; all other commands
            // route through activate_action.
            if cmd.action == "win.select-all" {
                let ctx = Rc::clone(&ctx_r);
                let action = cmd.action;
                // Weak: the popover owns this button (via popup_box), so a strong
                // clone here would form a reference cycle that never drops (leak
                // on every right-click). See ANTI-PATTERNS.md.
                edit_btns[i].connect_clicked(glib::clone!(
                    #[weak(rename_to = po)]
                    popover,
                    #[weak(rename_to = v)]
                    view,
                    #[strong]
                    ctx,
                    move |_| {
                        dismiss_context_popover(&po);
                        if let Some(label) = ctx.borrow().as_ref() {
                            label.select_region(0, -1);
                        } else if v.activate_action(action, None).is_err() {
                            // `log`, not `eprintln!`: this is a GUI-only path, and
                            // the Windows release build is `windows_subsystem =
                            // "windows"` with no console attached — a context-menu
                            // item silently doing nothing would leave no trace at
                            // all there (POLICY § Logging).
                            log::error!("activate_action(\"{action}\") failed");
                        }
                    }
                ));
            } else {
                let action = cmd.action;
                edit_btns[i].connect_clicked(glib::clone!(
                    #[weak(rename_to = po)]
                    popover,
                    #[weak(rename_to = v)]
                    view,
                    move |_| {
                        dismiss_context_popover(&po);
                        if v.activate_action(action, None).is_err() {
                            // `log`, not `eprintln!`: this is a GUI-only path, and
                            // the Windows release build is `windows_subsystem =
                            // "windows"` with no console attached — a context-menu
                            // item silently doing nothing would leave no trace at
                            // all there (POLICY § Logging).
                            log::error!("activate_action(\"{action}\") failed");
                        }
                    }
                ));
            }
        }

        // ── "main" page: EDIT_CMDS rows with section separators, then the editor
        //    section (Insert Emoji + the Change Case submenu row). ──
        let main_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
        // Added before every submenu's page: the stack slides by the order of its pages.
        stack.add_named(&main_box, Some("main"));
        // Focus Here, beneath Select All (TDD 9.41): only the command that starts from
        // THIS pane's selection — the preview offers the editor, the editor the preview.
        let on_preview = view.is::<crate::codeview::CodePreviewView>();
        let focus_here = crate::app::FOCUS_HERE
            .into_iter()
            .find(|f| f.from_preview == on_preview)
            .map(|f| {
                // `win.focus-here`'s shortcut, from the keymap in force like every other
                // row's (SSOT): opening this menu made this pane the focused one, so the
                // shortcut leads the same way as the row (sdd/CAM.md, Focus Here grant).
                let hint = crate::app::accel_hint(crate::app::FOCUS_HERE_TOOLBAR.accel())
                    .unwrap_or_default();
                let btn = keyed_btn(&crate::app::mnem(f.label), &hint, "main");
                // Bound by NAME, so GTK drives sensitivity and activation from the one
                // action (POLICY SSOT / ScrAP-9); the click only dismisses the menu.
                btn.set_action_name(Some(f.action));
                btn.connect_clicked(glib::clone!(
                    #[weak(rename_to = po)]
                    popover,
                    move |_| dismiss_context_popover(&po)
                ));
                btn
            });
        for (i, btn) in edit_btns.iter().enumerate() {
            if EDIT_CMDS[i].section_start {
                main_box.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
            }
            main_box.append(btn);
            if EDIT_CMDS[i].action == "win.select-all" {
                if let Some(f) = focus_here.as_ref() {
                    main_box.append(f);
                }
            }
        }
        main_box.append(&gtk::Separator::new(gtk::Orientation::Horizontal));

        // Annotate ▸ — the same submenu as the Edit menu's (TDD 17.79): Comment and the
        // three suggested edits, on a page of their own like Change Case. The row binds
        // `win.annotate-available`, the handler-less twin enabled with its items, so it
        // greys with them; activating the twin does nothing and `clicked` slides to the
        // page. Each item binds its action by NAME (and target), so GTK drives activation
        // AND sensitivity from the single action (POLICY SSOT / ScrAP-9).
        let annotate_btn = pages.submenu_row(&crate::app::mnem("Annotate"), "main", ANNOTATE_PAGE);
        annotate_btn.set_action_name(Some(&format!("win.{}", crate::window::ANNOTATE_AVAILABLE)));
        main_box.append(&annotate_btn);
        let annotate_box = pages.add_page(ANNOTATE_PAGE);
        for item in crate::app::ANNOTATE_SUBMENU {
            let crate::app::AnnotateItem {
                label,
                action,
                target,
                ..
            } = item;
            let hint = item
                .accel()
                .and_then(crate::app::accel_hint)
                .unwrap_or_default();
            let btn = keyed_btn(&crate::app::mnem(label), &hint, ANNOTATE_PAGE);
            btn.set_action_name(Some(action));
            if let Some(target) = target {
                btn.set_action_target_value(Some(&target.to_variant()));
            }
            btn.connect_clicked(glib::clone!(
                #[weak(rename_to = po)]
                popover,
                move |_| dismiss_context_popover(&po)
            ));
            annotate_box.append(&btn);
        }

        let emoji_marked = crate::app::mnem("Insert Emoji");
        let emoji_btn = keyed_btn(&emoji_marked, "", "main");
        // Bind to the action by NAME so GTK manages BOTH activation and the enabled
        // state from the single `win.insert-emoji` source of truth (POLICY). The
        // extra clicked handler only closes the popover.
        emoji_btn.set_action_name(Some("win.insert-emoji"));
        emoji_btn.connect_clicked(glib::clone!(
            #[weak(rename_to = po)]
            popover,
            move |_| {
                dismiss_context_popover(&po);
            }
        ));
        main_box.append(&emoji_btn);

        // Change Case is a real submenu (a second stack page) so its four variants
        // keep the SAME access keys as the menu bar's Change Case submenu (U/l/T/c) —
        // GTK4Rs/AP-69. This row slides to that page (it never dismisses).
        let change_case_btn =
            pages.submenu_row(&crate::app::mnem("Change Case"), "main", "change-case");
        // Bound by name, like every other row, so it greys with its four variants and
        // follows the action live: the row opens a page and has no action of its own, so
        // it was left enabled over variants gated on `win.change-case`. Activating the
        // twin does nothing (it has no handler); `clicked` slides to the page.
        change_case_btn.set_action_name(Some("win.change-case-available"));
        main_box.append(&change_case_btn);

        if let (Some(tab), Some(window)) = (spell_tab.as_ref(), win_ref.as_ref()) {
            if let Some(word) = misspelled {
                super::spellmenu::prepend_corrections(&main_box, &popover, tab, word);
            }
            super::spellmenu::append_submenu(&main_box, &pages, window);
        }

        // ── "change-case" page: a Back row + the four case variants. ──
        let case_box = pages.add_page("change-case");

        // All four variants gate on the same change-case action (disabled together
        // when there is no selection or the editor is not visible).
        let case_enabled = win_ref
            .as_ref()
            .and_then(|w| w.lookup_action("change-case"))
            .is_some_and(|a| a.is_enabled());
        for (marked, variant) in [
            (crate::app::mnem("UPPER CASE"), "upper"),
            (crate::app::mnem("lower case"), "lower"),
            (crate::app::mnem("Title Case"), "title"),
            (crate::app::mnem("tOGGLE cASE"), "toggle"),
        ] {
            let btn = keyed_btn(&marked, "", "change-case");
            btn.set_sensitive(case_enabled);
            let v_str = variant.to_string();
            btn.connect_clicked(glib::clone!(
                #[weak(rename_to = po)]
                popover,
                #[weak(rename_to = v)]
                view,
                move |_| {
                    dismiss_context_popover(&po);
                    let _ = v.activate_action("win.change-case", Some(&v_str.to_variant()));
                }
            ));
            case_box.append(&btn);
        }

        stack.set_visible_child_name("main");

        let at = at.translated(&view, &host);
        // Weak (never a strong clone): this closure is owned by the popover, which
        // lives in the window's widget tree — a strong capture would be the
        // uncollectable cycle GTK4Rs/AP-63 is about.
        let win_weak = win_ref.as_ref().map(|w| w.downgrade());
        let tab = spell_tab.as_ref().map(Rc::downgrade);
        pages.open(&host, at, move |menu| {
            if let Some(tab) = tab.as_ref().and_then(std::rc::Weak::upgrade) {
                super::spelling::menu_closed(&tab);
            }
            // Disarm the right-clicked link with the popover it belongs to, so the
            // pointer target cannot outlive the menu and leave the menu-bar and
            // toolbar surfaces enabled for a link nobody is pointing at.
            if let Some(w) = win_weak.as_ref().and_then(|w| w.upgrade()) {
                set_context_link(&w, None);
            }
            if let Some(before) = focus_before.upgrade() {
                return_focus_to_pane(menu, &before);
            }
        });
    });
    right_click.set_propagation_phase(gtk::PropagationPhase::Capture);
    view.add_controller(right_click);
}

/// **Closing a window with one of its right-click menus open releases the menu** — the
/// STATE guard all three menus (document, tab, toolbar) run, so none of them is safe only
/// by the grace of a sweep no test asserts.
///
/// The release is deferred out of `closed` (see `release_after_close`), so on a window
/// close it runs after the window is gone; the menu must therefore hang off a widget
/// whose own teardown unparents it. Parented to the window itself, it was left behind:
/// GTK warned "Finalizing GtkApplicationWindow, but it still has children left:
/// GtkPopover" (MEASURED on Windows 3 of 3, and on Linux). The toolbar and tab menus
/// are released by their hosts' `dispose` sweeps (`ToolbarWrapBox`, `TabBar`), so
/// narrowing either sweep brings that leak back — on Windows visibly, on Linux only
/// here.
///
/// The structural assertion comes first because, with the menu on the window, the
/// window's finalize leaves the menu's parent pointer dangling. For the same reason no
/// widget is read after the close at all: a host whose sweep was narrowed finalizes
/// with the menu still its child, and the menu's parent pointer then names freed
/// memory. The release is therefore RECORDED as it happens (`notify::parent` going to
/// `None`, emitted by `gtk_widget_unparent`), and afterwards only weak references are
/// upgraded: "the menu was unparented, or freed", and "its host was freed".
///
/// `menu` and `win` are taken by value and dropped here, and the caller must hold no
/// other strong reference to the window or the menu's host: one would keep the host
/// alive past the close and fail this for the wrong reason.
///
/// After the assertions it drains past the deferred release (`release_after_close`
/// runs `TOOLTIP_HOVER_DRAIN` after `closed`), so a critical raised by a release that
/// fires against the gone window is raised inside the test that provoked it, not in
/// whichever test runs next.
///
/// NOT asserted: that the popover object is freed. MEASURED on the document menu, it is
/// unparented and still alive after the window and its content are both finalized; what
/// holds it is not established (a popover unparented while still open, GTK4Rs/AP-123?).
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) fn assert_closing_the_window_releases(
    win: impl IsA<gtk::Window>,
    menu: gtk::Popover,
    what: &str,
) {
    use crate::testpump::{drain_for, until, until_or_for, Clock, TOOLTIP_HOVER_DRAIN};
    use std::{cell::Cell, rc::Rc, time::Duration};
    let unparented = Rc::new(Cell::new(false));
    let (menu, host) = {
        until(Clock::Frame, "the menu to map", || menu.is_mapped());
        let host = menu.parent().expect("an open menu has a parent");
        assert!(
            !host.is::<gtk::Window>(),
            "{what} is parented to the window, whose teardown never unparents a \
             set_parent child"
        );
        let flag = unparented.clone();
        menu.connect_notify_local(Some("parent"), move |m, _| {
            if m.parent().is_none() {
                flag.set(true);
            }
        });
        (menu.downgrade(), host.downgrade())
    };
    // Let the tooltip timeout the menu's map-time enter armed fire while its surface
    // exists (GTK4Rs/AP-117): this guard is about the unparent, not that.
    drain_for(Clock::Frame, TOOLTIP_HOVER_DRAIN);
    win.as_ref().destroy();
    drop(win);
    // Waited for on the host alone, and judged the moment it goes: a sweeping host
    // unparents the menu in its own dispose, before it is freed, so by then the release
    // has been recorded; a host that did not sweep has left the menu's parent pointer
    // dangling, and the deferred release would read it.
    let host_freed = || host.upgrade().is_none();
    until_or_for(
        Clock::Frame,
        TOOLTIP_HOVER_DRAIN + Duration::from_secs(2),
        host_freed,
    );
    assert!(host_freed(), "{what}'s host outlived its window");
    let released = unparented.get() || menu.upgrade().is_none();
    assert!(
        released,
        "{what} is still parented after its window was torn down"
    );
    drain_for(
        Clock::Frame,
        TOOLTIP_HOVER_DRAIN + Duration::from_millis(200),
    );
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;

    /// Taller than any monitor, so the popover cannot be given its natural height on
    /// either side of its anchor — the situation a right-click near the middle of a
    /// screen shorter than twice the menu puts the real context menu in.
    const TALLER_THAN_ANY_MONITOR: i32 = 20_000;

    use crate::testpump::{drain_for, until, until_for, until_or_for, Clock, TOOLTIP_HOVER_DRAIN};
    use std::time::Duration;

    /// How long a popover is given to close itself. The self-dismissal runs on a
    /// frame-clock tick after the surface is sized (GTK4Rs/AP-86), so it is WAITED for
    /// up to this bound, never sampled at a fixed moment: a late tick under load would
    /// otherwise read as "this GTK does not self-dismiss" and skip the effect half.
    const SELF_DISMISS_BOUND: Duration = Duration::from_secs(2);

    fn popped_over(
        window: &gtk::Window,
        install: impl Fn(&gtk::Popover, &gtk::Box),
    ) -> gtk::Popover {
        let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
        body.set_size_request(100, TALLER_THAN_ANY_MONITOR);
        let popover = gtk::Popover::new();
        install(&popover, &body);
        popover.set_parent(window);
        popover.popup();
        until(Clock::Frame, "the popover to map", || popover.is_mapped());
        popover
    }

    /// Whether `popover` closes itself within [`SELF_DISMISS_BOUND`].
    fn closes_itself(popover: &gtk::Popover) -> bool {
        until_or_for(Clock::Frame, SELF_DISMISS_BOUND, || !popover.is_visible())
    }

    /// popdown-then-unparent (GTK4Rs/AP-123), with GTK's tooltip hover timeout let run
    /// out in between. The 20000 px popover covers the pointer, so GTK's tooltip binds to
    /// the popover's surface and arms that timeout; on GTK 4.6, if it fires after
    /// `unparent()` has destroyed the surface, it raises a
    /// `gdk_surface_get_device_position` critical, fatal under the suite.
    fn close(popover: &gtk::Popover) {
        popover.popdown();
        drain_for(Clock::Frame, TOOLTIP_HOVER_DRAIN);
        popover.unparent();
    }

    /// A presented window over `md` whose preview has laid out, under a state home of
    /// its own, and the preview the document menu opens on.
    fn document_window(id: &str, md: &str) -> (ApplicationWindow, CodePreviewView) {
        let app = crate::window::testkit::test_app(&format!(
            "com.extollit.scribobulate.integrationtest.{id}"
        ));
        let win = crate::window::new_window(&app, "IT-docmenu", md, None);
        win.present();
        let view = crate::window::zoom::get_preview_view(&win).expect("a preview");
        until(Clock::Frame, "the preview to lay out", || view.height() > 0);
        (win, view)
    }

    /// Right-click `view` through its own secondary-button gesture, as a pointer
    /// would, and return the document menu once it has mapped.
    fn open_document_menu(win: &ApplicationWindow, view: &impl IsA<gtk::Widget>) -> gtk::Popover {
        menu_click::right_click(view, 20.0, 20.0);
        until_for(
            Clock::Frame,
            Duration::from_secs(5),
            "the document menu to open",
            || find_popover(win.upcast_ref()).is_some(),
        );
        let menu = find_popover(win.upcast_ref()).expect("the menu is open");
        until(Clock::Frame, "the menu to map", || menu.is_mapped());
        menu
    }

    /// **Closing the window with the document menu open releases the menu.** See
    /// [`assert_closing_the_window_releases`], which all three menus share.
    ///
    /// Mutation check: parenting the menu to the window again fails the helper's first
    /// assertion.
    #[gtktest::test]
    fn closing_the_window_with_the_document_menu_open_releases_the_menu() {
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let _teardown = crate::window::testkit::Teardown::new();
            let (win, view) = document_window("docmenuclose", "# H\n\ntext\n");
            let menu = open_document_menu(&win, &view);
            drop(view);
            assert_closing_the_window_releases(win, menu, "the document menu");
        });
    }

    /// **Closing the document menu frees its body.** The menu is built afresh on every
    /// right-click, so anything that keeps one body alive keeps one per right-click. The
    /// Change Case and Back rows once captured the `GtkStack` that owns them strongly
    /// (`stack → page → row → closure → stack`), so the stack, both pages and every row
    /// outlived the menu (GTK4Rs/AP-63, GTK4Rs/AP-140's shape). The test holds only a weak
    /// reference to the stack, so nothing but such a cycle can keep it alive.
    ///
    /// Mutation check: restoring a strong `stack.clone()` capture in either row's
    /// `clicked` handler fails the final assertion.
    #[gtktest::test]
    fn closing_the_document_menu_frees_its_body() {
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let _teardown = crate::window::testkit::Teardown::new();
            let (win, view) = document_window("docmenufree", "# H\n\ntext\n");
            let (menu, stack) = {
                let menu = open_document_menu(&win, &view);
                let stack = menu
                    .child()
                    .and_downcast::<gtk::ScrolledWindow>()
                    .and_then(|s| s.child())
                    .and_downcast::<gtk::Viewport>()
                    .and_then(|v| v.child())
                    .and_downcast::<gtk::Stack>()
                    .expect("the menu body is a stack in a scroller's viewport");
                assert!(
                    stack.child_by_name("change-case").is_some(),
                    "precondition: this is the document menu, with its Change Case page"
                );
                (menu.downgrade(), stack.downgrade())
            };
            // The release waits out GTK's tooltip delay (GTK4Rs/AP-117), so the menu's
            // own map-time enter is let fire first.
            drain_for(Clock::Frame, TOOLTIP_HOVER_DRAIN);
            menu.upgrade().expect("the menu is still open").popdown();
            until_for(
                Clock::Frame,
                TOOLTIP_HOVER_DRAIN + Duration::from_secs(2),
                "the closed menu to be released",
                || menu.upgrade().and_then(|m| m.parent()).is_none(),
            );
            assert!(
                until_or_for(Clock::Frame, Duration::from_secs(2), || stack
                    .upgrade()
                    .is_none()),
                "the document menu's body outlived the menu: something it owns holds it"
            );
            drop(view);
        });
    }

    /// **The document menu's Change Case row greys with its four variants.** The row
    /// slides to a second stack page and has no action of its own, so it was left enabled
    /// over variants gated on `win.change-case` (the same defect as the menu bar's row).
    /// It now binds `win.change-case-available`, the no-parameter twin the menu bar's row
    /// names, so both surfaces follow one action. In the preview (no selection, no
    /// editor) the row is unavailable; enabling the action while the menu is open
    /// enables the row, which a build-time snapshot would not.
    ///
    /// Mutation check: removing the row's `set_action_name` leaves it sensitive and fails
    /// the first assertion.
    #[gtktest::test]
    fn the_document_menus_change_case_row_follows_the_change_case_actions() {
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let _teardown = crate::window::testkit::Teardown::new();
            let (win, view) = document_window("docmenucase", "# H\n\ntext\n");
            let menu = open_document_menu(&win, &view);
            let row = || {
                find_widget(menu.upcast_ref(), |w| {
                    w.downcast_ref::<gtk::Label>()
                        .is_some_and(|l| l.text().contains("Change Case"))
                })
                .and_then(|l| l.ancestor(gtk::Button::static_type()))
                .expect("the menu has a Change Case row")
            };
            assert!(
                !row().is_sensitive(),
                "the Change Case row draws enabled over unavailable variants"
            );
            crate::window::set_action_enabled(&win, "change-case-available", true);
            until(Clock::Frame, "the row to follow the action", || {
                row().is_sensitive()
            });
            crate::window::set_action_enabled(&win, "change-case-available", false);
            menu.popdown();
            drain_for(Clock::Frame, TOOLTIP_HOVER_DRAIN);
            drop(view);
        });
    }

    /// Every label's text under `root`, in reading order.
    fn texts_in_order(root: &gtk::Widget) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(l) = root.downcast_ref::<gtk::Label>() {
            out.push(l.text().to_string());
        }
        let mut c = root.first_child();
        while let Some(child) = c {
            out.extend(texts_in_order(&child));
            c = child.next_sibling();
        }
        out
    }

    /// TDD 9.41: each pane's menu offers, right beneath Select All, only the Focus Here
    /// that leads AWAY from it. Mutation: pick the item by `!=` pane, or append it
    /// anywhere but after Select All, and this fails.
    #[gtktest::test]
    fn each_panes_menu_offers_its_own_focus_here_beneath_select_all() {
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let _teardown = crate::window::testkit::Teardown::new();
            let (win, view) = document_window("docmenufocus", "# H\n\ntext\n");
            crate::window::change_action_state(&win, "view-mode", &"split".to_variant());
            let view = crate::window::zoom::get_preview_view(&win).unwrap_or(view);
            let editor = crate::winstate::state(&win).expect("a tab").editor.clone();
            for (pane, own, other) in [
                (
                    view.upcast_ref::<gtk::Widget>(),
                    "Focus Here in Editor",
                    "Focus Here in Preview",
                ),
                (
                    editor.upcast_ref::<gtk::Widget>(),
                    "Focus Here in Preview",
                    "Focus Here in Editor",
                ),
            ] {
                let menu = open_document_menu(&win, pane);
                let texts = texts_in_order(menu.upcast_ref());
                let at = texts
                    .iter()
                    .position(|t| t == "Select All")
                    .expect("Select All");
                let next = texts[at + 1..]
                    .iter()
                    .find(|t| t.starts_with("Focus Here") || t.starts_with("Find"))
                    .expect("a row after Select All");
                assert_eq!(next, own, "the row beneath Select All");
                assert!(!texts.iter().any(|t| t == other), "{other} is offered too");
                menu.popdown();
                drain_for(Clock::Frame, TOOLTIP_HOVER_DRAIN);
            }
            drop(view);
        });
    }

    /// TDD 9.41 / sdd/CAM.md's Focus Here grant: the menu's Focus Here row shows
    /// `win.focus-here`'s shortcut, and that hint is honest — with a selection in BOTH
    /// panes of a split, opening the menu on a pane makes it the pane `win.focus-here`
    /// (Ctrl+J) leaves, so the shortcut goes the row's way. Each half starts with the
    /// keyboard in the OTHER pane, so a right-click that left the focused pane alone
    /// would send the shortcut the opposite way.
    ///
    /// Mutation checks: an empty hint fails the hint assertion; dropping the right-click's
    /// focus of its pane (`attach_context_menu`) fails the direction assertion.
    #[gtktest::test]
    fn the_focus_here_rows_shortcut_hint_goes_the_rows_way() {
        use crate::winstate::FocusedPane;
        const DOC: &str = "# H\n\nalpha beta gamma\n";
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let _teardown = crate::window::testkit::Teardown::new();
            let (win, view) = document_window("docmenufocushint", DOC);
            crate::window::change_action_state(&win, "view-mode", &"split".to_variant());
            let view = crate::window::zoom::get_preview_view(&win).unwrap_or(view);
            let st = crate::winstate::state(&win).expect("a tab");
            let chrome = crate::winstate::chrome(&win).expect("chrome");
            let hint = crate::app::accel_hint(crate::app::FOCUS_HERE_TOOLBAR.accel())
                .expect("win.focus-here has a shortcut in the keymap");
            assert!(!hint.is_empty(), "an empty shortcut hint");

            let select = |buf: &gtk::TextBuffer, needle: &str| {
                let text = buf.slice(&buf.start_iter(), &buf.end_iter(), true);
                let at = text[..text.find(needle).expect("needle")].chars().count() as i32;
                let end = at + needle.chars().count() as i32;
                buf.select_range(&buf.iter_at_offset(at), &buf.iter_at_offset(end));
            };
            let selected = |buf: &gtk::TextBuffer| {
                buf.selection_bounds()
                    .map(|(a, b)| buf.slice(&a, &b, true).to_string())
                    .unwrap_or_default()
            };
            let editor_buf: gtk::TextBuffer = st.editor_buf.clone().upcast();
            let enabled = |name: &str| win.lookup_action(name).is_some_and(|a| a.is_enabled());

            // Both panes' buffers publish to the one PRIMARY clipboard, and claiming it
            // collapses the previous owner's selection (`gtk_text_buffer_content_detach`,
            // GTK 4.6.9 `gtktextbuffer.c`; measured here: selecting in the preview emptied
            // the editor's selection). The preview's publication is withdrawn for the
            // test so the two selections can coexist, and restored at the end.
            let primary = view.primary_clipboard();
            view.buffer().remove_selection_clipboard(&primary);

            // (pane right-clicked, pane holding the keyboard before, its row, the pane
            //  `win.focus-here` must lead to)
            let editor_w: gtk::Widget = st.editor.clone().upcast();
            let preview_w: gtk::Widget = view.clone().upcast();
            for (pane, before, row, lands_in_editor) in [
                (&preview_w, &editor_w, "Focus Here in Editor", true),
                (&editor_w, &preview_w, "Focus Here in Preview", false),
            ] {
                select(&editor_buf, "beta");
                select(&view.buffer(), "gamma");
                crate::window::update_annotate_action_state(&win);
                assert!(
                    enabled(crate::window::focushere::TO_EDITOR)
                        && enabled(crate::window::focushere::TO_PREVIEW),
                    "precondition: a selection in both panes"
                );
                before.grab_focus();
                let before_pane = if lands_in_editor {
                    FocusedPane::Editor
                } else {
                    FocusedPane::Preview
                };
                until(
                    Clock::Frame,
                    "the keyboard to sit in the other pane",
                    || chrome.focused_pane.get() == before_pane,
                );

                let menu = open_document_menu(&win, pane);
                let texts = texts_in_order(menu.upcast_ref());
                let at = texts
                    .iter()
                    .position(|t| t == row)
                    .expect("the Focus Here row");
                assert_eq!(texts.get(at + 1), Some(&hint), "{row}'s shortcut hint");

                // What Ctrl+J would do now, with the menu open on `pane`.
                WidgetExt::activate_action(&win, "win.focus-here", None).unwrap();
                if lands_in_editor {
                    assert_eq!(
                        selected(&editor_buf),
                        "gamma",
                        "{row}: Ctrl+J went to the editor"
                    );
                } else {
                    assert_eq!(
                        selected(&view.buffer()),
                        "beta",
                        "{row}: Ctrl+J went to the preview"
                    );
                }
                menu.popdown();
                drain_for(Clock::Frame, TOOLTIP_HOVER_DRAIN);
            }
            view.buffer().add_selection_clipboard(&primary);
            drop(view);
        });
    }

    /// The first widget under `root` (inclusive) that `pick` accepts.
    fn find_widget(root: &gtk::Widget, pick: impl Fn(&gtk::Widget) -> bool) -> Option<gtk::Widget> {
        let mut stack = vec![root.clone()];
        while let Some(w) = stack.pop() {
            if pick(&w) {
                return Some(w);
            }
            let mut c = w.first_child();
            while let Some(child) = c {
                c = child.next_sibling();
                stack.push(child);
            }
        }
        None
    }

    /// Whether an annotation comment card is up and holding the keyboard focus — the
    /// state the reader needs to type a comment. Both panes' cards carry
    /// `ANNOTATION_CARD_CLASS`.
    fn annotation_card_is_up(win: &ApplicationWindow) -> bool {
        let card = find_widget(win.upcast_ref(), |w| {
            w.has_css_class(crate::window::ANNOTATION_CARD_CLASS) && w.is_visible() && w.is_mapped()
        });
        let Some(card) = card else { return false };
        let mut focus = GtkWindowExt::focus(win);
        while let Some(w) = focus {
            if w == card {
                return true;
            }
            focus = w.parent();
        }
        false
    }

    /// Right-click `view`, click the menu's Annotate row as the pointer would, and, once
    /// everything the click deferred has run (the menu's pop-down, its focus restore, the
    /// card's own idle and the menu's release), say what became of the comment card:
    /// `Ok` if it is up with the keyboard, or which way it is not.
    fn annotate_from_the_context_menu(
        win: &ApplicationWindow,
        view: &impl IsA<gtk::Widget>,
    ) -> Result<(), String> {
        crate::window::update_annotate_action_state(win);
        assert!(
            win.lookup_action("annotate")
                .is_some_and(|a| a.is_enabled()),
            "precondition: a selection enables win.annotate"
        );
        let menu = open_document_menu(win, view);
        let row = find_widget(menu.upcast_ref(), |w| {
            w.downcast_ref::<gtk::Button>()
                .and_then(|b| b.action_name())
                .is_some_and(|n| n == "win.annotate")
        })
        .and_downcast::<gtk::Button>()
        .expect("the context menu carries an Annotate row");
        assert!(row.is_sensitive(), "precondition: the Annotate row is live");
        // Heard from signals, so a card that is shown and dismissed between two turns of
        // the loop is not reported as one that never came.
        let was_shown = Rc::new(Cell::new(false));
        find_widget(win.upcast_ref(), |w| {
            if w.has_css_class(crate::window::ANNOTATION_CARD_CLASS) {
                let was_shown = Rc::clone(&was_shown);
                w.connect_visible_notify(move |w| was_shown.set(was_shown.get() || w.is_visible()));
            }
            false
        });
        row.emit_clicked();
        // Queued after the card's idle and at its priority, so it runs after it. A span of
        // time would not do: one long turn of a loaded loop outlasts it with the card's
        // idle still waiting.
        let ran = Rc::new(Cell::new(false));
        let on_ran = Rc::clone(&ran);
        glib::idle_add_local_once(move || on_ran.set(true));
        // Past the release too: the card must STAY, not flash and vanish.
        until(
            Clock::Frame,
            "the context menu to close and be released",
            || ran.get() && !menu.is_visible() && menu.parent().is_none(),
        );
        if annotation_card_is_up(win) {
            return Ok(());
        }
        let on_screen = find_widget(win.upcast_ref(), |w| {
            w.has_css_class(crate::window::ANNOTATION_CARD_CLASS) && w.is_mapped()
        });
        let how = match (on_screen, was_shown.get()) {
            (Some(_), _) => "up without the keyboard",
            (None, true) => "up and gone",
            (None, false) => "never up",
        };
        let selected = view
            .as_ref()
            .downcast_ref::<gtk::TextView>()
            .is_some_and(|v| v.buffer().has_selection());
        Err(format!(
            "the card is {how}; focus on {:?}, text still selected: {selected}",
            GtkWindowExt::focus(win).map(|w| w.type_()),
        ))
    }

    /// **TDD 17.23, editor: the context menu's Annotate raises the comment card.** The
    /// row both activated `win.annotate` (which raises the card on an idle) and queued
    /// the menu's pop-down on an idle of the same priority, queued second — so the card
    /// took focus first and the pop-down's focus restore then dismissed it. The menu
    /// closed, the selection stayed, and no card appeared, while the accelerator, the
    /// Edit menu and the toolbar worked.
    ///
    /// Mutation check: queuing the pop-down at `DEFAULT_IDLE` again fails this.
    #[gtktest::test]
    fn the_context_menu_annotate_raises_the_editor_card() {
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let _teardown = crate::window::testkit::Teardown::new();
            let (win, _preview) = document_window("ctxannotateeditor", "# Heading\n\nbody text\n");
            crate::window::change_action_state(&win, "view-mode", &"edit".to_variant());
            let st = state(&win).expect("state");
            let editor = st.editor.clone();
            until(Clock::Frame, "the editor to lay out", || {
                editor.height() > 0
            });
            editor.grab_focus();
            until(Clock::Frame, "the editor to take focus", || {
                editor.has_focus()
            });
            let buf = &st.editor_buf;
            buf.select_range(&buf.start_iter(), &buf.iter_at_offset(9));
            assert_eq!(
                annotate_from_the_context_menu(&win, &editor),
                Ok(()),
                "the context menu's Annotate must raise the editor's comment card and keep it"
            );
            assert!(
                buf.has_selection(),
                "the selection is still there to annotate"
            );
        });
    }

    /// **TDD 17.23, preview: the context menu's Annotate raises the comment card.** The
    /// same race as the editor case, through the preview's card.
    #[gtktest::test]
    fn the_context_menu_annotate_raises_the_preview_card() {
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let _teardown = crate::window::testkit::Teardown::new();
            let (win, view) = document_window("ctxannotatepreview", "# Heading\n\nbody text\n");
            view.grab_focus();
            until(Clock::Frame, "the preview to take focus", || {
                view.has_focus()
            });
            let buf = view.buffer();
            buf.select_range(&buf.start_iter(), &buf.iter_at_offset(7));
            assert_eq!(
                annotate_from_the_context_menu(&win, &view),
                Ok(()),
                "the context menu's Annotate must raise the preview's comment card and keep it"
            );
        });
    }

    /// The first `GtkPopover` anywhere under `root`.
    fn find_popover(root: &gtk::Widget) -> Option<gtk::Popover> {
        let mut stack = vec![root.clone()];
        while let Some(w) = stack.pop() {
            if let Ok(p) = w.clone().downcast::<gtk::Popover>() {
                return Some(p);
            }
            let mut c = w.first_child();
            while let Some(child) = c {
                c = child.next_sibling();
                stack.push(child);
            }
        }
        None
    }

    /// The context menu must open wherever the reader right-clicks. On GTK ≥ 4.14 a
    /// popover closes itself on the next frame when the screen gives it less room than
    /// its MINIMUM size (GTK4Rs/AP-86), so a menu whose minimum is its full height
    /// opened and vanished in the band of the screen where it fits neither above nor
    /// below the pointer.
    ///
    /// Two halves, because they reach different platforms:
    /// * the **effect** (the menu stays open) is only expressible where GTK
    ///   self-dismisses. Whether it does is MEASURED on a bare popover first, never read
    ///   off the version number: GTK 4.6 clips a too-tall popover, and GTK ≥ 4.23.1, on
    ///   any backend, gives a popover whose minimum equals its natural size its full
    ///   height off-screen, so neither closes it, while 4.14–4.22 does. Where the bare
    ///   popover stays open that half is announced as skipped; where it closes, the
    ///   control has proved the rig can fail;
    /// * the **state** that causes it (the body's minimum height does not grow with
    ///   its content) holds on every GTK and is asserted everywhere.
    #[gtktest::test]
    fn a_context_menu_taller_than_the_screen_still_opens() {
        let _teardown = crate::window::testkit::Teardown::new();
        let window = gtk::Window::new();
        window.set_default_size(400, 300);
        // Something must hold focus, as it always does in the app: a popover opened
        // over a window with no focus widget trips `gtk_widget_is_ancestor` while
        // saving the focus it will restore, a critical that is fatal on Linux.
        let focus_target = gtk::Button::with_label("focus");
        window.set_child(Some(&focus_target));
        window.present();
        focus_target.grab_focus();
        until_for(
            Clock::Frame,
            Duration::from_secs(10),
            "no display: the window never mapped",
            || window.is_mapped(),
        );

        // The control: a bare popover whose minimum exceeds the screen. Its fate decides
        // whether this GTK and backend can express the defect at all.
        let bare = popped_over(&window, |p, b| p.set_child(Some(b)));
        let self_dismisses = closes_itself(&bare);
        if !self_dismisses {
            println!(
                "SKIPPED [9.39]: effect half — GTK {}.{}.{} on this backend keeps a popover \
                 taller than the screen open instead of closing it",
                gtk::major_version(),
                gtk::minor_version(),
                gtk::micro_version()
            );
        }
        close(&bare);

        let menu = popped_over(&window, install_menu_body);
        if self_dismisses {
            assert!(
                !closes_itself(&menu),
                "the context menu closed itself because the screen could not fit it"
            );
        }
        let body = menu.child().expect("the menu has a body");
        let (min_h, _, _, _) = body.measure(gtk::Orientation::Vertical, -1);
        assert!(
            min_h < TALLER_THAN_ANY_MONITOR / 10,
            "the menu body's minimum height ({min_h}) follows its content, so a screen \
             shorter than the menu dismisses it"
        );
        // "Scrolling if it cannot be shown whole": the open menu is fitted to its
        // monitor and its scroller has the rest to scroll to. MEASURED on GTK 4.6.9/X11,
        // where a popover is NOT presented at its natural height once its minimum is
        // smaller: a 1156 px menu opened 879 px tall over a 1024 px screen and scrolled.
        // Asserted, never branched on: when this GTK does not self-dismiss (4.6, the Linux
        // gate) nothing above has checked the menu is still open, and a menu that closed
        // for any other reason would skip every assertion below and pass.
        assert!(
            menu.is_visible(),
            "the context menu closed though this GTK keeps a too-tall popover open"
        );
        let scroller = body
            .downcast_ref::<gtk::ScrolledWindow>()
            .expect("the menu body is its scroller");
        let adj = scroller.vadjustment();
        until(Clock::Frame, "the menu's scroller to be allocated", || {
            adj.page_size() > 0.0
        });
        // Range alone is not scrolling: a scroller that may not scroll still reports
        // the clipped rows as range. The scrollbar is how the reader reaches them.
        assert!(
            adj.upper() > adj.page_size() && scroller.vscrollbar().is_child_visible(),
            "the menu offers no way to the rows the screen cannot fit (upper {}, page \
                 {}, scrollbar shown: {})",
            adj.upper(),
            adj.page_size(),
            scroller.vscrollbar().is_child_visible()
        );
        let monitor = menu
            .native()
            .and_then(|n| n.surface())
            .and_then(|surface| menu.display().monitor_at_surface(&surface))
            .expect("the open menu is on a monitor");
        assert!(
            menu.height() <= monitor.geometry().height(),
            "the menu ({} px) is taller than its monitor ({} px): its bottom is clipped",
            menu.height(),
            monitor.geometry().height()
        );
        close(&menu);
    }
}
