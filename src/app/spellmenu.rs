//! Spell Checker: its menu, and the two application-wide settings it offers (TDD 31.4,
//! 31.6, 31.19–31.22).
//!
//! **One model, two surfaces.** [`build`] makes the `GMenu` behind Edit ▸ Spell Checker,
//! and the editor's context menu builds its pages by walking the same model
//! (`window::spellmenu`), so the two cannot differ.
//!
//! The two settings are `app.` actions, so every window shows the same state. Their values
//! are what the reader chose; whether checking can happen is [`apply`]'s to work out, and
//! the Language menu's first row says so when it cannot.

use super::mnemonics::{escape_mnemonic, mnem};
use crate::spell::{dictionary, ignore, langname};
use gtk::gio::{self, Menu, MenuItem};
use gtk::prelude::*;
use gtk::Application;

/// Whether spell checking is on: a boolean.
pub(crate) const ENABLED: &str = "spell-check";
/// The language chosen: a dictionary's tag, or [`AUTOMATIC`].
pub(crate) const LANGUAGE: &str = "spell-language";
/// The [`LANGUAGE`] state that follows the system.
const AUTOMATIC: &str = "";

thread_local! {
    /// The Language submenu: one model for the whole application, so a change of
    /// dictionaries is one rebuild that every window's menu bar shows. Never frozen,
    /// unlike the rest of the shared menus; changed only by [`show_languages`].
    static LANGUAGES: Menu = Menu::new();
    /// The Ignore Word submenu, shared and never frozen for the same reason: one of its
    /// rows names this instance, which is renamed by saving it as another.
    static IGNORE_WORD: Menu = Menu::new();
}

// ── the menu ─────────────────────────────────────────────────────────────────

/// The Spell Checker submenu, whole.
pub(crate) fn build() -> Menu {
    let ignore_word = IGNORE_WORD.with(Clone::clone);
    if ignore_word.n_items() == 0 {
        fill_ignore_word(&ignore_word);
    }
    let ignore_row = MenuItem::new_submenu(Some(&mnem("Ignore Word")), &ignore_word);
    // As on Change Case's row: a submenu row greys only through an action it names.
    ignore_row.set_attribute_value(
        "action",
        Some(&format!("win.{}", crate::window::spelling::IGNORE_AVAILABLE).to_variant()),
    );

    let toggle = Menu::new();
    toggle.append(Some(&mnem("Enabled")), Some(&format!("app.{ENABLED}")));
    let settings = Menu::new();
    settings.append_item(&ignore_row);
    settings.append_submenu(Some(&mnem("Language")), &LANGUAGES.with(Clone::clone));
    let menu = Menu::new();
    menu.append_section(None, &toggle);
    menu.append_section(None, &settings);
    menu
}

fn fill_ignore_word(menu: &Menu) {
    menu.remove_all();
    menu.append(
        Some(&mnem("Globally")),
        Some(&format!("win.{}", crate::window::spelling::IGNORE_GLOBAL)),
    );
    menu.append(
        Some(&this_instance(sessions::current().map(|i| i.shown()))),
        Some(&format!("win.{}", crate::window::spelling::IGNORE_INSTANCE)),
    );
}

/// This process is another instance from here on: name it in every window's menu. Not at
/// once, since a menu may be what asked for it (GTK4Rs/AP-76).
pub(crate) fn instance_renamed() {
    glib::idle_add_local_full(glib::Priority::HIGH_IDLE, || {
        IGNORE_WORD.with(fill_ignore_word);
        glib::ControlFlow::Break
    });
}

/// The row that ignores a word in this instance only, named after it.
fn this_instance(name: Option<&str>) -> String {
    match name {
        Some(name) => format!("{} _instance", escape_mnemonic(name)),
        None => "Default _instance".to_owned(),
    }
}

