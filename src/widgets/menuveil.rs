//! Concealing every card drawn inside a window while one of that window's menus is open:
//! every floating card, and the comment cards (whose owner conceals them itself when
//! their text scrolls away, so [`set_shown`] combines the two).
//!
//! **Why.** A [`FloatingCard`] is drawn inside the window (see its module), while a menu
//! — a right-click menu, a menu bar menu, a toolbar drop-down — is a `GtkPopover`, its
//! own surface stacked over the window. So the Annotate pop-up over a preview selection
//! and the editor's formatting bar stayed painted under an open menu, beside and behind
//! it, as if they belonged to it (TDD 17.82). Nothing about the card changes while the
//! menu is up, so the right answer is to stop drawing it until the menu closes, and then
//! to draw it again exactly as it was: still up if its owner kept it up (the selection
//! is still there), gone if its owner took it down meanwhile.
//!
//! **Concealed, not hidden.** The card keeps its state, its visibility and its focus;
//! only its opacity drops to 0 and it stops taking clicks, the same concealment the
//! preview's comment entry uses when its selection scrolls away (TDD 17.25). Hiding it
//! would emit `closed` (every hide does, GTK4Rs/AP-192), and each owner answers `closed`
//! as "the card went" — the selection pop-up's owner would forget it had been raised and
//! not raise it again. Because concealment is a different property from visibility, an
//! owner that pops its card up or down while a menu is open does so unaware, and the
//! card comes back in whatever state the owner left it.
//!
//! **One choke point for every menu.** The window's menus come from many places: the
//! app's own right-click menus, every `GtkPopoverMenuBar` item, toolbar menu buttons,
//! `GtkDropDown` lists, the context menu GTK builds for a text field. All of them are
//! `GtkPopover`s, so an emission hook on `GtkWidget::show` (filtered to popovers) and one
//! on `GtkPopover::closed` see every menu open and close, whoever built it — the shape
//! `popoverrelease` uses for the same reason. A popover INSIDE a card (the formatting
//! bar's heading menu) does not conceal that card, or the card would vanish from under
//! its own menu; one in another window conceals nothing here.
//!
//! **Why the opening popover is passed in.** The `show` hook runs before GTK sets the
//! widget's visible flag, so the popover being opened is not yet `is_visible()`; the
//! `closed` hook runs after GTK cleared it (`gtk_popover_hide`, 4.6.9). [`refresh`]
//! therefore counts the open menus as "visible, plus the one opening now", which is
//! right at both hooks whichever order GLib runs a hook and the class handler in.

use super::floating_card::FloatingCard;
use gtk::glib;
use gtk::glib::translate::IntoGlib;
use gtk::prelude::*;
use std::cell::{Cell, RefCell};

/// One surface drawn inside a window that a menu of that window conceals: a floating
/// card, or a comment card.
struct Surface {
    widget: glib::WeakRef<gtk::Widget>,
    /// Whether its owner shows it. Always `true` for a floating card, whose owner shows
    /// and hides it through its visibility; a comment card's owner conceals it this way
    /// when its text scrolls away ([`set_shown`]).
    shown: bool,
}

thread_local! {
    /// Every registered surface still alive. Pruned on each refresh.
    static SURFACES: RefCell<Vec<Surface>> = const { RefCell::new(Vec::new()) };
    /// Every popover seen opening that is still alive. Pruned on each refresh; whether
    /// one is still OPEN is read from its visibility, not from this list.
    static MENUS: RefCell<Vec<glib::WeakRef<gtk::Popover>>> = const { RefCell::new(Vec::new()) };
    /// Whether the two emission hooks are installed (once per process, never removed).
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
}

/// What one open menu is to one card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MenuFact {
    /// The menu is open (visible, or opening right now).
    pub(crate) open: bool,
    /// The menu belongs to the card's window.
    pub(crate) same_window: bool,
    /// The menu is inside the card itself (a menu button on the card).
    pub(crate) inside_card: bool,
}

/// Whether a card is concealed, given what each menu is to it: when any menu of its own
/// window, other than one of its own, is open.
pub(crate) fn concealed_by(menus: impl IntoIterator<Item = MenuFact>) -> bool {
    menus
        .into_iter()
        .any(|m| m.open && m.same_window && !m.inside_card)
}

