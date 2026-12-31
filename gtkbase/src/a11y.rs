//! The accessible name of a control and its tooltip, set together: a tooltip is no name to a
//! screen reader, and GTK takes neither for the other. The application's own `a11y` says
//! more, and adds what goes by its command tables.

use gtk::accessible::Property;
use gtk::prelude::*;

/// Name a control whose tooltip *is* its name — no shortcut, no extra hint.
///
/// The accessible name and the tooltip are the same string by construction, which is
/// the point: they cannot drift.
pub fn name(control: &impl IsA<gtk::Widget>, label: &str) {
    let control = control.as_ref();
    #[expect(clippy::disallowed_methods)] // this module IS the sanctioned route
    control.set_tooltip_text(Some(label));
    control.update_property(&[Property::Label(label)]);
}

/// Name a control whose tooltip carries a hint this module should not re-derive — a
/// shortcut that lives in a key controller rather than in the command tables, for
/// instance. The tooltip is used verbatim; the accessible name is the bare `label`.
pub fn name_with_tooltip(control: &impl IsA<gtk::Widget>, label: &str, tooltip: &str) {
    let control = control.as_ref();
    #[expect(clippy::disallowed_methods)] // this module IS the sanctioned route
    control.set_tooltip_text(Some(tooltip));
    control.update_property(&[Property::Label(label)]);
}

/// Name a **text field** — an entry that carries a placeholder but no visible label.
///
/// Deliberately sets no tooltip: a hover tip over a text field is not this application's
/// idiom, and the field already shows its placeholder. This is the one entry point that
/// names without touching the tooltip, because a placeholder is the *third* string that
/// looks like a name and is not one — GTK publishes it as `Placeholder`, which AT reads
/// as a hint about the expected content rather than as the field's identity, and which
/// disappears the moment the user types.
pub fn name_field(field: &impl IsA<gtk::Widget>, label: &str) {
    field.as_ref().update_property(&[Property::Label(label)]);
}

/// Attach an explanatory **description** — a tooltip that is not a name: why a control
/// is unavailable, a tab's full path, an image's alt text.
///
/// `None` clears both. Deliberately does not touch the name: a control keeps whatever
/// identity it already has, and gains (or loses) the explanation on top of it.
pub fn describe(control: &impl IsA<gtk::Widget>, description: Option<&str>) {
    let control = control.as_ref();
    #[expect(clippy::disallowed_methods)] // this module IS the sanctioned route
    control.set_tooltip_text(description);
    control.update_property(&[Property::Description(description.unwrap_or(""))]);
}

/// Whether `control` carries an accessible **name**.
///
/// GTK 4.6 exposes no getter for an accessible property (`gtk_accessible_get_at_context`
/// is 4.10), so the only read-back at this project's floor is the testing entry point
/// `gtk_test_accessible_has_property` — present in 4.6.9 (`nm -D`-confirmed, the GTK4Rs/AP-114
/// discipline), non-variadic, and asking exactly the question the regression guard needs:
/// *was a name set at all*, which is the omission this module exists to prevent.
#[cfg(any(test, feature = "test-support"))]
pub fn has_name(control: &impl IsA<gtk::Widget>) -> bool {
    use gtk::glib::translate::{IntoGlib, ToGlibPtr};
    let accessible = control.as_ref().clone().upcast::<gtk::Accessible>();
    // SAFETY: a live accessible and a property's number.
    unsafe {
        gtk::ffi::gtk_test_accessible_has_property(
            accessible.to_glib_none().0,
            gtk::AccessibleProperty::Label.into_glib(),
        ) != 0
    }
}
