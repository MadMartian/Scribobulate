//! The keyboard-shortcuts help window (`GtkShortcutsWindow`), wired to each
//! window's `win.show-help-overlay` action by `window::new_window`'s
//! `set_help_overlay` call and opened with Ctrl+? (TDD 16.1).
//!
//! ## Why this is built from Builder XML, not programmatically
//!
//! The obvious approach — `ShortcutsWindow::new()` +
//! `section.add_group()` / `group.add_shortcut()` — **cannot be used on GTK 4.6**.
//! `gtk_shortcuts_window_add_section` / `gtk_shortcuts_section_add_group` /
//! `gtk_shortcuts_group_add_shortcut` were only added in **GTK 4.14**; they are
//! absent from the 4.6.9 runtime this app links against (`nm -D libgtk-4.so.1`
//! confirms), so calling the gtk4-rs `add_*` wrappers references an undefined
//! symbol. Before 4.14 the *only* way to construct a `GtkShortcutsWindow` is via
//! its `Buildable` XML — which has been stable since GTK 4.0. So we generate the
//! `<interface>` XML as a string and load it with `gtk::Builder::from_string`.
//! (See ANTI-PATTERNS.md — "GtkShortcutsWindow programmatic API is 4.14+".)
//!
//! ## Drift
//!
//! Every row's keystroke comes from the keymap in force (`crate::keymap`), the same
//! table `setup::register_accelerators` binds from and the menu hints and toolbar
//! tooltips read, so this window cannot advertise a key the app does not bind. A
//! command the keymap leaves without a shortcut has no row. The
//! `gtk_integration_tests` below assert that every shipped keystroke parses and that
//! what `register_accelerators` binds equals the keymap.
//!
//! The window also names the reader's keymap file (TDD 28.6).

use crate::app::commands::FormatGroup;
use crate::app::{EDITOR_KEYS, EDIT_CMDS, FILE_CMDS, FORMAT_CMDS, INLINE_ACCEL_CMDS, VIEW_CMDS};

/// Escape the five XML predefined entities so a label or accelerator (which
/// contains `<`/`>`, e.g. `<Primary>o`) is safe to embed in the interface XML.
fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// One `<GtkShortcutsShortcut>` child (accelerator kind, the default). Empty
/// accelerators are the caller's responsibility to skip.
///
/// `accel` is the keymap's, already in this platform's spelling.
/// `GtkShortcutsShortcut` renders the modifier glyphs itself from the parsed
/// accelerator, so on macOS `<Meta>` draws as ⌘ with no further help.
fn shortcut_xml(title: &str, accel: &str) -> String {
    format!(
        "<child><object class=\"GtkShortcutsShortcut\">\
           <property name=\"title\">{}</property>\
           <property name=\"accelerator\">{}</property>\
         </object></child>",
        xml_escape(title),
        xml_escape(accel),
    )
}

/// A shortcut that is a **pointer gesture held under a key** — the modifier is a
/// real keystroke this window is the right place to advertise, the motion is not.
///
/// It carries no `action`, and that is the point of it being a separate table:
/// nothing here is bound by `register_accelerators`, because a wheel is not
/// expressible as an accelerator string. A row's modifier is the platform's primary
/// one ([`primary_modifier_accel`], ⌘ on macOS), and its subtitle names the motion.
struct PointerCmd {
    /// The shortcuts-window group heading this row appears under.
    group: &'static str,
    /// Human label — what the gesture does.
    label: &'static str,
    /// The motion, in words, since GTK's accelerator vocabulary has none for a
    /// wheel: `gtkshortcutlabel.c` understands only `...`, `+` and `&`, and hands
    /// everything else to `gtk_accelerator_parse`.
    subtitle: &'static str,
}

/// The pointer gestures worth advertising here. **A gesture with no key in it is
/// deliberately absent** — the Back/Forward thumb buttons are pointer buttons 8
/// and 9 with no keystroke at all, and this window describes keys (TDD 23.6).
const POINTER_CMDS: &[PointerCmd] = &[PointerCmd {
    group: "Zoom",
    label: "Zoom Preview In / Out",
    subtitle: "With the mouse wheel",
}];

/// One `<GtkShortcutsShortcut>` for a [`PointerCmd`].
///
/// An **accelerator** row, not `shortcut-type="gesture"`: that type draws a
/// `GtkImage` from an icon GTK derives from the type, and derives none for a plain
/// gesture (`gtkshortcutsshortcut.c:206-260`), so the row would render a visible
/// empty image at the default 64px and no words at all. `subtitle` displays on an
/// accelerator row — the explicit setter controls its visibility on its own and is
/// conditioned on nothing (`:132-133`, `:201`).
fn pointer_shortcut_xml(cmd: &PointerCmd) -> String {
    subtitled_shortcut_xml(cmd.label, primary_modifier_accel(), cmd.subtitle)
}

