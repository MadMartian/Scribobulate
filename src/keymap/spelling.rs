//! A keystroke as a person writes it (`Ctrl+Shift+S`, `Cmd+[`, `Num*`, `F2`), turned
//! into the one GTK accelerator string it means on a given platform — the only place
//! that translation exists (SCHEMA § Keymap file, "Keystroke spelling").
//!
//! Pure over plain data and free of `gtk::init`: the key name is resolved through
//! `gdk_keyval_from_name`, the same table `gtk_accelerator_parse` consults for the key
//! after the last modifier, so there is no second key-name list here — only the few
//! readable names keysyms spell differently (`Page Down`, `Num*`, `Back`).
//!
//! The output is **canonical**: modifiers in one fixed order, the key lower-cased, so
//! two spellings of one keystroke (`ctrl+s`, `Control+S`; `Ctrl+=`, `Ctrl+equal`) come
//! out as one string, and comparing strings is comparing keystrokes.

use crate::accel::Platform;
use gtk::gdk;
use gtk::glib::translate::{FromGlib, IntoGlib};

/// The longest keystroke text read at all. Longer text is that line's
/// mistake before anything parses it.
pub(crate) const MAX_KEYSTROKE_CHARS: usize = 40;

/// The modifiers a keymap may name. Bits, so a repeated name is harmless.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
struct Mods {
    control: bool,
    shift: bool,
    alt: bool,
    super_: bool,
    meta: bool,
}

impl Mods {
    fn any_but_shift(self) -> bool {
        self.control || self.alt || self.super_ || self.meta
    }

    /// GTK's spelling, in one fixed order so equal keystrokes are equal strings.
    fn gtk_prefix(self) -> String {
        let mut s = String::new();
        for (on, name) in [
            (self.control, "<Control>"),
            (self.shift, "<Shift>"),
            (self.alt, "<Alt>"),
            (self.super_, "<Super>"),
            (self.meta, "<Meta>"),
        ] {
            if on {
                s.push_str(name);
            }
        }
        s
    }
}

/// Why a keystroke's text cannot be used. Worded for the reader of their own file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum KeystrokeError {
    TooLong,
    Empty,
    UnknownKey,
    /// A key with no modifier (or Shift alone) would take over typing.
    NeedsModifier,
    /// Escape, Enter, or Tab without Ctrl: the widgets' own keys, which a reader must
    /// not take away.
    ReservedKey,
    /// Shift named on a key whose character Shift changes (`Ctrl+Shift+/`). GTK
    /// matches the character Shift types, so the line would never fire, or would
    /// silently share a key with `Ctrl+?` (GTK4Rs/AP-51).
    ShiftedCharacter,
}

impl std::fmt::Display for KeystrokeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::TooLong => "too long to be a keystroke",
            Self::Empty => "missing its key",
            Self::UnknownKey => {
                "written with a modifier or key name this application does not know"
            }
            Self::NeedsModifier => {
                "a key with no Ctrl, Alt, Cmd or Super, which would take over typing; \
                 only function keys and Back/Forward may stand alone"
            }
            Self::ShiftedCharacter => {
                "Shift on a key whose character has no upper and lower case; write the \
                 character Shift types instead, e.g. Ctrl+? rather than Ctrl+Shift+/"
            }
            Self::ReservedKey => {
                "a key the widgets keep (Escape, Enter, or Tab without Ctrl), so it cannot be bound"
            }
        })
    }
}

/// One modifier name, case-insensitively. `Option` is `Alt` (Decisions: Spelling).
fn modifier(name: &str, platform: Platform) -> Option<Mods> {
    let m = Mods::default();
    Some(match name.to_ascii_lowercase().as_str() {
        "ctrl" | "control" => Mods { control: true, ..m },
        "shift" => Mods { shift: true, ..m },
        "alt" | "option" => Mods { alt: true, ..m },
        // GTK spells macOS's Command `<Meta>` (gtkaccelgroup.c reads `<Primary>` as
        // Control on every backend); elsewhere the key that plays Cmd's part is Super.
        "cmd" | "command" => match platform {
            Platform::Mac => Mods { meta: true, ..m },
            Platform::Linux | Platform::Windows => Mods { super_: true, ..m },
        },
        "super" => Mods { super_: true, ..m },
        _ => return None,
    })
}

/// Readable key names that keysyms spell differently. Matched case-insensitively,
/// with spaces and underscores ignored (`Page Down`, `PageDown`, `page_down`).
const NAMED_KEYS: &[(&str, &str)] = &[
    ("pageup", "Page_Up"),
    ("pagedown", "Page_Down"),
    ("pgup", "Page_Up"),
    ("pgdn", "Page_Down"),
    ("left", "Left"),
    ("right", "Right"),
    ("up", "Up"),
    ("down", "Down"),
    ("home", "Home"),
    ("end", "End"),
    ("insert", "Insert"),
    ("delete", "Delete"),
    ("del", "Delete"),
    ("backspace", "BackSpace"),
    ("space", "space"),
    ("tab", "Tab"),
    ("enter", "Return"),
    ("return", "Return"),
    ("escape", "Escape"),
    ("esc", "Escape"),
    ("back", "XF86Back"),
    ("forward", "XF86Forward"),
    ("num*", "KP_Multiply"),
    ("num+", "KP_Add"),
    ("num-", "KP_Subtract"),
    ("num/", "KP_Divide"),
    ("num.", "KP_Decimal"),
    ("numenter", "KP_Enter"),
];

