//! What the window asks before a session is changed: a name, and whether to delete.

use std::rc::Rc;

use gtk::prelude::*;
use sessions::SessionName;

use super::{in_the_background, unsaved_in, Shown, GAP, SMALL_GAP, TITLE};
use crate::managing::Change;
use gtkbase::a11y;

/// Why a name typed cannot be one, among the sessions listed. The Manager looks again, at the
/// disk, before anything is changed.
fn refusal(text: &str, present: Option<&SessionName>, listed: &[String]) -> Option<String> {
    let name = match SessionName::parse(text) {
        Ok(name) => name,
        Err(why) => return Some(format!("The name cannot be used: {why}.")),
    };
    if present.is_some_and(|present| present.shown() == name.shown()) {
        return Some("The session has that name already.".to_owned());
    }
    // In other capitals it is still the same session.
    let is_its_own = present.is_some_and(|present| present.key() == name.key());
    let is_taken = !is_its_own && listed.iter().any(|key| key == name.key());
    is_taken.then(|| "There is a session with that name.".to_owned())
}

/// Ask what a new session is to be called.
pub(super) fn new_name(shown: &Rc<Shown>) {
    ask_name(shown, "Add Session", "_Add", None, Change::Add);
}

/// Ask for another name for the session that is chosen.
pub(super) fn other_name(shown: &Rc<Shown>) {
    let Some(from) = shown.chosen().and_then(|one| one.session) else {
        return;
    };
    let present = from.clone();
    ask_name(
        shown,
        "Rename Session",
        "_Rename",
        Some(present),
        move |to| Change::Rename {
            from: from.clone(),
            to,
        },
    );
}

fn ask_name(
    shown: &Rc<Shown>,
    title: &str,
    verb: &str,
    present: Option<SessionName>,
    change: impl Fn(SessionName) -> Change + 'static,
) {
    let dialog = gtk::Window::builder()
        .transient_for(&shown.window)
        .modal(true)
        .title(title)
        .default_width(360)
        .resizable(false)
        .build();
    #[cfg(windows)]
    gtkbase::platform::win32::caption::follow(&dialog);
    let label = gtk::Label::with_mnemonic("_Name");
    let entry = gtk::Entry::new();
    entry.set_text(present.as_ref().map_or("", SessionName::shown));
    entry.set_hexpand(true);
    entry.set_activates_default(true);
    a11y::name_field(&entry, "Name");
    label.set_mnemonic_widget(Some(&entry));
    let field = gtk::Box::new(gtk::Orientation::Horizontal, GAP);
    field.append(&label);
    field.append(&entry);
    let reason = gtk::Label::new(None);
    reason.set_xalign(0.0);
    reason.set_wrap(true);
    reason.add_css_class("dim-label");

    let cancel = gtk::Button::with_mnemonic("_Cancel");
    let ok = gtk::Button::with_mnemonic(verb);
    ok.add_css_class("suggested-action");
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, SMALL_GAP);
    buttons.set_halign(gtk::Align::End);
    buttons.append(&cancel);
    buttons.append(&ok);
    let all = gtk::Box::new(gtk::Orientation::Vertical, GAP);
    all.set_margin_top(GAP);
    all.set_margin_bottom(GAP);
    all.set_margin_start(GAP);
    all.set_margin_end(GAP);
    all.append(&field);
    all.append(&reason);
    all.append(&buttons);
    dialog.set_child(Some(&all));
    dialog.set_default_widget(Some(&ok));

    let judge = {
        let shown = Rc::downgrade(shown);
        move |text: &str| {
            let listed = shown.upgrade().map_or_else(Vec::new, |shown| {
                let listed = shown.listed.borrow();
                let named = listed.iter().filter_map(|one| one.session.as_ref());
                named.map(|name| name.key().to_owned()).collect()
            });
            refusal(text, present.as_ref(), &listed)
        }
    };
    let look = {
        let (ok, reason) = (ok.downgrade(), reason.downgrade());
        move |entry: &gtk::Entry| {
            let (Some(ok), Some(reason)) = (ok.upgrade(), reason.upgrade()) else {
                return;
            };
            let text = entry.text();
            let why = judge(text.as_str());
            ok.set_sensitive(why.is_none());
            // Nothing typed yet needs no telling.
            let why = why.filter(|_| !text.is_empty()).unwrap_or_default();
            reason.set_text(&why);
        }
    };
    look(&entry);
    entry.connect_changed(look);

    let weak = dialog.downgrade();
    cancel.connect_clicked(move |_| {
        if let Some(dialog) = weak.upgrade() {
            dialog.close();
        }
    });
    let (weak, field) = (dialog.downgrade(), entry.downgrade());
    let asked_in = Rc::downgrade(shown);
    ok.connect_clicked(move |_| {
        let (Some(dialog), Some(entry)) = (weak.upgrade(), field.upgrade()) else {
            return;
        };
        let name = SessionName::parse(entry.text().as_str());
        dialog.close();
        if let (Some(shown), Ok(name)) = (asked_in.upgrade(), name) {
            shown.change(change(name));
        }
    });
    close_on_escape(&dialog);
    gtkbase::close_by_the_usual_keys(&dialog);
    dialog.present();
    entry.grab_focus();
}