/// The platform's primary modifier as a **modifier-only** accelerator, the keycap a
/// [`PointerCmd`] row draws: the mask `window::zoomwheel` tests an event for, spelled.
/// GTK parses one of these to `keyval 0` with the modifier mask set, which
/// `GtkShortcutLabel` renders as the bare modifier keycap and nothing else.
fn primary_modifier_accel() -> &'static str {
    if crate::accel::primary_modifier_for_host() == gtk::gdk::ModifierType::META_MASK {
        "<Meta>"
    } else {
        "<Control>"
    }
}

/// An accelerator row with a subtitle: a [`PointerCmd`], or an
/// [`crate::app::EDITOR_KEYS`] key whose subtitle says where it works.
fn subtitled_shortcut_xml(label: &str, accel: &str, subtitle: &str) -> String {
    format!(
        "<child><object class=\"GtkShortcutsShortcut\">\
           <property name=\"title\">{}</property>\
           <property name=\"accelerator\">{}</property>\
           <property name=\"subtitle\">{}</property>\
         </object></child>",
        xml_escape(label),
        xml_escape(accel),
        xml_escape(subtitle),
    )
}

/// One `<GtkShortcutsGroup>` with a title and its accumulated shortcut children.
fn group_xml(title: &str, rows: &str) -> String {
    format!(
        "<child><object class=\"GtkShortcutsGroup\">\
           <property name=\"title\">{}</property>{}\
         </object></child>",
        xml_escape(title),
        rows,
    )
}

/// Collect the `(title, accelerator)` rows for one group: every Cmd-table entry
/// with a shortcut, then any [`crate::app::INLINE_ACCEL_CMDS`] tagged with this group
/// that has one, then any [`POINTER_CMDS`] tagged with it. A command shows every
/// keystroke the keymap binds to it, the menu's first (TDD 16.2).
fn rows_for(group: &str, cmd_rows: &[(&str, String)]) -> Vec<String> {
    let mut out = Vec::new();
    for (title, accel) in cmd_rows {
        if !accel.is_empty() {
            out.push(shortcut_xml(title, accel));
        }
    }
    out.extend(inline_rows(group, crate::keymap::active()));
    // Last in the group: a gesture is a footnote to the keys above it, not a peer.
    for cmd in POINTER_CMDS.iter().filter(|c| c.group == group) {
        out.push(pointer_shortcut_xml(cmd));
    }
    out
}

/// The rows `keymap` gives the [`crate::app::INLINE_ACCEL_CMDS`] tagged with `group`:
/// one per command it binds, every keystroke shown, and none for a command it leaves
/// without a shortcut. Takes the keymap rather than reading the one in force so a test
/// can ask what another platform's window lists (Minimize, TDD 15.23, has a row on
/// macOS only).
fn inline_rows(group: &str, keymap: &crate::keymap::Keymap) -> Vec<String> {
    INLINE_ACCEL_CMDS
        .iter()
        .filter(|c| c.group == group)
        .filter_map(|cmd| {
            let keys = keymap.accels(cmd.action);
            (!keys.is_empty()).then(|| shortcut_xml(cmd.label, &keys.join(" ")))
        })
        .collect()
}

/// The most shortcuts one group may hold.
///
/// GtkShortcutsSection lays out whole groups, never splitting one, and every page of
/// the section is as tall as its tallest group (both the window's and the section's
/// internal stacks are `vhomogeneous`). The window is not resizable and cannot be
/// shorter than that, so one long group pushes the page switcher off a short screen:
/// a 22-row Format group made the window 1095 px tall. `max-height` cannot help,
/// because it only decides which whole groups share a column.
#[cfg(test)]
const MAX_GROUP_ROWS: usize = 12;

/// Lines per column in the finished window.
const MAX_HEIGHT: u32 = 10;

/// The section's `max-height` while Builder adds the groups: tall enough that every
/// group fits one page.
///
/// GtkShortcutsSection re-lays out its groups each time one is added, and each re-layout
/// collects them page by page but PREPENDS every page's groups (gtkshortcutssection.c
/// `reflow_groups`, 4.6.9 lines 544-565), so every re-layout of a multi-page section
/// reverses its page order. Adding ten groups at the real height scrambled them (File and
/// Edit landed on page 4 of 5). A single page has no order to reverse, so the groups are
/// added at this height and the real [`MAX_HEIGHT`] is applied once, afterwards, in
/// [`make_shortcuts_window`].
const BUILD_MAX_HEIGHT: u32 = 1000;