/// Whether a surface is drawn: its owner shows it and no menu conceals it. The one place
/// the two meet, so neither can draw a surface the other conceals.
pub(crate) fn drawn(shown: bool, veiled: bool) -> bool {
    shown && !veiled
}

/// Register a newly built card, installing the hooks the first time. Called from the
/// card's `constructed`, so no card can be built outside this.
pub(super) fn register(card: &FloatingCard) {
    register_surface(card.upcast_ref(), true);
}

/// Register `widget` as a surface menus conceal, shown by its owner or not.
fn register_surface(widget: &gtk::Widget, shown: bool) {
    install();
    SURFACES.with(|s| {
        s.borrow_mut().push(Surface {
            widget: widget.downgrade(),
            shown,
        })
    });
}

/// Show or conceal `widget` for its OWNER's reasons (a comment card whose text scrolled
/// away, TDD 17.25), without closing it. It is drawn only while shown and no menu of its
/// window is open, so an open menu keeps it concealed and closing the menu cannot draw
/// a card its owner concealed. Registers `widget` on first use.
pub(crate) fn set_shown(widget: &gtk::Widget, on: bool) {
    let known = SURFACES.with(|s| {
        s.borrow_mut()
            .iter_mut()
            .find(|r| r.widget.upgrade().as_ref() == Some(widget))
            .map(|r| r.shown = on)
            .is_some()
    });
    if !known {
        register_surface(widget, on);
    }
    apply(widget, on, &live_menus(), None);
}

/// Bring `card`'s concealment in line with the menus open now. Called when the card is
/// shown, so a card raised while a menu is already open (or moved into a window that
/// has one open) comes up concealed.
pub(super) fn sync(card: &FloatingCard) {
    apply(card.upcast_ref(), true, &live_menus(), None);
}

/// Install the `show` and `closed` emission hooks, once.
fn install() {
    if INSTALLED.with(|i| i.replace(true)) {
        return;
    }
    hook("show", gtk::Widget::static_type(), on_show_hook);
    hook("closed", gtk::Popover::static_type(), on_closed_hook);
}

/// Add `f` as an emission hook on signal `name` of `ty`.
fn hook(
    name: &str,
    ty: glib::Type,
    f: unsafe extern "C" fn(
        *mut glib::gobject_ffi::GSignalInvocationHint,
        u32,
        *const glib::gobject_ffi::GValue,
        glib::ffi::gpointer,
    ) -> glib::ffi::gboolean,
) {
    // `g_signal_lookup` finds a signal only once its class is initialised. The class
    // reference is deliberately never dropped: the hooks live as long as the process.
    std::mem::forget(glib::Class::<glib::Object>::from_type(ty));
    let Some(signal) = glib::subclass::signal::SignalId::lookup(name, ty) else {
        log::error!("menu veil: no `{name}` signal on {ty}; floating cards will show under menus");
        return;
    };
    // SAFETY: `f` matches `GSignalEmissionHook`, the signal id is valid for `ty`, and no
    // user data is passed, so there is nothing to destroy.
    unsafe {
        glib::gobject_ffi::g_signal_add_emission_hook(
            signal.into_glib(),
            0,
            Some(f),
            std::ptr::null_mut(),
            None,
        );
    }
}

/// The popover a hook was emitted on, if it was emitted on one.
///
/// # Safety
/// `param_values` must point at `n_param_values` valid `GValue`s, as GLib passes them.
unsafe fn emitting_popover(
    n_param_values: u32,
    param_values: *const glib::gobject_ffi::GValue,
) -> Option<gtk::Popover> {
    if n_param_values == 0 || param_values.is_null() {
        return None;
    }
    // SAFETY: `param_values[0]` is the emitting instance, and `glib::Value` is a
    // transparent wrapper over `GValue`. It is borrowed for this call only.
    let instance = unsafe { &*(param_values as *const glib::Value) };
    instance.get::<gtk::Popover>().ok()
}

