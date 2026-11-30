//! The spotlight's motion check read against a real `GtkSettings` (TDD 9.41).
//!
//! `src/widgets/spotlight.rs` unit-tests the RULE (`motion_permitted`) and the suite
//! overrides the answer (`MotionOverride`), so nothing there proves that
//! `motion_allowed` actually READS the two desktop settings: a read of the wrong
//! property, or an enum read-back that always yields `None`, would pass all of it and
//! leave the glow playing for a reader who turned motion off.
//!
//! So this target writes both settings, each in both directions, and asks
//! `motion_allowed` after every write. The writes are process-global and GTK cannot be
//! un-initialised, so in the shared suite they would reach every body that ran after
//! them; that isolation is why this is its own `harness = false` process, per
//! `Cargo.toml` and `tests/macos_dark_mode.rs`. Do not fold it in.
//!
//! Before GTK 4.22 there is no reduced-motion setting; that half says so and is
//! skipped, and the animations half still runs.
//!
//! Run: `cargo test --features gtk-integration-tests --test motion_preference`

// The module under test, pulled in by path: the crate's tree is `pub(crate)`, which an
// external target cannot import. It is a leaf (see its header), so this costs nothing
// else.
#[path = "../src/widgets/motionpref.rs"]
#[allow(dead_code)]
mod motionpref;

use gtk::glib;
use gtk::prelude::*;
use motionpref::{motion_allowed, REDUCED_MOTION_SETTING};

/// `GTK_REDUCED_MOTION_NO_PREFERENCE` and `GTK_REDUCED_MOTION_REDUCE`.
const NO_PREFERENCE: i32 = 0;
const REDUCE: i32 = 1;

fn set_reduced(settings: &gtk::Settings, value: i32) {
    let pspec = settings
        .find_property(REDUCED_MOTION_SETTING)
        .expect("checked present by the caller");
    let class = glib::EnumClass::with_type(pspec.value_type()).expect("an enum setting");
    let v = class.to_value(value).expect("a GtkReducedMotion value");
    settings.set_property_from_value(REDUCED_MOTION_SETTING, &v);
    let back = glib::EnumValue::from_value(&settings.property_value(REDUCED_MOTION_SETTING))
        .map(|(_, e)| e.value());
    assert_eq!(back, Some(value), "the reduced-motion write did not take");
}

fn main() {
    #[cfg(windows)]
    std::env::set_var("GTK_CSD", "0");
    gtk::init().expect("GTK init on the process main thread");
    let settings = gtk::Settings::default().expect("a default GtkSettings");
    let has_reduced = settings.find_property(REDUCED_MOTION_SETTING).is_some();

    // The property's presence follows the GTK the process runs against: a misspelt
    // name would read as "absent" and silently skip the half below.
    let runtime_422 = gtk::check_version(4, 22, 0).is_none();
    assert_eq!(
        has_reduced,
        runtime_422,
        "`{REDUCED_MOTION_SETTING}` present={has_reduced} on a GTK {}≥ 4.22",
        if runtime_422 { "" } else { "not " }
    );

    // Positive control: everything permits motion, so a `false` below is the setting's
    // doing and not a constant.
    settings.set_gtk_enable_animations(true);
    if has_reduced {
        set_reduced(&settings, NO_PREFERENCE);
    }
    assert!(
        motion_allowed(&settings),
        "control: motion with both settings permitting it"
    );

    // Animations off stills it.
    settings.set_gtk_enable_animations(false);
    assert!(
        !settings.is_gtk_enable_animations(),
        "the animations write did not take"
    );
    assert!(
        !motion_allowed(&settings),
        "animations off must still the glow"
    );
    settings.set_gtk_enable_animations(true);
    assert!(motion_allowed(&settings), "animations back on must free it");

    if has_reduced {
        set_reduced(&settings, REDUCE);
        assert!(
            !motion_allowed(&settings),
            "reduced motion must still the glow"
        );
        set_reduced(&settings, NO_PREFERENCE);
        assert!(motion_allowed(&settings), "no preference must free it");
        println!("motion_preference: both settings checked.");
    } else {
        println!(
            "motion_preference: SKIPPED [GTK < 4.22 has no `{REDUCED_MOTION_SETTING}`] — \
             the animations setting alone was checked."
        );
    }
}