/// Every group's title and its shortcut rows, in display order.
fn group_rows(
    file: &[(&str, String)],
    edit: &[(&str, String)],
    view: &[(&str, String)],
    keymap_path: Option<&str>,
) -> Vec<(&'static str, Vec<String>)> {
    // The Format menu is split across four groups to respect MAX_GROUP_ROWS: text
    // styles, blocks, headings, insertions — by each command's own `group`, so a new
    // FORMAT_CMDS entry lands in exactly one.
    let format_group = |group: FormatGroup| -> Vec<String> {
        let editor_keys = EDITOR_KEYS.iter().filter(|k| {
            FORMAT_CMDS
                .iter()
                .any(|c| c.target == k.target && c.group == group)
        });
        FORMAT_CMDS
            .iter()
            .filter(|c| !c.accel().is_empty() && c.group == group)
            .map(|c| shortcut_xml(c.label, &c.all_accels()))
            // After the group's accelerators: a key that works only in one place
            // is a footnote to them, like a pointer gesture.
            .chain(editor_keys.map(|k| subtitled_shortcut_xml(k.label, k.accel, k.context)))
            .collect()
    };
    // The six headings are keymap commands with no FORMAT_CMDS row.
    let headings: Vec<String> = (1..=6u8)
        .filter_map(|n| {
            let accel = crate::keymap::all(&crate::app::heading_command(n));
            (!accel.is_empty()).then(|| shortcut_xml(&crate::app::heading_label(n), &accel))
        })
        .collect();
    vec![
        ("File", rows_for("File", file)),
        ("Edit", rows_for("Edit", edit)),
        // Comment, the three suggested edits and the annotation walk: their own group, as
        // the toolbar gives them their own section, and so Edit stays under the cap.
        ("Annotate", rows_for("Annotate", &[])),
        ("Format", format_group(FormatGroup::Text)),
        ("Blocks", format_group(FormatGroup::Block)),
        ("Headings", headings),
        ("Insert", format_group(FormatGroup::Insert)),
        ("View", rows_for("View", view)),
        ("Navigate", rows_for("Navigate", &[])),
        ("Zoom", rows_for("Zoom", &[])),
        // The Windows & Tabs group has no Cmd table behind it — every row comes from
        // INLINE_ACCEL_CMDS (group "Windows & Tabs"), pulled in by rows_for's empty
        // cmd slice.
        ("Windows & Tabs", rows_for("Windows & Tabs", &[])),
        (KEYMAP_GROUP, keymap_rows(keymap_path)),
    ]
}

/// The group that tells the reader where their keymap lives (TDD 28.6).
const KEYMAP_GROUP: &str = "Your Keymap";

/// What the keymap row says beneath the file's location: one process serves
/// every window, so the file is read again only once every window is closed.
const KEYMAP_SUBTITLE: &str =
    "Change a shortcut there, then close every Scribobulate window and start it again";

/// The keymap group's one row: the file's location, with no keystroke, and how a
/// change takes effect. `None` when this machine has no user configuration directory.
fn keymap_rows(path: Option<&str>) -> Vec<String> {
    let Some(path) = path else {
        return Vec::new();
    };
    vec![format!(
        "<child><object class=\"GtkShortcutsShortcut\">\
           <property name=\"title\">{}</property>\
           <property name=\"subtitle\">{}</property>\
         </object></child>",
        xml_escape(path),
        xml_escape(KEYMAP_SUBTITLE),
    )]
}

/// Build the interface XML for the whole shortcuts window.
fn interface_xml() -> String {
    // File / Edit / View rows come straight off the Cmd tables (labels + accels).
    let file: Vec<(&str, String)> = FILE_CMDS
        .iter()
        .map(|c| (c.label, c.all_accels()))
        .collect();
    let edit: Vec<(&str, String)> = EDIT_CMDS
        .iter()
        .map(|c| (c.label, c.all_accels()))
        .collect();
    let view: Vec<(&str, String)> = VIEW_CMDS
        .iter()
        .map(|c| (c.label, c.all_accels()))
        .collect();
    let path = crate::keymap::load::user_keymap_path()
        .map(|p| crate::keymap::escape(&p.display().to_string()));
    let mut groups = String::new();
    for (title, rows) in group_rows(&file, &edit, &view, path.as_deref()) {
        groups += &group_xml(title, &rows.concat());
    }

    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
         <interface>\
           <object class=\"GtkShortcutsWindow\" id=\"shortcuts\">\
             <property name=\"modal\">1</property>\
             <child>\
               <object class=\"GtkShortcutsSection\" id=\"section\">\
                 <property name=\"section-name\">shortcuts</property>\
                 <property name=\"max-height\">{BUILD_MAX_HEIGHT}</property>\
                 {groups}\
               </object>\
             </child>\
           </object>\
         </interface>"
    )
}

/// The modifier glyphs in the order the macOS menu bar (AppKit's `NSMenu`) prints them,
/// ⌃⌥⇧⌘. Not `accel_hint`'s order: GTK's own label puts ⇧ first.
const MAC_MODIFIER_GLYPHS: [&str; 4] = ["\u{2303}", "\u{2325}", "\u{21E7}", "\u{2318}"];

