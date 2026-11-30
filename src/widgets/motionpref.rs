//! Whether the desktop lets something on screen move: `gtk-enable-animations`, and GTK
//! ≥ 4.22's `gtk-interface-reduced-motion`. The spotlight (TDD 9.41) asks before it
//! plays.
//!
//! A deliberate LEAF — `gtk` and `glib` only, no `crate::` path — so
//! `tests/motion_preference.rs` can pull it in by `#[path]` and prove the read against
//! a real `GtkSettings` in a process of its own. Those writes are process-global, so the
//! main-thread suite would carry them into every later test; the suite overrides the
//! answer instead (`spotlight::MotionOverride`). Keep it a leaf.

use gtk::glib;
use gtk::prelude::*;

/// GTK ≥ 4.22's reduced-motion setting, read by name (gtk4-rs has no binding).
pub(crate) const REDUCED_MOTION_SETTING: &str = "gtk-interface-reduced-motion";

/// Whether the desktop allows motion at all, read from `settings`.
pub(crate) fn motion_allowed(settings: &gtk::Settings) -> bool {
    // Since GTK 4.22; absent before, and reading an absent property warns, so look it
    // up first. No gtk4-rs binding exists, hence by name. An enum Value reads back
    // through its integer.
    let name = REDUCED_MOTION_SETTING;
    let reduced = settings.find_property(name).and_then(|_| {
        glib::EnumValue::from_value(&settings.property_value(name)).map(|(_, e)| e.value())
    });
    motion_permitted(settings.is_gtk_enable_animations(), reduced)
}

/// The rule [`motion_allowed`] reads the two settings into: animations on, and reduced
/// motion absent (GTK < 4.22) or not `GTK_REDUCED_MOTION_REDUCE` (1).
pub(crate) fn motion_permitted(enable_animations: bool, reduced_motion: Option<i32>) -> bool {
    enable_animations && reduced_motion != Some(1)
}
