//! A keystroke the application binds never falls through to a text pane's own
//! binding for the same key (TDD 17.23).
//!
//! **The defect.** Every command's shortcut is a window accelerator, dispatched by the
//! window's application shortcut controller in the capture phase. When the command's
//! action is disabled, activation fails and GTK lets the key carry on
//! (`gtkshortcutcontroller.c`, TDD 9.29's mechanism) — to the focused pane, whose
//! class bindings then answer it with something the reader never asked for. The keymap
//! moved Comment to Ctrl+/ in 1.1.0, and `gtktextview.c` (4.6.9, `:1740-1743`) binds
//! Ctrl+/ to `select-all`: with nothing selected `win.annotate` is correctly disabled,
//! and the key selected the whole document instead (in the preview, the Annotate
//! pop-up then appeared over it). `gtklabel.c` binds the same key (`:2641-2644`), so a
//! focused table cell did the same to its cell.
//!
//! **It is a family, not one key.** On the shipped keymaps, among others: Ctrl+\
//! (Side by Side) is `GtkTextView`'s unselect-all, F7 (Next Annotation, Linux and
//! Windows) its caret-browsing toggle, Ctrl+Tab and Ctrl+Page Up/Down (tab switching,
//! disabled with one tab) its focus motion and horizontal paging, Ctrl+Shift+A
//! (Suggest Addition) its unselect-all, Ctrl+Z and Ctrl+Shift+Z its undo, and Alt+Left
//! / Alt+Right (Back / Forward on Linux and Windows, disabled with no history)
//! `GtkSourceView`'s `move-words`, which edits the document. So the repair is not a list
//! of collisions, which would rot as GTK or the keymap changes: **every keystroke the
//! keymap in force binds is answered at the pane once the command has declined it**,
//! and nothing happens — which is what a disabled command means.
//!
//! **Sited where the key is last the application's.** A capture-phase
//! `GtkShortcutController` on the pane runs after the window's own capture-phase
//! controllers (capture runs root first), so an enabled command still fires exactly as
//! before and this never sees its key; and before every controller below the pane and
//! every bubble-phase class binding on it, `GtkSourceView`'s own capture-phase key
//! controller included (`add_controller` prepends, GTK4Rs/AP-302). The shortcuts are
//! generated from the same keymap `setup::register_accelerators` binds from, so the two
//! cannot disagree about which keys are the application's.
//!
//! **What is left alone** is decided by [`crate::keynav::FocusSite::owns_app_keys`]: a
//! field the reader types into keeps its own Ctrl+A, Ctrl+C and Ctrl+Z (TDD 9.29 — the
//! annotation comment field is a text view inside a popover parented to the pane, so it
//! is in the pane's widget tree), and so does anything else in a popover, which is a
//! surface of its own.
//!
//! Wired from the two places a pane is built: `CodePreviewView::new` and
//! `window::tabs::lifecycle::build_tab_editor`.

use super::navkeys::focus_site;
use gtk::glib;
use gtk::prelude::*;

/// The controller's name, so a test (and the GTK inspector) can find it.
pub(crate) const CONTROLLER_NAME: &str = "scribobulate-app-owned-keys";

/// Make every keystroke the keymap in force binds stop at `pane` when the command it
/// invokes declined it. Call once, at the pane's construction.
pub(crate) fn wire_app_owned_keys(pane: &gtk::TextView) {
    let controller = gtk::ShortcutController::new();
    controller.set_name(Some(CONTROLLER_NAME));
    controller.set_propagation_phase(gtk::PropagationPhase::Capture);
    for (_command, keys) in crate::keymap::active().entries() {
        for key in keys {
            // Every shipped keystroke parses (`shortcuts.rs` asserts it); a reader's
            // that GTK cannot parse is not bound by the window either.
            let Some(trigger) = gtk::ShortcutTrigger::parse_string(key) else {
                continue;
            };
            if is_focus_escape(&trigger) {
                continue;
            }
            let action = gtk::CallbackAction::new(swallow_declined_app_key);
            controller.add_shortcut(gtk::Shortcut::new(Some(trigger), Some(action)));
        }
    }
    pane.add_controller(controller);
}

/// GTK's own way out of a text view from the keyboard, on every platform: Tab inserts a
/// tab there, so `GtkTextView` binds Ctrl+Tab and Ctrl+Shift+Tab to `move-focus`
/// (`gtktextview.c` `add_tab_bindings`, GTK 4.6.9). Where the keymap also binds them
/// (Next / Previous Tab on Linux and Windows) and the command is unavailable — one tab
/// open — the key must still reach that binding; swallowing it would leave a keyboard
/// user with no way out of the editor. macOS binds neither keystroke.
const FOCUS_ESCAPES: [&str; 3] = [
    "<Control>Tab",
    "<Control><Shift>Tab",
    "<Control><Shift>ISO_Left_Tab",
];