/// One keystroke's modifier keycaps respelled as macOS menus spell them: each is the
/// glyph for the modifier it names (by its index in `words`, which pairs with
/// [`MAC_MODIFIER_GLYPHS`]), all in the menus' order. `None` when a cap is not a
/// modifier `words` knows, so the keystroke is left as GTK drew it.
fn mac_modifier_caps(caps: &[String], words: &[String; 4]) -> Option<Vec<&'static str>> {
    let mut idx = caps
        .iter()
        .map(|c| words.iter().position(|w| w == c))
        .collect::<Option<Vec<_>>>()?;
    idx.sort_unstable();
    Some(idx.into_iter().map(|i| MAC_MODIFIER_GLYPHS[i]).collect())
}

/// On macOS, rewrite every keycap row in `root` so its modifiers read as the menus'
/// ⌃⌥⇧⌘. `GtkShortcutLabel` draws `<Meta>` as ⌘ there but Shift, Ctrl and Alt as
/// words (`Ctrl + ⌘ + F`), and has no property to change that, so the labels it built
/// are respelled in place. Its words are GTK's own translations (`keyboard label`
/// context, `gtk40` domain), matched as such so a non-English locale is respelled too.
///
/// A row is the label's children in order: `keycap` labels joined by `+` `dim-label`s
/// into one keystroke, keystrokes split by any other `dim-label` (`/`). Every keycap of
/// a keystroke but its last is a modifier.
fn respell_mac_modifiers(root: &gtk::Widget) {
    use gtk::prelude::*;
    let tr = |w: &str| gtk::glib::dpgettext2(Some("gtk40"), "keyboard label", w).to_string();
    let words = [tr("Ctrl"), tr("Alt"), tr("Shift"), "\u{2318}".to_string()];
    let flush = |run: &mut Vec<gtk::Label>| {
        if let Some((_key, mods)) = run.split_last() {
            let caps: Vec<String> = mods.iter().map(|l| l.text().to_string()).collect();
            if let Some(glyphs) = mac_modifier_caps(&caps, &words) {
                for (l, g) in mods.iter().zip(glyphs) {
                    l.set_text(g);
                }
            }
        }
        run.clear();
    };
    let mut stack = vec![root.clone()];
    while let Some(w) = stack.pop() {
        if !w.is::<gtk::ShortcutLabel>() {
            let mut c = w.first_child();
            while let Some(ch) = c {
                c = ch.next_sibling();
                stack.push(ch);
            }
            continue;
        }
        let mut run = Vec::new();
        let mut c = w.first_child();
        while let Some(ch) = c {
            c = ch.next_sibling();
            let Some(l) = ch.downcast_ref::<gtk::Label>() else {
                continue;
            };
            if l.has_css_class("keycap") {
                run.push(l.clone());
            } else if l.text() != "+" {
                flush(&mut run);
            }
        }
        flush(&mut run);
    }
}