/// The Language rows as `(label, tag)`: Automatic, then every dictionary, then the
/// reader's own choice where its dictionary has gone.
fn language_rows(available: &[dictionary::Found], chosen: &str) -> Vec<(String, String)> {
    let mut rows = vec![(automatic_label(available), AUTOMATIC.to_owned())];
    rows.extend(
        available
            .iter()
            .map(|d| (langname::display(&d.tag), d.tag.clone())),
    );
    if !rows.iter().any(|(_, tag)| tag == chosen) {
        let label = format!("{}: no dictionary", langname::display(chosen));
        rows.push((label, chosen.to_owned()));
    }
    let mut taken = Vec::new();
    for (label, _) in &mut rows {
        *label = with_free_letter(label, &mut taken);
    }
    rows
}

/// Automatic names the language it uses, or says why it uses none (TDD 31.20).
fn automatic_label(available: &[dictionary::Found]) -> String {
    let Some(system) = dictionary::system_language() else {
        return "Automatic: the system names no language".to_owned();
    };
    match dictionary::matching(&system, available) {
        Some(found) => format!("Automatic: {}", langname::display(&found.tag)),
        None => format!(
            "Automatic: no dictionary for {}",
            langname::display(&system)
        ),
    }
}

/// `label`, escaped, with the first letter no earlier row took marked as its access key.
/// Unmarked once every letter of it is taken.
fn with_free_letter(label: &str, taken: &mut Vec<char>) -> String {
    let free = label
        .char_indices()
        .find(|(_, c)| c.is_ascii_alphabetic() && !taken.contains(&c.to_ascii_lowercase()));
    let Some((at, letter)) = free else {
        return escape_mnemonic(label);
    };
    taken.push(letter.to_ascii_lowercase());
    let (before, after) = label.split_at(at);
    format!("{}_{}", escape_mnemonic(before), escape_mnemonic(after))
}

/// Put `rows` in the Language submenu. On an idle of its own whenever a window could be
/// showing it, because the change usually comes from one of these very rows being clicked
/// (GTK4Rs/AP-76).
fn show_languages(app: &Application, rows: Vec<(String, String)>) {
    let fill = move || LANGUAGES.with(|menu| fill_languages(menu, &rows));
    if app.windows().is_empty() {
        return fill();
    }
    glib::idle_add_local_full(glib::Priority::HIGH_IDLE, move || {
        fill();
        glib::ControlFlow::Break
    });
}

fn fill_languages(menu: &Menu, rows: &[(String, String)]) {
    menu.remove_all();
    for (label, tag) in rows {
        let item = MenuItem::new(Some(label), None);
        item.set_action_and_target_value(Some(&format!("app.{LANGUAGE}")), Some(&tag.to_variant()));
        menu.append_item(&item);
    }
}

// ── the settings ─────────────────────────────────────────────────────────────

/// Register the two settings with the reader's last choice in this instance, and put them
/// into effect. Before the first window, which is then built under them.
pub(crate) fn add_actions(app: &Application) {
    let saved = crate::session::load();
    let language = saved.spell_language.unwrap_or_default();
    for (name, parameter, initial) in [
        (ENABLED, None, saved.spell_check.to_variant()),
        (
            LANGUAGE,
            Some(glib::VariantTy::STRING),
            language.to_variant(),
        ),
    ] {
        app.add_action(&crate::window::nested_submenu_app_stateful_action(
            app,
            name,
            parameter,
            &initial,
            move |app, _| {
                remember(app, name);
                apply(app);
            },
        ));
    }
    apply(app);
}

/// Save the setting `name` as it now stands, and only it (TDD 31.6).
fn remember(app: &impl IsA<gio::ActionGroup>, name: &str) {
    let (on, language) = choices(app);
    crate::session::amend(|session| {
        if name == ENABLED {
            session.spell_check = on;
        } else {
            session.spell_language = language;
        }
    });
}

/// What the reader chose: whether checking is on, and the language,
/// `None` for Automatic.
fn choices(app: &impl IsA<gio::ActionGroup>) -> (bool, Option<String>) {
    let on = app
        .action_state(ENABLED)
        .and_then(|v| v.get::<bool>())
        .unwrap_or(false);
    let language = app
        .action_state(LANGUAGE)
        .and_then(|v| v.get::<String>())
        .filter(|tag| tag != AUTOMATIC);
    (on, language)
}