/// The keyval a key's text names, or `None`.
fn keyval(text: &str) -> Option<gdk::Key> {
    let mut chars = text.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        // One character names itself: Latin-1 keysyms equal their code point, and every
        // other character is `0x0100_0000 | cp` (the X keysym rule GDK follows).
        let cp = u32::from(c);
        let raw = if cp < 0x100 { cp } else { 0x0100_0000 | cp };
        // SAFETY: a keyval is a plain `u32` newtype; every value is a valid `Key`.
        let key = unsafe { gdk::Key::from_glib(raw) };
        return Some(key.to_lower());
    }
    let folded: String = text
        .chars()
        .filter(|c| *c != ' ' && *c != '_')
        .collect::<String>()
        .to_ascii_lowercase();
    if let Some((_, sym)) = NAMED_KEYS.iter().find(|(name, _)| *name == folded) {
        return gdk::Key::from_name(*sym);
    }
    if let Some(digit) = folded.strip_prefix("num") {
        if digit.len() == 1 && digit.chars().all(|d| d.is_ascii_digit()) {
            return gdk::Key::from_name(format!("KP_{digit}"));
        }
    }
    // A keysym name itself (`equal`, `F7`, `XF86Back`): exact, then with an
    // upper-case initial (`f7` → `F7`), then all lower-case (`EQUAL` → `equal`).
    gdk::Key::from_name(text)
        .or_else(|| {
            let mut c = text.chars();
            let first = c.next()?.to_ascii_uppercase();
            gdk::Key::from_name(format!("{first}{}", c.as_str()))
        })
        .or_else(|| gdk::Key::from_name(text.to_ascii_lowercase()))
        .map(|k| k.to_lower())
}

/// Keys a widget owns. Escape and Enter are kept whatever the modifiers; Tab is kept
/// unless Ctrl is held, so Ctrl+Tab and Ctrl+Shift+Tab can switch tabs as they did
/// before the keymap files (manual check 15.5).
fn is_reserved(key: gdk::Key, mods: Mods) -> bool {
    match key {
        gdk::Key::Escape | gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::ISO_Enter => true,
        gdk::Key::Tab | gdk::Key::ISO_Left_Tab | gdk::Key::KP_Tab => !mods.control,
        _ => false,
    }
}

/// A key that types a character with no upper and lower case, off the keypad: Shift
/// changes which character it types, so a shortcut must name that character instead.
fn is_shiftable_character(key: gdk::Key) -> bool {
    // `gdk_keyval_to_unicode` gives BackSpace, Delete and Clear control characters;
    // those are named keys, not characters Shift changes.
    key.to_unicode()
        .is_some_and(|c| !c.is_whitespace() && !c.is_control())
        && key.to_upper() == key.to_lower()
        && !key.name().is_some_and(|n| n.starts_with("KP_"))
}

/// Keys that may stand alone: the function keys and the dedicated Back/Forward.
fn may_stand_alone(key: gdk::Key) -> bool {
    (gdk::Key::F1.into_glib()..=gdk::Key::F35.into_glib()).contains(&key.into_glib())
        || key == gdk::Key::Back
        || key == gdk::Key::Forward
}

/// `text` as the GTK accelerator it means on `platform`, canonical.
pub(crate) fn to_gtk(text: &str, platform: Platform) -> Result<String, KeystrokeError> {
    if text.chars().count() > MAX_KEYSTROKE_CHARS {
        return Err(KeystrokeError::TooLong);
    }
    // A control character names no key a person writes, and a NUL would cut the
    // string GTK is later handed.
    if text.chars().any(char::is_control) {
        return Err(KeystrokeError::UnknownKey);
    }
    let mut rest = text.trim();
    let mut mods = Mods::default();
    // Peel `Name+` prefixes while the name is a modifier. What remains is the key, so
    // `Ctrl++` is Ctrl and `+`, and `Num+` (no modifier before it) is the keypad plus.
    while let Some(i) = rest.find('+') {
        if i == 0 {
            break;
        }
        let Some(m) = modifier(rest[..i].trim(), platform) else {
            break;
        };
        mods = Mods {
            control: mods.control || m.control,
            shift: mods.shift || m.shift,
            alt: mods.alt || m.alt,
            super_: mods.super_ || m.super_,
            meta: mods.meta || m.meta,
        };
        rest = rest[i + 1..].trim_start();
    }
    if rest.is_empty() {
        return Err(KeystrokeError::Empty);
    }
    let key = keyval(rest).ok_or(KeystrokeError::UnknownKey)?;
    if is_reserved(key, mods) {
        return Err(KeystrokeError::ReservedKey);
    }
    if !mods.any_but_shift() && !may_stand_alone(key) {
        return Err(KeystrokeError::NeedsModifier);
    }
    if mods.shift && is_shiftable_character(key) {
        return Err(KeystrokeError::ShiftedCharacter);
    }
    let name = key.name().ok_or(KeystrokeError::UnknownKey)?;
    // The name must read back as the same key: a character with no keysym of its own
    // is named `U+2605`, which `gtk_accelerator_parse` cannot read, and an
    // unparseable string makes `set_accels_for_action` drop every shortcut the
    // command has.
    if gdk::Key::from_name(name.as_str()) != Some(key) {
        return Err(KeystrokeError::UnknownKey);
    }
    Ok(format!("{}{name}", mods.gtk_prefix()))
}