/// As GTK's own dialogs do.
pub(super) fn close_on_escape(dialog: &gtk::Window) {
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(|keys, key, _, _| {
        let dialog = keys.widget().and_downcast::<gtk::Window>();
        match (key, dialog) {
            (gtk::gdk::Key::Escape, Some(dialog)) => {
                dialog.close();
                gtk::glib::Propagation::Stop
            }
            _ => gtk::glib::Propagation::Proceed,
        }
    });
    dialog.add_controller(keys);
}

/// What the reader is told before the session is deleted.
fn warning(is_open: bool, unsaved: usize) -> String {
    let work = match unsaved {
        _ if is_open => {
            " The session is open, so it is closed first and asks about unsaved documents, as \
             Quit does."
                .to_owned()
        }
        0 => String::new(),
        1 => " It holds unsaved work in one document, which is lost.".to_owned(),
        n => format!(" It holds unsaved work in {n} documents, which is lost."),
    };
    format!(
        "Its windows and settings are forgotten. The documents themselves are not deleted.{work}"
    )
}

/// Ask whether the session that is chosen may be deleted.
pub(super) fn delete(shown: &Rc<Shown>) {
    let Some(chosen) = shown.chosen() else { return };
    let Some(name) = chosen.session.clone() else {
        return;
    };
    let app_state = std::sync::Arc::clone(&shown.desk.app_state);
    let looked_at = name.clone();
    in_the_background(
        move || unsaved_in(&app_state, &looked_at),
        move |shown, unsaved| {
            // An open one counts none: what it had is asked about before it closes.
            let unsaved = unsaved.filter(|_| !chosen.is_open).unwrap_or(0);
            confirm(shown, name, chosen.is_open, unsaved);
        },
    );
}

fn confirm(shown: &Rc<Shown>, name: SessionName, is_open: bool, unsaved: usize) {
    let dialog = gtk::MessageDialog::builder()
        .transient_for(&shown.window)
        .modal(true)
        .title(TITLE)
        .message_type(gtk::MessageType::Warning)
        .text(format!("Delete the session “{}”?", name.shown()))
        .secondary_text(warning(is_open, unsaved))
        .build();
    #[cfg(windows)]
    gtkbase::platform::win32::caption::follow(&dialog);
    dialog.add_button("_Cancel", gtk::ResponseType::Cancel);
    let delete = dialog.add_button("_Delete", gtk::ResponseType::Accept);
    delete.add_css_class("destructive-action");
    dialog.set_default_response(gtk::ResponseType::Cancel);
    let shown = Rc::downgrade(shown);
    dialog.connect_response(move |dialog, response| {
        dialog.destroy();
        if let (gtk::ResponseType::Accept, Some(shown)) = (response, shown.upgrade()) {
            let name = name.clone();
            shown.change(Change::Delete { name, unsaved });
        }
    });
    dialog.present();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TDD 33.11. Mutations: a name in use not refused, in other capitals; the present name
    /// taken for another session's; the reason left out.
    #[test]
    fn a_name_that_cannot_be_used_says_why() {
        let listed = ["vet_snotes".to_owned(), "work".to_owned()];
        let own = SessionName::parse("Work").unwrap();
        let why = |text: &str, present| refusal(text, present, &listed).unwrap_or_default();
        assert_eq!(why("Trip", None), "");
        assert!(why("VET notes", None).contains("There is a session"));
        assert!(why("vet notes", Some(&own)).contains("There is a session"));
        assert!(why("a/b", None).contains("cannot be used"));
        assert!(why("Work", Some(&own)).contains("already"));
        assert_eq!(why("WORK", Some(&own)), "", "only written otherwise");
    }

    /// TDD 33.11, 33.11a. Mutations: unsaved work not mentioned; the documents not; the
    /// closing not.
    #[test]
    fn deleting_says_what_is_lost_and_what_is_not() {
        for (is_open, unsaved) in [(false, 0), (false, 1), (false, 3), (true, 0)] {
            assert!(warning(is_open, unsaved).contains("documents themselves are not deleted"));
        }
        assert!(!warning(false, 0).contains("unsaved"));
        assert!(warning(false, 1).contains("in one document, which is lost"));
        assert!(warning(false, 3).contains("in 3 documents"));
        assert!(warning(true, 0).contains("closed first"));
    }
}