/// Build a fresh `GtkShortcutsWindow` for one application window. Called once per
/// window; `window::new_window` passes it to `set_help_overlay`, which owns it,
/// creates the per-window `win.show-help-overlay` action, and hides (not
/// destroys) it on close so it can reopen.
pub(crate) fn make_shortcuts_window() -> gtk::ShortcutsWindow {
    use gtk::prelude::*;
    let builder = gtk::Builder::from_string(&interface_xml());
    // One re-layout, from a single page, in declaration order (see BUILD_MAX_HEIGHT).
    builder
        .object::<gtk::ShortcutsSection>("section")
        .expect("shortcuts section is defined in the interface XML")
        .set_property("max-height", MAX_HEIGHT); // GObject property; no typed setter below 4.14
    let window = builder
        .object::<gtk::ShortcutsWindow>("shortcuts")
        .expect("shortcuts window is defined in the interface XML");
    if crate::accel::Platform::host() == crate::accel::Platform::Mac {
        respell_mac_modifiers(window.upcast_ref());
    }
    window
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The host's spelling of File ▸ Open's accelerator, as it must appear escaped in
    /// the generated XML. Pinned as a `#[cfg]`'d literal rather than read from the
    /// keymap (GEP-18): the *point* of the assertion is that this window advertises
    /// Command on macOS, and deriving the expectation from the keymap under test would
    /// make it agree with itself.
    #[cfg(target_os = "macos")]
    const OPEN_ACCEL_XML: &str = "&lt;Meta&gt;o";
    #[cfg(not(target_os = "macos"))]
    const OPEN_ACCEL_XML: &str = "&lt;Control&gt;o";

    /// No group may be taller than MAX_GROUP_ROWS: the tallest group sets the
    /// window's minimum height, and the window cannot shrink below it (issue found
    /// at 22 rows → 1095 px, switcher off a laptop screen).
    /// GTK's keycap words become the menus' glyphs, in the menus' order; anything
    /// else leaves the keystroke as GTK drew it.
    #[test]
    fn mac_modifier_caps_respell_and_reorder() {
        let words = ["Ctrl", "Alt", "Shift", "\u{2318}"].map(String::from);
        let caps = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            mac_modifier_caps(&caps(&["Shift", "Alt", "\u{2318}"]), &words),
            Some(vec!["\u{2325}", "\u{21E7}", "\u{2318}"])
        );
        assert_eq!(
            mac_modifier_caps(&caps(&["Ctrl", "\u{2318}"]), &words),
            Some(vec!["\u{2303}", "\u{2318}"])
        );
        assert_eq!(mac_modifier_caps(&caps(&[]), &words), Some(vec![]));
        assert_eq!(mac_modifier_caps(&caps(&["Hyper"]), &words), None);
    }

    #[test]
    fn no_shortcut_group_is_taller_than_the_cap() {
        let file: Vec<(&str, String)> = FILE_CMDS
            .iter()
            .map(|c| (c.label, c.all_accels()))
            .collect();
        let edit: Vec<(&str, String)> = EDIT_CMDS
            .iter()
            .map(|c| (c.label, c.all_accels()))
            .collect();
        let view: Vec<(&str, String)> = VIEW_CMDS
            .iter()
            .map(|c| (c.label, c.all_accels()))
            .collect();
        for (title, rows) in group_rows(&file, &edit, &view, Some("/home/u/keymap.toml")) {
            assert!(!rows.is_empty(), "shortcut group {title:?} is empty");
            assert!(
                rows.len() <= MAX_GROUP_ROWS,
                "shortcut group {title:?} has {} rows; the cap is {MAX_GROUP_ROWS}",
                rows.len()
            );
        }
    }

    /// Every Format command with a shortcut is listed exactly once across the
    /// split Format groups.
    #[test]
    fn every_format_shortcut_is_listed_once() {
        let xml = interface_xml();
        for c in FORMAT_CMDS.iter().filter(|c| !c.accel().is_empty()) {
            let needle = format!(
                "<property name=\"title\">{}</property>",
                xml_escape(c.label)
            );
            assert_eq!(
                xml.matches(&needle).count(),
                1,
                "{:?} listed wrongly",
                c.label
            );
        }
    }

    /// Every editor-only key is shown, with where it works.
    /// MUTATION-CHECKED: dropping the `editor_keys` chain in `group_rows` fails it.
    #[test]
    fn every_editor_key_is_displayed_with_its_context() {
        let xml = interface_xml();
        for k in EDITOR_KEYS.iter() {
            for part in [k.label, k.context] {
                assert!(
                    xml.contains(&xml_escape(part)),
                    "EDITOR_KEYS {:?} is missing {part:?}",
                    k.label
                );
            }
            assert!(
                FORMAT_CMDS.iter().any(|c| c.target == k.target),
                "EDITOR_KEYS {:?} names no Format command",
                k.label
            );
        }
    }

    #[test]
    fn interface_xml_has_groups_and_escapes_accels() {
        let xml = interface_xml();
        for group in [
            "File",
            "Edit",
            "Format",
            "Blocks",
            "Headings",
            "Insert",
            "View",
            "Navigate",
            "Zoom",
            "Windows &amp; Tabs",
            KEYMAP_GROUP,
        ] {
            assert!(xml.contains(group), "interface XML missing group {group:?}");
        }
        // Accelerators must be entity-escaped, never raw — and spelled for this
        // platform, so a macOS reader is told ⌘O rather than a key the app does
        // not bind.
        assert!(
            xml.contains(OPEN_ACCEL_XML),
            "Open accel missing or not escaped as {OPEN_ACCEL_XML:?}"
        );
        assert!(
            !xml.contains("<property name=\"accelerator\"><"),
            "an accelerator was emitted with raw angle brackets"
        );
    }

    /// Every inline command that has a shortcut must actually be *displayed* in the
    /// window, not merely bound, and one without a shortcut must not be.
    /// `interface_xml` renders a FIXED set of group headings (see `group_rows`), so an
    /// `INLINE_ACCEL_CMDS` row tagged with a group outside that set would be bound
    /// yet silently never listed here (the latent CAM gap this guards).
    #[test]
    fn every_inline_accel_cmd_is_displayed() {
        let xml = interface_xml();
        for cmd in INLINE_ACCEL_CMDS {
            // The exact title: a bare substring let "New Window" be satisfied by
            // "Move Tab to New Window".
            let needle = format!(
                "<property name=\"title\">{}</property>",
                xml_escape(cmd.label)
            );
            let expected = usize::from(!cmd.accel().is_empty());
            assert_eq!(
                xml.matches(&needle).count(),
                expected,
                "INLINE_ACCEL_CMDS {:?} (group {:?}, shortcut {:?}) must be listed \
                 {expected} time(s) — is its group a rendered heading?",
                cmd.action,
                cmd.group,
                cmd.accel(),
            );
            if expected == 1 {
                // The whole row, so `F7` cannot be satisfied by `<Shift>F7`.
                assert!(
                    xml.contains(&shortcut_xml(cmd.label, &crate::keymap::all(cmd.action))),
                    "INLINE_ACCEL_CMDS {:?} shortcuts {:?} are not shown",
                    cmd.action,
                    crate::keymap::all(cmd.action),
                );
            }
        }
    }

    /// Minimize is listed under Windows & Tabs with ⌘M in the macOS window, and not at
    /// all in the Linux or Windows one, where it has no shortcut (TDD 15.23). Read from
    /// each platform's shipped keymap, so the macOS listing is checked on every host.
    /// MUTATION-CHECKED: tagging Minimize's `INLINE_ACCEL_CMDS` row with a group the
    /// window does not render, or `[]` for it in `macos.toml`, fails it.
    #[test]
    fn minimize_is_listed_on_macos_only() {
        use crate::accel::Platform;
        const GROUP: &str = "Windows & Tabs";
        let rendered: Vec<&str> = group_rows(&[], &[], &[], None)
            .into_iter()
            .map(|(title, _)| title)
            .collect();
        assert!(
            rendered.contains(&GROUP),
            "{GROUP:?} is not a rendered group"
        );
        let minimize = |platform| {
            let rows = inline_rows(GROUP, &crate::keymap::shipped(platform));
            // Every row in the group, not just Minimize's: an empty group would make
            // the "absent" half below pass for the wrong reason.
            assert!(!rows.is_empty(), "{platform:?}: {GROUP:?} lists nothing");
            rows.into_iter()
                .filter(|r| r.contains("<property name=\"title\">Minimize</property>"))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            minimize(Platform::Mac),
            [shortcut_xml("Minimize", "<Meta>m")],
            "macOS"
        );
        for platform in [Platform::Linux, Platform::Windows] {
            assert!(minimize(platform).is_empty(), "{platform:?} lists Minimize");
        }
    }

    /// A command with two keystrokes shows both, the menu's first (TDD 16.2).
    /// MUTATION-CHECKED: showing only `accel()` for inline rows fails it.
    #[test]
    fn a_command_with_two_keystrokes_shows_both() {
        let keys = crate::keymap::active().accels("win.next-tab");
        assert_eq!(
            keys.len(),
            2,
            "Next Tab has two keystrokes on every platform"
        );
        let xml = interface_xml();
        assert!(
            xml.contains(&shortcut_xml("Next Tab", &keys.join(" "))),
            "Next Tab's row does not show both {keys:?}"
        );
    }

    /// The window names the reader's keymap file and how a change takes effect
    /// (TDD 28.6). MUTATION-CHECKED: dropping the keymap group from
    /// `group_rows` fails it.
    #[test]
    fn the_window_names_the_keymap_file() {
        let rows = keymap_rows(Some("/home/u/.config/scribobulate/keymap.toml"));
        let xml = rows.concat();
        assert!(xml.contains("/home/u/.config/scribobulate/keymap.toml"));
        assert!(xml.contains(&xml_escape(KEYMAP_SUBTITLE)));
        assert!(
            !xml.contains("accelerator"),
            "the keymap row is a note, not a shortcut"
        );
        assert!(keymap_rows(None).is_empty());
        let groups = group_rows(&[], &[], &[], Some("/k.toml"));
        assert!(groups
            .iter()
            .any(|(title, rows)| *title == KEYMAP_GROUP && rows.concat().contains("/k.toml")));
        // And the window actually built carries this machine's path, escaped.
        if let Some(path) = crate::keymap::load::user_keymap_path() {
            let shown = xml_escape(&crate::keymap::escape(&path.display().to_string()));
            assert!(interface_xml().contains(&shown), "{shown} missing");
        }
    }

    /// The same coverage guard for [`POINTER_CMDS`], and it needs its own: those
    /// rows are bound by nothing, so the bind↔display equality test below cannot
    /// see them, and a row tagged with a group heading `interface_xml` does not
    /// render would silently vanish with no other symptom. The **subtitle** is
    /// asserted too — it is the only part of the row that says *wheel*, so a row
    /// that lost it would advertise a bare modifier as though it were a shortcut.
    ///
    /// MUTATION-CHECKED: deleting the `POINTER_CMDS` loop from [`rows_for`] fails it.
    #[test]
    fn every_pointer_cmd_is_displayed_with_its_subtitle() {
        let xml = interface_xml();
        for cmd in POINTER_CMDS {
            for part in [cmd.label, cmd.subtitle] {
                assert!(
                    xml.contains(&xml_escape(part)),
                    "POINTER_CMDS {:?} (group {:?}) is missing {part:?} — is its \
                     group a rendered heading?",
                    cmd.label,
                    cmd.group,
                );
            }
            let shown = primary_modifier_accel();
            assert!(
                xml.contains(&xml_escape(shown)),
                "POINTER_CMDS {:?} modifier {shown:?} is not shown",
                cmd.label,
            );
        }
    }
}

