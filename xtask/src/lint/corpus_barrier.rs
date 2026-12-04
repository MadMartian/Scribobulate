//! The corpus for check 27 — a window destroyed in a `window::` GTK test outside the
//! teardown barrier.
//!
//! Same contract as `corpus.rs`: every case calls the predicate THE CHECK calls. Each
//! violation case names the line it must report, so a check that fires on the wrong line,
//! or on production code beside the test, fails here too.

use crate::lint::checks::architecture::destroys_outside_barrier;

/// A violation: an inline test module that destroys its own window.
#[test]
fn a_destroy_in_an_inline_test_module_is_reported() {
    let text = "\
fn production(window: &gtk::Window) {
    window.destroy();
}

#[cfg(all(test, feature = \"gtk-integration-tests\"))]
mod gtk_integration_tests {
    #[gtktest::test]
    fn case() {
        let window = build();
        window.destroy();
    }
}
";
    let found = destroys_outside_barrier(&[("src/window/thing.rs", text)]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("src/window/thing.rs:10:"), "{found:?}");
}

/// A violation in a test-only FILE: the gate is on its declaration in the parent, through
/// a doc comment, and `testpump`'s popover-safe destroy counts as a destroy.
#[test]
fn a_destroy_in_a_test_file_declared_under_a_gate_is_reported() {
    let parent = "\
mod scope;
/// The bar, driven.
#[cfg(all(test, feature = \"gtk-integration-tests\"))]
mod bartests;
";
    let tests = "\
#[gtktest::test]
fn case() {
    let window = build();
    crate::testpump::destroy_after_tooltip_delay(&window, || {});
}
";
    let found = destroys_outside_barrier(&[
        ("src/window/find.rs", parent),
        ("src/window/find/bartests.rs", tests),
    ]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].starts_with("src/window/find/bartests.rs:4:"),
        "{found:?}"
    );
}

/// Compliant: the test ends at the barrier, production code destroys windows freely, a
/// file whose parent declares it WITHOUT a gate is production code, and a destroy only
/// mentioned in a comment is not a call.
#[test]
fn a_test_that_ends_at_the_barrier_is_clean() {
    let parent = "mod scope;\nmod bartests;\n";
    let production = "\
fn close(window: &gtk::Window) {
    window.destroy();
}
";
    let tests = "\
fn production(window: &gtk::Window) {
    window.destroy();
}

#[cfg(all(test, feature = \"gtk-integration-tests\"))]
mod gtk_integration_tests {
    #[gtktest::test]
    fn case() {
        let window = build();
        // Not `window.destroy()`: the barrier does it.
        crate::window::testkit::teardown([window], ());
    }
}
";
    let found = destroys_outside_barrier(&[
        ("src/window/find.rs", parent),
        ("src/window/find/bartests.rs", production),
        ("src/window/thing.rs", tests),
    ]);
    assert!(found.is_empty(), "FALSE POSITIVE: {found:?}");
}

/// The barrier's own file is where the destroy belongs.
#[test]
fn the_barrier_itself_may_destroy() {
    let text = "\
#[cfg(all(test, feature = \"gtk-integration-tests\"))]
mod barrier {
    fn teardown(window: gtk::Window) {
        window.destroy();
    }
}
";
    let found = destroys_outside_barrier(&[("src/window/testkit.rs", text)]);
    assert!(found.is_empty(), "FALSE POSITIVE: {found:?}");
}
