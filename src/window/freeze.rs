//! A session that has agreed to an update takes no input until the update goes ahead or is
//! called off (TDD 32.33): nobody would be asked about what was typed by then.
//!
//! In each document window everything but the notice of the update, which has the Cancel
//! button, is made insensitive, the other notices are kept off the screen, every command is
//! turned off and dialogs, file dialogs included, are closed, so that neither keys nor pointer nor
//! menus reach a document. Each window says why. All is put back when the [`Freeze`] is
//! dropped: a notice and a command as their own state then says.

use super::toast::INFO_STATUS_TIME;
use super::*;
use gtk::gio;

thread_local! {
    static HELD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether the session is frozen.
pub(crate) fn is_held() -> bool {
    HELD.get()
}

const LINE: &str = "Waiting for the other sessions to answer before updating";

/// What was changed, to be put back.
#[derive(Default)]
pub(crate) struct Freeze {
    insensitive: Vec<glib::WeakRef<gtk::Widget>>,
    hidden: Vec<glib::WeakRef<gtk::Widget>>,
    /// Commands turned off, by where they are: an action held on to would outlive its
    /// window, whose group would not survive hearing from it.
    disabled: Vec<(glib::WeakRef<gio::ActionMap>, String)>,
    /// Each window's line, and what had its keyboard.
    covered: Vec<Covered>,
    /// The windows whose file dialog was taken down, told of it again once it is over.
    lost_a_dialog: Vec<glib::WeakRef<ApplicationWindow>>,
}

struct Covered {
    window: glib::WeakRef<ApplicationWindow>,
    overlay: glib::WeakRef<gtk::Overlay>,
    line: gtk::Label,
    focus: Option<glib::WeakRef<gtk::Widget>>,
}

impl Freeze {
    /// Hold every document window there is. Called again while frozen, for a window opened
    /// meanwhile and a command turned on again.
    /// Says whether a window has been covered that came after the others.
    pub(crate) fn hold(&mut self, app: &gtk::Application) -> bool {
        // One that is ending still runs its timers, and has no commands left to ask for.
        if !app.is_registered() {
            return false;
        }
        let covered_before = self.covered.len();
        HELD.set(true);
        // First: GTK's own stand-in for a native chooser is a window too.
        for over in crate::saferizer::native_dialog::take_down_all() {
            if let Some(window) = document_window_of(Some(over), app) {
                say_the_dialog_was_closed(&window);
                self.lost_a_dialog.push(window.downgrade());
            }
        }
        close_dialogs(app);
        for name in app.list_actions() {
            // A quit changes no document, and calls the update off where it was chosen.
            if name != "quit" {
                self.disable(app.upcast_ref(), &name);
            }
        }
        for window in app.windows() {
            let Ok(window) = window.downcast::<ApplicationWindow>() else {
                continue;
            };
            for name in window.list_actions() {
                self.disable(window.upcast_ref(), &name);
            }
            self.cover(&window);
        }
        covered_before > 0 && self.covered.len() > covered_before
    }

    fn disable(&mut self, map: &gio::ActionMap, name: &str) {
        if let Some(action) = enabled_of(map, name, true) {
            action.set_enabled(false);
            self.disabled.push((map.downgrade(), name.to_owned()));
        }
    }

    fn cover(&mut self, window: &ApplicationWindow) {
        let Some(chrome) = winstate::chrome(window) else {
            return;
        };
        let notice: gtk::Widget = chrome.update_toast.widget().clone().upcast();
        let Some(overlay) = notice.parent().and_downcast::<gtk::Overlay>() else {
            return;
        };
        let is_new = !self
            .covered
            .iter()
            .any(|one| one.overlay.upgrade().as_ref() == Some(&overlay));
        if is_new {
            let line = gtk::Label::builder()
                .label(LINE)
                .wrap(true)
                .halign(gtk::Align::Center)
                .valign(gtk::Align::Start)
                .margin_top(12)
                .can_target(false)
                .css_classes(["app-notification", "osd"])
                .build();
            overlay.add_overlay(&line);
            let focus = gtk::prelude::GtkWindowExt::focus(window);
            self.covered.push(Covered {
                window: window.downgrade(),
                overlay: overlay.downgrade(),
                line,
                focus: focus.map(|widget| widget.downgrade()),
            });
        }
        // Up from the notice to the window: every sibling on the way.
        let mut kept = notice;
        while let Some(parent) = kept.parent() {
            let mut next = parent.first_child();
            while let Some(child) = next {
                next = child.next_sibling();
                let is_a_line = self.covered.iter().any(|one| child == one.line);
                // The window's own decoration stays, for its close button.
                if child == kept || is_a_line || child.is::<gtk::HeaderBar>() {
                    continue;
                }
                // Another notice may hide this one, and Cancel with it.
                if parent == overlay && overlay.child().as_ref() != Some(&child) {
                    // Not `set_visible`: whether it is up stays the notice's own to say.
                    if child.is_child_visible() {
                        child.set_child_visible(false);
                        self.hidden.push(child.downgrade());
                    }
                } else if child.get_sensitive() {
                    child.set_sensitive(false);
                    self.insensitive.push(child.downgrade());
                }
            }
            kept = parent;
        }
        chrome.update_toast.settle();
    }

    /// Put nothing back: the application is ending.
    pub(crate) fn abandon(mut self) {
        self.insensitive.clear();
        self.hidden.clear();
        self.disabled.clear();
        self.covered.clear();
        self.lost_a_dialog.clear();
    }
}

/// Close each dialog that is a window of its own over a document window of `app`: its
/// answer would reach the document.
fn close_dialogs(app: &gtk::Application) {
    let is_over_a_document =
        |window: &gtk::Window| document_window_of(window.transient_for(), app).is_some();
    gtk::Window::list_toplevels()
        .into_iter()
        .filter_map(|widget| widget.downcast::<gtk::Window>().ok())
        .filter(|window| !window.is::<ApplicationWindow>() && window.is_visible())
        .filter(is_over_a_document)
        .for_each(|window| window.close());
}

/// `window`, or the first it is over, that is a document window of `app`.
fn document_window_of(
    mut window: Option<gtk::Window>,
    app: &gtk::Application,
) -> Option<ApplicationWindow> {
    while let Some(one) = window {
        window = one.transient_for();
        if let Ok(document) = one.downcast::<ApplicationWindow>() {
            return (document.application().as_ref() == Some(app)).then_some(document);
        }
    }
    None
}

/// What the dialog was for is not done, and is not to be taken for done.
fn say_the_dialog_was_closed(window: &ApplicationWindow) {
    if let Some(chrome) = winstate::chrome(window) {
        chrome.push_info_notice(
            "A file dialog was closed for the update: nothing was saved or opened",
            INFO_STATUS_TIME,
        );
    }
}

impl Drop for Freeze {
    fn drop(&mut self) {
        HELD.set(false);
        for widget in self.insensitive.iter().filter_map(glib::WeakRef::upgrade) {
            widget.set_sensitive(true);
        }
        for widget in self.hidden.iter().filter_map(glib::WeakRef::upgrade) {
            widget.set_child_visible(true);
        }
        for (map, name) in &self.disabled {
            let action = map.upgrade().and_then(|map| enabled_of(&map, name, false));
            if let Some(action) = action {
                action.set_enabled(true);
            }
        }
        for one in &self.covered {
            if let Some(overlay) = one.overlay.upgrade() {
                overlay.remove_overlay(&one.line);
            }
            if let Some(widget) = one.focus.as_ref().and_then(glib::WeakRef::upgrade) {
                widget.grab_focus();
            }
            // A command whose state changed meanwhile was not told: ask again.
            if let Some(window) = one.window.upgrade().filter(|w| w.application().is_some()) {
                if let Some(chrome) = winstate::chrome(&window) {
                    chrome.update_toast.settle();
                }
                super::tabs::resync_window_actions(&window);
            }
        }
        for window in self.lost_a_dialog.iter().filter_map(glib::WeakRef::upgrade) {
            say_the_dialog_was_closed(&window);
        }
    }
}

/// The command `name` of `map`, where it is on or off as said.
fn enabled_of(map: &gio::ActionMap, name: &str, enabled: bool) -> Option<gio::SimpleAction> {
    let action = map.lookup_action(name).and_downcast::<gio::SimpleAction>();
    action.filter(|action| action.is_enabled() == enabled)
}
