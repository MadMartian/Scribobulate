//! The spell checker's rows in the editor's context menu (TDD 31.12, 31.15, 31.22):
//! corrections for the word right-clicked, and the Spell Checker submenu.
//!
//! The submenu's pages are built by walking the model Edit ▸ Spell Checker shows
//! (`app::spellmenu`), so the two surfaces offer the same items in the same order. Every
//! row binds its action by name, so its sensitivity, tick and effect are the action's.

use super::contextmenu::{dismiss_context_popover, text_row, MenuPages};
use super::spelling::{self, Word};
use super::*;
use gtk::gio::MenuModel;

/// The page Spell Checker opens. A submenu's page is named after its parent's, so Back
/// and the Left arrow know where to go ([`super::contextmenu::parent_page`]).
const PAGE: &str = "spell";

/// Put `word`'s corrections at the top of `main`. Nothing at all when there are none.
pub(super) fn prepend_corrections(
    main: &gtk::Box,
    popover: &gtk::Popover,
    tab: &Rc<winstate::TabState>,
    word: Word,
) {
    let corrections = spelling::corrections(&word);
    if corrections.is_empty() {
        return;
    }
    let word = Rc::new(word);
    main.prepend(&gtk::Separator::new(gtk::Orientation::Horizontal));
    for correction in corrections.into_iter().rev() {
        let (row, name) = text_row("");
        name.set_text(&correction);
        let tab = Rc::downgrade(tab);
        let word = word.clone();
        row.connect_clicked(glib::clone!(
            #[weak]
            popover,
            move |_| {
                dismiss_context_popover(&popover);
                if let Some(tab) = tab.upgrade() {
                    spelling::correct(&tab, &word, &correction);
                }
            }
        ));
        main.prepend(&row);
    }
}

/// Add the Spell Checker row to `main`, and its pages.
pub(super) fn append_submenu(main: &gtk::Box, pages: &MenuPages, window: &ApplicationWindow) {
    let row = pages.submenu_row(&crate::app::mnem("Spell Checker"), "main", PAGE);
    main.append(&row);
    add_page(
        pages,
        window,
        PAGE,
        crate::app::spellmenu::build().upcast_ref(),
    );
}

fn add_page(pages: &MenuPages, window: &ApplicationWindow, page: &str, model: &MenuModel) {
    let body = pages.add_page(page);
    append_items(&body, pages, window, page, model);
}

/// Append a row for each item of `model`, its sections set apart by separators as the menu
/// bar draws them.
fn append_items(
    body: &gtk::Box,
    pages: &MenuPages,
    window: &ApplicationWindow,
    page: &str,
    model: &MenuModel,
) {
    for i in 0..model.n_items() {
        if let Some(section) = model.item_link(i, "section") {
            if i > 0 {
                body.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
            }
            append_items(body, pages, window, page, &section);
            continue;
        }
        let text = |name: &str| {
            model
                .item_attribute_value(i, name, Some(glib::VariantTy::STRING))
                .and_then(|v| v.get::<String>())
                .unwrap_or_default()
        };
        let (label, action) = (text("label"), text("action"));
        if let Some(submenu) = model.item_link(i, "submenu") {
            let child = format!("{page}/{}", label.replace('_', ""));
            let row = pages.submenu_row(&label, page, &child);
            row.set_action_name(Some(&action).filter(|a| !a.is_empty()).map(String::as_str));
            body.append(&row);
            add_page(pages, window, &child, &submenu);
            continue;
        }
        let target = model.item_attribute_value(i, "target", None);
        body.append(&leaf_row(
            pages,
            window,
            page,
            &label,
            &action,
            target.as_ref(),
        ));
    }
}

/// A row that does something: a check button where its action holds a state to show, a
/// plain button otherwise.
fn leaf_row(
    pages: &MenuPages,
    window: &ApplicationWindow,
    page: &str,
    label: &str,
    action: &str,
    target: Option<&glib::Variant>,
) -> gtk::Widget {
    let app = window.application();
    let holds_state = action
        .strip_prefix("app.")
        .and_then(|name| app?.action_state(name))
        .is_some();
    let popover = pages.popover();
    if holds_state {
        let row = gtk::CheckButton::with_label(label);
        let markup = pages.add_access_key(&row, label, page);
        row.set_action_name(Some(action));
        row.set_action_target_value(target);
        // See `toolbarmenu::toggle_row`.
        if let Some(name) = row.last_child().and_downcast::<gtk::Label>() {
            name.set_markup(&markup);
        }
        row.connect_toggled(glib::clone!(
            #[weak]
            popover,
            move |row| {
                // Not the tick arriving with the action's state as the menu is built,
                // which is before the row is on screen.
                if row.is_mapped() {
                    dismiss_context_popover(&popover);
                }
            }
        ));
        return row.upcast();
    }
    let (row, name) = text_row("");
    name.set_markup(&pages.add_access_key(&row, label, page));
    row.set_action_name(Some(action));
    row.set_action_target_value(target);
    row.connect_clicked(glib::clone!(
        #[weak]
        popover,
        move |_| dismiss_context_popover(&popover)
    ));
    row.upcast()
}
