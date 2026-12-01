//! The platform facts a keyboard or pointer modifier depends on.
//!
//! Which keystroke invokes which command is not decided here: that is the keymap
//! (`crate::keymap`, `data/keymaps/*.toml`), one file per platform. What remains is
//! the handful of facts code needs without a keymap line to read — which modifier a
//! pointer gesture means by "primary", and how a dialog button is pressed on a Mac.
//!
//! GTK4 dropped GTK3's Quartz mapping of `<Primary>` onto the Command key, so on
//! macOS `<Primary>` is **Control**. GTK itself spells Command `<Meta>` on that
//! backend: `GNSMenuItem didChangeAccel` maps `GDK_META_MASK` to
//! `NSEventModifierFlagCommand` (GTK 4.22.4's `gtkapplication-quartz-menu.c`).

/// Which platform a keystroke or modifier is meant for. Passed explicitly so the
/// functions over it are testable for every platform from any host.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Platform {
    Linux,
    Windows,
    /// macOS / the GDK Quartz backend.
    Mac,
}

impl Platform {
    /// Every platform, for guards that check all three from one host.
    #[cfg(test)]
    pub(crate) const ALL: [Platform; 3] = [Platform::Linux, Platform::Windows, Platform::Mac];

    /// The platform this binary was built for.
    pub(crate) const fn host() -> Platform {
        if cfg!(target_os = "macos") {
            Platform::Mac
        } else if cfg!(windows) {
            Platform::Windows
        } else {
            Platform::Linux
        }
    }
}

/// The modifier a "primary" pointer gesture (Ctrl+wheel zoom) uses on `platform`, as
/// an event mask: Command on macOS, Control elsewhere — the modifier the SHIPPED keymap
/// gives the zoom commands. A reader who rebinds the zoom keys does not move the wheel
/// gesture: it is a pointer gesture, not a keymap command.
pub(crate) const fn primary_modifier(platform: Platform) -> gtk::gdk::ModifierType {
    match platform {
        // GTK spells macOS's Command `<Meta>`, and the Quartz backend reports it as
        // `GDK_META_MASK` in an event's modifier state.
        Platform::Mac => gtk::gdk::ModifierType::META_MASK,
        Platform::Linux | Platform::Windows => gtk::gdk::ModifierType::CONTROL_MASK,
    }
}

/// [`primary_modifier`] for the platform this binary runs on.
pub(crate) const fn primary_modifier_for_host() -> gtk::gdk::ModifierType {
    primary_modifier(Platform::host())
}

/// The shortcut that presses a dialog button whose label marks `letter` as its mnemonic
/// (`B_rowse…` → `r`), on `platform` — or `None` where the toolkit's own Alt+letter
/// mnemonic already does it.
///
/// On macOS the Alt key is Option, and Option+letter **types a character** (Option+S is
/// `ß`, Option+R is `®`): GTK's mnemonic never sees a plain letter, so the keystroke
/// lands in the focused field instead of pressing the button. Command+letter is the
/// platform's own way to press a dialog button, and it types nothing.
pub(crate) fn dialog_button_accel(letter: char, platform: Platform) -> Option<String> {
    match platform {
        Platform::Mac => Some(format!("<Meta>{}", letter.to_ascii_lowercase())),
        Platform::Linux | Platform::Windows => None,
    }
}

/// The mnemonic letter a label marks with `_` (`B_rowse…` → `r`), lower-cased; `None`
/// when it marks none. A doubled `__` is a literal underscore, not a marker.
pub(crate) fn mnemonic_letter(label: &str) -> Option<char> {
    let mut chars = label.chars();
    while let Some(c) = chars.next() {
        if c == '_' {
            match chars.next() {
                Some('_') => continue,
                Some(m) => return Some(m.to_ascii_lowercase()),
                None => return None,
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dialog_button_is_pressed_with_command_on_mac_and_by_the_toolkit_elsewhere() {
        assert_eq!(
            dialog_button_accel('R', Platform::Mac).as_deref(),
            Some("<Meta>r")
        );
        assert_eq!(dialog_button_accel('s', Platform::Linux), None);
        assert_eq!(dialog_button_accel('s', Platform::Windows), None);
    }

    #[test]
    fn a_mnemonic_letter_is_the_one_after_the_marker() {
        assert_eq!(mnemonic_letter("B_rowse…"), Some('r'));
        assert_eq!(mnemonic_letter("_Section"), Some('s'));
        assert_eq!(mnemonic_letter("snake__case"), None);
        assert_eq!(mnemonic_letter("a__b_Xy"), Some('x'));
        assert_eq!(mnemonic_letter("Plain"), None);
        assert_eq!(mnemonic_letter("trailing_"), None);
    }
}

/// GTK-object tests (`gtk::accelerator_parse` needs an initialised GTK, hence the
/// `gtk-integration-tests` feature and `#[gtktest::test]`).
#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;

    /// The mask a pointer gesture tests must be the modifier GTK parses out of the
    /// zoom shortcut each platform's keymap ships. The keymap states it as a keystroke
    /// and [`primary_modifier`] as a mask; nothing but this connects them, so a change
    /// to one alone would leave Ctrl+wheel live on a Mac whose every menu reads ⌘.
    ///
    /// MUTATION-CHECKED: `primary_modifier(Platform::Linux)` → `ALT_MASK` fails it.
    #[gtktest::test]
    fn mask_matches_the_shipped_zoom_shortcut() {
        for platform in Platform::ALL {
            let keymap = crate::keymap::shipped(platform);
            let zoom = keymap
                .primary("win.zoom-reset")
                .expect("every keymap binds Reset Zoom");
            let (_key, modifiers) = gtk::accelerator_parse(zoom).expect("GTK parses it");
            assert_eq!(
                modifiers,
                primary_modifier(platform),
                "{platform:?}: the gesture mask disagrees with Reset Zoom's {zoom:?}"
            );
        }
    }

    /// The Mac dialog-button spelling is one GTK parses into Command, so the binding
    /// and every other Command shortcut agree.
    #[gtktest::test]
    fn the_mac_dialog_button_accel_parses_to_command() {
        let accel = dialog_button_accel('s', Platform::Mac).expect("mac binds");
        let (key, mods) = gtk::accelerator_parse(&accel).expect("GTK parses it");
        assert_eq!(key, gtk::gdk::Key::s);
        assert_eq!(mods, primary_modifier(Platform::Mac));
    }
}
