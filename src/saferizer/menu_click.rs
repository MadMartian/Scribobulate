//! The right-click seam: the one way a right-click opens a menu, at the moment the
//! platform's GTK can take the click that follows it.

use gtk::prelude::*;
use std::cell::Cell;
use std::rc::Rc;

/// Where a right-click asked for a menu, in the clicked widget's coordinates.
///
/// Every right-click menu opens at one (`window::contextmenu::ContextMenu::open`), and only
/// [`gesture`] makes one, so a menu cannot be opened from a hand-wired press.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MenuPoint {
    x: f64,
    y: f64,
}

impl MenuPoint {
    pub(crate) fn x(self) -> f64 {
        self.x
    }

    pub(crate) fn y(self) -> f64 {
        self.y
    }

    /// The same point in `to`'s coordinates, or unchanged if the two share no window.
    pub(crate) fn translated(
        self,
        from: &impl IsA<gtk::Widget>,
        to: &impl IsA<gtk::Widget>,
    ) -> Self {
        from.translate_coordinates(to, self.x, self.y)
            .map_or(self, |(x, y)| Self { x, y })
    }

    #[cfg(all(test, feature = "gtk-integration-tests"))]
    pub(crate) fn for_test(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

/// Which half of a right-click opens the menu.
#[derive(Clone, Copy, Debug, PartialEq)]
enum OpensOn {
    Press,
    Release,
}

/// On macOS a menu opens as the button comes up. GTK closes an autohide menu on any press
/// that reaches it before the pointer is known to have entered it, and its Quartz backend
/// drops an entry made while a button is down, without repeating it. A menu opened by the
/// press, with the pointer moved onto it before the release, therefore closed on the next
/// click and ignored it (GTK4Rs/AP-437). MEASURED on 4.24.1: 10 of 10, and 0 of 10 released first.
const PLATFORM_OPENS_ON: OpensOn = if cfg!(target_os = "macos") {
    OpensOn::Release
} else {
    OpensOn::Press
};

/// A secondary-button gesture for the caller to add to its widget. It claims the press, so
/// nothing beneath answers it, and calls `open` once per right-click with where the button
/// went DOWN, whichever half opens the menu here.
pub(crate) fn gesture(open: impl Fn(MenuPoint) + 'static) -> gtk::GestureClick {
    gesture_opening_on(PLATFORM_OPENS_ON, open)
}

// The one release handler that is not a `ClickActivation`: that seam reports the release
// point, and a menu belongs to what was pressed.
#[expect(clippy::disallowed_methods)]
fn gesture_opening_on(when: OpensOn, open: impl Fn(MenuPoint) + 'static) -> gtk::GestureClick {
    let gesture = gtk::GestureClick::new();
    gesture.set_button(gtk::gdk::BUTTON_SECONDARY);
    let open = Rc::new(open);
    let pressed_at: Rc<Cell<Option<MenuPoint>>> = Rc::default();
    gesture.connect_pressed({
        let (open, pressed_at) = (Rc::clone(&open), Rc::clone(&pressed_at));
        move |gesture, _, x, y| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            let at = MenuPoint { x, y };
            match when {
                OpensOn::Press => open(at),
                OpensOn::Release => pressed_at.set(Some(at)),
            }
        }
    });
    gesture.connect_cancel({
        let pressed_at = Rc::clone(&pressed_at);
        move |_, _| pressed_at.set(None)
    });
    gesture.connect_released(move |_, _, _, _| {
        if let Some(at) = pressed_at.take() {
            open(at);
        }
    });
    gesture
}

/// Right-click at `(x, y)` through `widget`'s own right-click gesture, both halves, so the
/// menu opens on every platform.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) fn right_click(widget: &impl IsA<gtk::Widget>, x: f64, y: f64) {
    let gesture = widget
        .observe_controllers()
        .iter::<gtk::glib::Object>()
        .filter_map(Result::ok)
        .filter_map(|c| c.downcast::<gtk::GestureClick>().ok())
        .find(|g| g.button() == gtk::gdk::BUTTON_SECONDARY)
        .expect("the widget carries a right-click gesture");
    emit(&gesture, "pressed", x, y);
    emit(&gesture, "released", x, y);
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
fn emit(gesture: &gtk::GestureClick, signal: &str, x: f64, y: f64) {
    gesture.emit_by_name::<()>(signal, &[&1i32, &x, &y]);
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;
    use std::cell::RefCell;

    fn recording(when: OpensOn) -> (gtk::GestureClick, Rc<RefCell<Vec<MenuPoint>>>) {
        let opened: Rc<RefCell<Vec<MenuPoint>>> = Rc::default();
        let seen = Rc::clone(&opened);
        let gesture = gesture_opening_on(when, move |at| seen.borrow_mut().push(at));
        (gesture, opened)
    }

    /// TDD 9.50. Mutation: open on the press in both arms and the second half fails.
    #[gtktest::test]
    fn a_menu_opens_once_on_the_half_of_the_click_its_platform_needs() {
        let down = MenuPoint::for_test(10.0, 20.0);

        let (gesture, opened) = recording(OpensOn::Press);
        emit(&gesture, "pressed", 10.0, 20.0);
        assert_eq!(*opened.borrow(), [down], "on the press");
        emit(&gesture, "released", 90.0, 120.0);
        assert_eq!(*opened.borrow(), [down], "and not again on the release");

        let (gesture, opened) = recording(OpensOn::Release);
        emit(&gesture, "pressed", 10.0, 20.0);
        assert!(opened.borrow().is_empty(), "not while the button is down");
        emit(&gesture, "released", 90.0, 120.0);
        assert_eq!(*opened.borrow(), [down], "where the button went down");
        emit(&gesture, "released", 90.0, 120.0);
        assert_eq!(*opened.borrow(), [down], "a release needs its own press");
    }

    #[gtktest::test]
    fn a_cancelled_right_click_opens_nothing() {
        let (gesture, opened) = recording(OpensOn::Release);
        emit(&gesture, "pressed", 10.0, 20.0);
        gesture.emit_by_name::<()>("cancel", &[&None::<gtk::gdk::EventSequence>]);
        emit(&gesture, "released", 10.0, 20.0);
        assert!(opened.borrow().is_empty());
    }
}