/// Whether `trigger` is one of [`FOCUS_ESCAPES`].
fn is_focus_escape(trigger: &gtk::ShortcutTrigger) -> bool {
    FOCUS_ESCAPES.iter().any(|accel| {
        gtk::ShortcutTrigger::parse_string(accel).is_some_and(|escape| escape.equal(trigger))
    })
}

/// The shortcuts' one action: consume the key when the pane owns it, so no built-in
/// binding below acts on it. Reached only when the window's accelerator for the key
/// did not run its command.
fn swallow_declined_app_key(
    widget: &gtk::Widget,
    _args: Option<&glib::Variant>,
) -> glib::Propagation {
    let Some(pane) = widget.downcast_ref::<gtk::TextView>() else {
        return glib::Propagation::Proceed;
    };
    if focus_site(pane).owns_app_keys() {
        glib::Propagation::Stop
    } else {
        glib::Propagation::Proceed
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;
    use crate::codeview::CodePreviewView;

    /// Present `pane` in a window, focused, over a document with nothing selected.
    fn presented(pane: &gtk::TextView) -> gtk::Window {
        pane.buffer()
            .set_text("A document with nothing selected.\nA second line.\n");
        let window = gtk::Window::new();
        window.set_default_size(400, 300);
        window.set_child(Some(pane));
        window.present();
        pane.grab_focus();
        crate::testpump::until(crate::testpump::Clock::Idle, "the pane to focus", || {
            pane.has_focus()
        });
        let buf = pane.buffer();
        buf.place_cursor(&buf.end_iter());
        window
    }

    fn shortcut_controllers(pane: &gtk::TextView) -> Vec<gtk::ShortcutController> {
        let controllers = pane.observe_controllers();
        (0..controllers.n_items())
            .filter_map(|i| controllers.item(i))
            .filter_map(|c| c.downcast::<gtk::ShortcutController>().ok())
            .collect()
    }

    fn shortcuts(controller: &gtk::ShortcutController) -> Vec<gtk::Shortcut> {
        (0..controller.n_items())
            .filter_map(|i| controller.item(i))
            .filter_map(|s| s.downcast::<gtk::Shortcut>().ok())
            .collect()
    }

    /// The shortcut in `controller` whose trigger is `accel`.
    fn shortcut_for(controller: &gtk::ShortcutController, accel: &str) -> Option<gtk::Shortcut> {
        let wanted = gtk::ShortcutTrigger::parse_string(accel).expect("the accel parses");
        shortcuts(controller)
            .into_iter()
            .find(|s| s.trigger().is_some_and(|t| t.equal(&wanted)))
    }

    /// The selection's length in characters.
    fn selected_chars(pane: &gtk::TextView) -> i32 {
        pane.buffer()
            .selection_bounds()
            .map_or(0, |(start, end)| end.offset() - start.offset())
    }

    /// **The pane never stands between Ctrl+Tab and GTK's way out of it.** Tab types a
    /// tab in a text view, so `GtkTextView`'s own Ctrl+Tab / Ctrl+Shift+Tab `move-focus`
    /// binding is a keyboard user's only exit from the editor: the application's
    /// controller holds neither keystroke, and the pane's own binding for each moves
    /// focus off the editor.
    /// Mutation check: dropping the `is_focus_escape` skip fails the first assertion.
    #[gtktest::test]
    fn the_pane_leaves_ctrl_tab_to_move_focus_out_of_the_editor() {
        let (_buf, editor) = crate::window::build_tab_editor("");
        let editor: gtk::TextView = editor.upcast();
        editor.buffer().set_text("Some text.\n");
        let next = gtk::Button::with_label("next");
        let row = gtk::Box::new(gtk::Orientation::Vertical, 0);
        row.append(&editor);
        row.append(&next);
        let window = gtk::Window::new();
        window.set_default_size(400, 300);
        window.set_child(Some(&row));
        window.present();
        let ours = shortcut_controllers(&editor)
            .into_iter()
            .find(|c| c.name().as_deref() == Some(CONTROLLER_NAME))
            .expect("the editor carries the application-owned-keys controller");
        for accel in ["<Control>Tab", "<Control><Shift>Tab"] {
            assert!(
                shortcut_for(&ours, accel).is_none(),
                "{accel} must not be swallowed at the pane: it is the way out of the editor"
            );
            editor.grab_focus();
            crate::testpump::until(crate::testpump::Clock::Idle, "the editor to focus", || {
                editor.has_focus()
            });
            let builtin = shortcut_controllers(&editor)
                .into_iter()
                .filter(|c| c.name().as_deref() != Some(CONTROLLER_NAME))
                .find_map(|c| shortcut_for(&c, accel))
                .unwrap_or_else(|| panic!("GtkTextView binds {accel} to move-focus"));
            let args = builtin.arguments();
            builtin
                .action()
                .expect("a binding with an action")
                .activate(gtk::ShortcutActionFlags::empty(), &editor, args.as_ref());
            assert!(
                !editor.has_focus(),
                "{accel} moves the focus out of the editor"
            );
        }
        window.destroy();
    }

    /// **Comment's shortcut, declined with nothing selected, does not select the
    /// document** — in the editor and in the preview (TDD 17.23).
    ///
    /// Positive control first: the pane's own class binding for the very same keystroke
    /// exists and, run, selects the whole document — the defect as the reader met it,
    /// on this GTK. Then the application's controller: it holds that keystroke, runs in
    /// the capture phase (so before every class binding, and after the window's own
    /// accelerators), and consumes it. Without the controller there is nothing between
    /// the declined accelerator and the class binding, and the first `expect` fails.
    #[gtktest::test]
    fn the_comment_shortcut_declined_in_a_pane_selects_nothing() {
        let accel = crate::keymap::active()
            .primary("win.annotate")
            .expect("Comment has a shortcut on every platform")
            .to_string();
        let (_buf, editor) = crate::window::build_tab_editor("");
        let preview = CodePreviewView::new();
        for pane in [editor.upcast::<gtk::TextView>(), preview.upcast()] {
            let window = presented(&pane);

            let ours = shortcut_controllers(&pane)
                .into_iter()
                .find(|c| c.name().as_deref() == Some(CONTROLLER_NAME))
                .expect("the pane carries the application-owned-keys controller");
            assert_eq!(ours.propagation_phase(), gtk::PropagationPhase::Capture);
            let swallow = shortcut_for(&ours, &accel)
                .expect("the controller holds Comment's keystroke")
                .action()
                .expect("a shortcut with an action");
            assert!(
                swallow.activate(gtk::ShortcutActionFlags::empty(), &pane, None),
                "Comment's keystroke must be consumed at the focused pane"
            );
            assert_eq!(selected_chars(&pane), 0, "consuming it selects nothing");

            // The positive control: what the key reached before the controller existed.
            let builtin = shortcut_controllers(&pane)
                .into_iter()
                .filter(|c| c.name().as_deref() != Some(CONTROLLER_NAME))
                .find_map(|c| shortcut_for(&c, &accel));
            if let Some(builtin) = builtin {
                let args = builtin.arguments();
                let builtin = builtin.action().expect("a binding with an action");
                assert!(
                    builtin.downcast_ref::<gtk::CallbackAction>().is_none(),
                    "the built-in binding is GTK's own, not ours"
                );
                builtin.activate(gtk::ShortcutActionFlags::empty(), &pane, args.as_ref());
                assert!(
                    selected_chars(&pane) > 0,
                    "positive control: the pane's own binding for {accel} selects the \
                     document, which is the fall-through this controller stops"
                );
            } else {
                // macOS binds Comment to Cmd+/, which no GTK class binding uses.
                eprintln!(
                    "SKIPPED [17.23]: positive control — no built-in binding for {accel} \
                     on this pane here"
                );
            }
            window.destroy();
        }
    }

    /// **Every keystroke the keymap binds is held**, so a collision nobody listed —
    /// Ctrl+\, F7, Alt+Left — is covered as well as Comment's; except GTK's focus
    /// escapes, which are left to the pane (`FOCUS_ESCAPES`).
    #[gtktest::test]
    fn every_bound_keystroke_is_held_at_the_pane() {
        let preview = CodePreviewView::new();
        let pane: gtk::TextView = preview.upcast();
        let ours = shortcut_controllers(&pane)
            .into_iter()
            .find(|c| c.name().as_deref() == Some(CONTROLLER_NAME))
            .expect("the controller");
        for (command, keys) in crate::keymap::active().entries() {
            for key in keys {
                let trigger = gtk::ShortcutTrigger::parse_string(key).expect("the key parses");
                if is_focus_escape(&trigger) {
                    continue;
                }
                assert!(
                    shortcut_for(&ours, key).is_some(),
                    "{command}'s {key} must stop at the pane when declined"
                );
            }
        }
    }

    /// **A field the reader types into keeps its keys** — the annotation comment field
    /// is a text view in a popover parented to the pane, and its Ctrl+A is its own.
    #[gtktest::test]
    fn a_field_in_a_popover_on_the_pane_keeps_its_keys() {
        let preview = CodePreviewView::new();
        let pane: gtk::TextView = preview.clone().upcast();
        let window = presented(&pane);
        let field = crate::widgets::textfield::named_text_area("Comment", "draft");
        let popover = gtk::Popover::new();
        popover.set_autohide(false);
        popover.set_child(Some(&field));
        popover.set_parent(&pane);
        popover.popup();
        field.grab_focus();
        crate::testpump::until(crate::testpump::Clock::Idle, "the field to focus", || {
            field.has_focus()
        });
        assert!(
            !swallow_declined_app_key(pane.upcast_ref(), None).is_stop(),
            "a key declined while a field holds focus must reach the field"
        );
        popover.popdown();
        popover.unparent();
        window.destroy();
    }
}
