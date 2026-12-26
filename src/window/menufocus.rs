//! Giving the keyboard back after a menu-bar menu closes (TDD 9.44).
//!
//! **The GTK behaviour.** When one of a `GtkPopoverMenuBar`'s menus closes, GTK leaves the
//! window's focus on the bar's own item (the menu's title) rather than on the widget that
//! had it before the menu opened. MEASURED on GTK 4.24.1 (Windows), and the same on 4.6.9
//! (Linux) in the tests below: logging the window's
//! focus widget around View ▸ Status Bar and Edit ▸ Select All, by mouse and by access
//! key, read editor → a `GtkModelButton` in the menu → `GtkPopoverMenuBarItem`, where it
//! stayed. The same sequence appears headlessly when the item's menu is popped up and
//! down with an entry focused, which is what the tests below drive. The item takes no
//! typing, so after any menu-bar command the next letter went nowhere, and a Space was
//! seen to change the document. Why GTK lands there is not traced in its source.
//!
//! **What this does.** It remembers the last widget outside the menu bar to hold the
//! focus, and when the focus comes out of one of the bar's menus onto the bar itself, it
//! gives the focus back to that widget on the next main-loop turn. A command that moved
//! the focus itself (Find, a comment card, a pane switch) moved it to a widget outside the
//! bar, which is then the remembered one, so the command's choice stands. Nothing happens
//! when:
//!
//! - the focus reached the bar from outside a menu (F10, or Tab into the bar): the reader
//!   asked for the bar;
//! - something else has taken the focus by the time the turn comes, or another of the
//!   bar's menus has opened.
//!
//! Where the remembered widget can no longer take the focus (View ▸ Preview hid the editor,
//! or another tab is showing), the document on screen gets it instead.
//!
//! **Deferred, never in the close itself.** The focus lands on the item while the menu's
//! close is still being emitted; moving it from there is the GTK4Rs/AP-30 shape. An idle
//! callback runs once that emission has unwound, with no fixed delay.
//!
//! Not Windows-only: the menu bar is GTK's on every platform that packs one (macOS uses
//! the system menu bar and packs none, so nothing is installed there).

use gtk::glib;
use gtk::prelude::*;
use gtk::ApplicationWindow;
use std::cell::Cell;
use std::rc::Rc;