/// GTK-object tests (need `gtk::init`, hence the `gtk-integration-tests` feature
/// and `#[gtktest::test]`, same as `window/reload.rs` — see its note). `accelerator_parse`
/// and building the window both require an initialized GTK.
#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;
    use gtk::prelude::*;

    /// Every accelerator we render must be parseable by GTK, or the
    /// `GtkShortcutsShortcut` shows nothing / warns. Guards EVERY accelerator in
    /// the shared `INLINE_ACCEL_CMDS` table (the Cmd tables are guarded elsewhere)
    /// against a typo'd accel string.
    /// The window must fit a short screen: its height is set by its tallest group and
    /// it cannot be shrunk, so a group over MAX_GROUP_ROWS pushed the page switcher
    /// off a laptop screen (a 22-row group measured 1095 px). Bounded well under a
    /// 1366×768-class screen's usable height, with headroom for font metrics.
    #[gtktest::test]
    fn the_shortcuts_window_fits_a_short_screen() {
        let w = make_shortcuts_window();
        let (min, _, _, _) = w.measure(gtk::Orientation::Vertical, -1);
        assert!(min <= 720, "shortcuts window needs {min} px of height");
    }

    /// The groups reach the reader in the order they are declared, File and Edit first,
    /// read off the section's pages as its page switcher presents them. GTK's own
    /// re-layout reverses page order each time it runs on a multi-page section, which
    /// had put File and Edit on page 4 of 5 (see `BUILD_MAX_HEIGHT`).
    #[gtktest::test]
    fn groups_appear_in_declaration_order() {
        fn titles(w: &gtk::Widget, out: &mut Vec<String>) {
            if let Some(g) = w.downcast_ref::<gtk::ShortcutsGroup>() {
                out.push(g.property::<Option<String>>("title").unwrap_or_default());
                return;
            }
            let mut c = w.first_child();
            while let Some(ch) = c {
                titles(&ch, out);
                c = ch.next_sibling();
            }
        }
        fn section_stack(w: &gtk::Widget) -> Option<gtk::Stack> {
            if let Some(s) = w.downcast_ref::<gtk::Stack>() {
                if s.parent().is_some_and(|p| p.is::<gtk::ShortcutsSection>()) {
                    return Some(s.clone());
                }
            }
            let mut c = w.first_child();
            while let Some(ch) = c {
                if let Some(s) = section_stack(&ch) {
                    return Some(s);
                }
                c = ch.next_sibling();
            }
            None
        }
        let window = make_shortcuts_window();
        let stack = section_stack(window.upcast_ref()).expect("the section's page stack");
        let mut shown = Vec::new();
        let mut pages = 0;
        let mut page = stack.first_child();
        while let Some(pg) = page {
            titles(&pg, &mut shown);
            pages += 1;
            page = pg.next_sibling();
        }
        let declared: Vec<String> = group_rows(&[], &[], &[], Some("/k.toml"))
            .into_iter()
            .map(|(t, _)| t.to_string())
            .collect();
        assert_eq!(shown, declared, "groups are out of declaration order");
        assert!(
            pages > 1,
            "expected the real column height to split the groups into pages"
        );
    }

    /// Every keystroke in every shipped keymap parses as GTK reads it, all three
    /// platforms from any host: a string GTK cannot parse binds nothing and draws a
    /// blank shortcut label.
    #[gtktest::test]
    fn every_shipped_keystroke_parses() {
        for platform in crate::accel::Platform::ALL {
            for (command, keys) in crate::keymap::shipped(platform).entries() {
                for key in keys {
                    assert!(
                        gtk::accelerator_parse(key).is_some(),
                        "{platform:?} {command}: GTK cannot parse {key:?}"
                    );
                }
            }
        }
    }

    /// What `register_accelerators` actually BINDS for each command equals the keymap
    /// every surface displays from, so no surface advertises a key the app doesn't
    /// bind. Registering onto a real `GtkApplication` and reading `accels_for_action`
    /// back is the only faithful check.
    #[gtktest::test]
    fn registered_accels_match_the_keymap() {
        let app = gtk::Application::new(
            Some("com.extollit.scribobulate.acceltest"),
            gtk::gio::ApplicationFlags::NON_UNIQUE,
        );
        crate::app::register_accelerators(&app);
        let keymap = crate::keymap::active();
        assert!(keymap.entries().count() > 50, "the keymap is nearly empty");
        for (command, keys) in keymap.entries() {
            let bound: Vec<_> = app
                .accels_for_action(command)
                .iter()
                .map(|s| gtk::accelerator_parse(s.as_str()))
                .collect();
            let expected: Vec<_> = keys.iter().map(gtk::accelerator_parse).collect();
            assert_eq!(
                bound, expected,
                "binding for {command:?} drifted from the keymap"
            );
        }
    }

    /// A [`POINTER_CMDS`] row's modifier and the mask `window::zoomwheel` tests an
    /// event's state against must be the same platform decision. Nothing else
    /// connects them: the row is bound by no accelerator, so no bind↔display guard
    /// covers it, and the failure it prevents is silent and platform-specific —
    /// a window advertising ⌘ beside a gesture that answers only to Ctrl.
    ///
    /// Also proves the modifier-only accelerator PARSES. GTK's shortcut label hands
    /// anything it does not recognise straight to `gtk_accelerator_parse`, and a
    /// parse failure takes the whole label down rather than degrading, so the row
    /// would render blank with nothing logged.
    ///
    #[gtktest::test]
    fn pointer_row_modifier_matches_the_gesture_mask() {
        // Pinned per platform, not read from the code under test (GEP-18).
        #[cfg(target_os = "macos")]
        const EXPECTED: &str = "<Meta>";
        #[cfg(not(target_os = "macos"))]
        const EXPECTED: &str = "<Control>";
        assert_eq!(primary_modifier_accel(), EXPECTED);
        for cmd in POINTER_CMDS {
            let shown = primary_modifier_accel();
            let (keyval, modifiers) = gtk::accelerator_parse(shown)
                .unwrap_or_else(|| panic!("POINTER_CMDS {shown:?} does not parse"));
            assert_eq!(
                glib::translate::IntoGlib::into_glib(keyval),
                0,
                "POINTER_CMDS {shown:?} names a key — it must be modifiers only, or \
                 the row advertises a keystroke that is bound to nothing"
            );
            // The half of the rendering the source trace could only infer: with no
            // keyval, `GtkShortcutLabel`'s `default:` arm appends `gdk_keyval_name(0)`,
            // and the row draws as a bare modifier keycap only because that is NULL.
            assert!(
                keyval.name().is_none(),
                "keyval 0 has a name, so the row would draw a spurious keycap after \
                 the modifier"
            );
            assert_eq!(
                modifiers,
                crate::accel::primary_modifier_for_host(),
                "POINTER_CMDS {:?} advertises a modifier the gesture does not test for",
                cmd.label,
            );
        }
    }

    /// The interface XML must actually parse into a `GtkShortcutsWindow` (the 4.6
    /// Every keycap a `GtkShortcutLabel` in `w` draws, as text.
    fn keycap_texts(w: &gtk::Widget, inside: bool, out: &mut Vec<String>) {
        let inside = inside || w.is::<gtk::ShortcutLabel>();
        if inside {
            if let Some(l) = w.downcast_ref::<gtk::Label>() {
                out.push(l.text().to_string());
            }
        }
        let mut c = w.first_child();
        while let Some(ch) = c {
            keycap_texts(&ch, inside, out);
            c = ch.next_sibling();
        }
    }

    /// On macOS the window draws modifiers as the menus do, ⇧ ⌃ ⌥ ⌘, never as the
    /// words GTK's own keycaps use beside a ⌘ glyph (`Ctrl + ⌘ + F`).
    #[gtktest::test]
    fn macos_keycaps_spell_modifiers_as_menu_glyphs() {
        if crate::accel::Platform::host() != crate::accel::Platform::Mac {
            println!("SKIPPED [TDD 16.2]: modifier glyphs are the macOS spelling");
            return;
        }
        let window = make_shortcuts_window();
        let mut caps = Vec::new();
        keycap_texts(window.upcast_ref(), false, &mut caps);
        assert!(caps.iter().any(|c| c == "⌘"), "no ⌘ keycap in {caps:?}");
        let words: Vec<&String> = caps
            .iter()
            .filter(|c| ["Shift", "Ctrl", "Alt", "Option", "Meta", "Super"].contains(&c.as_str()))
            .collect();
        assert!(words.is_empty(), "modifier words on macOS: {words:?}");
    }

    /// Builder-XML construction path — a malformed group/section would make
    /// `builder.object` return `None`, so `make_shortcuts_window`'s `.expect`
    /// would panic here). Constructing it without a panic is the assertion.
    #[gtktest::test]
    fn xml_builds_a_shortcuts_window() {
        let w = make_shortcuts_window();
        // The window carries at least one child (the section) — a non-empty tree
        // confirms the Buildable XML populated, not just an empty shell.
        assert!(
            w.first_child().is_some(),
            "shortcuts window has no children"
        );
    }
}