/// `GtkWidget::show` emission hook: a popover is opening. Returns `TRUE` to stay installed.
unsafe extern "C" fn on_show_hook(
    _ihint: *mut glib::gobject_ffi::GSignalInvocationHint,
    n_param_values: u32,
    param_values: *const glib::gobject_ffi::GValue,
    _data: glib::ffi::gpointer,
) -> glib::ffi::gboolean {
    // SAFETY: GLib hands a hook the emission's own parameters.
    if let Some(popover) = unsafe { emitting_popover(n_param_values, param_values) } {
        // A panic must not unwind into GLib's C frames.
        let _ = std::panic::catch_unwind(|| {
            MENUS.with(|m| m.borrow_mut().push(popover.downgrade()));
            refresh(Some(&popover));
        });
    }
    glib::ffi::GTRUE
}

/// `GtkPopover::closed` emission hook: a popover has closed. Returns `TRUE` to stay
/// installed.
unsafe extern "C" fn on_closed_hook(
    _ihint: *mut glib::gobject_ffi::GSignalInvocationHint,
    n_param_values: u32,
    param_values: *const glib::gobject_ffi::GValue,
    _data: glib::ffi::gpointer,
) -> glib::ffi::gboolean {
    // SAFETY: GLib hands a hook the emission's own parameters.
    if unsafe { emitting_popover(n_param_values, param_values) }.is_some() {
        let _ = std::panic::catch_unwind(|| refresh(None));
    }
    glib::ffi::GTRUE
}

/// The popovers seen opening that are still alive, pruning the dead.
fn live_menus() -> Vec<gtk::Popover> {
    MENUS.with(|m| {
        let mut m = m.borrow_mut();
        m.retain(|w| w.upgrade().is_some());
        m.iter().filter_map(glib::WeakRef::upgrade).collect()
    })
}

/// Re-decide every surface's concealment. `opening` is a popover being shown right
/// now, which counts as open although GTK has not set its visible flag yet.
fn refresh(opening: Option<&gtk::Popover>) {
    let menus = live_menus();
    // Collected first, applied after: drawing a surface must not run under the borrow.
    let surfaces: Vec<(gtk::Widget, bool)> = SURFACES.with(|s| {
        let mut s = s.borrow_mut();
        s.retain(|r| r.widget.upgrade().is_some());
        s.iter()
            .filter_map(|r| r.widget.upgrade().map(|w| (w, r.shown)))
            .collect()
    });
    for (widget, shown) in &surfaces {
        apply(widget, *shown, &menus, opening);
    }
}

/// Draw or conceal `widget`, shown by its owner or not, against `menus` (plus `opening`).
fn apply(
    widget: &gtk::Widget,
    shown: bool,
    menus: &[gtk::Popover],
    opening: Option<&gtk::Popover>,
) {
    let root = widget.root();
    let facts = menus.iter().map(|menu| MenuFact {
        open: menu.is_visible() || Some(menu) == opening,
        same_window: root.is_some() && menu.root() == root,
        inside_card: menu.is_ancestor(widget),
    });
    draw(widget, drawn(shown, concealed_by(facts)));
}

/// Draw (`true`) or conceal `widget`: its opacity and whether it takes clicks. A no-op
/// when it is already in that state, so a refresh queues no redraw for one it leaves.
fn draw(widget: &gtk::Widget, on: bool) {
    let opacity = if on { 1.0 } else { 0.0 };
    if (widget.opacity() - opacity).abs() > f64::EPSILON {
        widget.set_opacity(opacity);
    }
    if widget.can_target() != on {
        widget.set_can_target(on);
    }
}

/// Whether `card` is concealed now — for tests on both sides of this module.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) fn is_concealed(card: &impl IsA<gtk::Widget>) -> bool {
    card.opacity() == 0.0 && !card.can_target()
}

#[cfg(test)]
mod tests {
    use super::{concealed_by, MenuFact};

    fn fact(open: bool, same_window: bool, inside_card: bool) -> MenuFact {
        MenuFact {
            open,
            same_window,
            inside_card,
        }
    }

    /// A surface is drawn only when its owner shows it and no menu conceals it.
    #[test]
    fn a_surface_is_drawn_only_when_shown_and_not_veiled() {
        assert!(super::drawn(true, false));
        assert!(
            !super::drawn(true, true),
            "a menu conceals what its owner shows"
        );
        assert!(
            !super::drawn(false, false),
            "an owner conceals with no menu open"
        );
        assert!(!super::drawn(false, true), "neither undoes the other");
    }

