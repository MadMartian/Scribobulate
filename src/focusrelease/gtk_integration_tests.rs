use super::*;
use crate::testpump::{until, Clock};
use gtk::prelude::*;
use gtkbase::focusrelease::Disabled;
use std::cell::Cell;
use std::rc::Rc;

/// A presented window with an editable text view inside a box, and the editor focused.
struct Host {
    window: gtk::Window,
    holder: gtk::Box,
    editor: gtk::TextView,
    /// At the editor's focus-out: whether it still had a surface, which is the one
    /// thing GTK 4.24's Win32 input-method focus-out needs to remove its filter.
    /// `None` until it loses focus.
    left_with_surface: Rc<Cell<Option<bool>>>,
}

/// Build a [`Host`], or `None` (announced) when the editor's focus never reached it as
/// an input-method focus would — a window that never became active. The controller is
/// added BEFORE the focus moves: one added later never sees the focus arrive, so it
/// never reports it leaving.
fn host(case: &str) -> Option<Host> {
    install();
    let window = gtk::Window::new();
    let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let editor = gtk::TextView::new();
    let left_with_surface = Rc::new(Cell::new(None));
    let focus = gtk::EventControllerFocus::new();
    focus.connect_leave({
        let left_with_surface = left_with_surface.clone();
        move |c| {
            let surface = c
                .widget()
                .and_then(|w| w.native())
                .and_then(|n| n.surface());
            if left_with_surface.get().is_none() {
                left_with_surface.set(Some(surface.is_some()));
            }
        }
    });
    editor.add_controller(focus.clone());
    holder.append(&editor);
    window.set_child(Some(&holder));
    window.set_default_size(300, 200);
    window.present();
    until(Clock::Frame, "the window to map", || window.is_mapped());
    editor.grab_focus();
    until(Clock::Frame, "the editor to take focus", || {
        editor.has_focus()
    });
    if !focus.is_focus() {
        support::testsymlink::skipped(
            case,
            "the window never became active, so the editor's focus never reached it \
             as an input method's would and there is no focus-out to observe",
        );
        window.destroy();
        return None;
    }
    Some(Host {
        window,
        holder,
        editor,
        left_with_surface,
    })
}

/// **A focused editor removed from a live window loses its focus while it still has a
/// surface** — the tab-close shape. GTK's own unparent only SCHEDULES the focus move,
/// and runs it after the editor has left the window, when there is no surface to find.
/// The control is the same removal with the hook off, which must lose the focus without
/// a surface (or never), or this test is not about the hook.
#[gtktest::test]
fn a_focused_editor_removed_from_its_window_loses_focus_while_it_has_a_surface() {
    const CASE: &str = "focus release: editor removed from a live window";
    let Some(control) = host(CASE) else { return };
    {
        let _off = Disabled::new();
        control.holder.remove(&control.editor);
    }
    until(Clock::Frame, "the scheduled focus move", || {
        gtk::prelude::RootExt::focus(&control.window).is_none()
    });
    assert_ne!(
        control.left_with_surface.get(),
        Some(true),
        "precondition: with the hook off the editor kept its surface through its \
         focus-out, so this case cannot tell the hook from GTK's own teardown"
    );
    control.window.destroy();

    let Some(case) = host(CASE) else { return };
    case.holder.remove(&case.editor);
    assert_eq!(
        case.left_with_surface.get(),
        Some(true),
        "the editor lost focus without a surface (or not at all) as it left the window: \
         GTK 4.24's Win32 input method then leaves its message filter on a freed context"
    );
    case.window.destroy();
}
// No window-close case: an active window that hides already gives its focus widget a
// focus-out with its surface, so such a case passes with the hook removed (measured)
// and would guard nothing. The removal case above is the one GTK gets wrong.