/// Make the dictionary in use, and the Language menu, follow the settings.
///
/// Everything is read afresh: the dictionary folders, so a dictionary the reader has just
/// added needs no restart, and both ignore lists, so words another instance ignored
/// globally take effect (SCHEMA § Ignored words).
fn apply(app: &Application) {
    let (on, language) = choices(app);
    let mut available = dictionary::available();
    let loaded = if on {
        ignore::load();
        load(&mut available, language.as_deref())
    } else {
        None
    };
    if on && loaded.is_none() {
        log::info!("spelling: on, with no dictionary to check with");
    }
    show_languages(
        app,
        language_rows(&available, language.as_deref().unwrap_or(AUTOMATIC)),
    );
    crate::window::spelling::use_dictionary(app, loaded);
}

/// Load the dictionary for `language` (`None`: the system's). One that turns out to be
/// unusable is named in the log and struck from `available`, and the next best is tried.
fn load(
    available: &mut Vec<dictionary::Found>,
    language: Option<&str>,
) -> Option<dictionary::Loaded> {
    let system = dictionary::system_language();
    loop {
        let found = match language {
            Some(tag) => available.iter().find(|d| d.tag == tag),
            None => dictionary::matching(system.as_deref()?, available),
        }?
        .clone();
        match dictionary::Loaded::read(&found) {
            Ok(loaded) => return Some(loaded),
            Err(e) => {
                log::warn!("spelling: leaving out the {} dictionary: {e}", found.tag);
                available.retain(|d| *d != found);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_row_takes_the_first_letter_no_earlier_row_has() {
        let mut taken = Vec::new();
        let mut mark = |label| with_free_letter(label, &mut taken);
        assert_eq!(mark("Automatic: Welsh (cy)"), "_Automatic: Welsh (cy)");
        assert_eq!(mark("English (en_CA)"), "_English (en__CA)");
        assert_eq!(mark("English (en_GB)"), "E_nglish (en__GB)");
        assert_eq!(mark("ea"), "ea", "every letter taken");
    }

    #[test]
    fn the_instance_row_names_the_instance() {
        assert_eq!(this_instance(None), "Default _instance");
        assert_eq!(this_instance(Some("my_work")), "my__work _instance");
    }

    /// TDD 31.19, 31.20: a chosen language whose dictionary has gone keeps its row, so
    /// the menu says why nothing is underlined and the choice still shows as made.
    #[test]
    fn a_chosen_language_with_no_dictionary_is_listed_as_such() {
        let rows = language_rows(&[], "cy");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].1, "cy");
        assert_eq!(rows[1].0.replace('_', ""), "Welsh (cy): no dictionary");
        assert_eq!(language_rows(&[], AUTOMATIC).len(), 1);
    }

    /// The rows of a menu as `(label, what it does)`.
    fn rows(menu: &impl IsA<gio::MenuModel>) -> Vec<(String, String)> {
        (0..menu.n_items())
            .map(|i| {
                let text = |attribute| {
                    menu.item_attribute_value(i, attribute, None)
                        .and_then(|value| value.get::<String>())
                        .unwrap_or_default()
                };
                (text("label"), text("action"))
            })
            .collect()
    }

    fn row(label: &str, action: &str) -> (String, String) {
        (label.to_owned(), action.to_owned())
    }

    /// TDD 31.17, 31.19, 31.22: the one model both surfaces show. Mutations: the Ignore
    /// Word row with no action to grey it; its two rows built again for each window.
    #[test]
    fn the_menu_offers_the_switch_the_ignore_rows_and_the_languages() {
        build();
        let menu = build();
        let section = |i| menu.item_link(i, "section").unwrap();
        assert_eq!(rows(&section(0)), [row("_Enabled", "app.spell-check")]);
        let ignore_available = format!("win.{}", crate::window::spelling::IGNORE_AVAILABLE);
        assert_eq!(
            rows(&section(1)),
            [
                row(&mnem("Ignore Word"), &ignore_available),
                row(&mnem("Language"), "")
            ]
        );
        let ignore_word = section(1).item_link(0, "submenu").unwrap();
        assert_eq!(rows(&ignore_word).len(), 2);
        assert_eq!(rows(&ignore_word)[1].0, "Default _instance");

        let languages = Menu::new();
        let chosen = vec![row("_Welsh", "cy"), row("_Automatic", AUTOMATIC)];
        for _ in 0..2 {
            fill_languages(&languages, &chosen);
        }
        assert_eq!(
            rows(&languages),
            [
                row("_Welsh", "app.spell-language"),
                row("_Automatic", "app.spell-language")
            ]
        );
        let target = languages.item_attribute_value(0, "target", None);
        assert_eq!(
            target.and_then(|t| t.get::<String>()).as_deref(),
            Some("cy")
        );
    }

    /// TDD 31.6: only the setting that was changed is saved. Mutations: both written; the
    /// Automatic state saved as a language.
    #[test]
    fn a_setting_is_remembered_on_its_own() {
        let settings = gio::SimpleActionGroup::new();
        let stateful = |name, initial: glib::Variant| {
            let kind = initial.type_().to_owned();
            let parameter = (name == LANGUAGE).then_some(&*kind);
            settings.add_action(&gio::SimpleAction::new_stateful(name, parameter, &initial));
        };
        stateful(ENABLED, true.to_variant());
        stateful(LANGUAGE, AUTOMATIC.to_variant());
        assert_eq!(choices(&settings), (true, None));

        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            crate::session::save(&crate::session::Session {
                spell_language: Some("cy".into()),
                ..Default::default()
            });
            let saved = || {
                let saved = crate::session::load();
                (saved.spell_check, saved.spell_language)
            };
            remember(&settings, ENABLED);
            assert_eq!(saved(), (true, Some("cy".to_owned())));
            settings.change_action_state(ENABLED, &false.to_variant());
            remember(&settings, LANGUAGE);
            assert_eq!(saved(), (true, None));
        });
    }

    /// TDD 31.21: a chosen dictionary that cannot be read is struck out and nothing is used
    /// in its place; a readable one is loaded. Mutations: left in the list; another
    /// language's loaded instead.
    #[test]
    fn a_dictionary_that_cannot_be_read_is_left_out() {
        let folder = tempfile::tempdir().unwrap();
        dictionary::testing::write_small(folder.path(), "qqa");
        dictionary::testing::write_small(folder.path(), "qqb");
        std::fs::write(folder.path().join("qqb.dic"), "damaged").unwrap();
        let mut available = dictionary::testing::found_in(folder.path());
        assert_eq!(available.len(), 2, "the control");

        let damaged = load(&mut available, Some("qqb"));
        assert!(damaged.is_none());
        assert_eq!(available.len(), 1);
        let loaded = load(&mut available, Some("qqa"));
        assert_eq!(loaded.map(|d| d.tag.clone()).as_deref(), Some("qqa"));
    }

    /// Turn the main loop until `done`. Needs no display.
    fn turn_until(mut done: impl FnMut() -> bool) {
        let context = glib::MainContext::default();
        for _ in 0..1000 {
            if done() {
                return;
            }
            context.iteration(false);
        }
        panic!("the main loop never got there");
    }

    /// TDD 33.4, 31.17: the row that names the instance follows it in a menu already built.
    /// Mutation: each menu given rows of its own when it is built.
    #[cfg_attr(not(feature = "gtk-integration-tests"), test)]
    #[cfg_attr(feature = "gtk-integration-tests", gtktest::test)]
    fn the_instance_row_follows_a_new_name() {
        // The lock whoever changes this process's session holds.
        let state = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(state.path(), || {
            struct Back;
            impl Drop for Back {
                fn drop(&mut self) {
                    sessions::set_current(None);
                }
            }
            let _back = Back;
            let built = build();
            let label = || {
                let row = built.item_link(1, "section").unwrap();
                let words = row.item_link(0, "submenu").unwrap();
                words
                    .item_attribute_value(1, "label", None)
                    .and_then(|label| label.get::<String>())
            };
            let before = label();
            sessions::set_current(Some(sessions::SessionName::parse("Vet notes").unwrap()));
            instance_renamed();
            assert_eq!(label(), before, "not from inside whatever asked");
            turn_until(|| label() != before);
            assert_eq!(label().as_deref(), Some("Vet notes _instance"));
            sessions::set_current(None);
            instance_renamed();
            turn_until(|| label() == before);
        });
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;
    use crate::session::Session;
    use crate::testpump::{until, Clock};

    /// Dictionaries of languages nobody has, in this suite's own configuration directory,
    /// removed however the test ends.
    struct Installed(std::path::PathBuf);

    impl Installed {
        fn new() -> Self {
            let folder = crate::config::user_config_dir()
                .expect("the suite pins a configuration directory")
                .join("scribobulate/dictionaries");
            dictionary::testing::write_small(&folder, "qqa");
            dictionary::testing::write_small(&folder, "qqb");
            std::fs::write(folder.join("qqb.dic"), "damaged").unwrap();
            Self(folder)
        }
    }

    impl Drop for Installed {
        fn drop(&mut self) {
            dictionary::set_in_use(None);
            for file in ["qqa.aff", "qqa.dic", "qqb.aff", "qqb.dic"] {
                let _ = std::fs::remove_file(self.0.join(file));
            }
        }
    }

    fn language_labels() -> Vec<String> {
        LANGUAGES.with(|menu| {
            (0..menu.n_items())
                .filter_map(|i| menu.item_attribute_value(i, "label", None)?.get::<String>())
                .map(|label| label.replace('_', ""))
                .collect()
        })
    }

    /// TDD 31.6, 31.19, 31.20, 31.21, 31.23, through the actions every surface names.
    #[gtktest::test]
    fn the_settings_choose_the_dictionary_and_are_remembered() {
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let _teardown = crate::window::testkit::Teardown::new();
            let _installed = Installed::new();
            let in_use = || dictionary::in_use().map(|d| d.tag.clone());

            let fresh = crate::window::testkit::test_app_suffixed("spellmenu.fresh");
            add_actions(&fresh);
            assert_eq!(choices(&fresh), (false, None), "off, and Automatic");
            assert_eq!(in_use(), None);
            let others: Vec<_> = dictionary::available()
                .into_iter()
                .filter(|d| d.tag == "qqa")
                .collect();
            assert_eq!(others.len(), 1);
            assert!(
                load(&mut others.clone(), None).is_none(),
                "another language's dictionary is not used in place of the system's"
            );
            let list = crate::session::state_directory()
                .unwrap()
                .join("ignored-words.toml");
            std::fs::create_dir_all(list.parent().unwrap()).unwrap();
            std::fs::write(list, "qqa = [\"zzkept\"]").unwrap();

            crate::session::save(&Session {
                spell_check: true,
                spell_language: Some("qqa".into()),
                ..Default::default()
            });
            let app = crate::window::testkit::test_app_suffixed("spellmenu.saved");
            add_actions(&app);
            assert_eq!(in_use().as_deref(), Some("qqa"), "as it was left");
            assert!(ignore::is_ignored("qqa", "zzkept"), "so are ignored words");
            assert!(language_labels()[0].starts_with("Automatic: "));
            assert!(language_labels().contains(&"qqa".to_owned()));

            let window = crate::window::new_window(&app, "spelling", "helo\n", None);
            app.activate_action(ENABLED, None);
            assert_eq!(in_use(), None, "off frees it");
            app.activate_action(LANGUAGE, Some(&"qqb".to_variant()));
            assert_eq!(in_use(), None, "still off");
            app.activate_action(ENABLED, None);
            assert_eq!(in_use(), None, "damaged, and nothing used in its place");
            until(Clock::Idle, "the menu to say so", || {
                language_labels().contains(&"qqb: no dictionary".to_owned())
            });
            app.activate_action(LANGUAGE, Some(&"qqa".to_variant()));
            assert_eq!(in_use().as_deref(), Some("qqa"));

            let left = || {
                let saved = crate::session::load();
                (saved.spell_check, saved.spell_language)
            };
            let chosen = (true, Some("qqa".to_owned()));
            assert_eq!(left(), chosen, "saved as it is chosen, so a crash keeps it");
            // Another process sharing the session chose last; this one quitting keeps that.
            crate::session::amend(|session| session.spell_check = false);
            crate::window::persist_for_test(&window);
            assert_eq!(left(), (false, chosen.1));
        });
    }
}