    /// Only an open menu of the card's own window, not inside the card, conceals it.
    #[test]
    fn only_an_open_menu_of_the_cards_window_outside_it_conceals_it() {
        assert!(!concealed_by([]), "no menus");
        assert!(
            concealed_by([fact(true, true, false)]),
            "an open menu of its window"
        );
        assert!(!concealed_by([fact(false, true, false)]), "a closed menu");
        assert!(
            !concealed_by([fact(true, false, false)]),
            "another window's menu"
        );
        assert!(
            !concealed_by([fact(true, true, true)]),
            "the card's own menu"
        );
        assert!(
            concealed_by([fact(true, true, true), fact(true, true, false)]),
            "its own menu open beside another of its window's"
        );
        assert!(
            !concealed_by([fact(false, true, false), fact(true, false, false)]),
            "a closed one and a foreign one"
        );
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;
    use crate::testpump::{drain_for, until, Clock, TOOLTIP_HOVER_DRAIN};
    use crate::widgets::floating_card::FloatingCardExt;
    use gtk::gdk;

    /// A presented window holding an overlay with a card popped up over it, plus a
    /// button to parent a menu to. The card holds a menu button of its own.
    struct Rig {
        win: gtk::Window,
        card: FloatingCard,
        host_button: gtk::Button,
        card_button: gtk::Button,
    }

    fn rig() -> Rig {
        let win = gtk::Window::new();
        let host = gtk::Overlay::new();
        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let host_button = gtk::Button::with_label("host");
        content.append(&host_button);
        host.set_child(Some(&content));
        host.set_size_request(400, 300);
        win.set_child(Some(&host));
        let card = FloatingCard::new();
        let card_button = gtk::Button::with_label("on the card");
        card.set_child(Some(&card_button));
        card.attach(&host, &content);
        card.set_pointing_to(Some(&gdk::Rectangle::new(150, 200, 1, 16)));
        win.present();
        card.popup();
        until(Clock::Frame, "the card to map", || card.is_mapped());
        Rig {
            win,
            card,
            host_button,
            card_button,
        }
    }

    /// A popover menu parented to `parent`, with something focusable in it (GTK 4.6.9
    /// raises a critical when an autohide popover with nothing to focus opens).
    fn menu_on(parent: &impl IsA<gtk::Widget>) -> gtk::Popover {
        let popover = gtk::Popover::new();
        popover.set_child(Some(&gtk::Button::with_label("item")));
        popover.set_parent(parent);
        popover
    }

    fn open(popover: &gtk::Popover) {
        popover.popup();
        until(Clock::Frame, "the menu to map", || popover.is_mapped());
    }

    /// Close the menus and the card, wait out GTK's tooltip timeout (GTK4Rs/AP-117), then
    /// unparent the menus and destroy the windows.
    fn teardown(wins: &[&gtk::Window], menus: &[&gtk::Popover], card: &FloatingCard) {
        for menu in menus {
            menu.popdown();
        }
        card.popdown();
        drain_for(Clock::Frame, TOOLTIP_HOVER_DRAIN);
        for menu in menus {
            menu.unparent();
        }
        for win in wins {
            win.destroy();
        }
    }

    /// **A menu of the card's window conceals the card while it is open, and the card
    /// comes back as it was when the menu closes (TDD 17.82).** The card stays visible
    /// throughout — concealment is not a hide, so its owner hears no `closed`.
    ///
    /// Mutation: drop the `show` hook and the first assertion fails; drop the `closed`
    /// hook and the card stays concealed after the menu closes.
    #[gtktest::test]
    fn a_menu_of_the_window_conceals_the_card_until_it_closes() {
        let Rig {
            win,
            card,
            host_button,
            ..
        } = rig();
        let closed = std::rc::Rc::new(Cell::new(0));
        card.connect_closed({
            let closed = closed.clone();
            move |_| closed.set(closed.get() + 1)
        });
        assert!(
            !is_concealed(&card),
            "precondition: the card is drawn before any menu"
        );

        let menu = menu_on(&host_button);
        open(&menu);
        assert!(is_concealed(&card), "an open menu must conceal the card");
        assert!(card.is_visible(), "concealed, not hidden");

        menu.popdown();
        assert!(
            !is_concealed(&card),
            "the card must come back when the menu closes"
        );
        assert!(card.is_visible(), "and still be up");
        assert_eq!(
            closed.get(),
            0,
            "concealing must never tell the owner the card went"
        );

        teardown(&[&win], &[&menu], &card);
    }

    /// **A card raised while a menu is already open comes up concealed, and one taken down
    /// meanwhile stays down when the menu closes.** Owners keep driving their card while
    /// the menu is up (a selection change pops it up or down); the menu decides only
    /// whether it is drawn.
    #[gtktest::test]
    fn a_card_driven_while_the_menu_is_open_follows_its_owner_once_it_closes() {
        let Rig {
            win,
            card,
            host_button,
            ..
        } = rig();
        card.popdown();
        let menu = menu_on(&host_button);
        open(&menu);
        card.popup();
        assert!(
            is_concealed(&card),
            "a card raised under an open menu stays concealed"
        );
        card.popdown();
        menu.popdown();
        assert!(!card.is_visible(), "a card its owner took down stays down");
        card.popup();
        assert!(!is_concealed(&card), "and is drawn when next raised");

        teardown(&[&win], &[&menu], &card);
    }

    /// **A menu on the card itself does not conceal it, and another window's menu does not
    /// either.** The first is the formatting bar's heading menu, which would otherwise take
    /// the bar away from under itself.
    #[gtktest::test]
    fn the_cards_own_menu_and_another_windows_leave_it_drawn() {
        let Rig {
            win,
            card,
            host_button,
            card_button,
        } = rig();
        let own = menu_on(&card_button);
        open(&own);
        assert!(
            !is_concealed(&card),
            "the card's own menu must not conceal it"
        );
        own.popdown();

        let other = gtk::Window::new();
        let other_button = gtk::Button::with_label("elsewhere");
        other.set_child(Some(&other_button));
        other.present();
        until(Clock::Frame, "the other window to map", || {
            other.is_mapped()
        });
        let foreign = menu_on(&other_button);
        open(&foreign);
        assert!(
            !is_concealed(&card),
            "another window's menu must not conceal it"
        );

        // Control: the same rig does conceal for a menu of its own window, or the two
        // assertions above prove nothing about this module.
        let host_menu = menu_on(&host_button);
        open(&host_menu);
        assert!(
            is_concealed(&card),
            "control: a menu of its window conceals it"
        );
        host_menu.popdown();

        teardown(&[&win, &other], &[&own, &foreign, &host_menu], &card);
    }

    /// **A card its owner concealed and a menu both decide whether it is drawn, and
    /// neither can draw it over the other (TDD 17.82, 17.25).** The comment card is
    /// concealed by its owner when its text scrolls away and by the veil while a menu is
    /// open, through the same two properties.
    ///
    /// Mutation: drawing on `!veiled` alone (ignoring `shown`) draws the scrolled-away
    /// card when the menu closes; drawing on `shown` alone draws it under the menu.
    #[gtktest::test]
    fn an_owner_and_a_menu_each_keep_a_comment_card_concealed() {
        let Rig {
            win,
            card,
            host_button,
            ..
        } = rig();
        // A comment card: an overlay child its owner shows through `set_shown`.
        let comment = gtk::Button::with_label("comment card");
        let host = card.parent().expect("the card's overlay");
        host.downcast_ref::<gtk::Overlay>()
            .expect("an overlay")
            .add_overlay(&comment);
        set_shown(comment.upcast_ref(), true);
        until(Clock::Frame, "the comment card to map", || {
            comment.is_mapped()
        });
        assert!(!is_concealed(&comment), "precondition: drawn");

        let menu = menu_on(&host_button);
        open(&menu);
        assert!(
            is_concealed(&comment),
            "an open menu conceals a comment card"
        );
        set_shown(comment.upcast_ref(), true);
        assert!(
            is_concealed(&comment),
            "its owner placing it again under an open menu must not draw it"
        );
        set_shown(comment.upcast_ref(), false);
        menu.popdown();
        assert!(
            is_concealed(&comment),
            "a card its owner concealed while the menu was open stays concealed after"
        );
        set_shown(comment.upcast_ref(), true);
        assert!(!is_concealed(&comment), "its owner shows it again");

        open(&menu);
        menu.popdown();
        assert!(
            !is_concealed(&comment),
            "a shown card is drawn again when the menu closes"
        );
        teardown(&[&win], &[&menu], &card);
    }
}