/// Watch `window`'s focus and give it back after `bar`'s menus close. Once per window.
pub(crate) fn install(window: &ApplicationWindow, bar: &gtk::PopoverMenuBar) {
    let page: Rc<glib::WeakRef<gtk::Widget>> = Rc::new(glib::WeakRef::new());
    // Whether one of the bar's menus has held the focus since the focus last reached the
    // bar. Set when the focus enters a menu, spent when it reaches the bar.
    let from_menu = Rc::new(Cell::new(false));
    let bar_ref = bar.downgrade();
    window.connect_notify_local(Some("focus-widget"), move |win, _| {
        let Some(bar) = bar_ref.upgrade() else {
            return;
        };
        let Some(focus) = gtk::prelude::GtkWindowExt::focus(win) else {
            return;
        };
        match place(&focus, &bar) {
            Place::Menu => from_menu.set(true),
            Place::Bar => {
                if from_menu.replace(false) {
                    give_back(win, &bar, &page);
                }
            }
            Place::Page => {
                // A command run from a menu that moves the focus lands here while the menu
                // is still open; the menu's close still follows, so the flag stays set.
                if !menu_open(&bar) {
                    from_menu.set(false);
                }
                if focus.ancestor(gtk::Popover::static_type()).is_none() {
                    page.set(Some(&focus));
                }
            }
        }
    });
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Place {
    /// Inside one of the bar's menus.
    Menu,
    /// On the bar itself, outside its menus.
    Bar,
    /// Anywhere else in the window.
    Page,
}

fn place(focus: &gtk::Widget, bar: &gtk::PopoverMenuBar) -> Place {
    let bar: &gtk::Widget = bar.upcast_ref();
    if focus != bar && !focus.is_ancestor(bar) {
        Place::Page
    } else if focus.ancestor(gtk::Popover::static_type()).is_some() {
        // The bar's menus are children of its items, so a popover between the focus and
        // the bar is one of them.
        Place::Menu
    } else {
        Place::Bar
    }
}

/// Whether any of the bar's menus is showing.
fn menu_open(bar: &gtk::PopoverMenuBar) -> bool {
    let children = |w: &gtk::Widget| std::iter::successors(w.first_child(), |c| c.next_sibling());
    children(bar.upcast_ref())
        .flat_map(|item| children(&item).collect::<Vec<_>>())
        .any(|w| w.is::<gtk::Popover>() && w.is_visible())
}

/// On the next turn, if the focus is still on the bar, move it back to the remembered
/// widget, or to the document on screen where that widget can no longer take it.
fn give_back(
    window: &ApplicationWindow,
    bar: &gtk::PopoverMenuBar,
    page: &Rc<glib::WeakRef<gtk::Widget>>,
) {
    let window = window.downgrade();
    let bar = bar.downgrade();
    let page = Rc::clone(page);
    glib::idle_add_local_once(move || {
        let (Some(window), Some(bar)) = (window.upgrade(), bar.upgrade()) else {
            return;
        };
        let still_on_bar = gtk::prelude::GtkWindowExt::focus(&window)
            .is_some_and(|f| place(&f, &bar) == Place::Bar);
        if !still_on_bar {
            return;
        }
        let returned = page.upgrade().is_some_and(|target| {
            let here = target.root().is_some_and(|r| {
                r.upcast_ref::<gtk::Widget>() == window.upcast_ref::<gtk::Widget>()
            });
            here && target.is_mapped() && target.is_sensitive() && target.grab_focus()
        });
        if !returned {
            super::annotations_nav::focus_document_pane(&window);
        }
    });
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;
    use crate::testpump::{until, Clock};
    use crate::winstate::state;

    fn window(suffix: &str, mode: &str) -> ApplicationWindow {
        let app = crate::window::testkit::test_app(&format!(
            "com.extollit.scribobulate.integrationtest.menufocus{suffix}"
        ));
        let win = crate::window::new_window(&app, "IT-menufocus", "# Title\n\nSome text.\n", None);
        crate::window::change_action_state(&win, "view-mode", &mode.to_variant());
        win.set_default_size(900, 600);
        win.present();
        until(Clock::Frame, "the window to map", || win.is_mapped());
        win
    }

    fn focus(win: &ApplicationWindow) -> Option<gtk::Widget> {
        gtk::prelude::GtkWindowExt::focus(win)
    }

    fn editor(win: &ApplicationWindow) -> gtk::Widget {
        state(win).expect("a tab").editor.clone().upcast()
    }

    /// The bar's first item and its menu. `None`, said out loud, where the window has no
    /// menu bar of its own, which may only be macOS.
    fn first_menu(win: &ApplicationWindow) -> Option<(gtk::Widget, gtk::Popover)> {
        let Some(bar) = crate::winstate::chrome(win)
            .expect("chrome")
            .menubar
            .clone()
        else {
            if !cfg!(target_os = "macos") {
                panic!("an in-window menu bar off macOS");
            }
            println!("SKIPPED [9.44]: the menu bar is the system's, so no menu of ours closes");
            return None;
        };
        let item = bar.first_child().expect("the first menu's item");
        let menu = std::iter::successors(item.first_child(), |w| w.next_sibling())
            .find_map(|w| w.downcast::<gtk::Popover>().ok())
            .expect("the first item's menu");
        Some((item, menu))
    }

    fn give_focus(win: &ApplicationWindow, to: &gtk::Widget, what: &str) {
        to.grab_focus();
        until(Clock::Frame, what, || focus(win).as_ref() == Some(to));
    }

    /// Wait until anything [`install`] does about a focus move already made has been done:
    /// one whole frame, then an idle callback of [`give_back`]'s own priority, which the
    /// loop runs after any `give_back` queued before it.
    ///
    /// Never a span of time. The first frame a process draws took about half a second here,
    /// in one main-loop turn: a wait of 300 ms ended inside it, before `give_back` had run,
    /// so the test below failed when run alone.
    fn settle(win: &ApplicationWindow) {
        let clock = win
            .frame_clock()
            .expect("a mapped window has a frame clock");
        let drawn = Rc::new(Cell::new(false));
        let on_drawn = Rc::clone(&drawn);
        let handler = clock.connect_after_paint(move |_| on_drawn.set(true));
        win.queue_draw();
        until(Clock::Frame, "a frame to be drawn", || drawn.get());
        clock.disconnect(handler);
        let ran = Rc::new(Cell::new(false));
        let on_ran = Rc::clone(&ran);
        glib::idle_add_local_once(move || on_ran.set(true));
        until(Clock::Frame, "the queued callbacks to run", || ran.get());
    }

    /// After a menu-bar menu closes, the keyboard is back where it was before the menu
    /// opened.
    ///
    /// Mutation check: without [`install`] the focus stays on the menu bar's item and the
    /// wait times out.
    #[gtktest::test]
    fn closing_a_menu_bar_menu_gives_the_keyboard_back_to_the_editor() {
        let _teardown = crate::window::testkit::Teardown::new();
        let win = window("back", "edit");
        let editor = editor(&win);
        give_focus(&win, &editor, "the editor to take the focus");
        let Some((_, menu)) = first_menu(&win) else {
            return;
        };
        menu.popup();
        until(Clock::Frame, "the menu to open", || menu.is_mapped());
        until(Clock::Frame, "the focus to enter the menu", || {
            focus(&win).is_some_and(|f| f.is_ancestor(&menu))
        });
        menu.popdown();
        until(Clock::Frame, "the keyboard to return to the editor", || {
            focus(&win).as_ref() == Some(&editor)
        });
    }

    /// A command that moves the focus while its menu is open keeps it there: here the
    /// command's choice is the preview, in Side by Side.
    ///
    /// Mutation checks: without [`install`] the focus stays on the bar's item, and with the
    /// remembered widget never updated while a menu is open the editor takes it.
    #[gtktest::test]
    fn a_command_that_moves_the_focus_keeps_it() {
        let _teardown = crate::window::testkit::Teardown::new();
        let win = window("moved", "split");
        let editor = editor(&win);
        give_focus(&win, &editor, "the editor to take the focus");
        let preview: gtk::Widget = crate::window::zoom::get_preview_view(&win)
            .expect("a preview")
            .upcast();
        let Some((_, menu)) = first_menu(&win) else {
            return;
        };
        menu.popup();
        until(Clock::Frame, "the focus to enter the menu", || {
            focus(&win).is_some_and(|f| f.is_ancestor(&menu))
        });
        preview.grab_focus();
        menu.popdown();
        // Not a wait for the preview to have the focus: it has it now, before GTK's own move
        // to the bar.
        settle(&win);
        assert_eq!(
            focus(&win).as_ref(),
            Some(&preview),
            "the command's choice did not stand"
        );
    }

    /// A command that hides what had the keyboard gives it to the document on screen.
    #[gtktest::test]
    fn a_command_that_hides_the_editor_gives_the_keyboard_to_the_preview() {
        let _teardown = crate::window::testkit::Teardown::new();
        let win = window("hidden", "edit");
        give_focus(&win, &editor(&win), "the editor to take the focus");
        let Some((_, menu)) = first_menu(&win) else {
            return;
        };
        menu.popup();
        until(Clock::Frame, "the focus to enter the menu", || {
            focus(&win).is_some_and(|f| f.is_ancestor(&menu))
        });
        crate::window::change_action_state(&win, "view-mode", &"preview".to_variant());
        menu.popdown();
        until(Clock::Frame, "the keyboard to reach the preview", || {
            focus(&win) == crate::window::zoom::get_preview_view(&win).map(|v| v.upcast())
        });
    }

    /// Reaching the bar without a menu (F10 does this) leaves the focus on the bar.
    #[gtktest::test]
    fn focus_moved_to_the_bar_directly_stays_there() {
        let _teardown = crate::window::testkit::Teardown::new();
        let win = window("direct", "edit");
        let editor = editor(&win);
        give_focus(&win, &editor, "the editor to take the focus");
        let Some((item, _)) = first_menu(&win) else {
            return;
        };
        give_focus(&win, &item, "the bar to take the focus");
        settle(&win);
        assert_eq!(
            focus(&win).as_ref(),
            Some(&item),
            "the focus was taken off the bar"
        );
    }
}
